use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};

fn register(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_register"))
        .arg("--local-storage")
        .arg(home.join("storage"))
        .arg("--local-keychain")
        .arg(home.join("keys"))
        .args(args)
        .env_remove("REGISTER_PASSPHRASE")
        .output()
        .unwrap()
}

fn owner_register(home: &Path) -> String {
    let folder = home.join("Band");
    let made = register(
        home,
        &[
            "create",
            folder.to_str().unwrap(),
            "--name",
            "Band",
            "--me",
            "Mia",
        ],
    );
    assert!(made.status.success());
    folder.to_str().unwrap().to_owned()
}

#[test]
fn invite_writes_the_code_to_the_named_file_and_prints_only_where() {
    let home = tempfile::tempdir().unwrap();
    let folder = owner_register(home.path());
    let file = home.path().join("alex.txt");

    for json in [false, true] {
        let _ = std::fs::remove_file(&file);
        let mut args = vec!["-C", &folder];
        if json {
            args.push("--json");
        }
        args.extend(["invite", "Alex", "--file", file.to_str().unwrap()]);
        let invited = register(home.path(), &args);
        assert_eq!(invited.status.code(), Some(0));
        assert!(invited.stderr.is_empty());
        let code = std::fs::read_to_string(&file).unwrap();
        assert!(code.trim().starts_with("register1-"));
        if json {
            assert!(
                serde_json::from_slice::<Value>(&invited.stdout)
                    .is_ok_and(|value| value == json!({ "file": file }))
            );
        } else {
            assert!(
                invited.stdout
                    == format!("Wrote the invite code to {}\n", file.display()).as_bytes()
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn invite_file_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let folder = owner_register(home.path());
    let file = home.path().join("alex.txt");
    let invited = register(
        home.path(),
        &[
            "-C",
            &folder,
            "invite",
            "Alex",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    assert!(invited.status.success());
    assert_eq!(
        std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn invite_leaves_an_existing_file_alone_and_makes_no_member() {
    let home = tempfile::tempdir().unwrap();
    let folder = owner_register(home.path());
    let file = home.path().join("alex.txt");
    std::fs::write(&file, "keep").unwrap();
    let invited = register(
        home.path(),
        &[
            "-C",
            &folder,
            "invite",
            "Alex",
            "--file",
            file.to_str().unwrap(),
        ],
    );
    assert!(!invited.status.success());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "keep");
    let members = register(home.path(), &["-C", &folder, "members"]);
    assert!(!String::from_utf8(members.stdout).unwrap().contains("Alex"));
}

#[test]
fn invite_with_an_unusable_passphrase_leaves_no_member_and_no_file() {
    let home = tempfile::tempdir().unwrap();
    let folder = owner_register(home.path());
    let file = home.path().join("alex.txt");
    let invited = Command::new(env!("CARGO_BIN_EXE_register"))
        .arg("--local-storage")
        .arg(home.path().join("storage"))
        .arg("--local-keychain")
        .arg(home.path().join("keys"))
        .args([
            "--json",
            "-C",
            &folder,
            "invite",
            "Alex",
            "--file",
            file.to_str().unwrap(),
        ])
        .env("REGISTER_PASSPHRASE", "")
        .output()
        .unwrap();
    assert_eq!(invited.status.code(), Some(1));
    assert!(invited.stderr.is_empty());
    assert!(
        serde_json::from_slice::<Value>(&invited.stdout)
            .is_ok_and(|value| value == json!({ "error": "the passphrase is empty" }))
    );
    assert!(!file.exists());
    let members = register(home.path(), &["-C", &folder, "members"]);
    assert!(!String::from_utf8(members.stdout).unwrap().contains("Alex"));
}

#[cfg(unix)]
#[test]
fn invite_refuses_a_file_name_that_is_not_text_before_making_a_member() {
    use std::os::unix::ffi::OsStrExt;
    let home = tempfile::tempdir().unwrap();
    let folder = owner_register(home.path());
    let file = home
        .path()
        .join(std::ffi::OsStr::from_bytes(b"alex-\xff.txt"));
    for json in [false, true] {
        let invited = Command::new(env!("CARGO_BIN_EXE_register"))
            .arg("--local-storage")
            .arg(home.path().join("storage"))
            .arg("--local-keychain")
            .arg(home.path().join("keys"))
            .args(["-C", &folder])
            .args(json.then_some("--json"))
            .args(["invite", "Alex", "--file"])
            .arg(&file)
            .output()
            .unwrap();
        assert_eq!(invited.status.code(), Some(1));
        assert!(!file.exists());
    }
    let members = register(home.path(), &["-C", &folder, "members"]);
    assert!(!String::from_utf8(members.stdout).unwrap().contains("Alex"));
}

#[test]
fn devices_says_plainly_when_the_storage_cannot_show_the_owners_computers() {
    let home = tempfile::tempdir().unwrap();
    let folder = owner_register(home.path());

    let listed = register(home.path(), &["--register", &folder, "devices"]);

    assert!(!listed.status.success());
    assert!(
        String::from_utf8_lossy(&listed.stderr)
            .contains("this kind of storage cannot show or end the owner's computers yet")
    );
}
