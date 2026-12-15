use data_encoding::BASE32_NOPAD;
use serde::Deserialize;

use crate::access::{is_google_issued_key, is_host_label, names_unknown_provider};
use crate::store::{Bucket, Credential, RemoteLocation, Secret};

const PREFIX: &str = "register-setup";
const INVITE_PREFIX: &str = "register";
/// The newest format this version reads. Google's codes stay at 1, which every release reads;
/// codes for Amazon start at 2, so that releases that cannot read them say they come from a newer
/// version instead of calling them damaged.
const VERSION: u32 = 2;
const FIRST_AMAZON_VERSION: u32 = 2;
const MAX_TEXT_LEN: usize = 64 * 1024;
const MAX_UNPACKED: usize = 64 * 1024;
const ZERO_WIDTH: [char; 4] = ['\u{200b}', '\u{200c}', '\u{200d}', '\u{feff}'];

/// What a setup script hands to the owner's app: the new bucket and the admin
/// credential that manages it.
///
/// The code is `register-setup1-` followed by base32 of zlib-compressed JSON;
/// zlib's checksum catches copy mistakes. Letter case and line breaks are
/// ignored. Like an invite code, it grants access to whoever holds it.
#[derive(Clone, Debug)]
pub struct OwnerSetup {
    pub location: RemoteLocation,
    pub credential: Credential,
    /// The owner device whose key a code for Amazon carries, when the code names it.
    pub device: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SetupCodeError {
    #[error("this is not a Register setup code")]
    NotASetupCode,
    #[error("this is an invite code; use it to join a register instead")]
    InviteCode,
    #[error("this setup code was made by a newer version of Register")]
    NewerVersion,
    #[error("the setup code is incomplete or was changed; copy the whole code again")]
    Damaged,
}

/// Deliberately not `Debug`: it holds the key.
#[derive(Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case", deny_unknown_fields)]
enum Payload {
    Gcs {
        bucket: String,
        service_account_key: String,
    },
    /// Amazon S3, with the key of one of the owner's devices. No endpoint: the code is for
    /// Amazon's own service only.
    S3 {
        bucket: String,
        region: String,
        access_key_id: String,
        secret_access_key: String,
        #[serde(default)]
        device: Option<String>,
    },
}

impl OwnerSetup {
    pub fn parse(text: &str) -> Result<Self, SetupCodeError> {
        if text.len() > MAX_TEXT_LEN {
            return Err(SetupCodeError::Damaged);
        }
        let compact: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && !ZERO_WIDTH.contains(c))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let Some((version, data)) = compact
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once('-'))
        else {
            return Err(if is_invite(&compact) {
                SetupCodeError::InviteCode
            } else {
                SetupCodeError::NotASetupCode
            });
        };
        let version = match version.parse::<u32>() {
            Ok(newer) if newer > VERSION => return Err(SetupCodeError::NewerVersion),
            Ok(version @ 1..) => version,
            _ => return Err(SetupCodeError::NotASetupCode),
        };
        let packed = BASE32_NOPAD
            .decode(data.to_ascii_uppercase().as_bytes())
            .map_err(|_| SetupCodeError::Damaged)?;
        let json = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, MAX_UNPACKED)
            .map_err(|_| SetupCodeError::Damaged)?;
        let json: serde_json::Value =
            serde_json::from_slice(&json).map_err(|_| SetupCodeError::Damaged)?;
        // No detail from the JSON error: its message can quote the key.
        let payload: Payload = serde_json::from_value(json.clone()).map_err(|_| {
            if names_unknown_provider(&json, &["gcs", "s3"]) {
                SetupCodeError::NewerVersion
            } else {
                SetupCodeError::Damaged
            }
        })?;
        payload.validate(version)
    }
}

fn is_invite(compact: &str) -> bool {
    compact
        .strip_prefix(INVITE_PREFIX)
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

impl Payload {
    /// Anyone can craft a code, so it gets the checks an invite code gets.
    fn validate(self, version: u32) -> Result<OwnerSetup, SetupCodeError> {
        match self {
            Self::Gcs {
                bucket,
                service_account_key,
            } if is_bucket_name(&bucket) && is_google_issued_key(&service_account_key) => {
                Ok(OwnerSetup {
                    location: RemoteLocation {
                        bucket: Bucket::Gcs { bucket },
                        prefix: String::new(),
                    },
                    credential: Credential::GcsServiceAccountKey(Secret::new(service_account_key)),
                    device: None,
                })
            }
            Self::S3 {
                bucket,
                region,
                access_key_id,
                secret_access_key,
                device,
            } if version >= FIRST_AMAZON_VERSION
                && is_s3_bucket_name(&bucket)
                && is_host_label(&region)
                && is_access_key_id(&access_key_id)
                && is_secret_access_key(&secret_access_key)
                && device.as_deref().is_none_or(is_device_id) =>
            {
                Ok(OwnerSetup {
                    location: RemoteLocation {
                        bucket: Bucket::S3 {
                            bucket,
                            region: Some(region),
                            endpoint: None,
                        },
                        prefix: String::new(),
                    },
                    credential: Credential::S3AccessKey {
                        access_key_id,
                        secret_access_key: Secret::new(secret_access_key),
                    },
                    device,
                })
            }
            Self::Gcs { .. } | Self::S3 { .. } => Err(SetupCodeError::Damaged),
        }
    }
}

/// Without dots, so that the bucket's own host name is covered by Amazon's certificate.
fn is_s3_bucket_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.ends_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && (name.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A long-term key of an IAM user; a temporary key (`ASIA…`) would need a session token and
/// stop working within hours.
fn is_access_key_id(id: &str) -> bool {
    id.len() == 20
        && id.starts_with("AKIA")
        && (id.bytes()).all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// Part of an IAM user name, so it reaches the browser terminal's commands.
fn is_device_id(device: &str) -> bool {
    (1..=40).contains(&device.len())
        && (device.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_secret_access_key(secret: &str) -> bool {
    secret.len() == 40
        && (secret.bytes()).all(|b| b.is_ascii_alphanumeric() || b == b'/' || b == b'+')
}

pub(super) fn is_bucket_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
