"use strict";

const vscode = require("vscode");
const { LanguageClient } = require("vscode-languageclient/node");

const clients = new Map();

async function activate(context) {
    if (!vscode.workspace.isTrusted) return;

    const executable = vscode.workspace.getConfiguration("provably").get("executable", "");
    for (const folder of vscode.workspace.workspaceFolders ?? []) {
        if (folder.uri.scheme !== "file") continue;
        const settings = vscode.workspace.getConfiguration("provably", folder.uri);
        const mode = settings.get("mode");
        const backend = settings.get("backend");
        if (mode && backend) {
            vscode.window.showWarningMessage(
                `Provably skipped ${folder.uri.fsPath}. Set only one of provably.mode and provably.backend, then reload.`,
            );
            continue;
        }
        const args = [
            "-I", context.asAbsolutePath("bridge"), "lsp", "--root", folder.uri.fsPath,
            ...(backend ? ["--backend", backend] : ["--mode", mode || "fast"]),
        ];
        if (settings.get("workspace", false)) args.push("--workspace");
        if (executable) args.push("--verifier", executable);
        const client = new LanguageClient(
            "provably",
            "Provably",
            { command: "python3", args, options: { cwd: folder.uri.fsPath } },
            {
                workspaceFolder: folder,
                documentSelector: [{
                    scheme: "file",
                    language: "rust",
                    pattern: new vscode.RelativePattern(folder, "**/*.rs"),
                }],
            },
        );
        await client.start();
        clients.set(folder.uri.toString(), client);
    }

    context.subscriptions.push(vscode.commands.registerCommand("provably.check", async () => {
        const doc = vscode.window.activeTextEditor?.document;
        const folder = doc && vscode.workspace.getWorkspaceFolder(doc.uri);
        const client = folder && clients.get(folder.uri.toString());
        if (!client || doc.languageId !== "rust" || doc.isDirty) {
            return vscode.window.showWarningMessage("Open a saved Rust file in a trusted workspace.");
        }
        const version = doc.version;
        const result = await client.sendRequest("provably/check", {
            textDocument: { uri: doc.uri.toString(), version },
        });
        if (doc.version !== version || doc.isClosed || vscode.window.activeTextEditor?.document !== doc) return;
        if (result.proven && result.provenance) {
            return vscode.window.showInformationMessage(
                `Provably checked ${result.results} result(s) in ${result.mode} mode (${result.backend}, ${result.provenance}). See Problems for assumptions.`,
            );
        }
        return vscode.window.showWarningMessage("Provably could not verify this file. See Problems.");
    }));
}

async function deactivate() {
    await Promise.all(Array.from(clients.values(), client => client.stop()));
    clients.clear();
}

module.exports = { activate, deactivate };
