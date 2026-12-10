use data_encoding::BASE32_NOPAD;
use serde::Deserialize;

use crate::access::is_google_issued_key;
use crate::store::{Bucket, Credential, RemoteLocation, Secret};

const PREFIX: &str = "register-setup";
const INVITE_PREFIX: &str = "register";
const VERSION: u32 = 1;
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
        match version.parse::<u32>() {
            Ok(VERSION) => {}
            Ok(newer) if newer > VERSION => return Err(SetupCodeError::NewerVersion),
            _ => return Err(SetupCodeError::NotASetupCode),
        }
        let packed = BASE32_NOPAD
            .decode(data.to_ascii_uppercase().as_bytes())
            .map_err(|_| SetupCodeError::Damaged)?;
        let json = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, MAX_UNPACKED)
            .map_err(|_| SetupCodeError::Damaged)?;
        // No detail from the JSON error: its message can quote the key.
        let payload: Payload =
            serde_json::from_slice(&json).map_err(|_| SetupCodeError::Damaged)?;
        payload.validate()
    }
}

fn is_invite(compact: &str) -> bool {
    compact
        .strip_prefix(INVITE_PREFIX)
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

impl Payload {
    /// Anyone can craft a code, so it gets the checks an invite code gets.
    fn validate(self) -> Result<OwnerSetup, SetupCodeError> {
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
                })
            }
            Self::Gcs { .. } => Err(SetupCodeError::Damaged),
        }
    }
}

pub(super) fn is_bucket_name(name: &str) -> bool {
    (3..=63).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}
