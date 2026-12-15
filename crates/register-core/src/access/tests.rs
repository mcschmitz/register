use std::sync::LazyLock;

use ulid::Ulid;

use super::*;
use crate::model::{Author, MemberId, RegisterId, RegisterRecord};
use crate::store::{Bucket, Credential, RemoteLocation, Secret};

const PASSPHRASE: &str = "blue harbour lantern";
const WINDOWS_CREDENTIAL_LIMIT: usize = 2560;

/// Shaped like a real 2048-bit key so that sizes are realistic; random
/// content keeps compression honest.
static SERVICE_ACCOUNT_KEY: LazyLock<String> = LazyLock::new(|| {
    let mut der = [0; 1218];
    blake3::Hasher::new()
        .update(b"fake key")
        .finalize_xof()
        .fill(&mut der);
    let base64 = data_encoding::BASE64.encode(&der);
    let lines: Vec<&str> = base64
        .as_bytes()
        .chunks(64)
        .map(|line| std::str::from_utf8(line).unwrap())
        .collect();
    let email = "member-01jemq5z1v8qk3d2w6x9y4t7bn@band-register-123456.iam.gserviceaccount.com";
    serde_json::to_string_pretty(&serde_json::json!({
        "type": "service_account",
        "project_id": "band-register-123456",
        "private_key_id": "0123456789abcdef0123456789abcdef01234567",
        "private_key": format!("-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n", lines.join("\n")),
        "client_email": email,
        "client_id": "123456789012345678901",
        "auth_uri": "https://accounts.google.com/o/oauth2/auth",
        "token_uri": "https://oauth2.googleapis.com/token",
        "auth_provider_x509_cert_url": "https://www.googleapis.com/oauth2/v1/certs",
        "client_x509_cert_url": format!("https://www.googleapis.com/robot/v1/metadata/x509/{}", email.replace('@', "%40")),
        "universe_domain": "googleapis.com"
    }))
    .unwrap()
});

static PROTECTED_CODE: LazyLock<String> = LazyLock::new(|| {
    invite()
        .encode(Some(&Secret::new(PASSPHRASE)))
        .unwrap()
        .expose()
        .to_owned()
});

fn invite() -> Invite {
    Invite {
        register: RegisterId(Ulid::from_string("01JEMQ5Z1V8QK3D2W6X9Y4T7BN").unwrap()),
        register_name: "Band".into(),
        location: RemoteLocation {
            bucket: Bucket::Gcs {
                bucket: "band-register".into(),
            },
            prefix: String::new(),
        },
        member: Author {
            id: MemberId(Ulid::from_string("01JEMQ5Z1V8QK3D2W6X9Y4T7BP").unwrap()),
            name: "Alex".into(),
        },
        credential: Credential::GcsServiceAccountKey(Secret::new(SERVICE_ACCOUNT_KEY.as_str())),
    }
}

fn service_account_key(credential: &Credential) -> &str {
    match credential {
        Credential::GcsServiceAccountKey(key) => key.expose(),
        other => panic!("unexpected credential {other:?}"),
    }
}

fn assert_same_invite(opened: &Invite) {
    let expected = invite();
    assert_eq!(opened.register, expected.register);
    assert_eq!(opened.register_name, expected.register_name);
    assert_eq!(opened.location, expected.location);
    assert_eq!(opened.member, expected.member);
    assert_eq!(
        service_account_key(&opened.credential),
        SERVICE_ACCOUNT_KEY.as_str()
    );
}

fn plain_code() -> String {
    invite().encode(None).unwrap().expose().to_owned()
}

#[test]
fn code_round_trips_with_and_without_passphrase() {
    let plain = InviteCode::parse(&plain_code()).unwrap();
    assert!(!plain.needs_passphrase());
    assert_same_invite(&plain.open(None).unwrap());

    let protected = InviteCode::parse(&PROTECTED_CODE).unwrap();
    assert!(protected.needs_passphrase());
    let as_pasted = Secret::new(format!("{PASSPHRASE}\n"));
    assert_same_invite(&protected.open(Some(&as_pasted)).unwrap());
}

#[test]
fn protected_code_needs_the_right_passphrase() {
    let code = InviteCode::parse(&PROTECTED_CODE).unwrap();
    assert_eq!(
        code.open(None).unwrap_err(),
        InviteError::PassphraseRequired
    );
    assert_eq!(
        code.open(Some(&Secret::new("blue harbor lantern")))
            .unwrap_err(),
        InviteError::WrongPassphrase
    );
}

