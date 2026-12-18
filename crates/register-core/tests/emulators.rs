//! The remote store's contract against storage emulators. Ignored by default because it needs
//! running emulators; CI starts them and runs `cargo test -p register-core --test emulators
//! -- --ignored`. Each emulator is configured through the `REGISTER_TEST_*` variables read below.

mod contract;

use std::sync::Arc;

use contract::*;
use object_store::aws::AmazonS3Builder;
use object_store::azure::MicrosoftAzureBuilder;
use object_store::client::ClientOptions;
use object_store::gcp::GoogleCloudStorageBuilder;
use object_store::path::Path;
use object_store::{ObjectStore, ObjectStoreExt};
use register_core::model::{ContentHash, ProjectId};
use register_core::store::{RemoteStore, StoreError, keys};
use ulid::Ulid;

const BUCKET: &str = "register-test";

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

fn gcs() -> Arc<dyn ObjectStore> {
    let key = r#"{"private_key":"","private_key_id":"","client_email":"","disable_oauth":true}"#;
    Arc::new(
        GoogleCloudStorageBuilder::new()
            .with_bucket_name(BUCKET)
            .with_service_account_key(key)
            .with_base_url(&var("REGISTER_TEST_GCS_URL"))
            .with_client_options(ClientOptions::new().with_allow_http(true))
            .build()
            .unwrap(),
    )
}

fn s3(access_key_id: &str, secret_access_key: &str) -> Arc<dyn ObjectStore> {
    Arc::new(
        AmazonS3Builder::new()
            .with_bucket_name(BUCKET)
            .with_region("us-east-1")
            .with_endpoint(var("REGISTER_TEST_S3_URL"))
            .with_allow_http(true)
            .with_access_key_id(access_key_id)
            .with_secret_access_key(secret_access_key)
            .build()
            .unwrap(),
    )
}

fn s3_owner() -> Arc<dyn ObjectStore> {
    s3(
        &var("REGISTER_TEST_S3_OWNER_KEY"),
        &var("REGISTER_TEST_S3_OWNER_SECRET"),
    )
}

fn s3_member() -> Arc<dyn ObjectStore> {
    s3(
        &var("REGISTER_TEST_S3_MEMBER_KEY"),
        &var("REGISTER_TEST_S3_MEMBER_SECRET"),
    )
}

fn azure(
    configure: impl FnOnce(MicrosoftAzureBuilder) -> MicrosoftAzureBuilder,
) -> Arc<dyn ObjectStore> {
    let builder = MicrosoftAzureBuilder::new()
        .with_account("devstoreaccount1")
        .with_container_name(BUCKET)
        .with_endpoint(var("REGISTER_TEST_AZURE_URL"))
        .with_allow_http(true);
    Arc::new(configure(builder).build().unwrap())
}

fn azure_owner() -> Arc<dyn ObjectStore> {
    azure(|b| b.with_access_key(var("REGISTER_TEST_AZURE_OWNER_KEY")))
}

fn azure_member() -> Arc<dyn ObjectStore> {
    azure(|b| {
        b.with_config(
            object_store::azure::AzureConfigKey::SasKey,
            var("REGISTER_TEST_AZURE_MEMBER_SAS"),
        )
    })
}

fn fresh_register(bucket: &Arc<dyn ObjectStore>) -> (RemoteStore, Path) {
    let prefix = Ulid::new().to_string();
    let store = RemoteStore::new(bucket.clone(), &prefix).unwrap();
    (store, Path::from(prefix))
}

fn shared(
    owner: Arc<dyn ObjectStore>,
    member: Arc<dyn ObjectStore>,
) -> (RemoteStore, RemoteStore, Path) {
    let (owner, prefix) = fresh_register(&owner);
    let member = RemoteStore::new(member, prefix.as_ref()).unwrap();
    (owner, member, prefix.join(keys::register().as_ref()))
}

