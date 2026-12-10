use std::path::Path;
use std::time::Duration;

use super::google::fake::{ADMIN, BUCKET, FakeGoogle, PROJECT, key_file};
use super::google::{GoogleProvisioner, Retry};
use super::*;
use crate::access::{InviteCode, MemoryKeychain};
use crate::store::Secret;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::path::Path as Key;
use object_store::{ObjectMeta, ObjectStore, PutPayload};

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

#[derive(Clone, Copy, Debug)]
enum NextCreate {
    Accepted,
    /// The record is written but the answer does not arrive.
    AnswerLost,
    /// The request fails without reaching the storage, without saying so.
    FailsUnclearly,
    Refused,
}

/// An in-memory bucket whose next create of an object can go wrong, and that can refuse reads.
#[derive(Debug)]
struct Flaky {
    inner: InMemory,
    next: Mutex<NextCreate>,
    reads_refused: Mutex<bool>,
}

impl Flaky {
    fn store(next: NextCreate) -> (Arc<Self>, RemoteStore) {
        let flaky = Arc::new(Self {
            inner: InMemory::new(),
            next: Mutex::new(next),
            reads_refused: Mutex::new(false),
        });
        let store = RemoteStore::new(flaky.clone(), "").unwrap();
        (flaky, store)
    }
}

impl fmt::Display for Flaky {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Flaky")
    }
}

#[async_trait]
impl ObjectStore for Flaky {
    async fn put_opts(
        &self,
        location: &Key,
        payload: PutPayload,
        opts: object_store::PutOptions,
    ) -> object_store::Result<object_store::PutResult> {
        let next = std::mem::replace(&mut *self.next.lock().unwrap(), NextCreate::Accepted);
        let lost = || object_store::Error::Generic {
            store: "test",
            source: "the connection was reset".into(),
        };
        match next {
            NextCreate::Accepted => self.inner.put_opts(location, payload, opts).await,
            NextCreate::AnswerLost => {
                self.inner.put_opts(location, payload, opts).await?;
                Err(lost())
            }
            NextCreate::FailsUnclearly => Err(lost()),
            NextCreate::Refused => Err(object_store::Error::PermissionDenied {
                path: location.to_string(),
                source: "refused".into(),
            }),
        }
    }

    async fn put_multipart_opts(
        &self,
        location: &Key,
        opts: object_store::PutMultipartOptions,
    ) -> object_store::Result<Box<dyn object_store::MultipartUpload>> {
        self.inner.put_multipart_opts(location, opts).await
    }

    async fn get_opts(
        &self,
        location: &Key,
        options: object_store::GetOptions,
    ) -> object_store::Result<object_store::GetResult> {
        if *self.reads_refused.lock().unwrap() {
            return Err(object_store::Error::PermissionDenied {
                path: location.to_string(),
                source: "refused".into(),
            });
        }
        self.inner.get_opts(location, options).await
    }

    fn delete_stream(
        &self,
        locations: BoxStream<'static, object_store::Result<Key>>,
    ) -> BoxStream<'static, object_store::Result<Key>> {
        self.inner.delete_stream(locations)
    }

    fn list(&self, prefix: Option<&Key>) -> BoxStream<'static, object_store::Result<ObjectMeta>> {
        self.inner.list(prefix)
    }

    async fn list_with_delimiter(
        &self,
        prefix: Option<&Key>,
    ) -> object_store::Result<object_store::ListResult> {
        self.inner.list_with_delimiter(prefix).await
    }

    async fn copy_opts(
        &self,
        from: &Key,
        to: &Key,
        options: object_store::CopyOptions,
    ) -> object_store::Result<()> {
        self.inner.copy_opts(from, to, options).await
    }
}

fn google() -> GoogleProvisioner<FakeGoogle> {
    google_with(FakeGoogle::default())
}

fn google_with(fake: FakeGoogle) -> GoogleProvisioner<FakeGoogle> {
    let retry = Retry {
        attempts: 1,
        first_delay: Duration::ZERO,
    };
    GoogleProvisioner::new(fake, PROJECT.into(), BUCKET.into(), ADMIN.into(), retry)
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

    let (_, refusing) = Flaky::store(NextCreate::Refused);
    for (provisioner, store) in [
        (google_with(unsafe_bucket), RemoteStore::in_memory()),
        (google(), used),
        (google(), refusing),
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
                ProvisionError::BucketNotReady(_)
                    | ProvisionError::BucketInUse
                    | ProvisionError::Store(StoreError::PermissionDenied(_))
            ),
            "{error:?}"
        );
        assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
        assert!(keychain.0.lock().unwrap().is_empty());
    }
}