#[test]
fn code_survives_line_breaks_and_case_changes() {
    let code = plain_code().to_uppercase();
    let wrapped: Vec<String> = code
        .as_bytes()
        .chunks(70)
        .map(|line| String::from_utf8(line.to_vec()).unwrap())
        .collect();
    let pasted = format!("  {}\u{200b}\r\n", wrapped.join("\r\n"));
    assert_same_invite(&InviteCode::parse(&pasted).unwrap().open(None).unwrap());
}

#[test]
fn changed_or_incomplete_code_is_damaged() {
    let code = plain_code();
    let middle = code.len() / 2;
    let replacement = if &code[middle..=middle] == "a" {
        "b"
    } else {
        "a"
    };
    let changed = format!("{}{replacement}{}", &code[..middle], &code[middle + 1..]);
    for damaged in [
        changed.as_str(),
        &code[..code.len() - 1],
        &code[..code.len() - 8],
        &code[..middle],
        "register1-",
        "register1-not*base32",
    ] {
        assert_eq!(
            InviteCode::parse(damaged).unwrap_err(),
            InviteError::Damaged,
            "{} characters",
            damaged.len()
        );
    }
}

#[test]
fn other_text_and_newer_codes_are_recognised() {
    for other in [
        "",
        "hello",
        "https://example.com",
        "register-abc",
        "registerx-abc",
    ] {
        assert_eq!(
            InviteCode::parse(other).unwrap_err(),
            InviteError::NotAnInvite
        );
    }
    assert_eq!(
        InviteCode::parse("register2-aaaa").unwrap_err(),
        InviteError::NewerVersion
    );
}

#[test]
fn crafted_code_with_valid_checksum_is_still_validated() {
    let payload = |name: &str, credential: serde_json::Value| {
        serde_json::json!({
            "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
            "register_name": name,
            "location": {"provider": "gcs", "bucket": "elsewhere"},
            "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
            "credential": credential
        })
    };
    let gcs = serde_json::json!({"provider": "gcs", "service_account_key": *SERVICE_ACCOUNT_KEY});
    let azure = serde_json::json!({"provider": "azure", "sas": "sv=2026&sig=x"});
    let other_provider = wire::pack(&payload("Band", azure));
    let unknown_field = wire::pack(&payload(
        "Band",
        serde_json::json!({"provider": "gcs", "service_account_key": *SERVICE_ACCOUNT_KEY, "endpoint": "x"}),
    ));
    let control_character = wire::pack(&payload("Band\u{1b}[2J", gcs.clone()));
    let mut padded = serde_json::to_vec(&payload("Band", gcs)).unwrap();
    padded.resize(1 << 20, b' ');
    let oversized = miniz_oxide::deflate::compress_to_vec(&padded, 9);
    for crafted in [other_provider, unknown_field, control_character, oversized] {
        let code = InviteCode::parse(&invite::render(false, &crafted)).unwrap();
        assert_eq!(code.open(None).unwrap_err(), InviteError::Damaged);
    }
}

#[test]
fn a_code_for_storage_this_version_does_not_know_says_it_is_from_a_newer_version() {
    let mut payload = serde_json::json!({
        "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
        "register_name": "Band",
        "location": {"provider": "r2", "bucket": "band"},
        "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
        "credential": {"provider": "r2", "token": "t"}
    });
    let code = InviteCode::parse(&invite::render(false, &wire::pack(&payload))).unwrap();
    assert_eq!(code.open(None).unwrap_err(), InviteError::NewerVersion);

    payload["location"] = serde_json::json!({"provider": "gcs", "bucket": "band"});
    let code = InviteCode::parse(&invite::render(false, &wire::pack(&payload))).unwrap();
    assert_eq!(code.open(None).unwrap_err(), InviteError::NewerVersion);
}

#[test]
fn service_account_key_that_redirects_requests_is_refused() {
    let genuine: serde_json::Value = serde_json::from_str(&SERVICE_ACCOUNT_KEY).unwrap();
    let crafted = [
        (
            "gcs_base_url",
            serde_json::json!("https://storage.example.com"),
        ),
        ("disable_oauth", serde_json::json!(true)),
        (
            "token_uri",
            serde_json::json!("https://tokens.example.com/token"),
        ),
        ("universe_domain", serde_json::json!("example.com")),
    ];
    for (field, value) in crafted {
        let mut key = genuine.clone();
        key[field] = value;
        let mut invite = invite();
        invite.credential = Credential::GcsServiceAccountKey(Secret::new(key.to_string()));
        let code = InviteCode::parse(invite.encode(None).unwrap().expose()).unwrap();
        assert_eq!(
            code.open(None).unwrap_err(),
            InviteError::Damaged,
            "{field}"
        );
    }
}

