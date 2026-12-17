use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::store::{Credential, Secret};

/// The serialized form of a [`Credential`], used only inside invite codes and
/// keychain entries. Deliberately not `Debug`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum CredentialForm {
    Gcs {
        service_account_key: String,
    },
    S3 {
        access_key_id: String,
        secret_access_key: String,
    },
    Azure {
        sas: String,
    },
}

impl From<&Credential> for CredentialForm {
    fn from(credential: &Credential) -> Self {
        match credential {
            Credential::GcsServiceAccountKey(key) => Self::Gcs {
                service_account_key: key.expose().to_owned(),
            },
            Credential::S3AccessKey {
                access_key_id,
                secret_access_key,
            } => Self::S3 {
                access_key_id: access_key_id.clone(),
                secret_access_key: secret_access_key.expose().to_owned(),
            },
            Credential::AzureSas(sas) => Self::Azure {
                sas: sas.expose().to_owned(),
            },
        }
    }
}

impl From<CredentialForm> for Credential {
    fn from(form: CredentialForm) -> Self {
        match form {
            CredentialForm::Gcs {
                service_account_key,
            } => Self::GcsServiceAccountKey(Secret::new(service_account_key)),
            CredentialForm::S3 {
                access_key_id,
                secret_access_key,
            } => Self::S3AccessKey {
                access_key_id,
                secret_access_key: Secret::new(secret_access_key),
            },
            CredentialForm::Azure { sas } => Self::AzureSas(Secret::new(sas)),
        }
    }
}

/// Compressed so that a Google service account key fits the 2560-byte limit
/// of the Windows Credential Manager.
pub(super) fn pack<T: Serialize>(value: &T) -> Vec<u8> {
    let json = serde_json::to_vec(value).expect("wire types serialize infallibly");
    miniz_oxide::deflate::compress_to_vec(&json, 9)
}

/// Whether `value` names a kind of storage this version does not know, as a code made by a newer
/// version of Register may.
pub(crate) fn names_unknown_provider(value: &serde_json::Value, known: &[&str]) -> bool {
    (value.get("provider").and_then(serde_json::Value::as_str))
        .is_some_and(|provider| !known.contains(&provider))
}

/// Packed data can come from a crafted invite code, so the unpacked size is
/// capped. Errors carry no detail: a JSON error message can quote the secret.
pub(super) fn unpack<T: DeserializeOwned>(packed: &[u8]) -> Option<T> {
    const MAX_UNPACKED: usize = 64 * 1024;
    let json = miniz_oxide::inflate::decompress_to_vec_with_limit(packed, MAX_UNPACKED).ok()?;
    serde_json::from_slice(&json).ok()
}
