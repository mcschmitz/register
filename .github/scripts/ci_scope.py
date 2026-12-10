import json
import os
import subprocess
from pathlib import Path


def checks(project):
    return {f"{project}:{task}" for task in ("format", "lint", "test")}


CORE = checks("register-core")
CLI = checks("register-cli")
NATIVE = checks("register-desktop")
RUST = CORE | CLI | NATIVE
WEB = checks("desktop") | {"desktop:build"}
FULL = checks("")


def select(paths, full):
    targets = set()
    workflows = moon = emulators = False
    for path in paths:
        if path.endswith(".md") or path.startswith(("docs/", ".agents/")):
            continue
        if path.startswith(".github/"):
            workflows = True
        elif path == ".moon/workspace.yml":
            moon = True
        elif path.startswith("apps/desktop/src-tauri/"):
            targets.update(NATIVE)
            if path.endswith((".json", ".yml")):
                targets.add("desktop:format")
        elif path.startswith("apps/desktop/"):
            targets.update(WEB)
        elif path.startswith("crates/register-cli/"):
            targets.update(CLI)
        elif path.startswith("crates/register-core/tests/"):
            targets.update(CORE)
            emulators |= path == "crates/register-core/tests/emulators.rs" or path.startswith(
                "crates/register-core/tests/contract/"
            )
        elif path.startswith(("crates/register-core/", "setup/")):
            targets.update(RUST)
            emulators |= path.startswith((
                "crates/register-core/src/store/", "crates/register-core/src/model/",
            )) or path in {
                "crates/register-core/src/store.rs", "crates/register-core/src/model.rs",
                "crates/register-core/src/lib.rs", "crates/register-core/Cargo.toml",
                "crates/register-core/build.rs",
            }
        elif path in {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml"} or path.startswith(".cargo/"):
            targets.update(RUST)
            emulators = True
        elif path.startswith(".moon/tasks/") or path in {"package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"}:
            targets.update(FULL)
            moon = True
        else:
            targets.update(FULL)
            emulators = True

    if full or FULL <= targets:
        targets = FULL
    platforms = "linux" if targets else "none"
    if full:
        platforms = "all"
        emulators = True
    return {
        "platforms": platforms,
        "targets": " ".join(sorted(targets)),
        "webview": targets == FULL or bool(targets & NATIVE),
        "rust": targets == FULL or bool(targets & RUST),
        "emulators": emulators,
        "workflows": workflows,
        "moon": moon,
    }


def main():
    if os.environ["GITHUB_EVENT_NAME"] == "workflow_dispatch":
        scope = select([".github/workflows/", ".moon/workspace.yml"], full=True)
    else:
        pr = json.loads(Path(os.environ["GITHUB_EVENT_PATH"]).read_text())["pull_request"]
        base, head = pr["base"], pr["head"]
        promotion = (
            base["ref"] == "main"
            and head["ref"] == "development"
            and head["repo"]["id"] == base["repo"]["id"]
        )
        if base["ref"] != "development" and not promotion:
            raise SystemExit("Promote this repository's development branch into main.")
        # Include both sides of renames and all commits on the PR, including forks.
        diff = subprocess.check_output([
            "git", "diff", "--name-only", "--no-renames", "-z", f"{base['sha']}...{head['sha']}", "--",
        ])
        paths = [os.fsdecode(path) for path in diff.split(b"\0") if path]
        labelled = any(label["name"].lower() == "all-platforms" for label in pr["labels"])
        scope = select(paths, full=promotion or labelled)

    for name, value in scope.items():
        print(f"{name}={str(value).lower() if isinstance(value, bool) else value}")


if __name__ == "__main__":
    main()