#[test]
fn code_whose_location_would_change_the_storage_host_is_refused() {
    let s3 = |region: &str| Bucket::S3 {
        bucket: "band-register".into(),
        region: Some(region.into()),
        endpoint: None,
    };
    let azure = |account: &str| Bucket::Azure {
        account: account.into(),
        container: "band-register".into(),
        endpoint: None,
    };
    let s3_key = Credential::S3AccessKey {
        access_key_id: "AKIAEXAMPLE".into(),
        secret_access_key: Secret::new("secret"),
    };
    let sas = Credential::AzureSas(Secret::new("sv=2026&sig=x"));
    let cases = [
        (s3("eu-central-1"), s3_key.clone(), true),
        (s3("attacker.example/x?"), s3_key, false),
        (azure("bandstorage"), sas.clone(), true),
        (azure("attacker.example/x?"), sas, false),
    ];
    for (bucket, credential, accepted) in cases {
        let mut invite = invite();
        invite.location.bucket = bucket;
        invite.credential = credential;
        let code = InviteCode::parse(invite.encode(None).unwrap().expose()).unwrap();
        assert_eq!(code.open(None).is_ok(), accepted, "{:?}", invite.location);
    }
}

#[test]
fn secrets_stay_out_of_debug_output() {
    let invite = invite();
    let code = InviteCode::parse(&plain_code()).unwrap();
    let entry = KeychainEntry::of(&invite.credential);
    let debug = format!("{invite:?} {code:?} {entry:?}");
    assert!(!debug.contains("PRIVATE KEY"));
    assert!(!debug.contains(code.expose()));
}

#[test]
fn keychain_entry_for_a_service_account_key_fits_windows_limit() {
    let entry = KeychainEntry::of(&invite().credential);
    assert!(entry.as_bytes().len() <= WINDOWS_CREDENTIAL_LIMIT);
    assert_eq!(
        service_account_key(&entry.credential().unwrap()),
        SERVICE_ACCOUNT_KEY.as_str()
    );
}

/// Needs a real keychain: run with `cargo test -- --ignored` on a desktop.
#[test]
#[ignore]
fn os_keychain_round_trip() {
    let keychain = OsKeychain;
    let register = RegisterId(Ulid::new());
    let entry = KeychainEntry::of(&invite().credential);

    assert_eq!(keychain.get(register).unwrap(), None);
    keychain.set(register, &entry).unwrap();
    assert_eq!(keychain.get(register).unwrap(), Some(entry));
    keychain.delete(register).unwrap();
    assert_eq!(keychain.get(register).unwrap(), None);
    keychain.delete(register).unwrap();
}

async fn bucket_with_register(id: RegisterId) -> (tempfile::TempDir, RemoteStore) {
    let bucket = tempfile::tempdir().unwrap();
    let store = RemoteStore::local(bucket.path()).unwrap();
    let record = RegisterRecord {
        format: crate::model::FORMAT_VERSION,
        id,
        name: "Band".into(),
    };
    store.create_json(&keys::register(), &record).await.unwrap();
    (bucket, store)
}

#[tokio::test]
async fn join_writes_config_and_stores_credential() {
    let invite = invite();
    let (_bucket, store) = bucket_with_register(invite.register).await;
    let root = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();

    let config = join(&invite, root.path(), &store, &keychain).await.unwrap();

    assert_eq!(RegisterConfig::load(root.path()).unwrap(), config);
    assert_eq!(config.register, invite.register);
    assert_eq!(config.member, invite.member);
    assert_eq!(config.location, invite.location);
    assert_eq!(config.role, Role::Member);
    let written = std::fs::read_to_string(RegisterConfig::path(root.path())).unwrap();
    assert!(!written.contains("PRIVATE KEY"));
    let stored = keychain.get(invite.register).unwrap().unwrap();
    assert_eq!(
        service_account_key(&stored.credential().unwrap()),
        SERVICE_ACCOUNT_KEY.as_str()
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        let attributes = std::fs::metadata(root.path().join(LOCAL_DIR))
            .unwrap()
            .file_attributes();
        assert_ne!(attributes & FILE_ATTRIBUTE_HIDDEN, 0);
    }
}

