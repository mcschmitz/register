//! The app's command layer against the engine, with a local folder as the online storage.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use register_core::engine::{ActivityUpdate, Engine, local};
use register_desktop::{Event, RegisterEntry, Registers, Unavailable};
use tempfile::TempDir;
use tokio::sync::mpsc;

/// One simulated computer sharing `storage` with the others.
fn computer(storage: &Path, home: &Path) -> Registers {
    let engine = Engine::new(
        Arc::new(local::Keys(home.join("keys"))),
        Arc::new(local::Folder(storage.to_path_buf())),
    );
    Registers::start(engine, true, &home.join("app")).unwrap()
}

fn picked(registers: &Registers, folder: PathBuf) -> PathBuf {
    std::fs::create_dir_all(&folder).unwrap();
    registers.remember_pick(folder.clone());
    folder
}

#[tokio::test]
async fn reopens_its_registers_and_copes_with_a_moved_folder() {
    let (storage, home, files) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let app = computer(storage.path(), home.path());
    let not_picked = files.path().join("Elsewhere");
    std::fs::create_dir_all(&not_picked).unwrap();
    let refused = app
        .create("Band", "Mia", &not_picked, "")
        .await
        .unwrap_err();
    assert_eq!(refused.kind, "choose-folder");

    let folder = picked(&app, files.path().join("Band"));
    let created = app.create("Band", "Mia", &folder, "").await.unwrap();
    drop(app);
    let saved = std::fs::read_to_string(home.path().join("app/registers.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(saved, serde_json::json!({ "folders": [folder] }));

    let moved = files.path().join("Band moved");
    std::fs::rename(&folder, &moved).unwrap();
    let app = computer(storage.path(), home.path());
    let [RegisterEntry::Unavailable { reason, .. }] = &app.list()[..] else {
        panic!("expected one unavailable register");
    };
    assert_eq!(*reason, Unavailable::FolderMissing);

    app.remember_pick(moved.clone());
    let located = app.locate(&folder, &moved).unwrap();
    assert_eq!(located.id, created.id);
    let again = computer(storage.path(), home.path());
    assert!(
        matches!(&again.list()[..], [RegisterEntry::Open { register }] if register.folder == moved)
    );
}

#[tokio::test]
async fn joins_with_the_invite_it_showed_and_then_lets_go_of_it() {
    let storage = TempDir::new().unwrap();
    let (owner_home, member_home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let owner = computer(storage.path(), owner_home.path());
    let folder = picked(&owner, owner_home.path().join("Band"));
    let band = owner.create("Band", "Mia", &folder, "").await.unwrap();
    let code = owner
        .get(band.id)
        .unwrap()
        .invite("Alex", None)
        .await
        .unwrap();

    let member = computer(storage.path(), member_home.path());
    let details = member.check_invite(code.expose(), None).unwrap();
    assert_eq!(
        (details.register_name.as_str(), details.member.name.as_str()),
        ("Band", "Alex")
    );
    let folder = picked(&member, member_home.path().join("Band"));
    let joined = member.join(&folder).await.unwrap();
    assert_eq!((joined.id, joined.me.name.as_str()), (band.id, "Alex"));

    let other = picked(&member, member_home.path().join("Again"));
    assert_eq!(
        member.join(&other).await.unwrap_err().kind,
        "invite-code-invalid"
    );
}

#[tokio::test]
async fn a_trial_refuses_real_setup_codes() {
    let (storage, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let app = computer(storage.path(), home.path());
    let folder = picked(&app, home.path().join("Band"));
    let refused = app
        .create("Band", "Mia", &folder, "register-setup1-abc")
        .await
        .unwrap_err();
    assert_eq!(refused.kind, "trial-mode");
}

#[tokio::test]
async fn shows_only_folders_inside_open_registers() {
    let (storage, home, outside) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let app = computer(storage.path(), home.path());
    let folder = picked(&app, home.path().join("Band"));
    app.create("Band", "Mia", &folder, "").await.unwrap();
    std::fs::create_dir(folder.join("Song")).unwrap();

    assert!(app.inside_open_register(&folder.join("Song")).is_ok());
    assert!(
        app.inside_open_register(&folder.join("Song/../../.."))
            .is_err()
    );
    assert!(app.inside_open_register(outside.path()).is_err());
}

#[tokio::test]
async fn passes_monitor_updates_on_with_their_register() {
    let (storage, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let app = computer(storage.path(), home.path());
    let (sender, mut events) = mpsc::unbounded_channel();
    app.subscribe(Box::new(move |event| {
        let _ = sender.send(event);
    }));
    let folder = picked(&app, home.path().join("Band"));
    let band = app.create("Band", "Mia", &folder, "").await.unwrap();

    let watching = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(Event::Activity {
                register,
                update: ActivityUpdate::Watching { .. },
            }) = events.recv().await
            {
                return register;
            }
        }
    });
    assert_eq!(watching.await.unwrap(), band.id);
}
