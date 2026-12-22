"""Check saved Rust documents, with versioned UTF-16 diagnostics."""

from __future__ import annotations

from dataclasses import dataclass
from urllib.parse import unquote, urlsplit

from transport import RpcError, send
from verification import Error, Json, Verifier, require, source_path


def position(text: str, span: Json) -> Json:
    lines = text.split("\n")

    def point(line, column):
        i = max(0, min(len(lines) - 1, line - 1))
        prefix = lines[i].rstrip("\r")[: max(0, column - 1)]
        return {"line": i, "character": len(prefix.encode("utf-16-le")) // 2}

    line = span.get("line", 1)
    column = span.get("column", 1)
    start = point(line, column)
    end = point(span.get("end_line", line), span.get("end_column", column + 1))
    if (end["line"], end["character"]) < (start["line"], start["character"]):
        end = start
    return {"start": start, "end": end}


def diagnostic(row: Json, text: str, span: Json) -> Json:
    status = row["status"]
    severity = {"Proven": 3, "Disproven": 1, "InternalError": 1}.get(status, 2)
    assurance = row.get("backend") or "verifier"
    if row.get("level"):
        assurance += ", " + row["level"]
    details = [f"{status} {row['function']} ({assurance})", row["message"]]
    if row.get("counterexample") is not None:
        label = "Replayed" if row.get("replay") else "Candidate"
        details.append(f"{label} inputs {row['counterexample']}")
    replay = row.get("replay")
    if isinstance(replay, dict) and replay.get("z3_unique_result") is not None:
        details.append(f"Unique contract result for this input (Z3) {replay['z3_unique_result']}")
    if row.get("assumptions"):
        details.append(f"Assumptions {row['assumptions']}")
    return {
        "source": "Provably",
        "code": row["code"],
        "severity": severity,
        "message": "\n".join(details),
        "range": position(text, span),
    }


def problem(message: str) -> Json:
    return {
        "source": "Provably",
        "code": "adapter",
        "severity": 1,
        "message": message,
        "range": position("", {}),
    }


@dataclass
class Document:
    version: int
    text: str


class Lsp:
    def __init__(self, verifier: Verifier, workspace: bool):
        self.verifier = verifier
        self.workspace = workspace
        self.documents: dict[str, Document] = {}
        self.initialized = False
        self.stopped = False

    def path(self, uri: str):
        parsed = urlsplit(uri)
        require(
            parsed.scheme == "file"
            and parsed.netloc in ("", "localhost")
            and not parsed.query
            and not parsed.fragment
            and parsed.path.startswith("/"),
            "expected a local file URI",
        )
        return source_path(self.verifier.root, unquote(parsed.path, errors="strict"))

    def publish(self, uri: str, diagnostics: list[Json]):
        params: Json = {"uri": uri, "diagnostics": diagnostics}
        if uri in self.documents:
            params["version"] = self.documents[uri].version
        send({"method": "textDocument/publishDiagnostics", "params": params}, lsp=True)

    def check(self, uri: str, saved: str | None):
        doc = self.documents[uri]
        try:
            path = self.path(uri)
            if saved is not None:
                require(saved == doc.text, "save differs from the synchronized editor buffer")
            require(
                path.read_text(encoding="utf-8") == doc.text.replace("\r\n", "\n"),
                "save this buffer before checking",
            )
            if self.workspace:
                for other, buffer in self.documents.items():
                    if other != uri:
                        require(
                            self.path(other).read_text(encoding="utf-8")
                            == buffer.text.replace("\r\n", "\n"),
                            "save all open Rust documents before checking the workspace",
                        )
            try:
                result = self.verifier.check(None if self.workspace else path)
            except FileNotFoundError as exc:
                raise Error(
                    "Cannot start cargo-provably. Check PATH or set an absolute "
                    "verifier path with --verifier (VS Code setting provably.executable)."
                ) from exc
            require(
                path.read_text(encoding="utf-8") == doc.text.replace("\r\n", "\n"),
                "document changed during verification",
            )
            diagnostics = []
            elsewhere = 0
            here = 0
            for row in result.results:
                span = row.get("span") or {}
                if row["function"] == "<selection>":
                    diagnostics.append(diagnostic(row, doc.text, {}))
                    here += 1
                    continue
                if span.get("file") and source_path(self.verifier.root, span["file"]) != path:
                    elsewhere += int(row["status"] != "Proven")
                    continue
                here += 1
                if row["status"] != "Proven" or row.get("assumptions") or row.get("level") == "L2":
                    diagnostics.append(diagnostic(row, doc.text, span))
            if elsewhere:
                diagnostics.append(problem(f"{elsewhere} issue(s) elsewhere in the workspace"))
            if not here:
                diagnostics.append(problem("The verifier returned no results for this document"))
            self.publish(uri, diagnostics)
            return {
                "proven": result.proven and here > 0,
                "results": here,
                "backend": result.backend,
            }
        except (Error, OSError, ValueError, TypeError) as exc:
            self.publish(uri, [problem(str(exc))])
            return {"proven": False, "error": str(exc)}

    def handle(self, method: str, params: Json):
        if method == "exit":
            raise SystemExit(0 if self.stopped else 1)
        if self.stopped:
            raise RpcError(-32600, "server has shut down")
        if method == "initialize":
            require(not self.initialized, "already initialized")
            self.initialized = True
            return {
                "capabilities": {
                    "positionEncoding": "utf-16",
                    "textDocumentSync": {
                        "openClose": True,
                        "change": 1,
                        "save": {"includeText": True},
                    },
                },
                "serverInfo": {"name": "Provably", "version": "0.1.0"},
            }
        if not self.initialized:
            raise RpcError(-32002, "initialize first")
        if method == "shutdown":
            self.stopped = True
            return None
        if method in {"initialized", "$/cancelRequest", "$/setTrace"}:
            return None
        if method not in {
            "textDocument/didOpen",
            "textDocument/didChange",
            "textDocument/didSave",
            "textDocument/didClose",
            "provably/check",
        }:
            raise RpcError(-32601, "method not found")
        item = params["textDocument"]
        uri = item["uri"]
        if method == "textDocument/didOpen":
            self.documents[uri] = Document(item["version"], item["text"])
        elif method == "textDocument/didChange":
            changes = params["contentChanges"]
            require(len(changes) == 1 and "range" not in changes[0], "expected full-text sync")
            self.documents[uri] = Document(item["version"], changes[0]["text"])
            for open_uri in self.documents if self.workspace else [uri]:
                self.publish(open_uri, [])
        elif method == "textDocument/didClose":
            self.documents.pop(uri, None)
            self.publish(uri, [])
        else:
            require(uri in self.documents, "open the document first")
            if "version" in item:
                require(self.documents[uri].version == item["version"], "stale document version")
            return self.check(uri, params.get("text"))
        return None
