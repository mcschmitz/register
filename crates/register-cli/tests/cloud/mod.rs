mod amazon;
mod bucket;
#[path = "../../../register-core/tests/contract/mod.rs"]
mod contract;
mod google;
mod poll;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Parser;
use register_core::engine::{
    Cloud, Credential, Engine, Error, InviteError, Keychain, MemoryKeychain, OwnerSetup, Provider,
    Secret, SetupCodeError, Storage, StorageProvider, local, register_in,
};
use register_core::model::RegisterRecord;
use register_core::provision::ProvisionError;
use register_core::store::{StoreError, keys};
use serde_json::Value;

use self::poll::{Check, eventually};
use crate::args::Cli;
use crate::out::Out;
use crate::{Failure, Input, commands};

struct Computer {
    folder: PathBuf,
    engine: Engine,
    keys: Arc<MemoryKeychain>,
    local: bool,
}

impl Computer {
    fn new(folder: PathBuf, provider: Arc<dyn Provider>, local: bool) -> Self {
        let keys = Arc::new(MemoryKeychain::default());
        Self {
            folder,
            engine: Engine::new(keys.clone(), provider),
            keys,
            local,
        }
    }

    fn credential(&self) -> Credential {
        let register = register_in(&self.folder).unwrap();
        self.keys
            .get(register)
            .unwrap()
            .unwrap()
            .credential()
            .unwrap()
    }

    fn path(&self) -> &str {
        self.folder.to_str().unwrap()
    }

    async fn run(&self, args: &[&str], stdin: &str) -> Result<Value, Failure> {
        self.run_with_passphrase(args, stdin, None).await
    }

    async fn run_with_passphrase(
        &self,
        args: &[&str],
        stdin: &str,
        passphrase: Option<&Secret>,
    ) -> Result<Value, Failure> {
        let mut command = vec!["register", "--json", "-C", self.path()];
        if self.local {
            command.extend(["--local-storage", "storage", "--local-keychain", "keys"]);
        }
        let cli = Cli::try_parse_from(command.into_iter().chain(args.iter().copied())).unwrap();
        let input = Input {
            stdin: &mut stdin.as_bytes(),
            terminal: false,
            passphrase,
        };
        let out = Out::Capture(Default::default());
        commands::run(&cli, &self.engine, &out, input).await?;
        Ok(out.into_result())
    }

    async fn check(&self, what: &'static str, seconds: u64, mut check: impl AsyncFnMut() -> Check) {
        let seconds = if self.local { 10 } else { seconds };
        eventually(what, seconds, async || match check().await {
            Check::Retry(reason) if self.local => Check::Failed(reason),
            result => result,
        })
        .await;
    }

    async fn ok(&self, args: &[&str]) -> Value {
        self.run(args, "").await.unwrap_or_else(|error| {
            eprintln!("Command failed: {}", args[0]);
            if matches!(error, Failure::Engine(Error::AccessDenied)) {
                eprintln!("Storage refused access");
            }
            panic!()
        })
    }
}

#[tokio::test]
async fn owner_commands_read_the_supplied_setup_code() {
    let home = tempfile::tempdir().unwrap();
    let provider = Arc::new(local::Folder(home.path().join("storage")));
    let owner = Computer::new(home.path().join("owner"), provider, false);
    for args in [
        &["replace-owner-access"][..],
        &["open-as-owner", owner.path(), "--check"],
    ] {
        let result = owner.run(args, "register-setup999-").await;
        assert!(matches!(
            result,
            Err(Failure::Engine(Error::SetupCode(
                SetupCodeError::NewerVersion
            )))
        ));
    }
}

#[tokio::test]
async fn join_again_takes_a_passphrase_per_invocation() {
    let home = tempfile::tempdir().unwrap();
    let provider = Arc::new(local::Folder(home.path().join("storage")));
    let owner = Computer::new(home.path().join("owner"), provider.clone(), true);
    let member = Computer::new(home.path().join("member"), provider, true);
    let register = owner
        .engine
        .create_register(&local::setup(), "Band", "Mia", &owner.folder)
        .await
        .unwrap();
    let (_, first) = register.invite_member("Alex", None).await.unwrap();
    member
        .engine
        .join_register(first.expose(), None, &member.folder)
        .await
        .unwrap();

    let passphrase = Secret::new(ulid::Ulid::new().to_string());
    let (_, next) = register
        .invite_member("Sam", Some(&passphrase))
        .await
        .unwrap();
    let result = member
        .run_with_passphrase(&["join-again"], next.expose(), Some(&passphrase))
        .await;
    assert!(result.is_ok_and(|info| info["me"]["name"] == "Sam"));
    assert!(matches!(
        member.run(&["join-again"], next.expose()).await,
        Err(Failure::Engine(Error::InviteCode(
            InviteError::PassphraseRequired
        )))
    ));
}

