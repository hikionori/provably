"""Install the local VSIX in a disposable VS Code profile, then test it in Xvfb."""

import argparse
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("code", type=Path, help="unpacked VSCode-linux-x64 directory")
    parser.add_argument("archive", type=Path, help="packaged VSIX")
    args = parser.parse_args()
    binary = shutil.which("cargo-provably")
    if not binary:
        parser.error("add the built cargo-provably to PATH")
    repo = Path(__file__).resolve().parents[2]
    env = {k: v for k, v in os.environ.items() if not k.startswith(("VSCODE_", "ELECTRON_"))}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for folder in ("workspace", "profile/User", "extensions", "harness"):
            (root / folder).mkdir(parents=True)
        shutil.copyfile(repo / "samples/invalid.rs", root / "workspace/check.rs")
        shutil.copyfile(Path(__file__).with_name("smoke.js"), root / "harness/smoke.js")
        harness = {
            "name": "smoke",
            "publisher": "provably-local",
            "version": "0.0.1",
            "engines": {"vscode": "^1.85.0"},
        }
        (root / "harness/package.json").write_text(json.dumps(harness))
        settings = {
            "telemetry.telemetryLevel": "off",
            "update.mode": "none",
            "extensions.autoUpdate": False,
            "extensions.autoCheckUpdates": False,
            "workbench.startupEditor": "none",
            "chat.disableAIFeatures": True,
            "provably.executable": str(Path(binary).resolve()),
        }
        (root / "profile/User/settings.json").write_text(json.dumps(settings))
        common = [
            f"--user-data-dir={root}/profile",
            f"--extensions-dir={root}/extensions",
            "--disable-telemetry",
        ]
        subprocess.run(
            [args.code / "bin/code", *common, "--install-extension", args.archive.resolve()],
            check=True,
            env=env,
            timeout=60,
        )
        # The disposable workspace contains only our own generated test inputs.
        # Never point this test invocation at a user folder.
        with (root / "run.log").open("w+") as log:
            with subprocess.Popen(
                [
                    "xvfb-run",
                    "-a",
                    args.code / "code",
                    *common,
                    "--disable-gpu",
                    "--disable-updates",
                    "--skip-welcome",
                    "--skip-release-notes",
                    "--disable-experiments",
                    "--disable-crash-reporter",
                    "--use-inmemory-secretstorage",
                    "--disable-workspace-trust",
                    f"--extensionDevelopmentPath={root}/harness",
                    f"--extensionTestsPath={root}/harness/smoke.js",
                    root / "workspace",
                ],
                stdout=log,
                stderr=subprocess.STDOUT,
                start_new_session=True,
                env=env,
            ) as proc:
                try:
                    proc.wait(timeout=120)
                except subprocess.TimeoutExpired:
                    os.killpg(proc.pid, signal.SIGKILL)
                    raise
            if proc.returncode != 0 or not (root / "passed").is_file():
                log.seek(0)
                raise SystemExit(log.read()[-4000:])
        print(
            "Installed extension passed CLI and save checks in VS Code",
            (root / "passed").read_text(),
        )


if __name__ == "__main__":
    main()
