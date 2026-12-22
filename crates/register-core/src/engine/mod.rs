//! The one way an application uses the engine: open, create or join a register folder, then
//! work with its projects through [`Register`]. Applications never pick ignore rules, take
//! locks or combine the other modules themselves.

mod activity;
mod error;
pub mod local;
mod maintenance;
mod mode;
mod progress;
mod projects;
mod view;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

pub use activity::{
    Activity, ActivityUpdate, LatestVersion, Monitor, NewerVersion, ProjectActivity, SharedVersion,
};
pub use error::{Error, Result};
pub use mode::{Operation, StorageMode};
pub use progress::{OnProgress, Phase, Progress};
pub use view::{
    AbsentAnswer, AbsentFiles, AddingProject, Applied, BackupInfo, ChangeCounts, ChangePreview,
    ComparedFile, Conflict, ConflictChoice, ErasePreview, FileChange, FileChangeKind, FileProblem,
    FolderComparison, InviteDetails, KnownIdentity, LiveSetInfo, Member, NewFolder, ProblemReason,
    ProjectDetail, ProjectList, ProjectStatus, ProjectStorage, ProjectSummary, RegisterInfo,
    RegisterStorage, Restored, Settled, SharePreview, StagedContent, Storage, StorageProvider,
    StorageSetup, StorageUsage, UnreadableProject, UnreadableVersion, VersionInfo,
};

pub use crate::access::{InviteCode, InviteError, Keychain, MemoryKeychain, OsKeychain};
pub use crate::activity::{Control, Settings};
pub use crate::model::{Author, MemberId, ProjectId, RegisterId, RelPath, TrashRetention};
pub use crate::profile::{LiveVersion, Warning};
pub use crate::provision::{
    BucketProblem, Ended, EndingTakesEffect, Identity, MemberAccess, MemberRights, OwnerAccessMode,
    OwnerDevice, OwnerDevices, OwnerSetup, Provisioner, SetupCodeError,
};
pub use crate::store::{Credential, RemoteLocation, RemoteStore, Secret};
pub use crate::synced::SyncService;
pub use crate::timestamp::Timestamp;

use crate::access::{self, LocalConfig, RegisterConfig, Role};
use crate::maintenance::Maintenance;
use crate::provision::{self, ProvisionError, amazon, google};
use crate::store::{Bucket, StoreError};
use crate::versions;
use mode::{InBucket, Mode};

/// Reaches a register's storage and, for the owner, the account at the storage provider.
/// [`Cloud`] is the real one; tests substitute local folders and fakes.
pub trait Provider: Send + Sync {
    fn store(
        &self,
        location: &RemoteLocation,
        credential: &Credential,
    ) -> Result<RemoteStore, StoreError>;

