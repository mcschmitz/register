use std::path::Path;
use std::time::Duration;

use super::google::fake::{ADMIN, BUCKET, FakeGoogle, PROJECT, key_file};
use super::google::{GoogleProvisioner, Retry};
use super::*;
use crate::access::{InviteCode, MemoryKeychain};
use crate::model::{ProjectId, Version};
use crate::store::Secret;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::path::Path as Key;
use object_store::{ObjectMeta, ObjectStore, PutPayload};

#[test]
fn setup_commands_carry_the_provider_scripts_unchanged() {
    for (provider, command, script) in [
        (
            "Google",
            google::setup_command(),
            include_bytes!("../../../../setup/google/setup.sh").as_slice(),
        ),
        (
            "Amazon",
            amazon::setup_command(),
            include_bytes!("../../../../setup/amazon/setup.sh").as_slice(),
        ),
    ] {
        let encoded = command
            .strip_prefix("bash -c \"$(echo ")
            .and_then(|rest| rest.strip_suffix(" | base64 -d)\" register-setup"))
            .unwrap();
        let decoded = data_encoding::BASE64.decode(encoded.as_bytes()).unwrap();
        assert!(decoded == script, "{provider} command changed the script");
        assert!(
            !script.contains(&b'\r'),
            "{provider} script needs LF line endings"
        );
    }
}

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
    lists_refused: Mutex<bool>,
}

