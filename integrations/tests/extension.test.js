// Exercise extension activation and command routing without launching a GUI.
"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const test = require("node:test");
const vm = require("node:vm");

function extension(trusted, settings = { backend: "antt" }) {
    const state = { messages: [], started: 0 };
    const folder = { uri: { toString: () => "file:///repo", scheme: "file", fsPath: "/repo" } };
    const vscode = {
        workspace: {
            isTrusted: trusted,
            workspaceFolders: [folder],
            getWorkspaceFolder: () => folder,
            getConfiguration: () => ({ get: key => ({
                ...settings, workspace: true, executable: "/tools/cargo-provably",
            })[key] }),
        },
        window: {
            activeTextEditor: {
                document: { uri: { toString: () => "file:///repo/util.rs" }, languageId: "rust" },
            },
            showInformationMessage: message => state.messages.push(message),
            showWarningMessage: message => state.messages.push(message),
        },
        commands: { registerCommand: (name, callback) => { state[name] = callback; } },
        RelativePattern: class {},
    };
    class LanguageClient {
        constructor(_id, _name, server) { state.server = server; }
        async start() { state.started++; }
        async sendRequest(method, params) {
            assert.equal(method, "provably/check");
            assert.equal(params.textDocument.uri, "file:///repo/util.rs");
            return {
                proven: true, results: 2, backend: "antt",
                mode: settings.mode || "strict", provenance: "KernelChecked",
            };
        }
        async stop() { state.started--; }
    }
    const module = {};
    const source = fs.readFileSync(path.resolve(__dirname, "../extension.js"), "utf8");
    vm.runInNewContext(source, {
        module,
        require(id) {
            if (id === "vscode") return vscode;
            if (id === "vscode-languageclient/node") return { LanguageClient };
            throw new Error(id);
        },
    });
    const context = { subscriptions: [], asAbsolutePath: name => "/tools/" + name };
    return { state, context, vscode, api: module.exports };
}

test("does not launch tools in an untrusted folder", async () => {
    const { api, context, state } = extension(false);
    await api.activate(context);
    assert.equal(state.started, 0);
    assert.equal(state.server, undefined);
});

test("passes a single mode and displays the checked evidence", async () => {
    for (const mode of ["fast", "strict", "hybrid", undefined]) {
        const { api, context, state } = extension(true, { mode });
        await api.activate(context);
        assert.deepEqual([...state.server.args].slice(5, 7), ["--mode", mode || "fast"]);
        assert(!state.server.args.includes("--backend"));
        if (mode === "hybrid") {
            await state["provably.check"]();
            assert.match(state.messages.pop(), /hybrid mode .*KernelChecked/);
        }
        await api.deactivate();
    }
});

test("conflicting legacy and mode settings cannot downgrade verification", async () => {
    const { api, context, state } = extension(true, { mode: "fast", backend: "antt" });
    await api.activate(context);
    assert.equal(state.started, 0);
    assert.match(state.messages.pop(), /only one of provably.mode and provably.backend/);
});

test("uses the configured backend, refuses dirty files, and stops its client", async () => {
    const { api, context, state, vscode } = extension(true);
    await api.activate(context);
    assert.equal(state.server.command, "python3");
    assert.deepEqual([...state.server.args], [
        "-I", "/tools/bridge", "lsp", "--root", "/repo", "--backend", "antt", "--workspace",
        "--verifier", "/tools/cargo-provably",
    ]);
    await state["provably.check"]();
    assert.match(state.messages.pop(), /2 result.*antt/);
    vscode.window.activeTextEditor.document.isDirty = true;
    await state["provably.check"]();
    assert.match(state.messages.pop(), /saved Rust file/);
    await api.deactivate();
    assert.equal(state.started, 0);
});

test("does not announce a result for a stale or inactive editor", async () => {
    const { api, context, state, vscode } = extension(true);
    await api.activate(context);
    const editor = vscode.window.activeTextEditor;
    editor.document.version = 1;
    const editing = state["provably.check"]();
    editor.document.version++;
    await editing;
    const switching = state["provably.check"]();
    vscode.window.activeTextEditor = undefined;
    await switching;
    assert.deepEqual(state.messages, []);
    await api.deactivate();
});
