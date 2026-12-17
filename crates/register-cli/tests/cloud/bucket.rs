use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use object_store::path::Path;
use register_core::engine::{
    Author, BucketProblem, Cloud, Credential, MemberAccess, MemberId, MemberRights, OwnerDevices,
    OwnerSetup, Provider, Provisioner, RemoteLocation, RemoteStore, Storage, StorageProvider,
};
use register_core::provision::ProvisionError;
use register_core::store::{CreateOutcome, StoreError, keys};

use super::amazon;

const PREFIX: &str = "register-ci";
const MEMBER: &str = "member.json";

pub(super) fn store(setup: &OwnerSetup, credential: &Credential, area: &str) -> RemoteStore {
    let location = RemoteLocation {
        prefix: format!("{PREFIX}/{area}"),
        ..setup.location.clone()
    };
    Cloud.store(&location, credential).unwrap()
}

pub(super) struct TestBucket {
    location: RemoteLocation,
    amazon: Option<amazon::Recovery>,
    files: RemoteStore,
}

impl TestBucket {
    pub async fn new(setup: &OwnerSetup) -> Arc<Self> {
        let root = Cloud.store(&setup.location, &setup.credential).unwrap();
        if root.exists(&keys::register()).await.unwrap() {
            eprintln!("Refusing to clean test storage in a bucket that holds a register");
            panic!();
        }
        let location = RemoteLocation {
            prefix: PREFIX.into(),
            ..setup.location.clone()
        };
        Arc::new(Self {
            location: setup.location.clone(),
            amazon: amazon::Recovery::new(setup),
            files: Cloud.store(&location, &setup.credential).unwrap(),
        })
    }

    pub async fn clear(&self, owner: &dyn Provisioner) {
        let result = clear(&self.files, &[10, 20, 40], async |id| match &self.amazon {
            Some(amazon) => amazon.revoke(owner, id).await,
            None => owner.revoke(id).await,
        })
        .await;
        assert!(result.is_ok(), "could not clear the previous run");
    }

    pub async fn removal_confirmed(&self) {
        self.files.delete(&Path::from(MEMBER)).await.unwrap();
    }
}

async fn clear(
    files: &RemoteStore,
    delays: &[u64],
    mut revoke: impl AsyncFnMut(MemberId) -> Result<(), ProvisionError>,
) -> Result<(), ProvisionError> {
    let marker = Path::from(MEMBER);
    match files.read_json::<MemberId>(&marker).await {
        Ok(member) => {
            // An account can still be invisible after creation. Revoking a missing account
            // succeeds, so keep its ID and try again even after apparent success.
            for &seconds in delays {
                let _ = revoke(member).await;
                tokio::time::sleep(Duration::from_secs(seconds)).await;
            }
            revoke(member).await?;
            files.delete(&marker).await?;
        }
        Err(StoreError::NotFound(_)) => {}
        Err(e) => return Err(e.into()),
    }
    for object in files.list_all(&Path::default(), None).await? {
        files.delete(&object.location).await?;
    }
    Ok(())
}

impl Provider for TestBucket {
    fn store(
        &self,
        location: &RemoteLocation,
        credential: &Credential,
    ) -> Result<RemoteStore, StoreError> {
        assert_eq!(location, &self.location);
        let mut scoped = location.clone();
        scoped.prefix = format!("{PREFIX}/band");
        Cloud.store(&scoped, credential)
    }

    fn provisioner(
        &self,
        location: &RemoteLocation,
        admin: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        assert_eq!(location, &self.location);
        Ok(Box::new(Recorded {
            provider: Storage::of(location).provider,
            inner: Cloud.provisioner(location, admin)?,
            files: self.files.clone(),
        }))
    }
}

struct Recorded {
    provider: StorageProvider,
    inner: Box<dyn Provisioner>,
    files: RemoteStore,
}

#[async_trait]
impl Provisioner for Recorded {
    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError> {
        // An interrupted invitation can leave an account outside the member list.
        let saved = self
            .files
            .create_json(&Path::from(MEMBER), &member.id)
            .await?;
        assert_eq!(saved, CreateOutcome::Created);
        self.inner.add_member(member).await
    }

