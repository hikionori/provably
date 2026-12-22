"""Check saved Rust documents, with versioned UTF-16 diagnostics."""

from __future__ import annotations

from dataclasses import dataclass
from pathlib import Path
from urllib.parse import unquote, urlsplit

from transport import RpcError, send
from verification import Error, Json, Verifier, require, source_path


def position(text: str, span: Json) -> Json:
    lines = text.split("\n")

    def point(line, column):
        i = max(0, min(len(lines) - 1, line - 1))
        # The compiler omits a UTF-8 BOM. Some editors retain it in their buffer.
        offset = int(i == 0 and text.startswith("\ufeff"))
        prefix = lines[i].rstrip("\r")[: offset + max(0, column - 1)]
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
    assurance = f"{row['mode']}, {row['backend']}, {row['provenance']}"
    if row.get("level"):
        assurance += ", " + row["level"]
    details = [f"{status} {row['function']} ({assurance})", row["message"]]
    replay = row.get("replay")
    if row.get("counterexample") is not None:
        label = "Replayed" if replay else "Candidate (unconfirmed)"
        details.append(f"{label} inputs {row['counterexample']}")
    if replay:
        details.append(
            "Compiled replay panicked"
            if replay["outcome"] == "panic"
            else f"Compiled replay returned {replay['value']}"
        )
        if replay.get("z3_unique_result") is not None:
            details.append(f"Unique contract result for this input (Z3) {replay['z3_unique_result']}")
    spec = row["specification"]
    if spec.get("requires"):
        details.append(f"Preconditions {spec['requires']}")
    if spec.get("assumes"):
        details.append(f"Trusted assumptions (#[assumes]) {spec['assumes']}")
    if spec.get("invariants"):
        details.append(f"Type invariants {spec['invariants']}")
    if row.get("dependencies"):
        details.append(f"Dependencies {row['dependencies']}")
    if row.get("level") == "L2":
        details.append("Safety only. No functional postcondition was checked.")
    return {
        "source": "Provably",
        "code": row["code"],
        "severity": severity,
        "data": {"mode": row["mode"], "provenance": row["provenance"]},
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

    def path(self, uri: str) -> Path:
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

    def saved_paths(self, uri: str) -> dict[str, Path]:
        paths = {}
        for key in self.documents if self.workspace else [uri]:
            path = self.path(key)
            # Rust normalizes CRLF once. Python universal newlines would
            # also turn a bare CR inside a line comment into a new Rust line.
            disk = path.read_bytes().decode("utf-8-sig").replace("\r\n", "\n")
            buffer = self.documents[key].text.removeprefix("\ufeff").replace("\r\n", "\n")
            require("\r" not in disk and "\r" not in buffer, "save Rust sources with LF or CRLF endings")
            require(
                disk == buffer,
                "save this buffer before checking"
                if key == uri
                else "save all open Rust documents before checking the workspace",
            )
            paths[key] = path
        return paths

    def check(self, uri: str, saved: str | None):
        try:
            if saved is not None:
                require(
                    saved == self.documents[uri].text,
                    "save differs from the synchronized editor buffer",
                )
            paths = self.saved_paths(uri)
            try:
                result = self.verifier.check(None if self.workspace else paths[uri])
            except FileNotFoundError as exc:
                raise Error(
                    "Cannot start cargo-provably. Check PATH or set an absolute "
                    "verifier path with --verifier (VS Code setting provably.executable)."
                ) from exc
            require(self.saved_paths(uri) == paths, "document paths changed during verification")

            # The results may include dependencies in other modules. Publish each
            # diagnostic against the version and UTF-16 text of its own buffer.
            by_path: dict[Path, list[Json]] = {}
            elsewhere = []
            for row in result.results:
                span = row.get("span") or {}
                require(
                    isinstance(span, dict) and isinstance(row.get("specification", {}), dict),
                    "invalid source diagnostic",
                )
                path = (
                    paths[uri]
                    if row["function"] == "<selection>"
                    else source_path(self.verifier.root, span.get("file"))
                )
                by_path.setdefault(path, []).append(row)
                if path != paths[uri] and row["status"] != "Proven":
                    relative = path.relative_to(self.verifier.root)
                    elsewhere.append(
                        f"{relative}:{span.get('line', 1)} {row['code']} {row['function']}"
                    )

            for key, path in paths.items():
                issues = []
                rows = by_path.get(path, [])
                for row in rows:
                    issues.append(diagnostic(row, self.documents[key].text, row.get("span") or {}))
                if key == uri:
                    if elsewhere:
                        issues.append(
                            problem(
                                f"{len(elsewhere)} issue(s) elsewhere in the workspace\n"
                                + "\n".join(elsewhere[:5])
                            )
                        )
                    if not rows:
                        issues.append(problem("The verifier returned no results for this document"))
                self.publish(key, issues)
            here = len(by_path.get(paths[uri], []))
            proven = result.proven and here > 0
            return {
                "proven": proven,
                "results": here,
                "backend": result.backend,
                "mode": result.mode,
                "provenance": result.results[0]["provenance"] if proven else None,
            }
        except (Error, OSError, ValueError, TypeError) as exc:
            if self.workspace:
                for other in self.documents:
                    if other != uri:
                        self.publish(other, [])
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
        require(isinstance(uri, str), "invalid document URI")
        if method == "textDocument/didOpen":
            require(uri not in self.documents, "document already open")
            require(
                type(item["version"]) is int and isinstance(item["text"], str), "invalid document"
            )
            self.documents[uri] = Document(item["version"], item["text"])
        elif method == "textDocument/didChange":
            changes = params["contentChanges"]
            require(
                uri in self.documents
                and type(item["version"]) is int
                and item["version"] > self.documents[uri].version,
                "stale document version",
            )
            require(
                isinstance(changes, list)
                and len(changes) == 1
                and isinstance(changes[0], dict)
                and "range" not in changes[0]
                and isinstance(changes[0]["text"], str),
                "expected full-text sync",
            )
            self.documents[uri] = Document(item["version"], changes[0]["text"])
            for open_uri in self.documents if self.workspace else [uri]:
                self.publish(open_uri, [])
        elif method == "textDocument/didClose":
            self.documents.pop(uri, None)
            self.publish(uri, [])
        else:
            require(uri in self.documents, "open the document first")
            if "version" in item:
                require(type(item["version"]) is int and self.documents[uri].version == item["version"],
                        "stale document version")
            return self.check(uri, params.get("text"))
        return None
