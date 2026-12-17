//! A folder of stand-ins for the tools a script calls, and runs of the script with them first on
//! its path. A stand-in finds the folder in `FAKE_STATE` and keeps what it remembers there; the
//! script runs in the folder, with it as its home.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Output};

use register_core::engine::OwnerSetup;

use crate::run;

/// The path of `setup/<name>`.
pub fn script(name: &str) -> String {
    format!("{}/../../setup/{name}", env!("CARGO_MANIFEST_DIR"))
}

/// A fresh folder with each `(name, script)` as an executable in its `bin/`.
pub fn folder(tools: &[(&str, &str)]) -> tempfile::TempDir {
    let state = tempfile::tempdir().unwrap();
    let bin = state.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    for (name, content) in tools {
        let tool = bin.join(name);
        fs::write(&tool, content).unwrap();
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();
    }
    state
}

pub fn start(state: &Path, script: &str, args: &[&str]) -> Child {
    let path = format!(
        "{}:{}",
        state.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    run::start(
        Command::new("bash")
            .arg(script)
            .args(args)
            .current_dir(state)
            .env("PATH", path)
            .env("HOME", state)
            .env("FAKE_STATE", state),
    )
}

/// Runs `script` to its end with `typed` as its input.
pub fn run(state: &Path, script: &str, args: &[&str], typed: &str) -> Output {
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
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let code = (stdout.lines())
        .find(|line| line.starts_with(prefix))
        .unwrap();
    OwnerSetup::parse(code).unwrap()
}
