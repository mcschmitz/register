//! The app's command layer against the engine, with a local folder as the online storage.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use register_core::access::{AccessError, Keychain, KeychainEntry, RegisterConfig};
use register_core::engine::{
    ActivityUpdate, Author, BucketProblem, Credential, Ended, Engine, MemberAccess, MemberId,
    MemberRights, Provider, Provisioner, RegisterId, RemoteLocation, RemoteStore, Secret,
    StorageProvider, TrashRetention, local,
};
use register_core::provision::ProvisionError;
use register_core::store::StoreError;
use register_desktop::{
    Event, FolderFor, IdentityChoice, InviteMade, InvitePart, RegisterEntry, Registers, Unavailable,
};
use tempfile::TempDir;
use tokio::sync::{Barrier, mpsc};

/// One simulated computer sharing `storage` with the others.
fn computer(storage: &Path, home: &Path) -> Registers {
    started(storage, home, true)
}

fn started(storage: &Path, home: &Path, trial: bool) -> Registers {
    let engine = Engine::new(
        Arc::new(local::Keys(home.join("keys"))),
        Arc::new(local::Folder(storage.to_path_buf())),
    );
    Registers::start(engine, trial, &home.join("app")).unwrap()
}

fn trial_folder(registers: &Registers, folder: PathBuf) -> (u64, PathBuf) {
    let id = registers.check_setup_code("", None).unwrap().attempt_id;
    (id, picked(registers, FolderFor::Create(id), folder))
}

fn picked(registers: &Registers, target: FolderFor, folder: PathBuf) -> PathBuf {
    std::fs::create_dir_all(&folder).unwrap();
    registers.remember_pick(target, folder.clone()).unwrap();
    folder
}

#[tokio::test]
async fn a_register_in_a_synced_folder_stays_closed_and_says_why() {
    let (storage, home, files) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let folder = files.path().join("Studio");
    let config = serde_json::json!({
        "format": 2,
        "kind": "synced_folder",
        "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
        "name": "Studio",
        "service": "dropbox",
        "shared_folder": files.path().join("Dropbox"),
        "working_folder": folder,
        "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Mia"},
    });
    std::fs::create_dir_all(folder.join(".register")).unwrap();
    std::fs::write(folder.join(".register/config.json"), config.to_string()).unwrap();
    std::fs::create_dir_all(home.path().join("app")).unwrap();
    let listed = serde_json::json!({ "folders": [folder] });
    std::fs::write(home.path().join("app/registers.json"), listed.to_string()).unwrap();

    let app = computer(storage.path(), home.path());

    let [RegisterEntry::Unavailable { message, .. }] = &app.list()[..] else {
        panic!("{:?}", app.list());
    };
    assert!(message.contains("synced folder"), "{message}");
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
    let attempt = app.check_setup_code("", None).unwrap().attempt_id;
    let refused = app
        .create(attempt, "Band", "Mia", &not_picked, TrashRetention::DEFAULT)
        .await
        .unwrap_err();
    assert_eq!(refused.kind, "choose-folder");

    let folder = picked(&app, FolderFor::Create(attempt), files.path().join("Band"));
    let created = app
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();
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

    app.remember_pick(FolderFor::Locate, moved.clone()).unwrap();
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
    let (attempt, folder) = trial_folder(&owner, owner_home.path().join("Band"));
    let band = owner
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();
    owner.invite(band.id, "Alex", false).await.unwrap();
    let code = owner.created_invite(InvitePart::Code).unwrap();

    let member = computer(storage.path(), member_home.path());
    let check = member.begin_invite_check(code.expose(), None, None);
    let details = member.check_invite(check).unwrap();
    assert_eq!(
        (details.register_name.as_str(), details.member.name.as_str()),
        ("Band", "Alex")
    );
    let folder = picked(
        &member,
        FolderFor::Join(check),
        member_home.path().join("Band"),
    );
    let joined = member.join(check, &folder).await.unwrap();
    assert_eq!((joined.id, joined.me.name.as_str()), (band.id, "Alex"));

    let other = member_home.path().join("Again");
    assert_eq!(
        member.join(check, &other).await.unwrap_err().kind,
        "invite-code-invalid"
    );
}

