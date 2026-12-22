//! A register in a synced folder, opened through the facade every application uses.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use register_core::access::{AccessError, KeychainEntry};
use register_core::engine::*;
use register_core::provision::ProvisionError;
use register_core::store::StoreError;
use serde_json::{Value, json};
use tempfile::TempDir;

/// Neither the keychain nor a storage provider may be asked.
struct Untouched;

impl Keychain for Untouched {
    fn get(&self, _: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        panic!("the keychain was read")
    }

    fn set(&self, _: RegisterId, _: &KeychainEntry) -> Result<(), AccessError> {
        panic!("the keychain was written")
    }

    fn delete(&self, _: RegisterId) -> Result<(), AccessError> {
        panic!("the keychain was changed")
    }
}

impl Provider for Untouched {
    fn store(&self, _: &RemoteLocation, _: &Credential) -> Result<RemoteStore, StoreError> {
        panic!("a storage was connected")
    }

    fn provisioner(
        &self,
        _: &RemoteLocation,
        _: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        panic!("a storage provider was connected")
    }
}

struct Computer {
    working: TempDir,
    shared: TempDir,
    engine: Engine,
}

impl Computer {
    fn with_config(change: impl FnOnce(&mut Value)) -> Self {
        let (working, shared) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut config = json!({
            "format": 2,
            "kind": "synced_folder",
            "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
            "name": "Studio",
            "service": "dropbox",
            "shared_folder": shared.path(),
            "working_folder": working.path(),
            "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
            "location": {"provider": "gcs", "bucket": ""},
        });
        change(&mut config);
        fs::create_dir(working.path().join(".register")).unwrap();
        let path = working.path().join(".register").join("config.json");
        fs::write(path, config.to_string()).unwrap();
        fs::create_dir(working.path().join("Song")).unwrap();
        fs::write(working.path().join("Song").join("Song.als"), "set").unwrap();
        fs::write(shared.path().join("notes.txt"), "ours").unwrap();
        Self {
            working,
            shared,
            engine: Engine::new(Arc::new(Untouched), Arc::new(Untouched)),
        }
    }

    fn open(&self) -> Result<Register> {
        self.engine.open(self.working.path())
    }

    fn contents(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        let mut found = BTreeMap::new();
        for root in [self.working.path(), self.shared.path()] {
            read_into(&mut found, root);
        }
        found
    }
}

fn read_into(found: &mut BTreeMap<PathBuf, Option<Vec<u8>>>, dir: &Path) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            read_into(found, &path);
            found.insert(path, None);
        } else {
            let content = fs::read(&path).unwrap();
            found.insert(path, Some(content));
        }
    }
}

fn no_progress(_: Progress) {}

fn refused<T>(result: Result<T>) -> bool {
    matches!(result, Err(Error::UnavailableInSyncedFolder))
}

#[test]
fn it_opens_without_access_or_a_storage_provider() {
    let computer = Computer::with_config(|_| {});

    let register = computer.open().unwrap();

    assert_eq!(register.storage_mode(), StorageMode::SyncedFolder);
    let info = register.info();
    assert_eq!(
        (info.name.as_str(), info.me.name.as_str()),
        ("Studio", "Alex")
    );
    assert!(!info.is_owner);
    assert_eq!(
        info.storage,
        RegisterStorage::SyncedFolder {
            service: SyncService::Dropbox,
            folder: computer.shared.path().to_path_buf(),
        }
    );
    assert_eq!(register_in(computer.working.path()).unwrap(), info.id);
}

