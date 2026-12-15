use std::fmt;

use age::secrecy::SecretString;
use data_encoding::BASE32_NOPAD;
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use super::wire::{self, CredentialForm};
use crate::model::{Author, RegisterId};
use crate::store::{Bucket, Credential, RemoteLocation, Secret};

const PREFIX: &str = "register";
const VERSION: u32 = 1;
const PLAIN: u8 = 0;
const PROTECTED: u8 = 1;
const CHECKSUM_LEN: usize = 4;
const MAX_TEXT_LEN: usize = 128 * 1024;
const MAX_NAME_CHARS: usize = 200;
const ZERO_WIDTH: [char; 4] = ['\u{200b}', '\u{200c}', '\u{200d}', '\u{feff}'];

/// Everything a member needs to join a register.
#[derive(Clone, Debug)]
pub struct Invite {
    pub register: RegisterId,
    pub register_name: String,
    pub location: RemoteLocation,
    pub member: Author,
    pub credential: Credential,
}

/// An invite code in text form: `register1-` followed by base32 of a kind
/// byte, the packed invite (encrypted with `age` when protected) and a
/// 4-byte BLAKE3 checksum against copy mistakes.
///
/// Whoever holds a code that is not protected has the member's access.
#[derive(Clone)]
pub struct InviteCode {
    text: Secret,
    protected: bool,
    payload: Vec<u8>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InviteError {
    #[error("this is not a Register invite code")]
    NotAnInvite,
    #[error("this invite code was made by a newer version of Register")]
    NewerVersion,
    #[error("the invite code is incomplete or was changed; copy the whole code again")]
    Damaged,
    #[error("this invite code is protected by a passphrase")]
    PassphraseRequired,
    #[error("the passphrase does not match this invite code")]
    WrongPassphrase,
    #[error("the passphrase is empty")]
    EmptyPassphrase,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    register: RegisterId,
    register_name: String,
    location: RemoteLocation,
    member: Author,
    credential: CredentialForm,
}

impl Invite {
    /// With a passphrase the code is encrypted with `age`'s scrypt mode, which
    /// takes about a second.
    pub fn encode(&self, passphrase: Option<&Secret>) -> Result<InviteCode, InviteError> {
        let packed = wire::pack(&Payload {
            register: self.register,
            register_name: self.register_name.clone(),
            location: self.location.clone(),
            member: self.member.clone(),
            credential: CredentialForm::from(&self.credential),
        });
        let (protected, payload) = match passphrase {
            None => (false, packed),
            Some(passphrase) => {
                let recipient = age::scrypt::Recipient::new(normalize(passphrase)?);
                let encrypted =
                    age::encrypt(&recipient, &packed).expect("encrypting in memory cannot fail");
                (true, encrypted)
            }
        };
        Ok(InviteCode {
            text: Secret::new(render(protected, &payload)),
            protected,
            payload,
        })
    }
}

impl InviteCode {
    /// Accepts the code as chat apps and mail clients pass it on: in any
    /// letter case and broken across lines.
    pub fn parse(text: &str) -> Result<Self, InviteError> {
        if text.len() > MAX_TEXT_LEN {
            return Err(InviteError::Damaged);
        }
        let compact: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && !ZERO_WIDTH.contains(c))
            .map(|c| c.to_ascii_lowercase())
            .collect();
        let (version, data) = compact
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once('-'))
            .ok_or(InviteError::NotAnInvite)?;
        match version.parse::<u32>() {
            Ok(VERSION) => {}
            Ok(newer) if newer > VERSION => return Err(InviteError::NewerVersion),
            _ => return Err(InviteError::NotAnInvite),
        }
        let body = BASE32_NOPAD
            .decode(data.to_ascii_uppercase().as_bytes())
            .map_err(|_| InviteError::Damaged)?;
        let Some(split) = body.len().checked_sub(CHECKSUM_LEN).filter(|&n| n > 0) else {
            return Err(InviteError::Damaged);
        };
        let (content, sum) = body.split_at(split);
        if checksum(content) != sum {
            return Err(InviteError::Damaged);
        }
        let protected = match content[0] {
            PLAIN => false,
            PROTECTED => true,
            _ => return Err(InviteError::NewerVersion),
        };
        Ok(Self {
            text: Secret::new(format!("{PREFIX}{VERSION}-{data}")),
            protected,
            payload: content[1..].to_vec(),
        })
    }

    pub fn needs_passphrase(&self) -> bool {
        self.protected
    }

    /// The passphrase is ignored for a code that is not protected.
    pub fn open(&self, passphrase: Option<&Secret>) -> Result<Invite, InviteError> {
        let decrypted;
        let packed = if self.protected {
            let passphrase = passphrase.ok_or(InviteError::PassphraseRequired)?;
            let identity = age::scrypt::Identity::new(normalize(passphrase)?);
            decrypted = age::decrypt(&identity, &self.payload).map_err(|e| match e {
                age::DecryptError::DecryptionFailed
                | age::DecryptError::KeyDecryptionFailed
                | age::DecryptError::NoMatchingKeys => InviteError::WrongPassphrase,
                _ => InviteError::Damaged,
            })?;
            &decrypted
        } else {
            &self.payload
        };
        let json: serde_json::Value = wire::unpack(packed).ok_or(InviteError::Damaged)?;
        // No detail from the JSON error: its message can quote the key.
        let payload: Payload = serde_json::from_value(json.clone()).map_err(|_| {
            let known = ["gcs", "s3", "azure"];
            if wire::names_unknown_provider(&json["location"], &known)
                || wire::names_unknown_provider(&json["credential"], &known)
            {
                InviteError::NewerVersion
            } else {
                InviteError::Damaged
            }
        })?;
        payload.validate()
    }

    pub fn expose(&self) -> &str {
        self.text.expose()
    }
}

