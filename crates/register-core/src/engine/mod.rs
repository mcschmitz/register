//! The one way an application uses the engine: open, create or join a register folder, then
//! work with its projects through [`Register`]. Applications never pick ignore rules, take
//! locks or combine the other modules themselves.

mod activity;
mod error;
pub mod local;
mod maintenance;
mod progress;
mod projects;
mod view;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use activity::{
    Activity, ActivityUpdate, LatestVersion, Monitor, NewerVersion, ProjectActivity,
};
pub use error::{Error, Result};
pub use progress::{OnProgress, Phase, Progress};
pub use view::{
    Applied, BackupInfo, BlockingVersion, ChangeCounts, ChangePreview, Conflict, ConflictChoice,
    ErasePreview, ErasedVersions, FileChange, FileChangeKind, FileProblem, InviteDetails,
    LiveSetInfo, Member, NewFolder, ProblemReason, ProjectDetail, ProjectList, ProjectStatus,
    ProjectStorage, ProjectSummary, RegisterInfo, Restored, SharePreview, StagedContent, Storage,
    StorageProvider, StorageSetup, StorageUsage, UnreadableProject, UnreadableVersion, VersionInfo,
};

pub use crate::access::{InviteCode, InviteError, Keychain, MemoryKeychain, OsKeychain};
pub use crate::activity::{Control, Settings};
pub use crate::model::{Author, MemberId, ProjectId, RegisterId, RelPath};
pub use crate::profile::{LiveVersion, Warning};
pub use crate::provision::{BucketProblem, MemberAccess, OwnerSetup, Provisioner, SetupCodeError};
pub use crate::store::{Credential, RemoteLocation, RemoteStore, Secret};

use crate::access::{self, RegisterConfig, Role};
use crate::maintenance::Maintenance;
use crate::provision::{self, ProvisionError, google};
use crate::store::StoreError;
use crate::versions;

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

/// How the owner sets up storage at `provider`.
pub fn storage_setup(provider: StorageProvider) -> Result<StorageSetup> {
    match provider {
        StorageProvider::Google => Ok(StorageSetup {
            url: google::CLOUD_SHELL_URL.to_owned(),
            command: google::setup_command(),
        }),
        StorageProvider::Amazon | StorageProvider::Azure => Err(Error::Unsupported),
    }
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
    /// [`Error::NotJoined`] when the keychain has no access for it.
    pub fn open(&self, folder: &Path) -> Result<Register> {
        let config = RegisterConfig::load(folder)?;
        let credential = self.credential(&config)?;
        let store = self.provider.store(&config.location, &credential)?;
        let versions = versions::Register::new(folder, store, config.member.clone());
        Ok(Register {
            maintenance: Arc::new(Maintenance::new(versions.clone())),
            versions,
            config,
            engine: self.clone(),
        })
    }

    /// Makes `folder` a new register in the storage a setup code describes, owned by this
    /// computer.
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

    fn credential(&self, config: &RegisterConfig) -> Result<Credential> {
        let entry = (self.keychain.get(config.register)?).ok_or(Error::NotJoined)?;
        Ok(entry.credential()?)
    }
}

/// An open register folder, as used by the member this computer acts as.
#[derive(Clone)]
pub struct Register {
    config: RegisterConfig,
    versions: versions::Register,
    maintenance: Arc<Maintenance>,
    engine: Engine,
}

impl Register {
    pub fn info(&self) -> RegisterInfo {
        RegisterInfo {
            id: self.config.register,
            name: self.config.name.clone(),
            folder: self.root().to_path_buf(),
            me: self.config.member.clone(),
            is_owner: self.config.role == Role::Owner,
            storage: Storage::of(&self.config.location),
        }
    }

    pub fn root(&self) -> &Path {
        self.versions.root()
    }

    /// Where backups go, to show in the file manager.
    pub fn backups_folder(&self) -> PathBuf {
        self.root().join(access::LOCAL_DIR).join("backups")
    }

    /// For the owner: creates access for a new member and returns their invite code. With a
    /// passphrase the code only opens with it.
    pub async fn invite(&self, name: &str, passphrase: Option<&Secret>) -> Result<InviteCode> {
        let provisioner = self.provisioner()?;
        let invite = provision::invite(&self.config, name, &*provisioner).await?;
        Ok(invite.encode(passphrase)?)
    }

    /// For the owner: the members who have access.
    pub async fn members(&self) -> Result<Vec<Member>> {
        let members = self.provisioner()?.members().await?;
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
        Ok(self.provisioner()?.revoke(member).await?)
    }

    fn provisioner(&self) -> Result<Box<dyn Provisioner>> {
        if self.config.role != Role::Owner {
            return Err(Error::NotOwner);
        }
        let admin = self.engine.credential(&self.config)?;
        Ok((self.engine.provider).provisioner(&self.config.location, &admin)?)
    }
}