    async fn members(&self) -> Result<Vec<MemberAccess>, ProvisionError> {
        self.inner.members().await
    }

    async fn revoke(&self, member: MemberId) -> Result<(), ProvisionError> {
        self.inner.revoke(member).await
    }

    async fn owner_devices(&self) -> Result<OwnerDevices, ProvisionError> {
        self.inner.owner_devices().await
    }

    async fn bucket_problems(&self) -> Result<Vec<BucketProblem>, ProvisionError> {
        self.inner.bucket_problems().await
    }

    async fn check_member_management(&self) -> Result<MemberRights, ProvisionError> {
        match self.provider {
            StorageProvider::Amazon => amazon::member_rights(&*self.inner).await,
            _ => self.inner.check_member_management().await,
        }
    }
}

#[tokio::test]
async fn interrupted_run_removes_only_its_member_and_files() {
    use object_store::memory::InMemory;
    use register_core::engine::local;
    use ulid::Ulid;

    let home = tempfile::tempdir().unwrap();
    let setup = local::setup();
    let owner = local::Folder(home.path().to_owned())
        .provisioner(&setup.location, &setup.credential)
        .unwrap();
    let bucket = Arc::new(InMemory::new());
    let root = RemoteStore::new(bucket.clone(), "").unwrap();
    let files = RemoteStore::new(bucket, PREFIX).unwrap();
    let recorded = Recorded {
        provider: Storage::of(&setup.location).provider,
        inner: owner,
        files: files.clone(),
    };
    let other = Author {
        id: MemberId(Ulid::new()),
        name: "Other".into(),
    };
    recorded.inner.add_member(&other).await.unwrap();
    recorded
        .add_member(&Author {
            id: MemberId(Ulid::new()),
            name: "Test".into(),
        })
        .await
        .unwrap();
    let key = Path::from("band/register.json");
    root.create_json(&key, &1).await.unwrap();
    files.create_json(&key, &2).await.unwrap();

    clear(&files, &[], async |id| recorded.inner.revoke(id).await)
        .await
        .unwrap();
    clear(&files, &[], async |id| recorded.inner.revoke(id).await)
        .await
        .unwrap();

    assert_eq!(root.read_json::<u32>(&key).await.unwrap(), 1);
    assert!(
        files
            .list_all(&Path::default(), None)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        recorded.members().await.unwrap(),
        [MemberAccess {
            member: other.id,
            name: other.name
        }]
    );
}

#[tokio::test]
async fn recovery_keeps_the_member_id_until_a_delayed_account_can_be_removed() {
    use object_store::memory::InMemory;
    use ulid::Ulid;

    let files = RemoteStore::new(Arc::new(InMemory::new()), PREFIX).unwrap();
    let marker = Path::from(MEMBER);
    let id = MemberId(Ulid::new());
    files.create_json(&marker, &id).await.unwrap();
    let mut visible = false;
    let mut removed = false;

    clear(&files, &[0], async |member| {
        assert_eq!(id, member);
        assert!(files.exists(&marker).await.unwrap());
        if visible {
            removed = true;
        }
        visible = true;
        Ok(())
    })
    .await
    .unwrap();

    assert!(removed);
    assert!(!files.exists(&marker).await.unwrap());
}

#[tokio::test]
async fn unconfirmed_removal_keeps_the_marker_for_the_next_run() {
    use object_store::memory::InMemory;
    use ulid::Ulid;

    let files = RemoteStore::new(Arc::new(InMemory::new()), PREFIX).unwrap();
    let marker = Path::from(MEMBER);
    let id = MemberId(Ulid::new());
    files.create_json(&marker, &id).await.unwrap();

    let result = clear(&files, &[], async |_| Err(ProvisionError::PermissionDenied)).await;

    assert!(matches!(result, Err(ProvisionError::PermissionDenied)));
    assert_eq!(files.read_json::<MemberId>(&marker).await.unwrap(), id);
}
