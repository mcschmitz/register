use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use object_store::path::Path;
use register_core::engine::{
    Author, BucketProblem, Cloud, Credential, MemberAccess, MemberId, MemberRights, OwnerDevices,
    OwnerSetup, Provider, Provisioner, RemoteLocation, RemoteStore,
};
use register_core::provision::ProvisionError;
use register_core::provision::amazon::{AmazonApi, ApiError, HttpAmazonApi};
use register_core::store::{Bucket, CreateOutcome, StoreError, keys};

const PREFIX: &str = "register-ci";
const MEMBER: &str = "member.json";

pub(super) async fn member_rights(owner: &dyn Provisioner) -> Result<MemberRights, ProvisionError> {
    for delay in [5, 10, 20] {
        let result = owner.check_member_management().await;
        if let Err(ProvisionError::Provider(source)) = &result
            && let Some(ApiError::Failed { code, .. }) = source.downcast_ref::<ApiError>()
            && matches!(code.as_str(), "Throttling" | "ThrottlingException")
        {
            eprintln!("Amazon throttled the permission check, retrying in {delay}s");
            tokio::time::sleep(Duration::from_secs(delay)).await;
        } else {
            return result;
        }
    }
    owner.check_member_management().await
}

pub(super) fn store(setup: &OwnerSetup, credential: &Credential, area: &str) -> RemoteStore {
    let location = RemoteLocation {
        prefix: format!("{PREFIX}/{area}"),
        ..setup.location.clone()
    };
    Cloud.store(&location, credential).unwrap()
}

pub(super) struct TestBucket {
    location: RemoteLocation,
    amazon: Option<HttpAmazonApi>,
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
        let amazon = match (&location.bucket, &setup.credential) {
            (
                Bucket::S3 {
                    region: Some(region),
                    ..
                },
                Credential::S3AccessKey {
                    access_key_id,
                    secret_access_key,
                },
            ) => Some(HttpAmazonApi::new(region, access_key_id, secret_access_key).unwrap()),
            _ => None,
        };
        Arc::new(Self {
            location: setup.location.clone(),
            amazon,
            files: Cloud.store(&location, &setup.credential).unwrap(),
        })
    }

    pub async fn clear(&self, owner: &dyn Provisioner) {
        clear(&self.files, &[10, 20, 40], async |id| {
            let result = owner.revoke(id).await;
            if let (Some(api), Err(ProvisionError::PermissionDenied)) = (&self.amazon, &result) {
                // A missing user no longer has the allowed IAM path. An empty key list,
                // on the other hand, means the user still exists outside the group.
                let user = format!("m-{}", id.0.to_string().to_ascii_lowercase());
                if matches!(
                    api.access_keys(&user).await,
                    Err(ApiError::Denied | ApiError::NotFound)
                ) && member_rights(owner).await? == MemberRights::Confirmed
                    && owner.members().await?.iter().all(|m| m.member != id)
                {
                    return Ok(());
                }
            }
            result
        })
        .await;
    }

    pub async fn removal_confirmed(&self) {
        self.files.delete(&Path::from(MEMBER)).await.unwrap();
    }
}

async fn clear(
    files: &RemoteStore,
    delays: &[u64],
    mut revoke: impl AsyncFnMut(MemberId) -> Result<(), ProvisionError>,
) {
    let marker = Path::from(MEMBER);
    match files.read_json::<MemberId>(&marker).await {
        Ok(member) => {
            // An account can still be invisible after creation. Revoking a missing account
            // succeeds, so keep its ID and try again even after apparent success.
            for &seconds in delays {
                let _ = revoke(member).await;
                tokio::time::sleep(Duration::from_secs(seconds)).await;
            }
            revoke(member).await.unwrap();
            files.delete(&marker).await.unwrap();
        }
        Err(StoreError::NotFound(_)) => {}
        Err(e) => panic!("cannot read the previous run's member: {e}"),
    }
    for object in files.list_all(&Path::default(), None).await.unwrap() {
        files.delete(&object.location).await.unwrap();
    }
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
            inner: Cloud.provisioner(location, admin)?,
            files: self.files.clone(),
        }))
    }
}

struct Recorded {
    inner: Box<dyn Provisioner>,
    files: RemoteStore,
}

#[async_trait]
impl Provisioner for Recorded {
    async fn add_member(&self, member: &Author) -> Result<Credential, ProvisionError> {
        // Amazon cannot list a user interrupted before joining or after leaving the group.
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
        member_rights(&*self.inner).await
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

    clear(&files, &[], async |id| recorded.inner.revoke(id).await).await;
    clear(&files, &[], async |id| recorded.inner.revoke(id).await).await;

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
    .await;

    assert!(removed);
    assert!(!files.exists(&marker).await.unwrap());
}