async fn share(owner: &Computer, member: &Computer, amazon: bool) {
    let song = owner.folder.join("Song");
    fs::create_dir(&song).unwrap();
    let mine = song.join("take.wav");
    let theirs = member.folder.join("Song/take.wav");
    fs::write(&mine, b"first").unwrap();
    owner.ok(&["add", "Song", "-m", "First take"]).await;
    // Joining reads one object. Listing the owner's project needs a separate permission.
    member
        .check(
            "the shared project in the new member's list",
            600,
            async || poll::projects(member.run(&["list"], "").await, amazon),
        )
        .await;
    member.ok(&["download", "Song"]).await;
    assert_eq!(fs::read(&theirs).unwrap(), b"first");

    fs::write(&mine, b"owner edit").unwrap();
    fs::write(&theirs, b"member edit").unwrap();
    member.ok(&["share", "Song", "-m", "Second take"]).await;
    assert!(matches!(
        owner.run(&["share", "Song", "-m", "My take"], "").await,
        Err(Failure::Engine(Error::NewerVersionExists))
    ));
    let preview = owner.ok(&["update", "Song", "--preview"]).await;
    let clash = &preview["conflicts"][0];
    assert_eq!(clash["path"], "take.wav");
    owner.ok(&["update", "Song", "--to", "2"]).await;
    assert_eq!(fs::read(&mine).unwrap(), b"member edit");
    assert_eq!(
        fs::read(song.join(clash["copy"].as_str().unwrap())).unwrap(),
        b"owner edit"
    );
}

async fn storage_contract(setup: &OwnerSetup, member: &Credential) {
    for (role, credential) in [("owner", &setup.credential), ("member", member)] {
        eprintln!("Checking {role} writes, listings and multipart transfers");
        let store = |area: &str| bucket::store(setup, credential, &format!("{role}/{area}"));
        contract::create_if_absent_keeps_the_first_write(&store("create")).await;
        contract::listing_returns_one_level(&store("list")).await;
        contract::blob_above_the_multipart_threshold_round_trips(&store("multipart")).await;
    }
    contract::member_can_delete(
        &bucket::store(setup, &setup.credential, "delete"),
        &bucket::store(setup, member, "delete"),
    )
    .await;
}

async fn scenario(home: &Path, provider: Arc<dyn Provider>, cloud: Option<(&OwnerSetup, &Secret)>) {
    let owner = Computer::new(home.join("owner"), provider.clone(), cloud.is_none());
    let member = Computer::new(home.join("member"), provider, cloud.is_none());
    eprintln!("Creating a register and inviting one member");
    let created = owner
        .run(
            &["create", owner.path(), "--name", "Band", "--me", "Mia"],
            cloud.map_or("", |(_, code)| code.expose()),
        )
        .await;
    assert!(created.is_ok());
    let file = home.join("invite");
    owner
        .ok(&["invite", "Alex", "--file", file.to_str().unwrap()])
        .await;
    let input = Secret::new(fs::read_to_string(&file).unwrap());
    fs::remove_file(file).unwrap();
    member
        .check("the new member's access", 600, async || {
            poll::join(member.run(&["join", member.path()], input.expose()).await)
        })
        .await;
    let joined = member.ok(&["info"]).await;
    assert_eq!(joined["isOwner"], false);
    let id = serde_json::from_value(joined["me"]["id"].clone()).unwrap();
    let credential = member.credential();
    owner
        .check("the invited member's name and ID", 60, async || {
            poll::members(owner.run(&["members"], "").await, id, true)
        })
        .await;

    eprintln!("Sharing and resolving two edits to the same file");
    let amazon = cloud.is_some() && matches!(credential, Credential::S3AccessKey { .. });
    share(&owner, &member, amazon).await;
    if let Some((setup, _)) = cloud {
        eprintln!("Checking that members cannot read settings or manage access");
        let as_member = Cloud.provisioner(&setup.location, &credential).unwrap();
        assert!(matches!(
            as_member.bucket_problems().await,
            Err(ProvisionError::PermissionDenied)
        ));
        assert!(matches!(
            as_member.members().await,
            Err(ProvisionError::PermissionDenied)
        ));
        match &credential {
            Credential::GcsServiceAccountKey(key) => {
                google::member_cannot_read_policy(&setup.location.bucket, key).await;
                google::certificate(key, true).await;
            }
            Credential::S3AccessKey { .. } => {
                eprintln!("Checking Amazon's owner computers");
                let computers = owner.ok(&["devices"]).await;
                assert!(
                    computers["devices"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|d| d["thisComputer"] == true)
                );
            }
            _ => unreachable!(),
        }
        storage_contract(setup, &credential).await;
    }

    eprintln!("Revoking the member");
    owner.ok(&["revoke", &id.to_string()]).await;
    if let Some((setup, _)) = cloud
        && amazon
    {
        // A new CLI invocation opens a fresh connection. S3 list errors lose their HTTP
        // status in object_store, so require a specific refusal when reading the register too.
        eventually("Amazon refusing the removed member", 60, async || {
            let files = bucket::store(setup, &credential, "band");
            match files.read_json::<RegisterRecord>(&keys::register()).await {
                Err(StoreError::PermissionDenied(_)) => {}
                Ok(_) => return Check::Retry("read still allowed"),
                Err(StoreError::Unreachable(_)) => return Check::Retry("offline"),
                Err(_) => return Check::Failed("unexpected read failure"),
            }
            match member.run(&["list"], "").await {
                Err(Failure::Engine(Error::AccessDenied | Error::StorageFailed)) => Check::Ready,
                Ok(list) if list["projects"][0]["name"] == "Song" => {
                    Check::Retry("list still allowed")
                }
                Ok(_) => Check::Failed("unexpected project list"),
                Err(error) => Check::command_error(error),
            }
        })
        .await;
    }
    owner
        .check("removal from the provider's member list", 120, async || {
            poll::members(owner.run(&["members"], "").await, id, false)
        })
        .await;
    if let Credential::GcsServiceAccountKey(key) = &credential {
        google::certificate(key, false).await;
    }
}