impl fmt::Debug for InviteCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("InviteCode(..)")
    }
}

impl Payload {
    /// The checksum only catches accidents; anyone can craft a code that
    /// passes it, so the content is checked as untrusted input.
    fn validate(self) -> Result<Invite, InviteError> {
        let names_valid = [&self.register_name, &self.member.name]
            .into_iter()
            .all(|name| is_valid_name(name));
        let credential_valid = match (&self.location.bucket, &self.credential) {
            (
                Bucket::Gcs { .. },
                CredentialForm::Gcs {
                    service_account_key,
                },
            ) => is_google_issued_key(service_account_key),
            (Bucket::S3 { .. }, CredentialForm::S3 { .. })
            | (Bucket::Azure { .. }, CredentialForm::Azure { .. }) => true,
            _ => false,
        };
        let host_valid = match &self.location.bucket {
            Bucket::S3 { region, .. } => region.as_deref().is_none_or(is_host_label),
            Bucket::Azure { account, .. } => is_host_label(account),
            Bucket::Gcs { .. } => true,
        };
        if !names_valid || !credential_valid || !host_valid {
            return Err(InviteError::Damaged);
        }
        Ok(Invite {
            register: self.register,
            register_name: self.register_name,
            location: self.location,
            member: self.member,
            credential: self.credential.into(),
        })
    }
}

/// The S3 region and the Azure account become part of the storage's host name, which the join
/// screen does not show for the providers' own services; anything but a plain label could
/// send every request to another host.
pub(crate) fn is_host_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && (label.bytes()).all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn is_valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= MAX_NAME_CHARS
        && !name.chars().any(char::is_control)
}

/// The fields of a key file as Google issues it. `object_store` also honours
/// `gcs_base_url` and `disable_oauth`, which would redirect storage requests
/// or switch authentication off, so any field not listed here is refused.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "most fields are listed only to be allowed")]
struct GoogleServiceAccountKey {
    #[serde(rename = "type")]
    kind: String,
    token_uri: String,
    universe_domain: Option<String>,
    private_key: IgnoredAny,
    private_key_id: IgnoredAny,
    client_email: IgnoredAny,
    project_id: Option<IgnoredAny>,
    client_id: Option<IgnoredAny>,
    auth_uri: Option<IgnoredAny>,
    auth_provider_x509_cert_url: Option<IgnoredAny>,
    client_x509_cert_url: Option<IgnoredAny>,
}

pub(crate) fn is_google_issued_key(key: &str) -> bool {
    const GOOGLE_TOKEN_URIS: [&str; 2] = [
        "https://oauth2.googleapis.com/token",
        "https://accounts.google.com/o/oauth2/token",
    ];
    let Ok(key) = serde_json::from_str::<GoogleServiceAccountKey>(key) else {
        return false;
    };
    key.kind == "service_account"
        && GOOGLE_TOKEN_URIS.contains(&key.token_uri.as_str())
        && key
            .universe_domain
            .is_none_or(|domain| domain == "googleapis.com")
}

/// The same passphrase typed on another system, or pasted with a trailing
/// line break, must still match.
fn normalize(passphrase: &Secret) -> Result<SecretString, InviteError> {
    let normalized: String = passphrase.expose().trim().nfc().collect();
    if normalized.is_empty() {
        return Err(InviteError::EmptyPassphrase);
    }
    Ok(SecretString::from(normalized))
}

fn checksum(content: &[u8]) -> [u8; CHECKSUM_LEN] {
    let hash = blake3::hash(content);
    let mut sum = [0; CHECKSUM_LEN];
    sum.copy_from_slice(&hash.as_bytes()[..CHECKSUM_LEN]);
    sum
}

pub(super) fn render(protected: bool, payload: &[u8]) -> String {
    let mut body = Vec::with_capacity(1 + payload.len() + CHECKSUM_LEN);
    body.push(if protected { PROTECTED } else { PLAIN });
    body.extend_from_slice(payload);
    body.extend_from_slice(&checksum(&body));
    format!(
        "{PREFIX}{VERSION}-{}",
        BASE32_NOPAD.encode(&body).to_ascii_lowercase()
    )
}