impl Flaky {
    fn store(next: NextCreate) -> (Arc<Self>, RemoteStore) {
        let flaky = Arc::new(Self {
            inner: InMemory::new(),
            next: Mutex::new(next),
            reads_refused: Mutex::new(false),
            lists_refused: Mutex::new(false),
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
        if *self.lists_refused.lock().unwrap() {
            return Err(object_store::Error::PermissionDenied {
                path: "".into(),
                source: "refused".into(),
            });
        }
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
    GoogleProvisioner::new(fake, PROJECT.into(), BUCKET.into(), retry)
}

fn admin_key(credential: &Credential) -> &str {
    match credential {
        Credential::GcsServiceAccountKey(key) => key.expose(),
        _ => panic!("expected a Google service account key"),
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
    assert!(parsed == expected);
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
        OwnerSetup::parse(&SETUP_CODE.replace("setup1-", "setup3-")).unwrap_err(),
        SetupCodeError::NewerVersion
    );
    assert_eq!(
        OwnerSetup::parse("hello").unwrap_err(),
        SetupCodeError::NotASetupCode
    );
}

fn setup_code_of(version: u32, payload: serde_json::Value) -> String {
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(payload.to_string().as_bytes(), 9);
    let data = data_encoding::BASE32_NOPAD
        .encode(&packed)
        .to_ascii_lowercase();
    format!("register-setup{version}-{data}")
}

fn amazon_payload() -> serde_json::Value {
    serde_json::json!({
        "provider": "s3",
        "bucket": "register-k3x9q2mzab",
        "region": "eu-central-1",
        "access_key_id": format!("AKIA{:016}", 1),
        "secret_access_key": "x".repeat(40),
        "device": "o-01jf2c8w5q",
    })
}

#[test]
fn an_amazon_setup_code_opens_to_its_bucket_region_and_device_key() {
    let payload = amazon_payload();
    let setup = OwnerSetup::parse(&setup_code_of(2, payload.clone())).unwrap();

    assert_eq!(
        setup.location,
        RemoteLocation {
            bucket: Bucket::S3 {
                bucket: "register-k3x9q2mzab".into(),
                region: Some("eu-central-1".into()),
                endpoint: None,
            },
            prefix: String::new(),
        }
    );
    let Credential::S3AccessKey {
        access_key_id,
        secret_access_key,
    } = &setup.credential
    else {
        panic!("not an S3 key");
    };
    assert!(payload["access_key_id"] == *access_key_id);
    assert!(payload["secret_access_key"] == secret_access_key.expose());
    assert_eq!(setup.device.as_deref(), Some("o-01jf2c8w5q"));
}

#[test]
fn amazon_setup_codes_use_a_format_that_releases_before_them_call_newer() {
    assert_eq!(
        OwnerSetup::parse(&setup_code_of(1, amazon_payload())).unwrap_err(),
        SetupCodeError::Damaged
    );
    assert_eq!(
        OwnerSetup::parse(&setup_code_of(3, amazon_payload())).unwrap_err(),
        SetupCodeError::NewerVersion
    );
}

#[test]
fn an_amazon_setup_code_that_could_point_elsewhere_or_expire_is_refused() {
    let crafted = [
        ("endpoint", serde_json::json!("https://storage.example.com")),
        ("region", serde_json::json!("eu-central-1.example.com/")),
        ("bucket", serde_json::json!("register.example.com")),
        ("access_key_id", serde_json::json!(format!("ASIA{:016}", 1))),
        ("device", serde_json::json!("o-x; rm -rf ~")),
    ];
    for (field, value) in crafted {
        let mut payload = amazon_payload();
        payload[field] = value;

        assert_eq!(
            OwnerSetup::parse(&setup_code_of(2, payload)).unwrap_err(),
            SetupCodeError::Damaged,
            "{field}"
        );
    }
}

#[test]
fn a_setup_code_for_storage_this_version_does_not_know_says_it_is_from_a_newer_version() {
    let code = setup_code_of(
        2,
        serde_json::json!({"provider": "azure", "account": "band"}),
    );

    assert_eq!(
        OwnerSetup::parse(&code).unwrap_err(),
        SetupCodeError::NewerVersion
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
    assert!(admin_key(&saved.credential().unwrap()) == admin_key(&setup().credential));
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
    assert!(admin_key(&opened.credential) != admin_key(&setup().credential));
}

/// The owner key the setup script makes when it replaces the one in [`SETUP_CODE`].
fn replacement() -> OwnerSetup {
    let key = key_file(ADMIN).replace("0123456789abcdef", "fedcba9876543210");
    OwnerSetup {
        location: setup().location,
        credential: Credential::GcsServiceAccountKey(Secret::new(key)),
        device: None,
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
    assert!(admin_key(&saved.credential().unwrap()) == admin_key(&replacement().credential));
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
    assert!(admin_key(&saved.credential().unwrap()) == admin_key(&replacement().credential));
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
    let cannot_read_access = FakeGoogle::default();
    cannot_read_access.state().withheld = vec!["storage.buckets.getIamPolicy"];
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
            google_with(cannot_read_access),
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
        ProvisionError::NoRegister,
        ProvisionError::SetupCodeRefused,
        ProvisionError::SetupCodeCannotManageMembers,
        ProvisionError::SetupCodeCannotManageMembers,
    ];
    assert_eq!(errors, expected.map(|e| e.to_string()));
}

/// The owner's storage as their lost computer left it: a register made by Kim, with versions by
/// Kim, by Alex, who is a member, by Sam, whose access was removed, and one whose author's name
/// would clear a terminal.
struct Lost {
    store: RemoteStore,
    /// Kim's two versions.
    song: ProjectId,
    provisioner: GoogleProvisioner<FakeGoogle>,
    kim: Author,
    alex: Author,
    sam: Author,
}

async fn lost_computer() -> Lost {
    let root = tempfile::tempdir().unwrap();
    let store = RemoteStore::in_memory();
    let provisioner = google();
    let config = create_register(
        &setup(),
        "Band",
        "Kim",
        root.path(),
        &provisioner,
        &store,
        &MemoryKeychain::default(),
    )
    .await
    .unwrap();
    let alex = invite(&config, "Alex", &provisioner).await.unwrap().member;
    let sam = Author {
        id: MemberId(Ulid::new()),
        name: "Sam".into(),
    };
    let song = ProjectId(Ulid::new());
    let beat = ProjectId(Ulid::new());
    let crafted = Author {
        id: MemberId(Ulid::new()),
        name: "Kim\u{1b}[2J".into(),
    };
    let shared = [
        (song, 1, &config.member),
        (song, 2, &config.member),
        (song, 3, &alex),
        (beat, 1, &sam),
        (beat, 2, &crafted),
    ];
    for (project, number, author) in shared {
        let version = version(project, number, author);
        let key = keys::version(project, number);
        store.create_json(&key, &version).await.unwrap();
    }
    Lost {
        store,
        song,
        provisioner,
        kim: config.member,
        alex,
        sam,
    }
}

fn version(project: ProjectId, number: u64, author: &Author) -> Version {
    Version {
        format: FORMAT_VERSION,
        project,
        number,
        name: "Song".into(),
        author: author.clone(),
        created_at: crate::timestamp::Timestamp::now(),
        message: String::new(),
        restored_from: None,
        deleted: false,
        trash_retention: None,
        erased: false,
        files: Vec::new(),
    }
}

async fn stored(store: &RemoteStore) -> Vec<String> {
    let mut keys: Vec<String> = (store.list_all(&Key::from(""), None).await.unwrap())
        .into_iter()
        .map(|object| object.location.to_string())
        .collect();
    keys.sort();
    keys
}

fn is_empty(root: &Path) -> bool {
    std::fs::read_dir(root).unwrap().next().is_none()
}

#[tokio::test]
async fn the_owner_opens_their_register_on_another_computer_as_the_same_person() {
    let lost = lost_computer().await;
    let before = stored(&lost.store).await;
    let root = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();

    let owned = owned_register(&lost.provisioner, &lost.store, &keychain)
        .await
        .unwrap();
    let (config, checked) = open_as_owner(
        &replacement(),
        None,
        &Identity::Known(lost.kim.id),
        root.path(),
        &lost.provisioner,
        &lost.store,
        &keychain,
    )
    .await
    .unwrap();

    let found: Vec<(&Author, usize)> = (owned.identities.iter())
        .map(|sharer| (&sharer.author, sharer.versions))
        .collect();
    assert_eq!(found, [(&lost.sam, 1), (&lost.kim, 2)]);
    assert_eq!(config.register, owned.record.id);
    assert_eq!(config.name, "Band");
    assert_eq!(config.member, lost.kim);
    assert_eq!(config.role, Role::Owner);
    assert_eq!(config.location, replacement().location);
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), config);
    assert_eq!(checked.member_rights, MemberRights::Confirmed);
    let saved = keychain.get(config.register).unwrap().unwrap();
    assert!(admin_key(&saved.credential().unwrap()) == admin_key(&replacement().credential));
    assert_eq!(stored(&lost.store).await, before);
}

#[tokio::test]
async fn the_owner_can_be_someone_new_on_another_computer() {
    let lost = lost_computer().await;
    let root = tempfile::tempdir().unwrap();

    let (config, _) = open_as_owner(
        &replacement(),
        None,
        &Identity::New(" Kimberly ".into()),
        root.path(),
        &lost.provisioner,
        &lost.store,
        &MemoryKeychain::default(),
    )
    .await
    .unwrap();

    assert_eq!(config.member.name, "Kimberly");
    assert!(![lost.kim.id, lost.alex.id, lost.sam.id].contains(&config.member.id));
}

#[tokio::test]
async fn the_owner_cannot_take_a_members_identity() {
    let lost = lost_computer().await;
    let root = tempfile::tempdir().unwrap();
    let keychain = CountingKeychain::default();

    let error = open_as_owner(
        &replacement(),
        None,
        &Identity::Known(lost.alex.id),
        root.path(),
        &lost.provisioner,
        &lost.store,
        &keychain,
    )
    .await
    .unwrap_err();

    assert!(
        matches!(error, ProvisionError::UnknownIdentity),
        "{error:?}"
    );
    assert!(is_empty(root.path()));
    assert!(keychain.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_members_invite_code_or_key_is_not_owner_access() {
    let lost = lost_computer().await;
    let config = RegisterConfig {
        format: FORMAT_VERSION,
        register: lost_register(&lost.store).await,
        name: "Band".into(),
        location: setup().location,
        member: lost.kim.clone(),
        role: Role::Owner,
    };
    let invite = invite(&config, "Mallory", &lost.provisioner).await.unwrap();
    let code = invite.encode(None).unwrap();
    // What Google answers a member's key: no bucket settings, none of the owner's rights.
    let as_member = FakeGoogle::default();
    as_member.state().bucket_denied = true;
    as_member.state().withheld = vec![
        "storage.buckets.getIamPolicy",
        "storage.buckets.setIamPolicy",
        "iam.serviceAccounts.create",
        "iam.serviceAccounts.list",
        "iam.serviceAccounts.delete",
        "iam.serviceAccountKeys.create",
    ];
    let member_key = OwnerSetup {
        location: invite.location.clone(),
        credential: invite.credential.clone(),
        device: None,
    };
    let root = tempfile::tempdir().unwrap();
    let keychain = CountingKeychain::default();

    let parsed = OwnerSetup::parse(code.expose()).unwrap_err();
    let error = open_as_owner(
        &member_key,
        None,
        &Identity::Known(lost.kim.id),
        root.path(),
        &google_with(as_member),
        &lost.store,
        &keychain,
    )
    .await
    .unwrap_err();

    assert_eq!(parsed, SetupCodeError::InviteCode);
    assert!(
        matches!(error, ProvisionError::SetupCodeRefused),
        "{error:?}"
    );
    assert!(is_empty(root.path()));
    assert!(keychain.0.lock().unwrap().is_empty());
}

async fn lost_register(store: &RemoteStore) -> RegisterId {
    let record: RegisterRecord = store.read_json(&keys::register()).await.unwrap();
    record.id
}

#[tokio::test]
async fn a_key_narrower_than_owner_access_is_refused() {
    let lost = lost_computer().await;
    let narrower = FakeGoogle::default();
    narrower.state().withheld = vec!["iam.serviceAccounts.create"];
    let root = tempfile::tempdir().unwrap();
    let keychain = CountingKeychain::default();

    let error = open_as_owner(
        &replacement(),
        None,
        &Identity::Known(lost.kim.id),
        root.path(),
        &google_with(narrower),
        &lost.store,
        &keychain,
    )
    .await
    .unwrap_err();

    assert!(
        matches!(error, ProvisionError::SetupCodeCannotManageMembers),
        "{error:?}"
    );
    assert!(is_empty(root.path()));
    assert!(keychain.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_code_for_storage_that_copies_a_register_this_computer_has_changes_nothing() {
    let existing = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();
    let config = owner_register(existing.path(), &RemoteStore::in_memory(), &keychain).await;
    let saved = keychain.get(config.register).unwrap();
    let theirs = RemoteStore::in_memory();
    let copied = RegisterRecord {
        format: FORMAT_VERSION,
        id: config.register,
        name: config.name.clone(),
    };
    theirs
        .create_json(&keys::register(), &copied)
        .await
        .unwrap();
    let mut crafted = replacement();
    crafted.location.bucket = Bucket::Gcs {
        bucket: "register-theirs".into(),
    };
    let root = tempfile::tempdir().unwrap();

    let error = open_as_owner(
        &crafted,
        None,
        &Identity::New("Kim".into()),
        root.path(),
        &google(),
        &theirs,
        &keychain,
    )
    .await
    .unwrap_err();

    assert!(
        matches!(error, ProvisionError::AlreadyOnThisComputer),
        "{error:?}"
    );
    assert!(is_empty(root.path()));
    assert_eq!(RegisterConfig::load(existing.path()).unwrap(), config);
    assert_eq!(keychain.get(config.register).unwrap(), saved);
}

#[tokio::test]
async fn a_folder_of_another_register_is_refused() {
    let lost = lost_computer().await;
    let other = tempfile::tempdir().unwrap();
    let other_config = owner_register(
        other.path(),
        &RemoteStore::in_memory(),
        &MemoryKeychain::default(),
    )
    .await;
    let keychain = CountingKeychain::default();

    let error = open_as_owner(
        &replacement(),
        None,
        &Identity::Known(lost.kim.id),
        other.path(),
        &lost.provisioner,
        &lost.store,
        &keychain,
    )
    .await
    .unwrap_err();

    assert!(
        matches!(
            error,
            ProvisionError::Access(AccessError::AlreadyARegister(_))
        ),
        "{error:?}"
    );
    assert_eq!(RegisterConfig::load(other.path()).unwrap(), other_config);
    assert!(keychain.0.lock().unwrap().is_empty());
}

#[tokio::test]
async fn storage_without_a_register_or_with_a_newer_or_unreadable_one_is_refused() {
    let newer = RemoteStore::in_memory();
    let record = RegisterRecord {
        format: FORMAT_VERSION + 1,
        id: RegisterId(Ulid::new()),
        name: "Band".into(),
    };
    newer.create_json(&keys::register(), &record).await.unwrap();
    // A name that would clear a terminal and reach the folder's config.
    let crafted_name = RemoteStore::in_memory();
    let record = RegisterRecord {
        format: FORMAT_VERSION,
        id: RegisterId(Ulid::new()),
        name: "Band\u{1b}[2J".into(),
    };
    crafted_name
        .create_json(&keys::register(), &record)
        .await
        .unwrap();
    let mut errors = Vec::new();
    for store in [RemoteStore::in_memory(), newer, crafted_name] {
        let root = tempfile::tempdir().unwrap();
        let keychain = CountingKeychain::default();

        let error = open_as_owner(
            &replacement(),
            None,
            &Identity::New("Kim".into()),
            root.path(),
            &google(),
            &store,
            &keychain,
        )
        .await
        .unwrap_err();

        errors.push(error.to_string());
        assert!(is_empty(root.path()));
        assert!(keychain.0.lock().unwrap().is_empty());
    }

    let expected = [
        ProvisionError::NoRegister,
        ProvisionError::Access(AccessError::NewerFormat),
        ProvisionError::NoRegister,
    ];
    assert_eq!(errors, expected.map(|e| e.to_string()));
}

#[tokio::test]
async fn a_preview_before_choosing_a_folder_refuses_different_saved_access() {
    let lost = lost_computer().await;
    let keychain = MemoryKeychain::default();
    let register = lost_register(&lost.store).await;
    let saved = KeychainEntry::of(&setup().credential);
    keychain.set(register, &saved).unwrap();
    let result =
        before_choosing_folder(&replacement(), &lost.provisioner, &lost.store, &keychain).await;
    assert!(matches!(result, Err(ProvisionError::AlreadyOnThisComputer)));
    assert!(keychain.get(register).unwrap() == Some(saved));
}

#[tokio::test]
async fn opening_again_finishes_an_attempt_that_stopped_after_saving_the_key() {
    let lost = lost_computer().await;
    let root = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();
    let stopped = RegisterConfig {
        format: FORMAT_VERSION,
        register: lost_register(&lost.store).await,
        name: "Band".into(),
        location: replacement().location,
        member: lost.kim.clone(),
        role: Role::Owner,
    };
    stopped.save_pending(root.path()).unwrap();
    let entry = KeychainEntry::of(&replacement().credential);
    keychain.set(stopped.register, &entry).unwrap();

    let (config, _) = open_as_owner(
        &replacement(),
        None,
        &Identity::Known(lost.kim.id),
        root.path(),
        &lost.provisioner,
        &lost.store,
        &keychain,
    )
    .await
    .unwrap();

    assert_eq!(config, stopped);
    assert_eq!(RegisterConfig::load(root.path()).unwrap(), config);
}

/// A folder in which opening `register` stopped after its pending config was written, for
/// storage that copies the register's id.
fn stopped_attempt(register: &RegisterConfig, crafted: &OwnerSetup) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let stopped = RegisterConfig {
        location: crafted.location.clone(),
        ..register.clone()
    };
    stopped.save_pending(root.path()).unwrap();
    root
}

#[tokio::test]
async fn a_stopped_attempt_leaves_a_register_joined_meanwhile_alone() {
    let existing = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();
    let config = owner_register(existing.path(), &RemoteStore::in_memory(), &keychain).await;
    let saved = keychain.get(config.register).unwrap();
    let theirs = RemoteStore::in_memory();
    let copied = RegisterRecord {
        format: FORMAT_VERSION,
        id: config.register,
        name: config.name.clone(),
    };
    theirs
        .create_json(&keys::register(), &copied)
        .await
        .unwrap();
    let mut crafted = replacement();
    crafted.location.bucket = Bucket::Gcs {
        bucket: "register-theirs".into(),
    };
    let stopped = stopped_attempt(&config, &crafted);

    let error = open_as_owner(
        &crafted,
        None,
        &Identity::New("Kim".into()),
        stopped.path(),
        &google(),
        &theirs,
        &keychain,
    )
    .await
    .unwrap_err();

    assert!(
        matches!(error, ProvisionError::AlreadyOnThisComputer),
        "{error:?}"
    );
    assert_eq!(keychain.get(config.register).unwrap(), saved);
    assert_eq!(RegisterConfig::load(existing.path()).unwrap(), config);
}

#[tokio::test]
async fn creating_again_leaves_a_register_joined_meanwhile_alone() {
    let existing = tempfile::tempdir().unwrap();
    let keychain = MemoryKeychain::default();
    let config = owner_register(existing.path(), &RemoteStore::in_memory(), &keychain).await;
    keychain
        .set(
            config.register,
            &KeychainEntry::of(&replacement().credential),
        )
        .unwrap();
    let saved = keychain.get(config.register).unwrap();
    let stopped = stopped_attempt(&config, &setup());

    let error = create(stopped.path(), &RemoteStore::in_memory(), &keychain)
        .await
        .unwrap_err();

    assert!(
        matches!(error, ProvisionError::AlreadyOnThisComputer),
        "{error:?}"
    );
    assert_eq!(keychain.get(config.register).unwrap(), saved);
}

#[tokio::test]
async fn opening_after_a_check_keeps_its_list_and_checks_membership_again() {
    let lost = lost_computer().await;
    let keychain = MemoryKeychain::default();
    let earlier = owned_register(&lost.provisioner, &lost.store, &keychain)
        .await
        .unwrap();
    for number in [1, 2] {
        let key = keys::version(lost.song, number);
        lost.store.delete(&key).await.unwrap();
    }
    lost.provisioner.add_member(&lost.sam).await.unwrap();
    let open = |me: Identity, root: tempfile::TempDir| {
        let (earlier, lost, keychain) = (&earlier, &lost, &keychain);
        async move {
            let opened = open_as_owner(
                &replacement(),
                Some(earlier),
                &me,
                root.path(),
                &lost.provisioner,
                &lost.store,
                keychain,
            )
            .await;
            (opened, root)
        }
    };

    let (as_sam, _) = open(Identity::Known(lost.sam.id), tempfile::tempdir().unwrap()).await;
    let (as_kim, _) = open(Identity::Known(lost.kim.id), tempfile::tempdir().unwrap()).await;

    let error = as_sam.unwrap_err();
    assert!(
        matches!(error, ProvisionError::UnknownIdentity),
        "{error:?}"
    );
    assert_eq!(as_kim.unwrap().0.member, lost.kim);
}

#[tokio::test]
async fn a_setup_code_that_may_not_list_yet_is_refused_as_a_setup_code() {
    let (storage, store) = Flaky::store(NextCreate::Accepted);
    let root = tempfile::tempdir().unwrap();
    owner_register(root.path(), &store, &MemoryKeychain::default()).await;
    *storage.lists_refused.lock().unwrap() = true;

    let result = owned_register(&google(), &store, &MemoryKeychain::default()).await;

    assert!(matches!(
        result.err(),
        Some(ProvisionError::SetupCodeRefused)
    ));
}
