use std::fmt;
use std::sync::Arc;

use object_store::ObjectStore;
use object_store::aws::AmazonS3Builder;
use object_store::azure::{AzureConfigKey, MicrosoftAzureBuilder};
use object_store::gcp::GoogleCloudStorageBuilder;
use serde::{Deserialize, Serialize};

use super::{StoreError, refusal};

/// Where a register lives. Contains no secrets, so it can be stored in the
/// local config.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteLocation {
    #[serde(flatten)]
    pub bucket: Bucket,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prefix: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case")]
pub enum Bucket {
    Gcs {
        bucket: String,
    },
    S3 {
        bucket: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        region: Option<String>,
        /// For S3-compatible services other than Amazon.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        endpoint: Option<String>,
    },
    Azure {
        account: String,
        container: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        endpoint: Option<String>,
    },
}

/// Deliberately not `Serialize`: writing a credential anywhere has to go
/// through [`Secret::expose`].
#[derive(Clone)]
pub enum Credential {
    /// The JSON key file of a service account.
    GcsServiceAccountKey(Secret),
    S3AccessKey {
        access_key_id: String,
        secret_access_key: Secret,
    },
    /// A SAS token in query-string form, with or without the leading `?`.
    AzureSas(Secret),
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credential(..)")
    }
}

#[derive(Clone)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(..)")
    }
}

pub(super) fn build(
    bucket: &Bucket,
    credential: &Credential,
) -> Result<Arc<dyn ObjectStore>, StoreError> {
    let built: object_store::Result<Arc<dyn ObjectStore>> = match (bucket, credential) {
        (Bucket::Gcs { bucket }, Credential::GcsServiceAccountKey(key)) => {
            google(bucket, key).build().map(|s| Arc::new(s) as _)
        }
        (
            Bucket::S3 {
                bucket,
                region,
                endpoint,
            },
            Credential::S3AccessKey {
                access_key_id,
                secret_access_key,
            },
        ) => {
            let mut builder = amazon(bucket, access_key_id, secret_access_key);
            if let Some(region) = region {
                builder = builder.with_region(region);
            }
            if let Some(endpoint) = endpoint {
                builder = builder.with_endpoint(endpoint);
            }
            builder.build().map(|s| Arc::new(s) as _)
        }
        (
            Bucket::Azure {
                account,
                container,
                endpoint,
            },
            Credential::AzureSas(sas),
        ) => {
            let mut builder = MicrosoftAzureBuilder::new()
                .with_account(account)
                .with_container_name(container)
                .with_config(AzureConfigKey::SasKey, sas.expose());
            if let Some(endpoint) = endpoint {
                builder = builder.with_endpoint(endpoint.clone());
            }
            builder.build().map(|s| Arc::new(s) as _)
        }
        _ => {
            return Err(StoreError::InvalidLocation(
                "the access code is for a different storage provider".into(),
            ));
        }
    };
    built.map_err(|e| StoreError::InvalidLocation(e.to_string()))
}

pub(super) fn google(bucket: &str, key: &Secret) -> GoogleCloudStorageBuilder {
    GoogleCloudStorageBuilder::new()
        .with_bucket_name(bucket)
        .with_service_account_key(key.expose())
        .with_http_connector(refusal::Connector::default())
}

pub(super) fn amazon(bucket: &str, id: &str, secret: &Secret) -> AmazonS3Builder {
    AmazonS3Builder::new()
        .with_bucket_name(bucket)
        .with_access_key_id(id)
        .with_secret_access_key(secret.expose())
        .with_http_connector(refusal::Connector::default())
}
