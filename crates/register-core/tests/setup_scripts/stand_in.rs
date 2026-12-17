//! A folder of stand-ins for the tools a script calls, and runs of the script with them first on
//! its path. A stand-in finds the folder in `FAKE_STATE` and keeps what it remembers there; the
//! script runs in the folder, with it as its home.

use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use register_core::engine::OwnerSetup;

use crate::run::{self, Child};

/// The path of `setup/<name>`.
pub fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../setup")
        .join(name)
}

/// A fresh folder with each `(name, script)` as an executable in its `bin/`.
pub fn folder(tools: &[(&str, &str)]) -> tempfile::TempDir {
    let state = tempfile::Builder::new()
        .prefix("setup test ")
        .tempdir()
        .unwrap();
    let bin = state.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    for (name, content) in tools {
        let tool = bin.join(name);
        fs::write(&tool, content.replace("\r\n", "\n")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    }
    state
}

#[cfg(unix)]
fn bash() -> Command {
    let mut command = Command::new("bash");
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap());
    command
}

#[cfg(windows)]
fn bash() -> Command {
    let path = std::env::var_os("PATH").unwrap();
    let git = std::env::split_paths(&path)
        .map(|dir| dir.join("git.exe"))
        .find(|file| file.is_file())
        .expect("Git for Windows is required for the setup tests");
    // Use Git's MSYS shell, never the Windows launcher for WSL.
    let bash = git
        .ancestors()
        .map(|dir| dir.join("usr/bin/bash.exe"))
        .find(|file| file.is_file())
        .expect("cannot find Git Bash beside Git");
    let python = std::env::split_paths(&path)
        .map(|dir| dir.join("python.exe"))
        .find(|file| file.is_file())
        .expect("Python 3 must be on PATH");
    let mut command = Command::new(bash);
    command
        .env_clear()
        .env("SystemRoot", std::env::var_os("SystemRoot").unwrap())
        .env("PYTHON", python.to_str().unwrap().replace('\\', "/"))
        .env("MSYS2_ARG_CONV_EXCL", "*");
    command
}

pub fn start(state: &Path, script: &Path, args: &[&str]) -> Child {
    let source = fs::read_to_string(script).unwrap();
    fs::write(state.join("script.sh"), source.replace("\r\n", "\n")).unwrap();
    // Pin every external service to the test folder, even when a stand-in is missing.
    // Relative mktemp paths work in both Git Bash and native Windows Python.
    let launch = r#"
if [[ -n "$PYTHON" ]]; then
  PATH=/usr/bin:/bin
  python3() { "$PYTHON" -I -X utf8 "$@" | /usr/bin/tr -d '\r'; }
fi
export HOME="$PWD" FAKE_STATE="$PWD" TMPDIR=. PATH="$PWD/bin:$PATH"
for tool in aws gcloud gh pnpm; do
  hash -p "$PWD/bin/$tool" "$tool" || exit 1
done
source ./script.sh
"#;
    let mut command = bash();
    command
        .args(["--noprofile", "--norc", "-c", launch, "script.sh"])
        .args(args)
        .current_dir(state);
    run::start(command)
}

/// Runs `script` to its end with `typed` as its input.
pub fn run(state: &Path, script: &Path, args: &[&str], typed: &str) -> Output {
    run::finish(start(state, script, args), typed)
}

/// Everything the run printed, its output then its errors.
pub fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The setup code a successful run printed, on its own line starting with `prefix`.
pub fn setup_code(output: &Output, prefix: &str) -> OwnerSetup {
    assert!(
        output.status.success(),
        "setup failed with {}",
        output.status
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let code = (stdout.lines())
        .find(|line| line.starts_with(prefix))
        .unwrap();
    OwnerSetup::parse(code).unwrap()
}
