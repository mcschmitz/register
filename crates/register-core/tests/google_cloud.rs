//! The remote store's contract and member provisioning against a real Google Cloud Storage
//! bucket made by `setup/google/setup.sh`. Ignored by default; the manually started
//! `google-cloud` workflow runs `cargo test -p register-core --test google_cloud -- --ignored`
//! with the `REGISTER_TEST_GCS_*` variables read below.

mod contract;

use std::sync::Arc;
use std::time::{Duration, Instant};

use object_store::ObjectStore;
use object_store::gcp::GoogleCloudStorageBuilder;
use register_core::model::{Author, MemberId, ProjectId};
use register_core::provision::{self, ProvisionError};
use register_core::store::{
    Bucket, CreateOutcome, Credential, RemoteLocation, RemoteStore, Secret, StoreError, keys,
};
use ulid::Ulid;

/// Google documents that new grants and keys can take minutes to apply.
const PROPAGATION: Duration = Duration::from_secs(10 * 60);

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn location() -> RemoteLocation {
    RemoteLocation {
        bucket: Bucket::Gcs {
            bucket: var("REGISTER_TEST_GCS_BUCKET"),
        },
        prefix: String::new(),
    }
}

fn bucket(key: &str) -> Arc<dyn ObjectStore> {
    Arc::new(
        GoogleCloudStorageBuilder::new()
            .with_bucket_name(var("REGISTER_TEST_GCS_BUCKET"))
            .with_service_account_key(key)
            .build()
            .unwrap(),
    )
}

fn owner() -> Arc<dyn ObjectStore> {
    bucket(&var("REGISTER_TEST_GCS_OWNER_KEY"))
}

fn member() -> Arc<dyn ObjectStore> {
    bucket(&var("REGISTER_TEST_GCS_MEMBER_KEY"))
}

macro_rules! contract {
    ($credential:ident) => {
        mod $credential {
            use super::*;

            #[tokio::test]
            #[ignore = "needs a Google Cloud bucket"]
            async fn create_if_absent_keeps_the_first_write() {
                contract::create_if_absent_keeps_the_first_write($credential()).await;
            }

            #[tokio::test]
            #[ignore = "needs a Google Cloud bucket"]
            async fn listing_returns_one_level() {
                contract::listing_returns_one_level($credential()).await;
            }

            #[tokio::test]
            #[ignore = "needs a Google Cloud bucket"]
            async fn blob_above_the_multipart_threshold_round_trips() {
                contract::blob_above_the_multipart_threshold_round_trips($credential()).await;
            }
        }
    };
}

contract!(owner);
contract!(member);

#[tokio::test]
#[ignore = "needs a Google Cloud bucket"]
async fn member_can_delete() {
    contract::member_can_delete(owner(), member()).await;
}

/// Retries `check` until it holds or propagation time runs out.
async fn eventually<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let start = Instant::now();
    while !check().await {
        assert!(
            start.elapsed() < PROPAGATION,
            "{what} did not happen in time"
        );
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
}

#[tokio::test]
#[ignore = "needs a Google Cloud bucket"]
async fn invited_member_can_add_and_erase_files_until_revoked() {
    let admin = Credential::GcsServiceAccountKey(Secret::new(var("REGISTER_TEST_GCS_OWNER_KEY")));
    let provisioner = provision::provisioner(&location(), &admin).unwrap();
    assert_eq!(provisioner.bucket_problems().await.unwrap(), []);
    // A project set up before the setup script turned on its Resource Manager API needs
    // `gcloud services enable cloudresourcemanager.googleapis.com` for a confirmed answer. Google
    // may also leave out a right the setup grants under a condition; then the rights are
    // unconfirmed, which is still not a refusal.
    let rights = provisioner.check_member_management().await.unwrap();
    println!("member management: {rights:?}");
    let author = Author {
        id: MemberId(Ulid::new()),
        name: "CI member".into(),
    };

    let credential = provisioner.add_member(&author).await.unwrap();

    let listed = provisioner.members().await.unwrap();
    assert!(listed.iter().any(|m| m.member == author.id));
    let store = RemoteStore::connect(&location(), &credential).unwrap();
    let prefix = Ulid::new().to_string();
    let key = |n: u64| {
        object_store::path::Path::from(prefix.as_str())
            .join(keys::version(ProjectId(Ulid::new()), n).as_ref())
    };
    eventually("the member's first write", || async {
        store.create_json(&key(1), &1).await.ok() == Some(CreateOutcome::Created)
    })
    .await;
    store.delete(&key(1)).await.unwrap();
    assert!(!store.exists(&key(1)).await.unwrap());
    let as_member = provision::provisioner(&location(), &credential).unwrap();
    assert!(matches!(
        as_member.check_member_management().await,
        Err(ProvisionError::PermissionDenied)
    ));

    provisioner.revoke(author.id).await.unwrap();

    assert!(
        !provisioner
            .members()
            .await
            .unwrap()
            .iter()
            .any(|m| m.member == author.id)
    );
    eventually("revoking the member's access", || async {
        matches!(
            store.create_json(&key(2), &2).await,
            Err(StoreError::PermissionDenied(_))
        )
    })
    .await;
}