#[tokio::test]
async fn finishing_a_join_preserves_a_folder_chosen_for_creation() {
    let home = TempDir::new().unwrap();
    let storage = home.path().join("shared");
    let owner = computer(&storage, &home.path().join("owner"));
    let (id, folder) = trial_folder(&owner, home.path().join("Band"));
    let band = owner
        .create(id, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();
    owner.invite(band.id, "Alex", false).await.unwrap();
    let code = owner.created_invite(InvitePart::Code).unwrap();

    let provider = Arc::new(LocalProvider::new(&storage));
    let engine = Engine::new(
        Arc::new(local::Keys(home.path().join("keys"))),
        provider.clone(),
    );
    let app = Registers::start(engine, true, &home.path().join("app")).unwrap();
    let check = app.begin_invite_check(code.expose(), None, None);
    app.check_invite(check).unwrap();
    let joined = picked(&app, FolderFor::Join(check), home.path().join("joined"));
    let (creation, chosen) = trial_folder(&app, home.path().join("chosen"));
    assert_eq!(
        app.join(check, &chosen).await.unwrap_err().kind,
        "choose-folder"
    );
    app.join(check, &joined).await.unwrap();

    *provider.folder.lock().unwrap() = local::Folder(home.path().join("new-storage"));
    let created = app
        .create(creation, "Studio", "Alex", &chosen, TrashRetention::DEFAULT)
        .await
        .unwrap();
    assert_eq!(created.folder, chosen);
}

struct DelayFirstSave {
    saved: register_core::access::MemoryKeychain,
    entered: std::sync::mpsc::Sender<()>,
    resume: Mutex<Option<std::sync::mpsc::Receiver<()>>>,
}

impl Keychain for DelayFirstSave {
    fn get(&self, id: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        self.saved.get(id)
    }

    fn set(&self, id: RegisterId, entry: &KeychainEntry) -> Result<(), AccessError> {
        if let Some(rx) = self.resume.lock().unwrap().take() {
            self.entered.send(()).unwrap();
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            return Err(AccessError::KeychainUnavailable(None));
        }
        self.saved.set(id, entry)
    }

    fn delete(&self, id: RegisterId) -> Result<(), AccessError> {
        self.saved.delete(id)
    }
}

#[tokio::test]
async fn a_late_failure_cannot_replace_the_invite_shown_after_going_back() {
    let storage = TempDir::new().unwrap();
    let (owner_home, member_home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let owner = computer(storage.path(), owner_home.path());
    let (attempt, folder) = trial_folder(&owner, owner_home.path().join("Band"));
    let band = owner
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();
    owner.invite(band.id, "First", false).await.unwrap();
    let old = owner.created_invite(InvitePart::Code).unwrap();
    owner.invite(band.id, "Second", false).await.unwrap();
    let new = owner.created_invite(InvitePart::Code).unwrap();
    let (entered, wait) = std::sync::mpsc::channel();
    let (finish, resume) = std::sync::mpsc::channel();
    let keys = DelayFirstSave {
        saved: Default::default(),
        entered,
        resume: Mutex::new(Some(resume)),
    };
    let engine = Engine::new(
        Arc::new(keys),
        Arc::new(local::Folder(storage.path().to_owned())),
    );
    let app = Arc::new(Registers::start(engine, true, &member_home.path().join("app")).unwrap());

    let first = app.begin_invite_check(old.expose(), None, None);
    assert_eq!(app.check_invite(first).unwrap().member.name, "First");
    let one = picked(&app, FolderFor::Join(first), member_home.path().join("one"));
    let two = member_home.path().join("two");
    let other = app.clone();
    let task = std::thread::spawn(move || {
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        other.forget_invite(first);
        let second = other.begin_invite_check(new.expose(), None, None);
        let displayed = other.check_invite(second).unwrap();
        assert_eq!(displayed.member.name, "Second");
        let two = picked(&other, FolderFor::Join(second), two);
        finish.send(()).unwrap();
        (second, displayed.member, two)
    });
    assert_eq!(
        app.join(first, &one).await.unwrap_err().kind,
        "password-storage"
    );
    let (second, shown, two) = task.join().unwrap();
    app.forget_invite(first);
    assert_eq!(
        app.join(first, &one).await.unwrap_err().kind,
        "invite-code-invalid"
    );
    let joined = app.join(second, &two).await.unwrap();
    assert_eq!(joined.me, shown);
    assert_eq!(joined.folder, two);
}

#[tokio::test]
async fn a_failed_join_can_retry_the_checked_invite_in_another_folder() {
    let (storage, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let owner = computer(storage.path(), &home.path().join("owner"));
    let (attempt, taken) = trial_folder(&owner, home.path().join("Band"));
    let band = owner
        .create(attempt, "Band", "Mia", &taken, TrashRetention::DEFAULT)
        .await
        .unwrap();
    owner.invite(band.id, "Alex", false).await.unwrap();
    let code = owner.created_invite(InvitePart::Code).unwrap();

    let member = computer(storage.path(), &home.path().join("member"));
    let check = member.begin_invite_check(code.expose(), None, None);
    let shown = member.check_invite(check).unwrap();
    member
        .remember_pick(FolderFor::Join(check), taken.clone())
        .unwrap();
    assert_eq!(
        member.join(check, &taken).await.unwrap_err().kind,
        "folder-in-use"
    );
    let folder = picked(&member, FolderFor::Join(check), home.path().join("Here"));
    assert_eq!(member.join(check, &folder).await.unwrap().me, shown.member);
}

#[tokio::test]
async fn creates_only_with_a_setup_code_it_checked_and_never_in_a_trial() {
    let (storage, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let app = started(storage.path(), home.path(), false);
    let attempt = 0;
    let folder = home.path().join("Band");
    let unchecked = app
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap_err();
    assert_eq!(unchecked.kind, "setup-code-invalid");
    let damaged = app
        .check_setup_code("register-setup1-abc", Some(StorageProvider::Google))
        .unwrap_err();
    assert_eq!(damaged.kind, "setup-code-invalid");

    let trial = computer(storage.path(), home.path());
    let refused = trial
        .check_setup_code("register-setup1-abc", Some(StorageProvider::Google))
        .unwrap_err();
    assert_eq!(refused.kind, "trial-mode");
}

#[tokio::test]
async fn a_late_creation_keeps_the_next_setup_and_its_folder() {
    let home = TempDir::new().unwrap();
    let provider = Arc::new(LocalProvider::new(&home.path().join("first-storage")));
    let engine = Engine::new(
        Arc::new(local::Keys(home.path().join("keys"))),
        provider.clone(),
    );
    let app = Registers::start(engine, true, &home.path().join("app")).unwrap();
    let (a, first) = trial_folder(&app, home.path().join("first"));
    let (created, (b, second)) = provider
        .during_check(
            app.create(a, "One", "Mia", &first, TrashRetention::DEFAULT),
            async {
                app.forget_setup_code(a);
                *provider.folder.lock().unwrap() =
                    local::Folder(home.path().join("second-storage"));
                trial_folder(&app, home.path().join("second"))
            },
        )
        .await;
    assert_eq!(created.unwrap().folder, first);
    app.forget_setup_code(a);
    assert_eq!(
        app.create(a, "Two", "Mia", &second, TrashRetention::DEFAULT)
            .await
            .unwrap_err()
            .kind,
        "setup-code-invalid"
    );
    let created = app
        .create(b, "Two", "Mia", &second, TrashRetention::DEFAULT)
        .await
        .unwrap();
    assert_eq!(created.folder, second);
    assert_eq!(app.list().len(), 2);
}

#[tokio::test]
async fn only_the_current_setup_can_retry_with_its_own_folder() {
    let home = TempDir::new().unwrap();
    let app = computer(&home.path().join("storage"), home.path());
    let (old, first) = trial_folder(&app, home.path().join("first"));
    let (current, second) = trial_folder(&app, home.path().join("second"));
    assert!(
        app.remember_pick(FolderFor::Create(old), first.clone())
            .is_err()
    );
    assert_eq!(
        app.create(current, "Band", "Mia", &first, TrashRetention::DEFAULT)
            .await
            .unwrap_err()
            .kind,
        "choose-folder"
    );
    assert_eq!(
        app.create(current, "", "Mia", &second, TrashRetention::DEFAULT)
            .await
            .unwrap_err()
            .kind,
        "invalid-name"
    );
    app.create(current, "Band", "Mia", &second, TrashRetention::DEFAULT)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_late_replacement_leaves_the_new_code_for_its_register() {
    let home = TempDir::new().unwrap();
    let (app, provider) = owner_on_another_computer(home.path()).await;
    let mut folders = Vec::new();
    for name in ["Band", "Studio"] {
        *provider.folder.lock().unwrap() = local::Folder(home.path().join(name));
        let check = app.begin_owned_check("").unwrap();
        app.check_owned_setup_code(check).await.unwrap();
        let folder = picked(
            &app,
            FolderFor::Open(check),
            home.path().join(format!("here-{name}")),
        );
        app.open_as_owner(check, someone_new(), &folder)
            .await
            .unwrap();
        folders.push(folder);
    }
    let (first, second) = (&folders[1], &folders[0]);
    let a = app.check_owner_setup_code(first, "").unwrap();
    let (replaced, b) = provider
        .during_check(app.replace_owner_access(a, first), async {
            app.forget_setup_code(a);
            let b = app.check_owner_setup_code(second, "").unwrap();
            let creation = app.check_setup_code("", None).unwrap();
            app.forget_setup_code(creation.attempt_id);
            b
        })
        .await;
    assert_eq!(replaced.unwrap().register.folder, *first);
    assert_eq!(
        app.replace_owner_access(b, first).await.unwrap_err().kind,
        "setup-code-invalid"
    );
    assert_eq!(
        app.replace_owner_access(a, second).await.unwrap_err().kind,
        "setup-code-invalid"
    );
    *provider.folder.lock().unwrap() = local::Folder(home.path().join("Band"));
    assert_eq!(
        app.replace_owner_access(b, second)
            .await
            .unwrap()
            .register
            .folder,
        *second
    );
}

#[tokio::test]
async fn keeps_the_trash_setting_chosen_when_creating() {
    let (storage, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let app = computer(storage.path(), home.path());
    let (attempt, folder) = trial_folder(&app, home.path().join("Band"));
    let band = (app.create(attempt, "Band", "Mia", &folder, TrashRetention::Never))
        .await
        .unwrap();
    let retention = app.get(band.id).unwrap().trash_retention().await.unwrap();
    assert_eq!(retention, TrashRetention::Never);
}

#[tokio::test]
async fn saves_an_invite_that_opens_only_with_its_generated_passphrase() {
    let storage = TempDir::new().unwrap();
    let (owner_home, member_home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let owner = computer(storage.path(), owner_home.path());
    let (attempt, folder) = trial_folder(&owner, owner_home.path().join("Band"));
    let band = owner
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();

    let made = owner.invite(band.id, "Alex", true).await.unwrap();
    let passphrase = made.passphrase.unwrap().expose().to_owned();
    let groups: Vec<&str> = passphrase.split('-').collect();
    assert!(groups.len() == 4 && groups.iter().all(|g| g.len() == 4));
    assert_eq!(
        owner.created_invite_file_name().unwrap(),
        "Invite to Band for Alex.txt"
    );
    let file = owner_home.path().join("invite.txt");
    owner.save_created_invite(&file).unwrap();
    owner.forget_created_invite();
    assert_eq!(
        owner.created_invite(InvitePart::Code).unwrap_err().kind,
        "invite-gone"
    );

    let code = std::fs::read_to_string(&file).unwrap();
    assert_eq!(code.trim().len(), made.code_length);
    let member = computer(storage.path(), member_home.path());
    let check = member.begin_invite_check(&code, None, None);
    assert_eq!(
        member.check_invite(check).unwrap_err().kind,
        "passphrase-needed"
    );
    let check = member.begin_invite_check(&code, Some(&passphrase), None);
    let details = member.check_invite(check).unwrap();
    assert_eq!(details.member.name, "Alex");
}

#[tokio::test]
async fn lets_only_the_owner_see_and_remove_members() {
    let storage = TempDir::new().unwrap();
    let (owner_home, member_home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let owner = computer(storage.path(), owner_home.path());
    let (attempt, folder) = trial_folder(&owner, owner_home.path().join("Band"));
    let band = owner
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();
    owner.invite(band.id, "Alex", false).await.unwrap();
    let code = owner.created_invite(InvitePart::Code).unwrap();
    let member = computer(storage.path(), member_home.path());
    let check = member.begin_invite_check(code.expose(), None, None);
    member.check_invite(check).unwrap();
    let folder = picked(
        &member,
        FolderFor::Join(check),
        member_home.path().join("Band"),
    );
    member.join(check, &folder).await.unwrap();

    assert_eq!(member.members(band.id).await.unwrap_err().kind, "not-owner");
    let members = owner.members(band.id).await.unwrap();
    let [alex] = &members[..] else {
        panic!("expected Alex alone, got {members:?}");
    };
    owner.remove_access(band.id, alex.id).await.unwrap();
    assert!(owner.members(band.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn shows_only_the_folders_it_hands_out() {
    let (storage, home, outside) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let app = computer(storage.path(), home.path());
    let (attempt, folder) = trial_folder(&app, home.path().join("Band"));
    app.create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();
    let project = folder.join("Song.app");
    std::fs::create_dir_all(project.join("Contents")).unwrap();
    std::fs::write(project.join("Contents/run"), "").unwrap();
    std::fs::write(folder.join("notes.txt"), "").unwrap();
    let backup = folder.join(".register/backups/2026-01-01T00-00-00.000Z");
    let staged = folder.join(".register/staging/01ARZ3NDEKTSV4RRFFQ69G5FAV");
    std::fs::create_dir_all(&backup).unwrap();
    std::fs::create_dir_all(&staged).unwrap();

    for handed_out in [&folder, &project, &backup, &staged] {
        assert!(app.folder_to_show(handed_out).is_ok(), "{handed_out:?}");
    }
    for refused in [
        folder.join("notes.txt"),
        project.join("Contents"),
        project.join("Contents/run"),
        folder.join(".register"),
        folder.join(".register/config.json"),
        folder.join(".register/staging"),
        folder.join("Song.app/../../.."),
        outside.path().to_path_buf(),
    ] {
        assert!(app.folder_to_show(&refused).is_err(), "{refused:?}");
    }
}

#[tokio::test]
async fn keeps_the_passphrase_out_of_debug_output_but_gives_it_to_the_window() {
    let made = InviteMade {
        member: "Alex".to_owned(),
        passphrase: Some(Secret::new("kx7m-p2qd-9hzt-c4wn")),
        code_length: 100,
    };

    assert!(!format!("{made:?}").contains("kx7m"));
    assert!(!format!("{made:#?}").contains("kx7m"));
    let sent = serde_json::to_value(&made).unwrap();
    assert_eq!(sent["passphrase"], "kx7m-p2qd-9hzt-c4wn");
}

#[cfg(unix)]
#[tokio::test]
async fn saves_an_invite_over_an_existing_file_for_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let (storage, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let app = computer(storage.path(), home.path());
    let (attempt, folder) = trial_folder(&app, home.path().join("Band"));
    let band = app
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();
    app.invite(band.id, "Alex", false).await.unwrap();
    let file = home.path().join("invite.txt");
    std::fs::write(
        &file,
        "old and much longer than any invite code could ever be",
    )
    .unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();

    app.save_created_invite(&file).unwrap();

    let mode = std::fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let code = app.created_invite(InvitePart::Code).unwrap();
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(saved.strip_suffix('\n') == Some(code.expose()));
}

#[tokio::test]
async fn passes_monitor_updates_on_with_their_register() {
    let (storage, home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let app = computer(storage.path(), home.path());
    let (sender, mut events) = mpsc::unbounded_channel();
    app.subscribe(Box::new(move |event| {
        let _ = sender.send(event);
    }));
    let (attempt, folder) = trial_folder(&app, home.path().join("Band"));
    let band = app
        .create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT)
        .await
        .unwrap();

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

#[tokio::test]
async fn keeps_the_notification_setting_on_this_computer() {
    let (storage, home, other) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let app = computer(storage.path(), home.path());
    assert!(app.notifications());
    app.set_notifications(false).unwrap();
    drop(app);
    assert!(!computer(storage.path(), home.path()).notifications());
    assert!(computer(storage.path(), other.path()).notifications());
}

#[tokio::test]
async fn an_owner_who_lost_access_gets_the_register_back_from_the_list() {
    let (storage, home, files) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let app = computer(storage.path(), home.path());
    let (attempt, folder) = trial_folder(&app, files.path().join("Band"));
    let band = (app.create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT))
        .await
        .unwrap();
    drop(app);
    std::fs::remove_file(home.path().join("keys").join(band.id.to_string())).unwrap();
    let app = computer(storage.path(), home.path());
    let [RegisterEntry::Unavailable { reason, .. }] = &app.list()[..] else {
        panic!("expected one unavailable register");
    };
    assert_eq!(*reason, Unavailable::OwnerAccessLost);

    let id = app.check_owner_setup_code(&folder, "").unwrap();
    let elsewhere = app
        .replace_owner_access(id, files.path())
        .await
        .unwrap_err();
    let replaced = app.replace_owner_access(id, &folder).await.unwrap();

    assert_eq!(elsewhere.kind, "register-not-open");
    assert_eq!(replaced.register.id, band.id);
    assert!(replaced.storage_problems.is_empty());
    assert!(matches!(&app.list()[..], [RegisterEntry::Open { .. }]));
    app.members(band.id).await.unwrap();
}

async fn joined_member(
    storage: &Path,
    owner_home: &Path,
    member_home: &Path,
) -> (Registers, PathBuf, RegisterId) {
    let owner = computer(storage, owner_home);
    let (attempt, owners_folder) = trial_folder(&owner, owner_home.join("Band"));
    let band = (owner.create(
        attempt,
        "Band",
        "Mia",
        &owners_folder,
        TrashRetention::DEFAULT,
    ))
    .await
    .unwrap();
    owner.invite(band.id, "Alex", false).await.unwrap();
    let first = owner.created_invite(InvitePart::Code).unwrap();
    let member = computer(storage, member_home);
    let check = member.begin_invite_check(first.expose(), None, None);
    member.check_invite(check).unwrap();
    let folder = picked(&member, FolderFor::Join(check), member_home.join("Band"));
    member.join(check, &folder).await.unwrap();
    drop(member);
    (owner, folder, band.id)
}

#[tokio::test]
async fn a_member_who_lost_access_joins_again_into_the_same_folder() {
    let (storage, owner_home, member_home) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (owner, folder, band) =
        joined_member(storage.path(), owner_home.path(), member_home.path()).await;
    std::fs::remove_file(member_home.path().join("keys").join(band.to_string())).unwrap();
    let member = computer(storage.path(), member_home.path());
    let [RegisterEntry::Unavailable { reason, .. }] = &member.list()[..] else {
        panic!("expected one unavailable register");
    };
    assert_eq!(*reason, Unavailable::NoAccess);
    owner.invite(band, "Alex again", false).await.unwrap();
    let second = owner.created_invite(InvitePart::Code).unwrap();

    let stale = member.begin_invite_check(second.expose(), None, Some(&folder));
    member.check_invite(stale).unwrap();
    let replacement = member.begin_invite_check(second.expose(), None, Some(&folder));
    member.check_invite(replacement).unwrap();
    assert_eq!(
        member.join_again(stale, &folder).await.unwrap_err().kind,
        "invite-code-invalid"
    );
    let joined = member.join_again(replacement, &folder).await.unwrap();

    assert_eq!((joined.id, joined.me.name.as_str()), (band, "Alex again"));
    assert!(
        matches!(&member.list()[..], [RegisterEntry::Open { register }] if register.folder == folder)
    );
}

#[tokio::test]
async fn join_again_finishes_only_in_the_pending_folder_it_was_checked_for() {
    let (storage, owner_home, member_home) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let (owner, folder, band) =
        joined_member(storage.path(), owner_home.path(), member_home.path()).await;
    RegisterConfig::load(&folder)
        .unwrap()
        .save_pending(&folder)
        .unwrap();
    std::fs::remove_file(RegisterConfig::path(&folder)).unwrap();
    let member = computer(storage.path(), member_home.path());
    assert!(matches!(
        member.list().as_slice(),
        [RegisterEntry::Unavailable {
            reason: Unavailable::NoAccess,
            ..
        }]
    ));
    owner.invite(band, "Robin", false).await.unwrap();
    let code = owner.created_invite(InvitePart::Code).unwrap();
    let check = member.begin_invite_check(code.expose(), None, Some(&folder));
    let shown = member.check_invite(check).unwrap();

    let other = member_home.path().join("Other");
    assert_eq!(
        member.join_again(check, &other).await.unwrap_err().kind,
        "invite-code-invalid"
    );
    assert_eq!(
        member.join(check, &other).await.unwrap_err().kind,
        "invite-code-invalid"
    );
    let joined = member.join_again(check, &folder).await.unwrap();
    assert_eq!(joined.folder, folder);
    assert_eq!(RegisterConfig::load(&folder).unwrap().member, shown.member);
}

#[tokio::test]
async fn opens_a_register_its_owner_has_elsewhere_as_the_person_they_chose() {
    let storage = TempDir::new().unwrap();
    let (lost_home, new_home) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let lost = computer(storage.path(), lost_home.path());
    let (attempt, folder) = trial_folder(&lost, lost_home.path().join("Band"));
    let band = (lost.create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT))
        .await
        .unwrap();
    std::fs::create_dir_all(folder.join("Song")).unwrap();
    std::fs::write(folder.join("Song/a.wav"), "a").unwrap();
    lost.get(band.id)
        .unwrap()
        .add("Song", "first", &|_| {})
        .await
        .unwrap();
    let app = computer(storage.path(), new_home.path());
    let folder = new_home.path().join("Band");

    let unchecked = app
        .open_as_owner(0, IdentityChoice::New { name: "Mia".into() }, &folder)
        .await
        .unwrap_err();
    let check = app.begin_owned_check("").unwrap();
    let details = app.check_owned_setup_code(check).await.unwrap();
    picked(&app, FolderFor::Open(check), folder.clone());
    let mia = details.identities[0].member.clone();
    let opened = app
        .open_as_owner(
            details.check_id,
            IdentityChoice::Known { member: mia.id },
            &folder,
        )
        .await
        .unwrap();
    let other = new_home.path().join("Other");
    let again = app
        .open_as_owner(
            details.check_id,
            IdentityChoice::Known { member: mia.id },
            &other,
        )
        .await
        .unwrap_err();

    assert_eq!(unchecked.kind, "setup-code-invalid");
    assert_eq!(details.register_name, "Band");
    assert_eq!(mia, band.me);
    assert_eq!(
        (opened.register.id, &opened.register.me),
        (band.id, &band.me)
    );
    assert!(opened.register.is_owner);
    assert!(matches!(&app.list()[..], [RegisterEntry::Open { .. }]));
    assert_eq!(again.kind, "setup-code-invalid");
}

#[tokio::test]
async fn restarting_after_owner_access_was_saved_finishes_only_in_the_pending_folder() {
    let home = TempDir::new().unwrap();
    let storage = home.path().join("Band");
    let old = computer(&storage, &home.path().join("old"));
    let (attempt, previous) = trial_folder(&old, home.path().join("previous"));
    let band = old
        .create(attempt, "Band", "Mia", &previous, TrashRetention::DEFAULT)
        .await
        .unwrap();
    std::fs::create_dir(previous.join("Song")).unwrap();
    std::fs::write(previous.join("Song/a.wav"), "a").unwrap();
    old.get(band.id)
        .unwrap()
        .add("Song", "first", &|_| {})
        .await
        .unwrap();
    let folder = home.path().join("Here");
    let engine = Engine::new(
        Arc::new(InterruptConfirmation {
            keys: local::Keys(home.path().join("keys")),
            folder: folder.clone(),
        }),
        Arc::new(local::Folder(storage.clone())),
    );
    let first = Registers::start(engine, true, &home.path().join("app")).unwrap();
    let check = first.begin_owned_check("").unwrap();
    let details = first.check_owned_setup_code(check).await.unwrap();
    assert!(!details.needs_pending_folder);
    let mia = IdentityChoice::Known { member: band.me.id };
    picked(&first, FolderFor::Open(check), folder.clone());
    first
        .open_as_owner(check, mia.clone(), &folder)
        .await
        .unwrap_err();
    drop(first);
    std::fs::remove_dir(RegisterConfig::path(&folder)).unwrap();
    let pending = RegisterConfig::load_pending(&folder).unwrap().unwrap();

    let restarted = computer(&storage, home.path());
    assert!(restarted.list().is_empty());
    let check = restarted.begin_owned_check("").unwrap();
    let shown = restarted.check_owned_setup_code(check).await.unwrap();
    assert!(shown.needs_pending_folder);
    assert_eq!(shown.identities[0].member, band.me);
    let other = picked(
        &restarted,
        FolderFor::Open(check),
        home.path().join("Other"),
    );
    let refused = restarted
        .open_as_owner(check, mia.clone(), &other)
        .await
        .unwrap_err();
    assert_eq!(refused.kind, "already-on-this-computer");
    assert!(!RegisterConfig::exists_in(&other).unwrap());
    picked(&restarted, FolderFor::Open(check), folder.clone());
    let opened = restarted
        .open_as_owner(shown.check_id, mia, &folder)
        .await
        .unwrap();
    assert_eq!(opened.register.id, band.id);
    assert_eq!(RegisterConfig::load(&folder).unwrap(), pending);
    drop(restarted);

    let again = computer(&storage, home.path());
    assert!(
        matches!(again.list().as_slice(), [RegisterEntry::Open { register }] if register.id == band.id && register.folder == folder)
    );
    again.members(band.id).await.unwrap();
}

struct InterruptConfirmation {
    keys: local::Keys,
    folder: PathBuf,
}

impl Keychain for InterruptConfirmation {
    fn get(&self, id: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        self.keys.get(id)
    }

    fn set(&self, id: RegisterId, entry: &KeychainEntry) -> Result<(), AccessError> {
        self.keys.set(id, entry)?;
        std::fs::create_dir(RegisterConfig::path(&self.folder))?;
        Ok(())
    }

    fn delete(&self, id: RegisterId) -> Result<(), AccessError> {
        self.keys.delete(id)
    }
}

#[tokio::test]
async fn refuses_to_open_a_register_it_lists_even_without_its_access() {
    let (storage, home, files) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let app = computer(storage.path(), home.path());
    let (attempt, folder) = trial_folder(&app, files.path().join("Band"));
    let band = (app.create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT))
        .await
        .unwrap();
    drop(app);
    std::fs::remove_file(home.path().join("keys").join(band.id.to_string())).unwrap();
    let app = computer(storage.path(), home.path());

    let check = app.begin_owned_check("").unwrap();
    let refused = app.check_owned_setup_code(check).await.unwrap_err();

    assert_eq!(refused.kind, "already-on-this-computer");
    assert!(
        refused.message.contains(folder.to_str().unwrap()),
        "{}",
        refused.message
    );
    assert!(matches!(
        &app.list()[..],
        [RegisterEntry::Unavailable { .. }]
    ));
}

async fn owner_on_another_computer(home: &Path) -> (Registers, Arc<LocalProvider>) {
    for name in ["Band", "Studio"] {
        let old = computer(&home.join(name), &home.join(format!("old-{name}")));
        let (attempt, folder) = trial_folder(&old, home.join(format!("files-{name}")));
        old.create(attempt, name, "Mia", &folder, TrashRetention::DEFAULT)
            .await
            .unwrap();
    }
    let provider = Arc::new(LocalProvider::new(&home.join("Band")));
    let engine = Engine::new(Arc::new(local::Keys(home.join("keys"))), provider.clone());
    (
        Registers::start(engine, true, &home.join("app")).unwrap(),
        provider,
    )
}

fn someone_new() -> IdentityChoice {
    IdentityChoice::New {
        name: "Alex".into(),
    }
}

#[tokio::test]
async fn a_late_check_cannot_replace_the_register_shown_to_someone_new() {
    let home = TempDir::new().unwrap();
    let (app, provider) = owner_on_another_computer(home.path()).await;

    let band = app.begin_owned_check("").unwrap();
    let (late, shown) = provider
        .during_check(app.check_owned_setup_code(band), async {
            *provider.folder.lock().unwrap() = local::Folder(home.path().join("Studio"));
            let studio = app.begin_owned_check("").unwrap();
            app.check_owned_setup_code(studio).await.unwrap()
        })
        .await;

    assert_eq!(late.unwrap_err().kind, "setup-code-invalid");
    assert_eq!(shown.register_name, "Studio");
    app.forget_owned_check(band);
    let folder = picked(
        &app,
        FolderFor::Open(shown.check_id),
        home.path().join("Here"),
    );
    let stale = app
        .open_as_owner(band, someone_new(), &folder)
        .await
        .unwrap_err();
    assert_eq!(stale.kind, "setup-code-invalid");
    assert!(!folder.join(".register").exists());
    let opened = app
        .open_as_owner(shown.check_id, someone_new(), &folder)
        .await
        .unwrap();
    assert_eq!(opened.register.name, shown.register_name);
    assert_eq!(opened.register.me.name, "Alex");
}

#[tokio::test]
async fn back_discards_even_a_check_that_has_not_finished() {
    let home = TempDir::new().unwrap();
    let (app, provider) = owner_on_another_computer(home.path()).await;
    let check = app.begin_owned_check("").unwrap();
    let (late, ()) = provider
        .during_check(app.check_owned_setup_code(check), async {
            app.forget_owned_check(check);
        })
        .await;
    assert_eq!(late.unwrap_err().kind, "setup-code-invalid");
    let folder = home.path().join("Here");
    let stale = app
        .open_as_owner(check, someone_new(), &folder)
        .await
        .unwrap_err();
    assert_eq!(stale.kind, "setup-code-invalid");
}

#[tokio::test]
async fn a_late_open_does_not_clear_a_newer_preview() {
    let home = TempDir::new().unwrap();
    let (app, provider) = owner_on_another_computer(home.path()).await;

    let band = app.begin_owned_check("").unwrap();
    app.check_owned_setup_code(band).await.unwrap();
    let folder = picked(&app, FolderFor::Open(band), home.path().join("Here"));
    let other = home.path().join("Other");
    let (opened, shown) = provider
        .during_check(app.open_as_owner(band, someone_new(), &folder), async {
            *provider.folder.lock().unwrap() = local::Folder(home.path().join("Studio"));
            let studio = app.begin_owned_check("").unwrap();
            let shown = app.check_owned_setup_code(studio).await.unwrap();
            picked(&app, FolderFor::Open(studio), other.clone());
            shown
        })
        .await;
    assert_eq!(opened.unwrap().register.name, "Band");

    let opened = app
        .open_as_owner(shown.check_id, someone_new(), &other)
        .await
        .unwrap();
    assert_eq!(opened.register.name, "Studio");
}

#[tokio::test]
async fn a_discarded_open_that_fails_cannot_restore_its_preview() {
    let home = TempDir::new().unwrap();
    let (app, provider) = owner_on_another_computer(home.path()).await;

    let id = app.begin_owned_check("").unwrap();
    app.check_owned_setup_code(id).await.unwrap();
    let folder = picked(&app, FolderFor::Open(id), home.path().join("Here"));
    let invalid = IdentityChoice::New {
        name: String::new(),
    };
    let (failed, ()) = provider
        .during_check(app.open_as_owner(id, invalid, &folder), async {
            app.forget_owned_check(id);
        })
        .await;
    assert_eq!(failed.unwrap_err().kind, "invalid-name");
    let stale = app
        .open_as_owner(id, someone_new(), &folder)
        .await
        .unwrap_err();
    assert_eq!(stale.kind, "setup-code-invalid");
}

#[tokio::test]
async fn a_failed_open_can_retry_the_same_preview() {
    let home = TempDir::new().unwrap();
    let (app, _) = owner_on_another_computer(home.path()).await;

    let id = app.begin_owned_check("").unwrap();
    app.check_owned_setup_code(id).await.unwrap();
    let folder = picked(&app, FolderFor::Open(id), home.path().join("Here"));
    let invalid = IdentityChoice::New {
        name: String::new(),
    };
    let failed = app.open_as_owner(id, invalid, &folder).await.unwrap_err();
    assert_eq!(failed.kind, "invalid-name");
    let opened = app.open_as_owner(id, someone_new(), &folder).await.unwrap();
    assert_eq!(opened.register.name, "Band");
}

struct LocalProvider {
    folder: Mutex<local::Folder>,
    pause_next: Mutex<Option<Arc<Barrier>>>,
}

impl LocalProvider {
    fn new(storage: &Path) -> Self {
        Self {
            folder: Mutex::new(local::Folder(storage.to_path_buf())),
            pause_next: Mutex::default(),
        }
    }

    async fn during_check<F: Future, G: Future>(
        &self,
        check: F,
        meanwhile: G,
    ) -> (F::Output, G::Output) {
        let pause = Arc::new(Barrier::new(2));
        *self.pause_next.lock().unwrap() = Some(pause.clone());
        tokio::pin!(check);
        tokio::select! {
            _ = &mut check => panic!("expected the storage check to pause"),
            _ = pause.wait() => {}
        }
        let result = meanwhile.await;
        let (checked, _) = tokio::join!(check, pause.wait());
        (checked, result)
    }
}

impl Provider for LocalProvider {
    fn store(
        &self,
        location: &RemoteLocation,
        key: &Credential,
    ) -> Result<RemoteStore, StoreError> {
        self.folder.lock().unwrap().store(location, key)
    }

    fn provisioner(
        &self,
        location: &RemoteLocation,
        key: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        Ok(Box::new(ThisComputer(
            self.folder.lock().unwrap().provisioner(location, key)?,
            self.pause_next.lock().unwrap().take(),
        )))
    }
}

struct ThisComputer(Box<dyn Provisioner>, Option<Arc<Barrier>>);

#[async_trait::async_trait]
impl Provisioner for ThisComputer {
    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError> {
        if let Some(pause) = &self.1 {
            pause.wait().await;
            pause.wait().await;
        }
        self.0.bucket_problems().await
    }

    async fn check_member_management(&self) -> Result<MemberRights, ProvisionError> {
        self.0.check_member_management().await
    }

    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError> {
        self.0.add_member(member).await
    }

    async fn members(&self) -> Result<Vec<MemberAccess>, ProvisionError> {
        self.0.members().await
    }

    async fn revoke(&self, member: MemberId) -> Result<(), ProvisionError> {
        self.0.revoke(member).await
    }

    async fn end_owner_device(&self, _: &str) -> Result<Ended, ProvisionError> {
        Ok(Ended::ThisComputer)
    }
}

#[tokio::test]
async fn a_computer_that_ends_its_own_owner_access_keeps_the_register_listed_without_it() {
    let (storage, home, files) = (
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
        TempDir::new().unwrap(),
    );
    let engine = Engine::new(
        Arc::new(local::Keys(home.path().join("keys"))),
        Arc::new(LocalProvider::new(storage.path())),
    );
    let app = Registers::start(engine, true, &home.path().join("app")).unwrap();
    let (attempt, folder) = trial_folder(&app, files.path().join("Band"));
    let band = (app.create(attempt, "Band", "Mia", &folder, TrashRetention::DEFAULT))
        .await
        .unwrap();

    let ended = app.end_owner_device(band.id, "this one").await.unwrap();

    assert_eq!(ended, Ended::ThisComputer);
    let [RegisterEntry::Unavailable { reason, .. }] = &app.list()[..] else {
        panic!("expected one unavailable register");
    };
    assert_eq!(*reason, Unavailable::OwnerAccessLost);
}
