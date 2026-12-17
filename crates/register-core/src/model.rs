//! Wire types shared by every module. Their JSON form is the remote format
//! described in `docs/architecture.md`; changing it needs a `FORMAT_VERSION` bump.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use ulid::Ulid;
use unicode_normalization::UnicodeNormalization;

use crate::timestamp::Timestamp;

pub const FORMAT_VERSION: u32 = 1;

/// BLAKE3 hash of a file's content, hex-encoded on the wire.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ContentHash([u8; 32]);

impl ContentHash {
    pub fn of(bytes: &[u8]) -> Self {
        blake3::hash(bytes).into()
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl From<blake3::Hash> for ContentHash {
    fn from(hash: blake3::Hash) -> Self {
        Self(*hash.as_bytes())
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&blake3::Hash::from_bytes(self.0).to_hex())
    }
}

impl fmt::Debug for ContentHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl FromStr for ContentHash {
    type Err = InvalidHash;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        blake3::Hash::from_hex(s)
            .map(Into::into)
            .map_err(|_| InvalidHash)
    }
}

impl TryFrom<String> for ContentHash {
    type Error = InvalidHash;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        s.parse()
    }
}

impl From<ContentHash> for String {
    fn from(hash: ContentHash) -> Self {
        hash.to_string()
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("not a 64-character hex content hash")]
pub struct InvalidHash;

/// Path of a file inside a project: `/`-separated, NFC-normalized, and valid on
/// macOS, Windows and Linux alike.
///
/// Manifests come from other people's machines, so this type is the guard
/// against path traversal: a `RelPath` can always be joined onto a project root
/// without escaping it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelPath(String);

const WINDOWS_RESERVED_CHARS: [char; 8] = ['<', '>', ':', '"', '\\', '|', '?', '*'];
const WINDOWS_RESERVED_NAMES: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

impl RelPath {
    pub fn new(path: &str) -> Result<Self, InvalidPath> {
        let normalized: String = path.nfc().collect();
        if normalized.is_empty() {
            return Err(InvalidPath::Empty);
        }
        for component in normalized.split('/') {
            validate_component(component)?;
        }
        Ok(Self(normalized))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn components(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    pub fn to_native(&self, root: &Path) -> PathBuf {
        self.components()
            .fold(root.to_path_buf(), |path, c| path.join(c))
    }
}

fn validate_component(component: &str) -> Result<(), InvalidPath> {
    let invalid = |reason| InvalidPath::Component {
        component: component.to_owned(),
        reason,
    };
    if component.is_empty() {
        return Err(invalid("is empty"));
    }
    if component == "." || component == ".." {
        return Err(invalid("is a relative reference"));
    }
    if component
        .chars()
        .any(|c| c.is_control() || WINDOWS_RESERVED_CHARS.contains(&c))
    {
        return Err(invalid(
            "contains a character that is not allowed on Windows",
        ));
    }
    if component.ends_with(['.', ' ']) {
        return Err(invalid("ends with a dot or space"));
    }
    let stem = component.split('.').next().unwrap_or(component);
    if WINDOWS_RESERVED_NAMES
        .iter()
        .any(|reserved| stem.eq_ignore_ascii_case(reserved))
    {
        return Err(invalid("is a reserved name on Windows"));
    }
    Ok(())
}

impl TryFrom<String> for RelPath {
    type Error = InvalidPath;

    fn try_from(path: String) -> Result<Self, Self::Error> {
        Self::new(&path)
    }
}

impl From<RelPath> for String {
    fn from(path: RelPath) -> Self {
        path.0
    }
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum InvalidPath {
    #[error("path is empty")]
    Empty,
    #[error("path component {component:?} {reason}")]
    Component {
        component: String,
        reason: &'static str,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RegisterId(pub Ulid);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectId(pub Ulid);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct MemberId(pub Ulid);

/// One register folder on one computer, made up there. Tells a person's computers apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(pub Ulid);

impl fmt::Display for RegisterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for ProjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Display for MemberId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// `register.json`, written once by the owner.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRecord {
    pub format: u32,
    pub id: RegisterId,
    /// Refused when reading unless it is a name the app accepts: it reaches the config, the
    /// window and the terminal, and the storage it comes from may be somebody else's.
    #[serde(deserialize_with = "register_name")]
    pub name: String,
}

fn register_name<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let name = String::deserialize(deserializer)?;
    match crate::access::is_valid_name(&name) {
        true => Ok(name),
        false => Err(serde::de::Error::custom("the register's name is not valid")),
    }
}

/// Self-declared by each member's app; not proof of identity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub id: MemberId,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: RelPath,
    pub size: u64,
    pub hash: ContentHash,
}

/// One immutable snapshot of a project, stored at
/// `projects/<project>/v/<number, 8 digits>.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub format: u32,
    pub project: ProjectId,
    /// 1-based and gapless per project.
    pub number: u64,
    /// The project's folder name inside the register at this version.
    pub name: String,
    pub author: Author,
    /// The author's clock; display the object's server-side timestamp where available.
    pub created_at: Timestamp,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restored_from: Option<u64>,
    /// Marks the project as moved to the trash; `files` is empty. A later
    /// version without the flag brings the project back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
    /// On a version that moves the project to the trash: how long it stays there, as the
    /// register's setting was when it was moved. Absent means the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trash_retention: Option<TrashRetention>,
    /// The project is erased for good: no version may follow, and every app treats the project
    /// as not existing. Also `deleted`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub erased: bool,
    /// Sorted by path, no duplicates.
    pub files: Vec<FileEntry>,
}

/// How long a project stays in the trash before every member's app erases it for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrashRetention {
    Days(u32),
    /// Only the owner erases it, by hand.
    Never,
}

impl TrashRetention {
    pub const DEFAULT: Self = Self::Days(30);
    pub const MIN_DAYS: u32 = 1;
    pub const MAX_DAYS: u32 = 365;