macro_rules! contract {
    ($emulator:ident, $bucket:expr) => {
        mod $emulator {
            use super::*;

            #[tokio::test]
            #[ignore = "needs a running emulator"]
            async fn create_if_absent_keeps_the_first_write() {
                super::create_if_absent_keeps_the_first_write(&fresh_register(&$bucket).0).await;
            }

            #[tokio::test]
            #[ignore = "needs a running emulator"]
            async fn listing_returns_one_level() {
                super::listing_returns_one_level(&fresh_register(&$bucket).0).await;
            }

            #[tokio::test]
            #[ignore = "needs a running emulator"]
            async fn blob_above_the_multipart_threshold_round_trips() {
                super::blob_above_the_multipart_threshold_round_trips(&fresh_register(&$bucket).0)
                    .await;
            }
        }
    };
}

contract!(minio, s3_owner());
contract!(azurite, azure_owner());

/// fake-gcs-server does not implement the XML API `object_store` writes through, so objects
/// are placed with its JSON upload API instead.
async fn seed_gcs(key: &Path, body: impl Into<reqwest::Body>) {
    let url = format!(
        "{}/upload/storage/v1/b/{BUCKET}/o?uploadType=media&name={}",
        var("REGISTER_TEST_GCS_URL"),
        key.as_ref().replace('/', "%2F")
    );
    let response = reqwest::Client::new()
        .post(url)
        .body(body)
        .send()
        .await
        .unwrap();
    assert!(response.status().is_success(), "{}", response.status());
}

mod fake_gcs_server {
    use super::*;

    #[tokio::test]
    #[ignore = "needs a running emulator"]
    async fn reads_what_another_member_stored() {
        let (store, prefix) = fresh_register(&gcs());
        let content = b"stored by someone else";
        let hash = ContentHash::of(content);
        seed_gcs(&prefix.clone().join(keys::register().as_ref()), "\"first\"").await;
        seed_gcs(
            &prefix.join(keys::blob(SONG, &hash).as_ref()),
            content.as_slice(),
        )
        .await;

        assert_eq!(
            store.read_json::<String>(&keys::register()).await.unwrap(),
            "first"
        );
        assert!(store.exists(&keys::blob(SONG, &hash)).await.unwrap());
        assert!(
            !store
                .exists(&keys::blob(SONG, &ContentHash::of(b"absent")))
                .await
                .unwrap()
        );
        assert!(matches!(
            store
                .read_json::<String>(&keys::version(ProjectId(Ulid::new()), 1))
                .await,
            Err(StoreError::NotFound(_))
        ));
        let work = tempfile::tempdir().unwrap();
        let dest = work.path().join("copy");
        store
            .download_blob(SONG, hash, content.len() as u64, &dest, &|_| {})
            .await
            .unwrap();
        assert_eq!(std::fs::read(dest).unwrap(), content);
    }

    #[tokio::test]
    #[ignore = "needs a running emulator"]
    async fn listing_returns_one_level() {
        let (store, prefix) = fresh_register(&gcs());
        let (first, second) = (ProjectId(Ulid::new()), ProjectId(Ulid::new()));
        for (project, number) in [(first, 3), (first, 1), (first, 2), (second, 1)] {
            let key = prefix.clone().join(keys::version(project, number).as_ref());
            seed_gcs(&key, number.to_string()).await;
        }

        assert_listing(&store, first, second).await;
    }
}

mod minio_members {
    #[tokio::test]
    #[ignore = "needs a running emulator"]
    async fn member_can_delete() {
        let (owner, member, _) = super::shared(super::s3_owner(), super::s3_member());
        super::member_can_delete(&owner, &member).await;
    }
}

/// Azure keeps refusing it to a SAS without write permission.
async fn member_cannot_overwrite(owner: Arc<dyn ObjectStore>, member: Arc<dyn ObjectStore>) {
    let (owner_store, member_store, key) = shared(owner, member.clone());
    register_shared_with_member(&owner_store, &member_store).await;

    assert!(member.put(&key, "member".into()).await.is_err());
    assert_eq!(
        owner_store
            .read_json::<String>(&keys::register())
            .await
            .unwrap(),
        "owner"
    );
}

mod azurite_members {
    #[tokio::test]
    #[ignore = "needs a running emulator"]
    async fn member_cannot_overwrite() {
        super::member_cannot_overwrite(super::azure_owner(), super::azure_member()).await;
    }

    #[tokio::test]
    #[ignore = "needs a running emulator"]
    async fn member_can_delete() {
        let (owner, member, _) = super::shared(super::azure_owner(), super::azure_member());
        super::member_can_delete(&owner, &member).await;
    }
}
