//! What Register 0.1.0 to 0.3.2 do with a config and a register record: their parsing code,
//! unchanged since the first of them. Do not update it with the current types.

use serde::Deserialize;
use ulid::Ulid;

const FORMAT_VERSION: u32 = 1;

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// "This register was set up with a newer version of Register. Update Register, then try
    /// again."
    NewerFormat,
    /// "Register’s settings in this folder can’t be read. Join the register again with an
    /// invite code, in a new folder."
    ConfigInvalid,
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "parsed as the releases do")]
struct RegisterConfig {
    format: u32,
    register: Ulid,
    name: String,
    location: RemoteLocation,
    member: Author,
    #[serde(default)]
    role: Role,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Role {
    Owner,
    #[default]
    Member,
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "parsed as the releases do")]
struct Author {
    id: Ulid,
    name: String,
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "parsed as the releases do")]
struct RemoteLocation {
    #[serde(flatten)]
    bucket: Bucket,
    #[serde(default)]
    prefix: String,
}

#[derive(Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case")]
#[expect(dead_code, reason = "parsed as the releases do")]
enum Bucket {
    Gcs {
        bucket: String,
    },
    S3 {
        bucket: String,
        #[serde(default)]
        region: Option<String>,
        #[serde(default)]
        endpoint: Option<String>,
    },
    Azure {
        account: String,
        container: String,
        #[serde(default)]
        endpoint: Option<String>,
    },
}

#[derive(Deserialize)]
#[expect(dead_code, reason = "parsed as the releases do")]
struct RegisterRecord {
    format: u32,
    id: Ulid,
    name: String,
}

/// `RegisterConfig::read`, which loads `config.json` and `pending.json`.
pub fn read_config(bytes: &[u8]) -> Result<(), Refused> {
    let config: RegisterConfig =
        serde_json::from_slice(bytes).map_err(|_| Refused::ConfigInvalid)?;
    match config.format > FORMAT_VERSION {
        true => Err(Refused::NewerFormat),
        false => Ok(()),
    }
}

/// The check of a `register.json` before joining.
pub fn read_record(bytes: &[u8]) -> Result<(), Refused> {
    let record: RegisterRecord =
        serde_json::from_slice(bytes).map_err(|_| Refused::ConfigInvalid)?;
    match record.format > FORMAT_VERSION {
        true => Err(Refused::NewerFormat),
        false => Ok(()),
    }
}