#[tokio::test]
async fn two_people_on_the_command_line() {
    let home = tempfile::tempdir().unwrap();
    let provider = local::Folder(home.path().join("storage"));
    scenario(home.path(), Arc::new(provider), None).await;
}

async fn real(provider: StorageProvider) -> Result<(), &'static str> {
    // A provider error can quote request details. Report only the stage and source location.
    std::panic::set_hook(Box::new(|panic| {
        if let Some(location) = panic.location() {
            eprintln!("Check failed at {location}");
        }
    }));
    eprintln!("Checking the test setup code for {}", provider.plain_name());
    let code = std::env::var("REGISTER_TEST_SETUP")
        .ok()
        .filter(|code| !code.trim().is_empty())
        .map(Secret::new)
        .ok_or("REGISTER_TEST_SETUP is missing, empty or not valid UTF-8")?;
    let setup = OwnerSetup::parse(code.expose())
        .map_err(|_| "REGISTER_TEST_SETUP is not a valid setup code")?;
    if Storage::of(&setup.location).provider != provider {
        return Err("REGISTER_TEST_SETUP is for a different provider");
    }
    let bucket = bucket::TestBucket::new(&setup).await;
    let owner = Cloud
        .provisioner(&setup.location, &setup.credential)
        .unwrap();
    eprintln!("Clearing any interrupted run");
    bucket.clear(&*owner).await;
    eprintln!("Checking the owner's member management permissions");
    if provider == StorageProvider::Amazon {
        amazon::check_owner(&*owner).await;
    } else {
        owner.check_member_management().await.unwrap();
    }
    let test = bucket.clone();
    let result = tokio::task::LocalSet::new()
        .run_until(async move {
            tokio::task::spawn_local(async move {
                let home = tempfile::tempdir().unwrap();
                scenario(home.path(), test, Some((&setup, &code))).await;
            })
            .await
        })
        .await;
    if result.is_ok() {
        bucket.removal_confirmed().await;
    }
    eprintln!("Clearing the test files and any unfinished invitation");
    bucket.clear(&*owner).await;
    assert!(result.is_ok());
    Ok(())
}

#[tokio::test]
#[ignore = "needs dedicated Google Cloud test storage"]
async fn google_cloud() -> Result<(), &'static str> {
    real(StorageProvider::Google).await
}

#[tokio::test]
#[ignore = "needs dedicated Amazon S3 test storage"]
async fn amazon() -> Result<(), &'static str> {
    real(StorageProvider::Amazon).await
}

#[test]
fn live_tests_fail_without_setup() {
    for test in ["cloud::google_cloud", "cloud::amazon"] {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", test, "--nocapture"])
            .env_remove("REGISTER_TEST_SETUP")
            .output()
            .unwrap();
        assert!(!output.status.success(), "{test} passed without setup");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("REGISTER_TEST_SETUP"),
            "{test} did not report the missing setup code"
        );
    }
}