    fn provisioner(
        &self,
        location: &RemoteLocation,
        admin: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Cloud;

impl Provider for Cloud {
    fn store(
        &self,
        location: &RemoteLocation,
        credential: &Credential,
    ) -> Result<RemoteStore, StoreError> {
        RemoteStore::connect(location, credential)
    }

    fn provisioner(
        &self,
        location: &RemoteLocation,
        admin: &Credential,
    ) -> Result<Box<dyn Provisioner>, ProvisionError> {
        provision::provisioner(location, admin)
    }
}

/// How the owner sets up storage at `provider`. `computer` names this computer for the owner's
/// other computers, where the provider takes the name there.
pub fn storage_setup(provider: StorageProvider, computer: Option<&str>) -> Result<StorageSetup> {
    match provider {
        StorageProvider::Google => Ok(StorageSetup {
            provider,
            url: google::CLOUD_SHELL_URL.to_owned(),
            command: google::setup_command(),
        }),
        StorageProvider::Amazon => Ok(StorageSetup {
            provider,
            url: amazon::CLOUD_SHELL_URL.to_owned(),
            command: named(amazon::setup_command(), computer)?,
        }),
        StorageProvider::Azure => Err(Error::Unsupported),
    }
}

/// An Amazon setup command that also names the computer it makes owner access for.
fn named(command: String, computer: Option<&str>) -> Result<String> {
    // JavaScript trim() includes the byte order mark and excludes NEXT LINE.
    let name = computer
        .unwrap_or_default()
        .trim_matches(|c: char| c == '\u{feff}' || (c.is_whitespace() && c != '\u{85}'));
    if name.is_empty() {
        return Ok(command);
    }
    let option = amazon::name_option(name).ok_or(Error::InvalidComputerName)?;
    Ok(format!("{command} {option}"))
}

/// The ways the owner can get fresh owner access to storage at `provider`, for this computer
/// or another one.
pub fn owner_access_modes(provider: StorageProvider) -> &'static [OwnerAccessMode] {
    match provider {
        StorageProvider::Google => &[OwnerAccessMode::ReplaceAll],
        StorageProvider::Amazon => &[OwnerAccessMode::ReplaceAll, OwnerAccessMode::AddOne],
        StorageProvider::Azure => &[],
    }
}

/// How the owner gets a setup code with fresh owner access to their storage at `provider`, to
/// open a register they own on a computer that does not have it, named `computer` as in
/// [`storage_setup`].
pub fn owner_access_steps(
    provider: StorageProvider,
    mode: OwnerAccessMode,
    computer: Option<&str>,
) -> Result<StorageSetup> {
    owner_access_steps_at(provider, None, mode, computer)
}

/// `bucket` names the storage when it is known; otherwise the steps find it.
fn owner_access_steps_at(
    provider: StorageProvider,
    bucket: Option<&str>,
    mode: OwnerAccessMode,
    computer: Option<&str>,
) -> Result<StorageSetup> {
    if !owner_access_modes(provider).contains(&mode) {
        return Err(Error::Unsupported);
    }
    match provider {
        StorageProvider::Google => Ok(StorageSetup {
            provider,
            url: google::CLOUD_SHELL_URL.to_owned(),
            command: google::replace_owner_key_command(bucket).ok_or(Error::InvalidLocation)?,
        }),
        StorageProvider::Amazon => Ok(StorageSetup {
            provider,
            url: amazon::CLOUD_SHELL_URL.to_owned(),
            command: named(
                amazon::owner_access_command(mode, bucket).ok_or(Error::InvalidLocation)?,
                computer,
            )?,
        }),
        StorageProvider::Azure => Err(Error::Unsupported),
    }
}

/// The register in `folder`, also while its setup is pending. Changes nothing and needs no access.
pub fn register_in(folder: &Path) -> Result<RegisterId> {
    match LocalConfig::load_pending(folder)? {
        Some(pending) => Ok(pending.register()),
        None => Ok(LocalConfig::load(folder)?.register()),
    }
}

/// What a setup code for an existing register leads to, for showing before opening the register
/// as its owner on this computer. Holds nothing secret.
#[derive(Clone)]
pub struct OwnedRegister {
    pub register: RegisterId,
    pub needs_pending_folder: bool,
    pub register_name: String,
    pub storage: Storage,
    /// Who the owner can be on this computer, most recently shared first.
    pub identities: Vec<KnownIdentity>,
    /// Settings the storage should have and lacks, for the owner to restore at the provider.
    pub storage_problems: Vec<BucketProblem>,
    /// Unconfirmed when the provider could not be asked whether the access may invite and
    /// remove members.
    pub member_rights: MemberRights,
    checked: provision::OwnedRegister,
}

/// A register opened with owner access from a new setup code: on the computer that lost it, or
/// on another one.
pub struct OwnerAccessReplaced {
    pub register: Register,
    /// Settings the storage should have and lacks, for the owner to restore at the provider.
    pub storage_problems: Vec<BucketProblem>,
    /// Unconfirmed when the provider could not be asked whether the new access may invite and
    /// remove members.
    pub member_rights: MemberRights,
}

/// One per application. Holds where credentials are kept and how storage is reached.
#[derive(Clone)]
pub struct Engine {
    keychain: Arc<dyn Keychain>,
    provider: Arc<dyn Provider>,
}

impl Engine {
    pub fn new(keychain: Arc<dyn Keychain>, provider: Arc<dyn Provider>) -> Self {
        Self { keychain, provider }
    }

    /// The operating system's keychain and the real storage providers.
    pub fn system() -> Self {
        Self::new(Arc::new(OsKeychain), Arc::new(Cloud))
    }

