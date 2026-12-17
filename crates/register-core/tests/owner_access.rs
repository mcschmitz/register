//! The owner gets their register back after this computer lost its owner access, with a local
//! folder as the storage, as in a trial.

use std::sync::Arc;

use register_core::engine::*;
use register_core::provision::ProvisionError;
use register_core::store::{Bucket, StoreError};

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

/// The local folder, with a provisioner that ends this computer's owner access when asked.
struct EndsThisComputer(local::Folder);

impl Provider for EndsThisComputer {
    fn store(
        &self,
        location: &RemoteLocation,
        key: &Credential,
    ) -> Result<RemoteStore, StoreError> {
        self.0.store(location, key)
    }

    fn provisioner(
        &self,
        location: &RemoteLocation,
        key: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        Ok(Box::new(ThisComputer(self.0.provisioner(location, key)?)))
    }
}

struct ThisComputer(Box<dyn Provisioner>);

#[async_trait::async_trait]
impl Provisioner for ThisComputer {
    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError> {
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
async fn a_computer_that_ends_its_own_owner_access_forgets_it() {
    let (storage, keys, files) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let engine = Engine::new(
        Arc::new(local::Keys(keys.path().to_path_buf())),
        Arc::new(EndsThisComputer(local::Folder(
            storage.path().to_path_buf(),
        ))),
    );
    let folder = files.path().join("Band");
    std::fs::create_dir(&folder).unwrap();
    let register = (engine.create_register(&local::setup(), "Band", "Kim", &folder))
        .await
        .unwrap();

    let ended = register.end_owner_device("this one").await.unwrap();

    assert_eq!(ended, Ended::ThisComputer);
    let refused = engine.open(&folder).err().unwrap();
    assert!(matches!(refused, Error::OwnerAccessMissing), "{refused:?}");
}

/// Any storage location, kept in a local folder, with the local folder's members.
struct AnyLocation(local::Folder);

impl Provider for AnyLocation {
    fn store(&self, _: &RemoteLocation, _: &Credential) -> Result<RemoteStore, StoreError> {
        std::fs::create_dir_all(&self.0.0)?;
        RemoteStore::local(&self.0.0)
    }

    fn provisioner(
        &self,
        _: &RemoteLocation,
        key: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        self.0.provisioner(&local::setup().location, key)
    }
}

fn amazon_setup(device: &str) -> OwnerSetup {
    OwnerSetup {
        location: RemoteLocation {
            bucket: Bucket::S3 {
                bucket: "register-k3x9q2mzab".into(),
                region: Some("eu-west-1".into()),
                endpoint: None,
            },
            prefix: String::new(),
        },
        credential: Credential::S3AccessKey {
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: Secret::new("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"),
        },
        device: Some(device.into()),
    }
}

#[tokio::test]
async fn an_ended_amazon_computer_is_offered_its_owner_access_back_without_ending_the_others() {
    let (storage, files) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let engine = Engine::new(
        Arc::new(MemoryKeychain::default()),
        Arc::new(AnyLocation(local::Folder(storage.path().to_path_buf()))),
    );
    let folder = files.path().join("Band");
    std::fs::create_dir(&folder).unwrap();
    (engine.create_register(&amazon_setup("o-first"), "Band", "Kim", &folder))
        .await
        .unwrap();

    let again = engine
        .owner_access_setup(&folder, OwnerAccessMode::AddOne, Some("Kim's laptop"))
        .unwrap();
    let all = engine
        .owner_access_setup(&folder, OwnerAccessMode::ReplaceAll, None)
        .unwrap();
    let replaced = engine
        .replace_owner_access(&folder, &amazon_setup("o-second"))
        .await
        .unwrap();

    assert!(
        again
            .command
            .ends_with(" --add-device register-k3x9q2mzab --name S2ltJ3MgbGFwdG9w"),
        "{}",
        again.command
    );
    assert!(
        all.command
            .ends_with(" --replace-owner-access register-k3x9q2mzab")
    );
    assert!(replaced.register.info().is_owner);
}