    /// Other members' apps write the records this is read from, so what is read is brought
    /// into range rather than trusted.
    pub fn clamped(self) -> Self {
        match self {
            Self::Days(days) => Self::Days(days.clamp(Self::MIN_DAYS, Self::MAX_DAYS)),
            Self::Never => Self::Never,
        }
    }
}

impl Default for TrashRetention {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// `settings/<number>.json`, a numbered sequence the owner's app adds to; the latest readable
/// one is in effect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsRecord {
    pub format: u32,
    /// For projects moved to the trash from now on.
    pub trash_retention: TrashRetention,
}

/// A member's app announcing that the member has, or no longer has, unpublished changes in a
/// project. Stored at `activity/<ulid>.json`. It says nothing about which files changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityEvent {
    pub format: u32,
    pub project: ProjectId,
    pub member: Author,
    /// Absent in events of apps before devices were told apart; those apps ignore it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceId>,
    #[serde(flatten)]
    pub state: ActivityState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ActivityState {
    /// The member has had unpublished changes for `for_seconds` when the event was written.
    /// A duration rather than a time, so the member's clock does not have to be set right.
    Working { for_seconds: u64 },
    /// The member published or reverted their changes.
    Idle,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rel_path_rejects_paths_that_escape_or_are_not_portable() {
        for bad in [
            "",
            "/etc/passwd",
            "../outside",
            "a/../../b",
            "a//b",
            "a/./b",
            "a\\b",
            "C:/Windows",
            "what?.wav",
            "trailing./x",
            "trailing /x",
            "samples/nul.wav",
            "tab\there",
        ] {
            assert!(RelPath::new(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn rel_path_normalizes_to_nfc_and_joins_under_root() {
        let decomposed = "Samples/u\u{308}ber.wav";
        let path = RelPath::new(decomposed).unwrap();
        assert_eq!(path.as_str(), "Samples/\u{fc}ber.wav");
        assert_eq!(
            path.to_native(Path::new("root")),
            Path::new("root").join("Samples").join("\u{fc}ber.wav")
        );
    }

    #[test]
    fn version_wire_format_is_stable() {
        let json = r#"{
            "format": 1,
            "project": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
            "number": 2,
            "name": "My Song Project",
            "author": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
            "created_at": "2026-12-09T19:05:00Z",
            "message": "new bass line",
            "files": [{
                "path": "My Song.als",
                "size": 3,
                "hash": "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
            }]
        }"#;
        let version: Version = serde_json::from_str(json).unwrap();
        assert_eq!(version.files[0].hash, ContentHash::of(b"abc"));
        assert_eq!(version.restored_from, None);
        assert!(!version.deleted && !version.erased);
        assert_eq!(version.trash_retention, None);

        let written = serde_json::to_value(&version).unwrap();
        assert_eq!(written["created_at"], "2026-12-09T19:05:00Z");

        let reparsed: Version =
            serde_json::from_str(&serde_json::to_string(&version).unwrap()).unwrap();
        assert_eq!(reparsed, version);
    }

    #[test]
    fn trash_retention_wire_format_is_stable() {
        let days: TrashRetention = serde_json::from_str(r#"{"days": 400}"#).unwrap();
        assert_eq!(
            days.clamped(),
            TrashRetention::Days(TrashRetention::MAX_DAYS)
        );
        let never: TrashRetention = serde_json::from_str(r#""never""#).unwrap();
        assert_eq!(never, TrashRetention::Never);
        assert_eq!(
            serde_json::to_string(&TrashRetention::DEFAULT).unwrap(),
            r#"{"days":30}"#
        );
    }

    #[test]
    fn apps_that_do_not_know_devices_read_events_that_name_one() {
        /// An activity event as apps before devices read it.
        #[derive(Deserialize)]
        struct Older {
            member: Author,
            #[serde(flatten)]
            state: ActivityState,
        }
        let member = Author {
            id: MemberId(Ulid::new()),
            name: "Alex".into(),
        };
        for state in [
            ActivityState::Working { for_seconds: 90 },
            ActivityState::Idle,
        ] {
            let event = ActivityEvent {
                format: FORMAT_VERSION,
                project: ProjectId(Ulid::new()),
                member: member.clone(),
                device: Some(DeviceId(Ulid::new())),
                state,
            };
            let written = serde_json::to_string(&event).unwrap();

            let older: Older = serde_json::from_str(&written).unwrap();

            assert!(written.contains("device"));
            assert_eq!((older.member, older.state), (member.clone(), state));
        }
    }

    #[test]
    fn activity_event_wire_format_is_stable() {
        let json = r#"{
            "format": 1,
            "project": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
            "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
            "state": "working",
            "for_seconds": 90
        }"#;
        let event: ActivityEvent = serde_json::from_str(json).unwrap();
        assert_eq!(event.state, ActivityState::Working { for_seconds: 90 });

        let idle = ActivityEvent {
            state: ActivityState::Idle,
            ..event
        };
        let written = serde_json::to_value(&idle).unwrap();
        assert_eq!(written["state"], "idle");
        assert_eq!(
            serde_json::from_value::<ActivityEvent>(written).unwrap(),
            idle
        );
    }

    #[test]
    fn manifest_with_traversal_path_fails_to_parse() {
        let entry = r#"{"path": "../../evil", "size": 0, "hash": "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"}"#;
        assert!(serde_json::from_str::<FileEntry>(entry).is_err());
    }
}