    /// Opens a register folder this computer created or joined. Fails with
    /// [`Error::NotJoined`] when the keychain has no access for it, and with
    /// [`Error::Unfinished`] or [`Error::JoinAgainUnfinished`] while a config is pending.
    /// The kind of storage is decided first: a register in a synced folder never touches the
    /// keychain, a storage provider or anything that erases.
    pub fn open(&self, folder: &Path) -> Result<Register> {
        let config = match LocalConfig::load(folder)? {
            LocalConfig::Bucket(config) => config,
            LocalConfig::SyncedFolder(config) => {
                return Ok(self.register(folder, Mode::SyncedFolder(Box::new(config))));
            }
        };
        let credential = self.credential(&config)?;
        let store = self.provider.store(&config.location, &credential)?;
        let versions = versions::Register::new(folder, store, config.member.clone())
            .with_device(access::device_in(folder));
        let bucket = InBucket {
            maintenance: Arc::new(Maintenance::new(versions.clone())),
            versions,
            config,
        };
        Ok(self.register(folder, Mode::Bucket(Box::new(bucket))))
    }

    fn register(&self, folder: &Path, mode: Mode) -> Register {
        Register {
            root: folder.to_path_buf(),
            mode,
            engine: self.clone(),
            comparing: Arc::default(),
        }
    }

    /// Makes `folder` a new register in the storage a setup code describes, owned by this
    /// computer. When the storage's answer was unclear, `folder` keeps a pending register
    /// that calling this again with the same storage finishes.
    pub async fn create_register(
        &self,
        setup: &OwnerSetup,
        name: &str,
        my_name: &str,
        folder: &Path,
    ) -> Result<Register> {
        let provisioner = (self.provider).provisioner(&setup.location, &setup.credential)?;
        let store = self.provider.store(&setup.location, &setup.credential)?;
        provision::create_register(
            setup,
            name,
            my_name,
            folder,
            &*provisioner,
            &store,
            &*self.keychain,
        )
        .await?;
        self.open(folder)
    }

    /// For the owner of the register in `folder`: how to get a setup code that gives this
    /// computer owner access again, ending it on every computer or, where the storage offers it,
    /// leaving the owner's other computers theirs ([`owner_access_modes`]). Named `computer` as
    /// in [`storage_setup`]. Works without the old access.
    pub fn owner_access_setup(
        &self,
        folder: &Path,
        mode: OwnerAccessMode,
        computer: Option<&str>,
    ) -> Result<StorageSetup> {
        let config = RegisterConfig::load(folder)?;
        if config.role != Role::Owner {
            return Err(Error::NotOwner);
        }
        match &config.location.bucket {
            Bucket::Gcs { bucket } if config.location.prefix.is_empty() => {
                owner_access_steps_at(StorageProvider::Google, Some(bucket), mode, computer)
            }
            Bucket::S3 {
                bucket,
                endpoint: None,
                ..
            } if config.location.prefix.is_empty() => {
                owner_access_steps_at(StorageProvider::Amazon, Some(bucket), mode, computer)
            }
            _ => Err(Error::Unsupported),
        }
    }

    /// The register a setup code with owner access leads to, checked as
    /// [`Self::open_as_owner`] checks it. Changes nothing.
    pub async fn owned_register(&self, setup: &OwnerSetup) -> Result<OwnedRegister> {
        self.owner_preview(setup, false).await
    }

    /// Before picking a folder, matching saved access allows a preview that can only
    /// finish an interrupted opening in its pending folder.
    pub async fn owned_register_before_choosing_folder(
        &self,
        setup: &OwnerSetup,
    ) -> Result<OwnedRegister> {
        self.owner_preview(setup, true).await
    }

    async fn owner_preview(
        &self,
        setup: &OwnerSetup,
        before_choosing_folder: bool,
    ) -> Result<OwnedRegister> {
        let provisioner = (self.provider).provisioner(&setup.location, &setup.credential)?;
        let store = self.provider.store(&setup.location, &setup.credential)?;
        let owned = if before_choosing_folder {
            provision::before_choosing_folder(setup, &*provisioner, &store, &*self.keychain).await?
        } else {
            provision::owned_register(&*provisioner, &store, &*self.keychain).await?
        };
        Ok(OwnedRegister {
            register: owned.record.id,
            needs_pending_folder: owned.needs_pending_folder,
            register_name: owned.record.name.clone(),
            storage: Storage::of(&setup.location),
            identities: owned.identities.iter().cloned().map(Into::into).collect(),
            storage_problems: owned.checked.storage_problems.clone(),
            member_rights: owned.checked.member_rights,
            checked: owned,
        })
    }