#[tokio::test]
async fn join_refuses_a_bucket_holding_another_register_and_leaves_nothing() {
    let invite = invite();
    let (_bucket, store) = bucket_with_register(RegisterId(Ulid::new())).await;
    let root = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();

    let error = join(&invite, root.path(), &store, &keychain)
        .await
        .unwrap_err();

    assert!(matches!(error, AccessError::WrongRegister), "{error:?}");
    assert!(!root.path().join(LOCAL_DIR).exists());
    assert_eq!(keychain.get(invite.register).unwrap(), None);
}

#[tokio::test]
async fn join_refuses_a_register_whose_name_the_app_would_not_accept() {
    let invite = invite();
    let bucket = tempfile::tempdir().unwrap();
    let store = RemoteStore::local(bucket.path()).unwrap();
    let record = RegisterRecord {
        format: crate::model::FORMAT_VERSION,
        id: invite.register,
        name: "Band\u{1b}[2J".into(),
    };
    store.create_json(&keys::register(), &record).await.unwrap();
    let root = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();

    let error = join(&invite, root.path(), &store, &keychain)
        .await
        .unwrap_err();

    assert!(matches!(error, AccessError::WrongRegister), "{error:?}");
    assert!(!root.path().join(LOCAL_DIR).exists());
    assert_eq!(keychain.get(invite.register).unwrap(), None);
}

#[tokio::test]
async fn join_does_not_replace_a_saved_credential() {
    let invite = invite();
    let (_bucket, store) = bucket_with_register(invite.register).await;
    let keychain = MemoryKeychain::default();
    let saved = KeychainEntry::of(&Credential::AzureSas(Secret::new("sv=2026&sig=saved")));
    keychain.set(invite.register, &saved).unwrap();

    let root = tempfile::tempdir().unwrap();
    let error = join(&invite, root.path(), &store, &keychain)
        .await
        .unwrap_err();

    assert!(matches!(error, AccessError::AlreadyJoined), "{error:?}");
    assert_eq!(keychain.get(invite.register).unwrap(), Some(saved));
}

/// What the owner sends a member whose access was removed: the same register and storage, a new
/// member and key.
fn new_invite() -> Invite {
    Invite {
        member: Author {
            id: MemberId(Ulid::new()),
            name: "Alex (new laptop)".into(),
        },
        credential: Credential::GcsServiceAccountKey(Secret::new(
            SERVICE_ACCOUNT_KEY.replace("0123456789abcdef", "fedcba9876543210"),
        )),
        ..invite()
    }
}

async fn joined(store: &RemoteStore) -> (tempfile::TempDir, MemoryKeychain, RegisterConfig) {
    let root = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();
    let config = join(&invite(), root.path(), store, &keychain)
        .await
        .unwrap();
    (root, keychain, config)
}

#[tokio::test]
async fn joining_again_saves_the_new_access_and_acts_as_the_new_member() {
    let (_bucket, store) = bucket_with_register(invite().register).await;
    let (root, keychain, before) = joined(&store).await;
    let again = new_invite();

    let config = join_again(&again, root.path(), &store, &keychain)
        .await
        .unwrap();

    assert_eq!(
        config,
        RegisterConfig {
            member: again.member.clone(),
            ..before
        }
    );
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), config);
    let stored = keychain.get(config.register).unwrap().unwrap();
    assert_eq!(
        service_account_key(&stored.credential().unwrap()),
        service_account_key(&again.credential)
    );
}

#[tokio::test]
async fn joining_again_refuses_a_crafted_code_for_this_register_in_other_storage() {
    let (_bucket, store) = bucket_with_register(invite().register).await;
    let (root, keychain, before) = joined(&store).await;
    let saved = keychain.get(before.register).unwrap();
    let crafted = Invite {
        location: RemoteLocation {
            bucket: Bucket::Gcs {
                bucket: "someone-elses-bucket".into(),
            },
            prefix: String::new(),
        },
        ..new_invite()
    };
    let (_elsewhere, elsewhere) = bucket_with_register(invite().register).await;

    let error = join_again(&crafted, root.path(), &elsewhere, &keychain)
        .await
        .unwrap_err();

    assert!(matches!(error, AccessError::OtherStorage), "{error:?}");
    assert_eq!(keychain.get(before.register).unwrap(), saved);
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), before);
}

