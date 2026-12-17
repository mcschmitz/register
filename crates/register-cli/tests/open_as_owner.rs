use std::path::Path;
use std::process::{Command, Output};

/// `keys` names the simulated computer.
fn register(home: &Path, keys: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_register"))
        .arg("--local-storage")
        .arg(home.join("storage"))
        .arg("--local-keychain")
        .arg(home.join(keys))
        .args(args)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn the_owner_sees_who_they_can_be_then_opens_their_register_as_them() {
    let home = tempfile::tempdir().unwrap();
    let lost = home.path().join("Band");
    let lost = lost.to_str().unwrap();
    text(&register(
        home.path(),
        "lost",
        &["create", lost, "--name", "Band", "--me", "Kim"],
    ));
    std::fs::create_dir_all(home.path().join("Band/Song")).unwrap();
    std::fs::write(home.path().join("Band/Song/a.wav"), "a").unwrap();
    text(&register(home.path(), "lost", &["-C", lost, "add", "Song"]));
    let folder = home.path().join("Band again");
    let folder = folder.to_str().unwrap();

    let checked = text(&register(
        home.path(),
        "new",
        &["--json", "open-as-owner", folder, "--check"],
    ));
    let checked: serde_json::Value = serde_json::from_str(&checked).unwrap();
    let kim = checked["identities"][0]["member"]["id"].as_str().unwrap();
    let checking_wrote = Path::new(folder).exists();
    let opened = text(&register(
        home.path(),
        "new",
        &["open-as-owner", folder, "--as", kim],
    ));

    assert_eq!(checked["registerName"], "Band");
    assert_eq!(checked["identities"][0]["member"]["name"], "Kim");
    assert_eq!(checked["identities"][0]["versions"], 1);
    assert!(!checking_wrote);
    assert!(opened.contains("Opened Band as its owner on this computer, as Kim"));
    let info = text(&register(
        home.path(),
        "new",
        &["-C", folder, "--json", "info"],
    ));
    let info: serde_json::Value = serde_json::from_str(&info).unwrap();
    assert_eq!(info["me"]["id"], kim);
    assert_eq!(info["isOwner"], true);
}

#[test]
fn the_help_warns_about_setup_codes_and_distinguishes_the_two_owner_access_modes() {
    let help = Command::new(env!("CARGO_BIN_EXE_register"))
        .args(["open-as-owner", "--help"])
        .output()
        .unwrap();

    let help = text(&help).split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(help.contains("A setup code is your owner access"), "{help}");
    assert!(
        help.contains("Paste only a code you made yourself"),
        "{help}"
    );
    assert!(
        help.contains("By default the setup command ends owner access on all computers"),
        "{help}"
    );
    assert!(
        help.contains("--provider amazon --keep-others adds this computer and keeps owner access on the others"),
        "{help}"
    );
}
