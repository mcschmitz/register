use std::time::Duration;

use super::google::fake::{ADMIN, BUCKET, FakeGoogle, PROJECT, key_file};
use super::google::{GoogleProvisioner, Retry};
use super::*;
use crate::access::{InviteCode, MemoryKeychain};
use std::collections::HashMap;
use std::sync::Mutex;

/// Unlike [`MemoryKeychain`], shows whether it holds anything.
#[derive(Default)]
struct CountingKeychain(Mutex<HashMap<RegisterId, KeychainEntry>>);

impl Keychain for CountingKeychain {
    fn get(&self, register: RegisterId) -> Result<Option<KeychainEntry>, AccessError> {
        Ok(self.0.lock().unwrap().get(&register).cloned())
    }

    fn set(&self, register: RegisterId, entry: &KeychainEntry) -> Result<(), AccessError> {
        self.0.lock().unwrap().insert(register, entry.clone());
        Ok(())
    }

    fn delete(&self, register: RegisterId) -> Result<(), AccessError> {
        self.0.lock().unwrap().remove(&register);
        Ok(())
    }
}

/// Made by `setup/google/setup_code.py register-band-k3x9` from `key_file(ADMIN)`.
const SETUP_CODE: &str = "register-setup1-pdng3d3pjpbtaeehx7flrv3lvon77vsxfilbtqqqcfaqrfbuxfswpwveeruxddd5o7nvax5yte36d3q6t2556ak2m55zf2baa4stztfb5kcmmmeubyk7tabovg4jdck6p2xynkkh26j4beqlme5rgsun7mat2mai7mlbtzhmsrqdaz7dsixrjijedgixh42ekhhqhdwol7zoe4vrxs5l5on5lpyuusg4tzzbcswg65mdzlzxwpl3p5ohyn5tc6zjhzrzomnt4uniol4wyxtospzeljcu2oaeykdfh7pxjixbwmxx45d2pre3krgxtj5yvgye3vafvpizjhnd5dniluh2htfsz36cn2isu22vrw6ckp7slfsbshhb7absjmeg3m";

fn google() -> GoogleProvisioner<FakeGoogle> {
    google_with(FakeGoogle::default())
}

fn google_with(fake: FakeGoogle) -> GoogleProvisioner<FakeGoogle> {
    let retry = Retry {
        attempts: 1,
        first_delay: Duration::ZERO,
    };
    GoogleProvisioner::new(fake, PROJECT.into(), BUCKET.into(), retry)
}

fn admin_key(credential: &Credential) -> &str {
    match credential {
        Credential::GcsServiceAccountKey(key) => key.expose(),
        other => panic!("unexpected credential {other:?}"),
    }
}

#[test]
fn code_from_the_setup_script_opens_despite_line_breaks_and_case() {
    let (head, tail) = SETUP_CODE.split_at(80);
    let pasted = format!("  {}\n{}\n", head.to_ascii_uppercase(), tail);

    let setup = OwnerSetup::parse(&pasted).unwrap();

    assert_eq!(
        setup.location.bucket,
        Bucket::Gcs {
            bucket: BUCKET.into()
        }
    );
    let parsed: serde_json::Value = serde_json::from_str(admin_key(&setup.credential)).unwrap();
    let expected: serde_json::Value = serde_json::from_str(&key_file(ADMIN)).unwrap();
    assert_eq!(parsed, expected);
}

#[test]
fn damaged_or_other_codes_are_recognised() {
    let mut damaged = SETUP_CODE.to_owned();
    let last = damaged.pop().unwrap();
    damaged.push(if last == 'a' { 'b' } else { 'a' });
    assert_eq!(
        OwnerSetup::parse(&damaged).unwrap_err(),
        SetupCodeError::Damaged
    );
    assert_eq!(
        OwnerSetup::parse(&SETUP_CODE[..SETUP_CODE.len() - 10]).unwrap_err(),
        SetupCodeError::Damaged
    );
    assert_eq!(
        OwnerSetup::parse("register1-aaaa").unwrap_err(),
        SetupCodeError::InviteCode
    );
    assert_eq!(
        OwnerSetup::parse(&SETUP_CODE.replace("setup1-", "setup2-")).unwrap_err(),
        SetupCodeError::NewerVersion
    );
    assert_eq!(
        OwnerSetup::parse("hello").unwrap_err(),
        SetupCodeError::NotASetupCode
    );
}

