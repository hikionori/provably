// Loaded in a separate extension-test host with a fresh profile and a temporary file.
"use strict";

const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vscode = require("vscode");

async function expectDiagnostics(uri, code, count) {
    const current = () => vscode.languages.getDiagnostics(uri).filter(d => d.source === "Provably");
    const matches = () => current().filter(d => d.code === code).length === count;
    if (matches()) return;
    await new Promise((resolve, reject) => {
        const listener = vscode.languages.onDidChangeDiagnostics(() => {
            if (matches()) {
                clearTimeout(timeout);
                listener.dispose();
                resolve();
            }
        });
        const timeout = setTimeout(() => {
            listener.dispose();
            reject(new Error(`Expected ${count} ${code} diagnostics, found ${JSON.stringify(current())}`));
        }, 30000);
    });
}

exports.run = async () => {
    const root = path.resolve(__dirname, "..");
    const extension = vscode.extensions.getExtension("provably-local.provably-dev");
    assert(extension && extension.extensionPath.startsWith(path.join(root, "extensions/")));
    assert(vscode.workspace.isTrusted);
    await extension.activate();
    assert(extension.isActive);

    const uri = vscode.Uri.file(path.join(root, "workspace", "check.rs"));
    const document = await vscode.workspace.openTextDocument(uri);
    await vscode.window.showTextDocument(document);
    assert.equal(document.languageId, "rust");
    void vscode.commands.executeCommand("provably.check");
    await expectDiagnostics(uri, "PV0001", 2);
    const failures = vscode.languages.getDiagnostics(uri).filter(d => d.source === "Provably");
    assert(failures.some(d => d.message.includes("Unique contract result for this input (Z3)")));
    assert(failures.every(d => d.message.includes("ConcreteCounterexample")));

    const edit = new vscode.WorkspaceEdit();
    const range = new vscode.Range(document.positionAt(0), document.positionAt(document.getText().length));
    edit.replace(uri, range, [
        "#[provably::requires(x < 255)]",
        "#[provably::assumes(x <= 200)]",
        "#[provably::ensures(result == x + 1)]",
        "pub fn increment(x: u8) -> u8 { x + 1 }",
        "",
    ].join("\n"));
    assert(await vscode.workspace.applyEdit(edit));
    assert(await document.save());
    await expectDiagnostics(uri, "PV0000", 1);
    const [proof] = vscode.languages.getDiagnostics(uri).filter(d => d.source === "Provably");
    assert.match(proof.message, /fast, z3, SolverVerified/);
    assert.match(proof.message, /Trusted assumptions .*x <= 200/);
    fs.writeFileSync(path.join(root, "passed"), vscode.version);
};
