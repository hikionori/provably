// Exercise the real stdio protocol using the VS Code client's protocol library.
"use strict";

const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const test = require("node:test");
const { pathToFileURL } = require("node:url");
const lsp = require("vscode-languageserver-protocol/node");

test("VS Code protocol clears replay diagnostics on edit and shows hybrid evidence on recheck",
    { timeout: 60000 }, async t => {
        const root = fs.mkdtempSync(path.join(os.tmpdir(), "provably-lsp-"));
        t.after(() => fs.rmSync(root, { recursive: true, force: true }));
        const source = path.join(root, "check.rs");
        fs.copyFileSync(path.resolve(__dirname, "../../samples/invalid.rs"), source);
        const uri = pathToFileURL(source).href;
        const text = fs.readFileSync(source, "utf8");
        const bridge = path.resolve(__dirname, "../bridge");
        const child = spawn("python3", ["-I", bridge, "lsp", "--mode", "hybrid"], {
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
        assert.equal(checked.mode, "hybrid");
        assert.equal(checked.provenance, null);
        assert.equal(checked.results, 2);
        assert.equal(updates[0].uri, uri);
        assert.deepEqual(updates[0].diagnostics.map(d => d.code), ["PV0001", "PV0001"]);
        assert(updates[0].diagnostics.every(d => d.data.provenance === "ConcreteCounterexample"));
        await connection.sendNotification(lsp.DidChangeTextDocumentNotification.type, {
            textDocument: { uri, version: 2 }, contentChanges: [{ text: text + "\n" }],
        });
        const fixed = [
            "#[provably::requires(n < 255)]",
            "#[provably::assumes(n <= 10)]",
            "#[provably::ensures(result == n + 1)]",
            "pub fn next(n: u8) -> u8 { n + 1 }",
        ].join("\n");
        fs.writeFileSync(source, fixed);
        await connection.sendNotification(lsp.DidChangeTextDocumentNotification.type, {
            textDocument: { uri, version: 3 }, contentChanges: [{ text: fixed }],
        });
        const repaired = await connection.sendRequest("provably/check", {
            textDocument: { uri, version: 3 },
        });
        assert.equal(repaired.proven, true);
        assert.equal(repaired.provenance, "KernelChecked");
        assert.equal(updates[1].version, 2);
        assert.deepEqual(updates[1].diagnostics, []);
        const [proof] = updates.at(-1).diagnostics;
        assert.deepEqual(proof.data, { mode: "hybrid", provenance: "KernelChecked" });
        assert.match(proof.message, /Preconditions .*n < 255/);
        assert.match(proof.message, /Trusted assumptions .*n <= 10/);
        await connection.sendRequest(lsp.ShutdownRequest.type);
        const exited = once(child, "exit");
        await connection.sendNotification(lsp.ExitNotification.type);
        const [code] = await exited;
        assert.equal(code, 0);
    });
