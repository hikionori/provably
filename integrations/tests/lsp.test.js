// Exercise the real stdio protocol using the VS Code client's protocol library.
"use strict";

const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const lsp = require("vscode-languageserver-protocol/node");

test("VS Code protocol receives replayed failures and clears them on edit",
    { timeout: 60000 }, async t => {
        const root = path.resolve(__dirname, "../..");
        const source = path.resolve(root, "samples/invalid.rs");
        const uri = pathToFileURL(source).href;
        const text = fs.readFileSync(source, "utf8");
        const child = spawn("python3", ["-I", "integrations/bridge", "lsp"], {
            cwd: root, stdio: ["pipe", "pipe", "inherit"],
        });
        const connection = lsp.createProtocolConnection(
            new lsp.StreamMessageReader(child.stdout),
            new lsp.StreamMessageWriter(child.stdin),
        );
        t.after(() => {
            connection.dispose();
            if (child.exitCode === null) child.kill();
        });
        const updates = [];
        connection.onNotification(lsp.PublishDiagnosticsNotification.type, msg => updates.push(msg));
        connection.listen();
        const { capabilities } = await connection.sendRequest(lsp.InitializeRequest.type, {
            processId: process.pid, rootUri: pathToFileURL(root).href, capabilities: {},
        });
        assert.equal(capabilities.positionEncoding, "utf-16");
        await connection.sendNotification(lsp.InitializedNotification.type, {});
        await connection.sendNotification(lsp.DidOpenTextDocumentNotification.type, {
            textDocument: { uri, languageId: "rust", version: 1, text },
        });
        const checked = await connection.sendRequest("provably/check", {
            textDocument: { uri, version: 1 },
        });
        assert.equal(checked.proven, false);
        assert.equal(checked.results, 2);
        assert.equal(updates[0].uri, uri);
        assert.deepEqual(updates[0].diagnostics.map(d => d.code), ["PV0001", "PV0001"]);
        await connection.sendNotification(lsp.DidChangeTextDocumentNotification.type, {
            textDocument: { uri, version: 2 }, contentChanges: [{ text: text + "\n" }],
        });
        await connection.sendRequest(lsp.ShutdownRequest.type);
        assert.equal(updates[1].version, 2);
        assert.deepEqual(updates[1].diagnostics, []);
        const exited = once(child, "exit");
        await connection.sendNotification(lsp.ExitNotification.type);
        const [code] = await exited;
        assert.equal(code, 0);
    });