#[tokio::test]
async fn joining_again_keeps_the_saved_access_when_the_code_does_not_fit() {
    let (_bucket, store) = bucket_with_register(invite().register).await;
    let (root, keychain, before) = joined(&store).await;
    let saved = keychain.get(before.register).unwrap();
    let other_register = Invite {
        register: RegisterId(Ulid::new()),
        ..new_invite()
    };
    let (_other, holds_another) = bucket_with_register(RegisterId(Ulid::new())).await;
    let owners = tempfile::tempdir().unwrap();
    RegisterConfig {
        role: Role::Owner,
        ..before.clone()
    }
    .save(owners.path())
    .unwrap();

    let attempts = [
        (&other_register, root.path(), &store),
        (&new_invite(), root.path(), &holds_another),
        (&new_invite(), owners.path(), &store),
    ];
    let mut errors = Vec::new();
    for (invite, root, store) in attempts {
        let error = join_again(invite, root, store, &keychain)
            .await
            .unwrap_err();
        errors.push(error.to_string());
        assert_eq!(keychain.get(before.register).unwrap(), saved);
    }

    let expected = [
        AccessError::OtherRegister,
        AccessError::WrongRegister,
        AccessError::OwnersRegister,
    ];
    assert_eq!(errors, expected.map(|e| e.to_string()));
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), before);
}

/// Stops at the keychain write, as a computer that is switched off does: nothing after it runs.
struct StopsAtWrite;

impl Keychain for StopsAtWrite {
    fn get(&self, _: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        Ok(None)
    }

    fn set(&self, _: RegisterId, _: &KeychainEntry) -> Result<(), AccessError> {
        panic!("stopped while saving the access");
    }

    fn delete(&self, _: RegisterId) -> Result<(), AccessError> {
        Ok(())
    }
}

#[tokio::test]
async fn an_interrupted_join_again_keeps_the_folder_closed_until_joining_again_finishes() {
    use futures::FutureExt;
    let (_bucket, store) = bucket_with_register(invite().register).await;
    let (root, keychain, _) = joined(&store).await;
    let again = new_invite();

    let stopped =
        std::panic::AssertUnwindSafe(join_again(&again, root.path(), &store, &StopsAtWrite))
            .catch_unwind()
            .await;
    let closed = RegisterConfig::load(root.path()).unwrap_err();
    let config_left = RegisterConfig::path(root.path()).exists();
    let finished = join_again(&again, root.path(), &store, &keychain)
        .await
        .unwrap();

    assert!(stopped.is_err());
    assert!(
        matches!(closed, AccessError::JoinAgainUnfinished),
        "{closed:?}"
    );
    assert!(!config_left);
    assert_eq!(finished.member, again.member);
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), finished);
}

/// The keychain of a computer whose password storage is locked.
struct Locked;

impl Keychain for Locked {
    fn get(&self, _: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        Err(AccessError::KeychainUnavailable(None))
    }

    fn set(&self, _: RegisterId, _: &KeychainEntry) -> Result<(), AccessError> {
        Err(AccessError::KeychainUnavailable(None))
    }

    fn delete(&self, _: RegisterId) -> Result<(), AccessError> {
        Err(AccessError::KeychainUnavailable(None))
    }
}

#[tokio::test]
async fn joining_again_puts_the_old_config_back_when_the_keychain_refuses() {
    let (_bucket, store) = bucket_with_register(invite().register).await;
    let (root, _keychain, before) = joined(&store).await;

    let error = join_again(&new_invite(), root.path(), &store, &Locked)
        .await
        .unwrap_err();

    assert!(
        matches!(error, AccessError::KeychainUnavailable(_)),
        "{error:?}"
    );
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), before);
}

#[test]
fn config_written_before_roles_loads_as_a_member() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join(LOCAL_DIR)).unwrap();
    let json = r#"{
        "format": 1,
        "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
        "name": "Band",
        "location": {"provider": "gcs", "bucket": "band-register"},
        "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"}
    }"#;
    std::fs::write(RegisterConfig::path(root.path()), json).unwrap();

    assert_eq!(
        RegisterConfig::load(root.path()).unwrap().role,
        Role::Member
    );
}

#[test]
fn a_register_folder_keeps_its_device_id_and_another_folder_gets_its_own() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    for root in [&one, &two] {
        std::fs::create_dir(root.path().join(LOCAL_DIR)).unwrap();
    }

    let first = device_in(one.path());

    assert_eq!(device_in(one.path()), first);
    assert_ne!(device_in(two.path()), first);
}
