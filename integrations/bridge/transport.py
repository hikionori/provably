"""JSON-RPC over LSP headers or MCP's newline-delimited UTF-8 transport."""

from __future__ import annotations

import json
import sys

from verification import Error, Json, parse

LIMIT = 16 * 1024 * 1024


class RpcError(Exception):
    def __init__(self, code: int, message: str):
        super().__init__(message)
        self.code = code


def frame(stream, lsp: bool) -> bytes | None:
    if not lsp:
        data = stream.readline(LIMIT + 1)
        if len(data) > LIMIT:
            raise Error("MCP message too large")
        return data or None

    length = None
    for _ in range(32):
        header = stream.readline(4096)
        if not header and length is None:
            return None
        if header == b"\r\n":
            break
        name, sep, value = header.partition(b":")
        if not sep or not header.endswith(b"\r\n"):
            raise Error("invalid LSP header")
        if name.lower() == b"content-length":
            if length is not None or not value.strip().isdigit():
                raise Error("invalid or repeated LSP length")
            length = int(value.strip())
    else:
        raise Error("too many LSP headers")
    if length is None or length > LIMIT:
        raise Error("missing or excessive LSP length")
    data = stream.read(length)
    if len(data) != length:
        raise Error("truncated LSP message")
    return data


def send(message: Json, lsp: bool):
    data = json.dumps({"jsonrpc": "2.0", **message}, separators=(",", ":")).encode()
    prefix = f"Content-Length: {len(data)}\r\n\r\n".encode() if lsp else b""
    sys.stdout.buffer.write(prefix + data + (b"" if lsp else b"\n"))
    sys.stdout.buffer.flush()


def serve(server, lsp: bool) -> int:
    while (data := frame(sys.stdin.buffer, lsp)) is not None:
        try:
            request = parse(data)
        except Error as exc:
            send({"id": None, "error": {"code": -32700, "message": str(exc)}}, lsp)
            continue
        method = request.get("method")
        if request.get("jsonrpc") != "2.0" or not isinstance(method, str):
            send({"id": None, "error": {"code": -32600, "message": "invalid request"}}, lsp)
            continue
        params = request.get("params", {})
        response = {"id": request.get("id")}
        try:
            # A notification has no response channel. Never silently execute a
            # tool invocation or an explicit check without a valid request ID.
            if method in {"tools/call", "provably/check"} and type(request.get("id")) not in (
                int,
                str,
            ):
                raise RpcError(-32600, "expected a request ID")
            if params is not None and not isinstance(params, dict):
                raise RpcError(-32602, "expected an object")
            response["result"] = server.handle(method, params or {})
        except (RpcError, Error, OSError, ValueError, KeyError, TypeError) as exc:
            code = exc.code if isinstance(exc, RpcError) else -32602
            response["error"] = {"code": code, "message": str(exc)}
            if "id" not in request:
                print(f"{method} failed ({exc})", file=sys.stderr)
        if "id" in request:
            send(response, lsp)
    return 0
