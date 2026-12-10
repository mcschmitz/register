//! The owner gets their register back after this computer lost its owner access, with a local
//! folder as the storage, as in a trial.

use std::sync::Arc;

use register_core::engine::*;

#[tokio::test]
async fn owner_without_saved_access_replaces_it_without_needing_the_old_one() {
    let (storage, keys, files) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let keychain = Arc::new(local::Keys(keys.path().to_path_buf()));
    let engine = Engine::new(
        keychain.clone(),
        Arc::new(local::Folder(storage.path().to_path_buf())),
    );
    let folder = files.path().join("Band");
    std::fs::create_dir(&folder).unwrap();
    let register = (engine.create_register(&local::setup(), "Band", "Kim", &folder))
        .await
        .unwrap();
    keychain.delete(register.info().id).unwrap();

    let refused = engine.open(&folder).err().unwrap();
    let replaced = engine
        .replace_owner_access(&folder, &local::setup())
        .await
        .unwrap();

    assert!(matches!(refused, Error::OwnerAccessMissing), "{refused:?}");
    assert!(replaced.storage_problems.is_empty());
    assert!(replaced.register.info().is_owner);
    replaced.register.members().await.unwrap();
    engine.open(&folder).unwrap();
}