    /// Opens the register a setup code with owner access leads to, as its owner, with `folder`
    /// as its folder on this computer, which does not have it yet. Nothing from another computer
    /// is needed, and nothing is written to the storage. `earlier`, what
    /// [`Self::owned_register`] found for the same setup code, saves reading the register's
    /// history again; everything else is checked again. When this stops part-way, doing it again
    /// in the same folder with the same setup code finishes it.
    pub async fn open_as_owner(
        &self,
        setup: &OwnerSetup,
        earlier: Option<&OwnedRegister>,
        me: &Identity,
        folder: &Path,
    ) -> Result<OwnerAccessReplaced> {
        let provisioner = (self.provider).provisioner(&setup.location, &setup.credential)?;
        let store = self.provider.store(&setup.location, &setup.credential)?;
        let (_, checked) = provision::open_as_owner(
            setup,
            earlier.map(|earlier| &earlier.checked),
            me,
            folder,
            &*provisioner,
            &store,
            &*self.keychain,
        )
        .await?;
        Ok(OwnerAccessReplaced {
            register: self.open(folder)?,
            storage_problems: checked.storage_problems,
            member_rights: checked.member_rights,
        })
    }

    /// For the owner of the register in `folder`: makes a new setup code for the same register
    /// this computer's owner access, then opens the register with it. Works without the old
    /// access, also when the folder cannot be opened for lack of it; when it fails, the old
    /// access stays.
    pub async fn replace_owner_access(
        &self,
        folder: &Path,
        setup: &OwnerSetup,
    ) -> Result<OwnerAccessReplaced> {
        let config = RegisterConfig::load(folder)?;
        let provisioner = (self.provider).provisioner(&setup.location, &setup.credential)?;
        let store = self.provider.store(&setup.location, &setup.credential)?;
        let checked =
            provision::replace_owner_access(&config, setup, &*provisioner, &store, &*self.keychain)
                .await?;
        Ok(OwnerAccessReplaced {
            register: self.open(folder)?,
            storage_problems: checked.storage_problems,
            member_rights: checked.member_rights,
        })
    }

    /// What `code` leads to, for showing before joining.
    pub fn invite_details(&self, code: &str, passphrase: Option<&Secret>) -> Result<InviteDetails> {
        let invite = InviteCode::parse(code)?.open(passphrase)?;
        Ok(InviteDetails {
            register: invite.register,
            register_name: invite.register_name,
            member: invite.member,
            storage: Storage::of(&invite.location),
        })
    }

    /// Joins the register an invite code points to, with `folder` as its local folder.
    pub async fn join_register(
        &self,
        code: &str,
        passphrase: Option<&Secret>,
        folder: &Path,
    ) -> Result<Register> {
        let invite = InviteCode::parse(code)?.open(passphrase)?;
        let store = self.provider.store(&invite.location, &invite.credential)?;
        match access::join(&invite, folder, &store, &*self.keychain).await {
            Ok(_) => self.open(folder),
            Err(access::AccessError::Store(StoreError::NotFound(_))) => Err(Error::WrongRegister),
            Err(e) => Err(e.into()),
        }
    }

    /// For a member of the register in `folder`: makes an invite code to the same register, in
    /// the same storage, this computer's access to it, then opens the register as the invited
    /// member. Works without the old access; when it fails, the old access stays.
    pub async fn join_again(
        &self,
        folder: &Path,
        code: &str,
        passphrase: Option<&Secret>,
    ) -> Result<Register> {
        let invite = InviteCode::parse(code)?.open(passphrase)?;
        let store = self.provider.store(&invite.location, &invite.credential)?;
        access::join_again(&invite, folder, &store, &*self.keychain).await?;
        self.open(folder)
    }