#[test]
fn setup_code_stays_out_of_debug_output() {
    let setup = OwnerSetup::parse(SETUP_CODE).unwrap();
    assert!(!format!("{setup:?}").contains("PRIVATE KEY"));
}

fn setup() -> OwnerSetup {
    OwnerSetup::parse(SETUP_CODE).unwrap()
}

#[tokio::test]
async fn create_register_writes_record_config_and_admin_credential() {
    let root = tempfile::tempdir().unwrap();
    let store = RemoteStore::in_memory();
    let keychain = MemoryKeychain::default();

    let config = create_register(
        &setup(),
        " Band ",
        "Kim",
        root.path(),
        &google(),
        &store,
        &keychain,
    )
    .await
    .unwrap();

    let record: RegisterRecord = store.read_json(&keys::register()).await.unwrap();
    assert_eq!(
        record,
        RegisterRecord {
            format: FORMAT_VERSION,
            id: config.register,
            name: "Band".into(),
            trash_days: None,
        }
    );
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), config);
    assert_eq!(config.location, setup().location);
    assert_eq!(config.member.name, "Kim");
    assert_eq!(config.role, Role::Owner);
    let saved = keychain.get(config.register).unwrap().unwrap();
    assert_eq!(
        admin_key(&saved.credential().unwrap()),
        admin_key(&setup().credential)
    );
}

#[tokio::test]
async fn create_register_refuses_an_unsafe_or_used_bucket_and_leaves_nothing() {
    let unsafe_bucket = FakeGoogle::default();
    unsafe_bucket.state().settings.soft_delete_seconds = 0;
    let used = RemoteStore::in_memory();
    used.create_json(&keys::register(), &"someone else's")
        .await
        .unwrap();

    for (provisioner, store) in [
        (google_with(unsafe_bucket), RemoteStore::in_memory()),
        (google(), used),
    ] {
        let root = tempfile::tempdir().unwrap();
        let keychain = CountingKeychain::default();

        let error = create_register(
            &setup(),
            "Band",
            "Kim",
            root.path(),
            &provisioner,
            &store,
            &keychain,
        )
        .await
        .unwrap_err();

        assert!(
            matches!(
                error,
                ProvisionError::BucketNotReady(_) | ProvisionError::BucketInUse
            ),
            "{error:?}"
        );
        assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
        assert!(keychain.0.lock().unwrap().is_empty());
    }
}

#[tokio::test]
async fn invite_opens_with_a_new_members_own_credential() {
    let root = tempfile::tempdir().unwrap();
    let provisioner = google();
    let config = create_register(
        &setup(),
        "Band",
        "Kim",
        root.path(),
        &provisioner,
        &RemoteStore::in_memory(),
        &MemoryKeychain::default(),
    )
    .await
    .unwrap();

    let invite = invite(&config, "Alex", &provisioner).await.unwrap();

    let code = invite.encode(None).unwrap();
    let opened = InviteCode::parse(code.expose())
        .unwrap()
        .open(None)
        .unwrap();
    assert_eq!(opened.register, config.register);
    assert_eq!(opened.location, config.location);
    assert_eq!(opened.member.name, "Alex");
    assert_ne!(opened.member.id, config.member.id);
    assert_eq!(
        provisioner.members().await.unwrap(),
        [MemberAccess {
            member: opened.member.id,
            name: "Alex".into(),
        }]
    );
    assert_ne!(
        admin_key(&opened.credential),
        admin_key(&setup().credential)
    );
}