#[tokio::test]
async fn every_operation_it_does_not_offer_is_refused_and_changes_nothing() {
    let computer = Computer::with_config(|_| {});
    let before = computer.contents();
    let register = computer.open().unwrap();
    let folder = computer.working.path();
    let id = ProjectId("01JEMQ6A0M3V9C5R8E2K7H4XTD".parse().unwrap());
    let member = register.info().me.id;
    let settled = Settled {
        to: 1,
        shown: String::new(),
        choices: BTreeMap::new(),
        absent: None,
        folder: None,
    };
    let choices = BTreeMap::new();

    let results = [
        ("invite", refused(register.invite("Mia", None).await)),
        (
            "invite_member",
            refused(register.invite_member("Mia", None).await),
        ),
        ("members", refused(register.members().await)),
        ("revoke", refused(register.revoke(member).await)),
        ("owner_devices", refused(register.owner_devices().await)),
        (
            "end_owner_device",
            refused(register.end_owner_device("a").await),
        ),
        ("projects", refused(register.projects().await)),
        ("project", refused(register.project(id).await)),
        ("new_folders", refused(register.new_folders().await)),
        ("folders_for", refused(register.folders_for(id).await)),
        ("backups", refused(register.backups().await)),
        ("remove_backup", refused(register.remove_backup("a").await)),
        ("staged", refused(register.staged().await)),
        ("remove_staged", refused(register.remove_staged(id).await)),
        ("preview_add", refused(register.preview_add("Song").await)),
        (
            "add",
            refused(register.add("Song", "a", &no_progress).await),
        ),
        ("start_add", refused(register.start_add("Song", "a").await)),
        (
            "continue_add",
            refused(register.continue_add(id, &no_progress).await),
        ),
        ("cancel_add", refused(register.cancel_add(id).await)),
        (
            "download",
            refused(register.download(id, &no_progress).await),
        ),
        ("preview_share", refused(register.preview_share(id).await)),
        (
            "share",
            refused(register.share(id, "a", &no_progress).await),
        ),
        (
            "preview_update",
            refused(register.preview_update(id, &choices).await),
        ),
        (
            "update",
            refused(register.update(id, 1, &choices, &no_progress).await),
        ),
        (
            "preview_restore",
            refused(register.preview_restore(id, 1).await),
        ),
        (
            "restore",
            refused(register.restore(id, 1, "a", &no_progress).await),
        ),
        (
            "free_up_space",
            refused(register.free_up_space(id, true).await),
        ),
        ("trash", refused(register.trash(id, "a").await)),
        ("put_back", refused(register.put_back(id, "a").await)),
        (
            "compare_folder",
            refused(register.compare_folder(id, None, &no_progress).await),
        ),
        (
            "preview_folder",
            refused(register.preview_folder(id, None, None, &no_progress).await),
        ),
        (
            "use_folder",
            refused(register.use_folder(id, settled, &no_progress).await),
        ),
        ("storage_usage", refused(register.storage_usage().await)),
        ("preview_erase", refused(register.preview_erase(id).await)),
        ("erase", refused(register.erase(id).await)),
        ("trash_retention", refused(register.trash_retention().await)),
        (
            "set_trash_retention",
            refused(register.set_trash_retention(TrashRetention::Never).await),
        ),
        (
            "shared_version",
            refused(register.shared_version(id, 1).await),
        ),
        ("local_name", refused(register.local_name(id).await)),
        ("monitor", refused(register.monitor(Settings::default()))),
        (
            "owner_access_setup",
            refused((computer.engine).owner_access_setup(
                folder,
                OwnerAccessMode::ReplaceAll,
                None,
            )),
        ),
    ];

    let allowed: Vec<_> = (results.iter().filter(|(_, refused)| !refused))
        .map(|(name, _)| name)
        .collect();
    assert!(allowed.is_empty(), "{allowed:?}");
    assert!(register.operations().is_empty());
    assert_eq!(computer.contents(), before);
}

#[test]
fn a_kind_or_format_this_version_does_not_know_asks_for_a_newer_one() {
    for (field, value) in [("format", json!(3)), ("kind", json!("something_else"))] {
        let computer = Computer::with_config(|config| config[field] = value);

        assert!(
            matches!(computer.open(), Err(Error::NewerApp)),
            "changed {field}"
        );
    }
}

#[test]
fn operations_are_listed_once_each() {
    let names: BTreeSet<String> = (Operation::ALL.iter())
        .map(|operation| format!("{operation:?}"))
        .collect();

    assert_eq!(names.len(), Operation::ALL.len());
    assert!((Operation::ALL.into_iter()).all(|operation| StorageMode::Bucket.supports(operation)));
}
