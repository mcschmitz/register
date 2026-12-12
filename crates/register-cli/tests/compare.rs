use std::path::Path;
use std::process::{Command, Output};

fn register(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_register"))
        .arg("--local-storage")
        .arg(home.join("storage"))
        .arg("--local-keychain")
        .arg(home.join("keys"))
        .args(args)
        .output()
        .unwrap()
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, content).unwrap();
}

#[test]
fn an_answer_about_missing_files_is_refused_once_they_are_back() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("Band");
    let band = folder.to_str().unwrap();
    let run = |args: &[&str]| register(home.path(), &[&["-C", band], args].concat());
    let made = register(
        home.path(),
        &["create", band, "--name", "Band", "--me", "Mia"],
    );
    assert!(made.status.success());
    let song = folder.join("Song");
    write(&song.join("Song.als"), "set 1");
    write(&song.join("take.wav"), "take 1");
    assert!(run(&["add", "Song", "--message", "first"]).status.success());
    std::fs::rename(&song, folder.join("Song 2")).unwrap();
    assert!(run(&["list"]).status.success());
    write(&song.join("Song.als"), "set 1");

    let compared = run(&["--json", "compare", "Song"]);
    let compared: serde_json::Value = serde_json::from_slice(&compared.stdout).unwrap();
    let code = compared["missingCode"].as_str().unwrap().to_owned();
    write(&song.join("take.wav"), "another take");
    let used = run(&[
        "compare",
        "Song",
        "--use",
        "--absent",
        "keep-removed",
        "--missing",
        &code,
    ]);

    assert!(!used.status.success());
    let mut names: Vec<_> = std::fs::read_dir(&song)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["Song.als", "take.wav"]);
    assert_eq!(
        std::fs::read_to_string(song.join("take.wav")).unwrap(),
        "another take"
    );
}

#[test]
fn a_stale_answer_for_a_renamed_folder_neither_connects_nor_changes_it() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("Band");
    let band = folder.to_str().unwrap();
    let run = |args: &[&str]| register(home.path(), &[&["-C", band], args].concat());
    let made = register(
        home.path(),
        &["create", band, "--name", "Band", "--me", "Mia"],
    );
    assert!(made.status.success());
    write(&folder.join("Song/Song.als"), "set 1");
    write(&folder.join("Song/take.wav"), "take 1");
    assert!(run(&["add", "Song", "--message", "first"]).status.success());
    let renamed = folder.join("Renamed");
    std::fs::rename(folder.join("Song"), &renamed).unwrap();
    std::fs::rename(renamed.join("take.wav"), home.path().join("take.wav")).unwrap();

    let compared = run(&["--json", "compare", "Song", "--folder", "Renamed"]);
    let compared: serde_json::Value = serde_json::from_slice(&compared.stdout).unwrap();
    let code = compared["missingCode"].as_str().unwrap().to_owned();
    std::fs::rename(home.path().join("take.wav"), renamed.join("take.wav")).unwrap();
    let used = run(&[
        "compare",
        "Song",
        "--folder",
        "Renamed",
        "--use",
        "--absent",
        "keep-removed",
        "--missing",
        &code,
    ]);
    let listed = String::from_utf8(run(&["list"]).stdout).unwrap();

    assert!(!used.status.success());
    assert!(listed.contains("folder-missing"), "{listed}");
    assert!(!listed.contains("Renamed"), "{listed}");
}

#[test]
fn a_folder_is_used_at_the_version_asked_for() {
    let home = tempfile::tempdir().unwrap();
    let folder = home.path().join("Band");
    let band = folder.to_str().unwrap();
    let run = |args: &[&str]| register(home.path(), &[&["-C", band], args].concat());
    let made = register(
        home.path(),
        &["create", band, "--name", "Band", "--me", "Mia"],
    );
    assert!(made.status.success());
    let beat = folder.join("Beat");
    write(&beat.join("Beat.als"), "beat 1");
    assert!(run(&["add", "Beat", "--message", "first"]).status.success());
    write(&beat.join("Beat.als"), "beat 2");
    assert!(
        run(&["share", "Beat", "--message", "second"])
            .status
            .success()
    );
    assert!(run(&["free", "Beat"]).status.success());
    write(&beat.join("Beat.als"), "beat 1");

    let used = run(&["compare", "Beat", "--use", "--to", "1"]);

    assert!(
        used.status.success(),
        "{}",
        String::from_utf8_lossy(&used.stderr)
    );
    let status = String::from_utf8(run(&["status", "Beat"]).stdout).unwrap();
    assert!(status.contains("here: v1"), "{status}");
}
