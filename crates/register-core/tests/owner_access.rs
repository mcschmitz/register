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

#[tokio::test]
async fn owner_opens_their_register_on_a_new_computer_as_themselves() {
    let (storage, lost_keys, new_keys, files) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let on = |keys: &tempfile::TempDir| {
        Engine::new(
            Arc::new(local::Keys(keys.path().to_path_buf())),
            Arc::new(local::Folder(storage.path().to_path_buf())),
        )
    };
    let lost_folder = files.path().join("Band");
    std::fs::create_dir(&lost_folder).unwrap();
    let lost = (on(&lost_keys).create_register(&local::setup(), "Band", "Kim", &lost_folder))
        .await
        .unwrap();
    std::fs::create_dir(lost_folder.join("Song")).unwrap();
    std::fs::write(lost_folder.join("Song/a.wav"), "a").unwrap();
    let song = lost.add("Song", "first", &|_| {}).await.unwrap().id;
    let kim = lost.info().me;
    let engine = on(&new_keys);
    let folder = files.path().join("Band again");
    std::fs::create_dir(&folder).unwrap();

    let owned = engine.owned_register(&local::setup()).await.unwrap();
    let opened = engine
        .open_as_owner(
            &local::setup(),
            Some(&owned),
            &Identity::Known(kim.id),
            &folder,
        )
        .await
        .unwrap();
    opened.register.download(song, &|_| {}).await.unwrap();

    assert_eq!(owned.register_name, "Band");
    let found: Vec<&Author> = owned.identities.iter().map(|known| &known.member).collect();
    assert_eq!(found, [&kim]);
    let info = opened.register.info();
    assert_eq!(
        (info.id, info.me, info.is_owner),
        (lost.info().id, kim, true)
    );
    assert_eq!(
        std::fs::read_to_string(folder.join("Song/a.wav")).unwrap(),
        "a"
    );
    opened.register.members().await.unwrap();
}