async fn create(
    root: &Path,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> Result<RegisterConfig, ProvisionError> {
    create_register(&setup(), "Band", "Kim", root, &google(), store, keychain).await
}

#[tokio::test]
async fn an_unclear_answer_keeps_a_pending_register_that_trying_again_finishes() {
    for next in [NextCreate::AnswerLost, NextCreate::FailsUnclearly] {
        let root = tempfile::tempdir().unwrap();
        let (_, store) = Flaky::store(next);
        let keychain = MemoryKeychain::default();

        let error = create(root.path(), &store, &keychain).await.unwrap_err();
        let pending = RegisterConfig::load_pending(root.path()).unwrap().unwrap();
        let opened = RegisterConfig::load(root.path()).unwrap_err();
        let config = create_register(
            &setup(),
            "Other name",
            "Other owner",
            root.path(),
            &google(),
            &store,
            &keychain,
        )
        .await
        .unwrap();

        assert!(
            matches!(error, ProvisionError::Store(_)),
            "{next:?}: {error:?}"
        );
        assert!(matches!(opened, AccessError::Unfinished), "{opened:?}");
        assert_eq!(config, pending);
        assert_eq!(RegisterConfig::load(root.path()).unwrap(), config);
        assert_eq!(RegisterConfig::load_pending(root.path()).unwrap(), None);
        let record: RegisterRecord = store.read_json(&keys::register()).await.unwrap();
        assert_eq!((record.id, record.name.as_str()), (config.register, "Band"));
        assert!(keychain.get(config.register).unwrap().is_some());
    }
}

#[tokio::test]
async fn a_pending_register_is_hidden_from_apps_that_do_not_know_it() {
    let root = tempfile::tempdir().unwrap();
    let (_, store) = Flaky::store(NextCreate::AnswerLost);

    create(root.path(), &store, &MemoryKeychain::default())
        .await
        .unwrap_err();

    assert!(!RegisterConfig::path(root.path()).exists());
}

#[tokio::test]
async fn a_refused_retry_keeps_the_pending_register_for_a_later_one() {
    let root = tempfile::tempdir().unwrap();
    let (flaky, store) = Flaky::store(NextCreate::AnswerLost);
    let keychain = MemoryKeychain::default();
    create(root.path(), &store, &keychain).await.unwrap_err();
    let pending = RegisterConfig::load_pending(root.path()).unwrap().unwrap();
    *flaky.next.lock().unwrap() = NextCreate::Refused;
    *flaky.reads_refused.lock().unwrap() = true;

    let refused = create(root.path(), &store, &keychain).await.unwrap_err();
    let kept = RegisterConfig::load_pending(root.path()).unwrap();
    *flaky.reads_refused.lock().unwrap() = false;
    let config = create(root.path(), &store, &keychain).await.unwrap();

    assert!(
        matches!(
            refused,
            ProvisionError::Store(StoreError::PermissionDenied(_))
        ),
        "{refused:?}"
    );
    assert_eq!(kept, Some(pending.clone()));
    assert_eq!(config, pending);
}

#[tokio::test]
async fn trying_again_removes_the_pending_register_when_the_storage_holds_another() {
    let root = tempfile::tempdir().unwrap();
    let (_, store) = Flaky::store(NextCreate::FailsUnclearly);
    let keychain = CountingKeychain::default();
    create(root.path(), &store, &keychain).await.unwrap_err();
    let other = RegisterRecord {
        format: FORMAT_VERSION,
        id: RegisterId(Ulid::new()),
        name: "Someone else's".into(),
    };
    store.create_json(&keys::register(), &other).await.unwrap();

    let error = create(root.path(), &store, &keychain).await.unwrap_err();

    assert!(matches!(error, ProvisionError::BucketInUse), "{error:?}");
    assert!(std::fs::read_dir(root.path()).unwrap().next().is_none());
    assert!(keychain.0.lock().unwrap().is_empty());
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

/// The owner key the setup script makes when it replaces the one in [`SETUP_CODE`].
fn replacement() -> OwnerSetup {
    let key = key_file(ADMIN).replace("0123456789abcdef", "fedcba9876543210");
    OwnerSetup {
        location: setup().location,
        credential: Credential::GcsServiceAccountKey(Secret::new(key)),
    }
}

async fn owner_register(
    root: &Path,
    store: &RemoteStore,
    keychain: &dyn Keychain,
) -> RegisterConfig {
    create_register(&setup(), "Band", "Kim", root, &google(), store, keychain)
        .await
        .unwrap()
}

#[tokio::test]
async fn replacing_owner_access_saves_the_new_key_and_reports_what_the_storage_lacks() {
    let root = tempfile::tempdir().unwrap();
    let store = RemoteStore::in_memory();
    let keychain = MemoryKeychain::default();
    let config = owner_register(root.path(), &store, &keychain).await;
    let fake = FakeGoogle::default();
    fake.state().settings.soft_delete_seconds = 0;

    let checked = replace_owner_access(
        &config,
        &replacement(),
        &google_with(fake),
        &store,
        &keychain,
    )
    .await
    .unwrap();

    assert_eq!(
        checked,
        OwnerAccessChecked {
            storage_problems: vec![BucketProblem::NoDeletedFileRetention],
            member_rights: MemberRights::Confirmed,
        }
    );
    let saved = keychain.get(config.register).unwrap().unwrap();
    assert_eq!(
        admin_key(&saved.credential().unwrap()),
        admin_key(&replacement().credential)
    );
}

#[tokio::test]
async fn replacing_owner_access_accepts_a_key_whose_rights_cannot_be_asked_and_says_so() {
    let root = tempfile::tempdir().unwrap();
    let store = RemoteStore::in_memory();
    let keychain = MemoryKeychain::default();
    let config = owner_register(root.path(), &store, &keychain).await;
    let unanswered = FakeGoogle::default();
    unanswered.state().project_unanswered = true;

    let checked = replace_owner_access(
        &config,
        &replacement(),
        &google_with(unanswered),
        &store,
        &keychain,
    )
    .await
    .unwrap();

    assert_eq!(checked.member_rights, MemberRights::Unconfirmed);
    let saved = keychain.get(config.register).unwrap().unwrap();
    assert_eq!(
        admin_key(&saved.credential().unwrap()),
        admin_key(&replacement().credential)
    );
}

#[tokio::test]
async fn replacing_owner_access_keeps_the_old_access_when_the_code_does_not_fit() {
    let root = tempfile::tempdir().unwrap();
    let store = RemoteStore::in_memory();
    let keychain = MemoryKeychain::default();
    let config = owner_register(root.path(), &store, &keychain).await;
    let old = keychain.get(config.register).unwrap();
    let member = RegisterConfig {
        role: Role::Member,
        ..config.clone()
    };
    let mut elsewhere = replacement();
    elsewhere.location.bucket = Bucket::Gcs {
        bucket: "register-other".into(),
    };
    let other_register = RemoteStore::in_memory();
    other_register
        .create_json(
            &keys::register(),
            &RegisterRecord {
                id: RegisterId(Ulid::new()),
                ..store.read_json(&keys::register()).await.unwrap()
            },
        )
        .await
        .unwrap();
    let refusing = FakeGoogle::default();
    refusing.state().bucket_denied = true;
    let cannot_change_members = FakeGoogle::default();
    cannot_change_members.state().withheld = vec![
        "storage.buckets.setIamPolicy",
        "iam.serviceAccountKeys.create",
        "iam.serviceAccounts.delete",
    ];
    let cannot_create_members = FakeGoogle::default();
    cannot_create_members.state().withheld = vec!["iam.serviceAccounts.create"];

    let attempts = [
        (&member, &replacement(), google(), &store),
        (&config, &elsewhere, google(), &store),
        (&config, &replacement(), google(), &other_register),
        (&config, &replacement(), google(), &RemoteStore::in_memory()),
        (&config, &replacement(), google_with(refusing), &store),
        (
            &config,
            &replacement(),
            google_with(cannot_change_members),
            &store,
        ),
        (
            &config,
            &replacement(),
            google_with(cannot_create_members),
            &store,
        ),
    ];
    let mut errors = Vec::new();
    for (config, setup, provisioner, store) in attempts {
        let error = replace_owner_access(config, setup, &provisioner, store, &keychain)
            .await
            .unwrap_err();
        errors.push(error.to_string());
        assert_eq!(keychain.get(config.register).unwrap(), old);
    }

    let expected = [
        ProvisionError::NotOwner,
        ProvisionError::OtherStorage,
        ProvisionError::OtherRegister,
        ProvisionError::OtherRegister,
        ProvisionError::SetupCodeRefused,
        ProvisionError::SetupCodeCannotManageMembers,
        ProvisionError::SetupCodeCannotManageMembers,
    ];
    assert_eq!(errors, expected.map(|e| e.to_string()));
}