    fn credential(&self, config: &RegisterConfig) -> Result<Credential> {
        let entry = (self.keychain.get(config.register)?).ok_or(Error::NotJoined);
        match (entry.and_then(|entry| Ok(entry.credential()?)), config.role) {
            (Err(Error::NotJoined | Error::PasswordStorageDamaged), Role::Owner) => {
                Err(Error::OwnerAccessMissing)
            }
            (result, _) => result,
        }
    }
}

/// An open register folder, as used by the member this computer acts as.
#[derive(Clone)]
pub struct Register {
    root: PathBuf,
    mode: Mode,
    engine: Engine,
    /// Set to stop the comparison of a project's folder that is running.
    comparing: Arc<Mutex<HashMap<ProjectId, Arc<AtomicBool>>>>,
}

impl Register {
    pub fn info(&self) -> RegisterInfo {
        let folder = self.root.clone();
        match &self.mode {
            Mode::Bucket(bucket) => RegisterInfo {
                id: bucket.config.register,
                name: bucket.config.name.clone(),
                folder,
                me: bucket.config.member.clone(),
                is_owner: bucket.config.role == Role::Owner,
                storage: RegisterStorage::Bucket(Storage::of(&bucket.config.location)),
            },
            Mode::SyncedFolder(config) => RegisterInfo {
                id: config.register,
                name: config.name.clone(),
                folder,
                me: config.member.clone(),
                is_owner: false,
                storage: RegisterStorage::SyncedFolder {
                    service: config.service,
                    folder: config.shared_folder.clone(),
                },
            },
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where backups go, to show in the file manager.
    pub fn backups_folder(&self) -> PathBuf {
        self.root().join(access::LOCAL_DIR).join("backups")
    }

    /// For the owner: creates access for a new member and returns their invite code. With a
    /// passphrase the code only opens with it.
    pub async fn invite(&self, name: &str, passphrase: Option<&Secret>) -> Result<InviteCode> {
        Ok(self.invite_member(name, passphrase).await?.1)
    }

    /// Like [`Self::invite`], and also returns the new member's id so a caller that fails to
    /// deliver the code can revoke exactly that access. A passphrase that cannot be used
    /// revokes it here.
    pub async fn invite_member(
        &self,
        name: &str,
        passphrase: Option<&Secret>,
    ) -> Result<(MemberId, InviteCode)> {
        let bucket = self.bucket(Operation::ManageMembers)?;
        let provisioner = self.provisioner(bucket)?;
        let invite = provision::invite(&bucket.config, name, &*provisioner).await?;
        let member = invite.member.id;
        match invite.encode(passphrase) {
            Ok(code) => Ok((member, code)),
            Err(error) => {
                let _ = provisioner.revoke(member).await;
                Err(error.into())
            }
        }
    }

    /// For the owner: the members who have access.
    pub async fn members(&self) -> Result<Vec<Member>> {
        let bucket = self.bucket(Operation::ManageMembers)?;
        let members = self.provisioner(bucket)?.members().await?;
        Ok(members
            .into_iter()
            .map(|access| Member {
                id: access.member,
                name: access.name,
            })
            .collect())
    }

    /// For the owner: deletes a member's access at the provider.
    pub async fn revoke(&self, member: MemberId) -> Result<()> {
        let bucket = self.bucket(Operation::ManageMembers)?;
        Ok(self.provisioner(bucket)?.revoke(member).await?)
    }

    /// For the owner: the computers with owner access, this one marked.
    pub async fn owner_devices(&self) -> Result<OwnerDevices> {
        let bucket = self.bucket(Operation::ManageOwnerAccess)?;
        Ok(self.provisioner(bucket)?.owner_devices().await?)
    }

    /// For the owner: ends the owner access of one of [`Self::owner_devices`]. Ending this
    /// computer's also forgets it here, so the register no longer opens on this computer until
    /// it gets owner access again.
    pub async fn end_owner_device(&self, device: &str) -> Result<Ended> {
        let bucket = self.bucket(Operation::ManageOwnerAccess)?;
        let ended = (self.provisioner(bucket)?.end_owner_device(device)).await?;
        if ended == Ended::ThisComputer {
            self.engine.keychain.delete(bucket.config.register)?;
        }
        Ok(ended)
    }

    fn provisioner(&self, bucket: &InBucket) -> Result<Box<dyn Provisioner>> {
        bucket.owner_only()?;
        let admin = self.engine.credential(&bucket.config)?;
        Ok((self.engine.provider).provisioner(&bucket.config.location, &admin)?)
    }
}
