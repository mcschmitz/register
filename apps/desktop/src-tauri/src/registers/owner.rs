use std::path::{Path, PathBuf};

use register_core::engine::{
    self, Ended, Error, Identity, KnownIdentity, Member, MemberId, MemberRights, OwnedRegister,
    OwnerAccessMode, OwnerDevices, OwnerSetup, RegisterId, RegisterInfo, Storage, StorageProvider,
    StorageSetup, TrashRetention, local,
};
use serde::{Deserialize, Serialize};

use super::{PickedFolder, Registers, State, lock};
use crate::problem::Problem;

/// After the owner's access was replaced.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnerAccessReplaced {
    pub register: RegisterInfo,
    /// What the storage's settings lack, in plain words.
    pub storage_problems: Vec<String>,
    /// False when the provider could not be asked whether the new access may invite and remove
    /// people.
    pub members_confirmed: bool,
}

/// The register a setup code for an existing register leads to, as the window shows it before
/// opening the register as its owner. The code stays here.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedDetails {
    pub check_id: u64,
    pub needs_pending_folder: bool,
    pub register_name: String,
    pub storage: Storage,
    /// Who the owner can be on this computer, most recently shared first.
    pub identities: Vec<KnownIdentity>,
    /// What the storage's settings lack, in plain words.
    pub storage_problems: Vec<String>,
    /// False when the provider could not be asked whether the access may invite and remove
    /// people.
    pub members_confirmed: bool,
}

/// Who the owner chose to be on this computer.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IdentityChoice {
    /// One of [`OwnedDetails::identities`].
    Known {
        member: MemberId,
    },
    New {
        name: String,
    },
}

#[derive(Default)]
pub(super) struct OwnerCheck {
    id: u64,
    pub(super) picked: PickedFolder,
    pending: Option<OwnerSetup>,
    checked: Option<(OwnerSetup, OwnedRegister)>,
}

impl OwnerCheck {
    fn reset(&mut self) {
        self.id += 1;
        self.picked = PickedFolder::default();
        self.pending = None;
        self.checked = None;
    }

    pub(super) fn require(&mut self, id: u64) -> Result<&mut Self, Problem> {
        if id == 0 || self.id != id {
            return Err(check_again());
        }
        Ok(self)
    }
}

fn check_again() -> Problem {
    Problem::new(
        "setup-code-invalid",
        "Check the setup code again before opening the register.",
    )
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupDetails {
    pub attempt_id: u64,
    pub storage: Storage,
}

#[derive(Default)]
pub(super) struct Setups {
    next_id: u64,
    creation: Option<Creation>,
    replacement: Option<Replacement>,
}

pub(super) struct Creation {
    id: u64,
    setup: OwnerSetup,
    pub(super) picked: PickedFolder,
}

struct Replacement {
    id: u64,
    setup: OwnerSetup,
    folder: PathBuf,
    register: RegisterId,
}

impl Setups {
    pub(super) fn creation(&mut self, id: u64) -> Result<&mut Creation, Problem> {
        self.creation
            .as_mut()
            .filter(|attempt| attempt.id == id)
            .ok_or_else(|| {
                Problem::new(
                    "setup-code-invalid",
                    "Paste the setup code again, then check it.",
                )
            })
    }
}

impl Registers {
    fn setup(&self, code: &str) -> Result<OwnerSetup, Problem> {
        match (self.trial, code.is_empty()) {
            (true, true) => Ok(local::setup()),
            (true, false) => Err(Problem::trial_only()),
            (false, _) => Ok(OwnerSetup::parse(code).map_err(Error::from)?),
        }
    }

    pub fn check_setup_code(
        &self,
        code: &str,
        provider: Option<StorageProvider>,
    ) -> Result<SetupDetails, Problem> {
        let mut attempts = lock(&self.setups);
        attempts.creation = None;
        let setup = self.setup(code)?;
        let storage = Storage::of(&setup.location);
        if !self.trial {
            let provider = provider.ok_or_else(check_again)?;
            if storage.provider != provider {
                return Err(Problem::new(
                    "setup-code-invalid",
                    format!("Paste the setup code from {}.", provider.plain_name()),
                ));
            }
        }
        attempts.next_id += 1;
        let attempt_id = attempts.next_id;
        attempts.creation = Some(Creation {
            id: attempt_id,
            setup,
            picked: PickedFolder::default(),
        });
        Ok(SetupDetails {
            attempt_id,
            storage,
        })
    }

    pub fn forget_setup_code(&self, id: u64) {
        let mut attempts = lock(&self.setups);
        attempts.creation.take_if(|attempt| attempt.id == id);
        attempts.replacement.take_if(|attempt| attempt.id == id);
    }

    /// How to get a setup code for a register the owner has on another computer, or had on a
    /// lost one, for this computer named `computer`. With `ReplaceAll`, making it ends their
    /// owner access everywhere else.
    pub fn owned_register_setup(
        &self,
        provider: StorageProvider,
        mode: OwnerAccessMode,
        computer: Option<&str>,
    ) -> Result<StorageSetup, Problem> {
        Ok(engine::owner_access_steps(provider, mode, computer)?)
    }

    /// Reserve the check before the lookup so Back can discard even a pending result.
    pub fn begin_owned_check(&self, code: &str) -> Result<u64, Problem> {
        let mut check = lock(&self.owned);
        check.reset();
        check.pending = Some(match self.trial {
            true => local::setup(),
            false => OwnerSetup::parse(code).map_err(Error::from)?,
        });
        Ok(check.id)
    }

    pub fn forget_owned_check(&self, check_id: u64) {
        let mut check = lock(&self.owned);
        if check.id == check_id {
            check.reset();
        }
    }

    /// Where the code leads and who the owner can be. Refused for any register in the list.
    pub async fn check_owned_setup_code(&self, check_id: u64) -> Result<OwnedDetails, Problem> {
        let setup = lock(&self.owned)
            .require(check_id)?
            .pending
            .take()
            .ok_or_else(check_again)?;
        let owned = self
            .engine
            .owned_register_before_choosing_folder(&setup)
            .await?;
        self.not_listed(owned.register)?;
        let details = OwnedDetails {
            check_id,
            needs_pending_folder: owned.needs_pending_folder,
            register_name: owned.register_name.clone(),
            storage: owned.storage.clone(),
            identities: owned.identities.clone(),
            storage_problems: (owned.storage_problems.iter())
                .map(ToString::to_string)
                .collect(),
            members_confirmed: owned.member_rights == MemberRights::Confirmed,
        };
        lock(&self.owned).require(check_id)?.checked = Some((setup, owned));
        Ok(details)
    }

    /// Opens the register shown by `check_id`, as its owner, in `folder`, a
    /// folder the person picked. Uses what the check found about who the owner can be and
    /// checks everything else again. The code is kept when this fails, to try again.
    pub async fn open_as_owner(
        &self,
        check_id: u64,
        me: IdentityChoice,
        folder: &Path,
    ) -> Result<OwnerAccessReplaced, Problem> {
        let _saving = self.saving.lock().await;
        let picked = lock(&self.owned)
            .require(check_id)?
            .picked
            .require(folder)?;
        let folder = self.new_register_folder(picked)?;
        let (setup, owned) = lock(&self.owned)
            .require(check_id)?
            .checked
            .take()
            .ok_or_else(check_again)?;
        let me = match me {
            IdentityChoice::Known { member } => Identity::Known(member),
            IdentityChoice::New { name } => Identity::New(name),
        };
        let opened = async {
            self.not_listed(owned.register)?;
            self.engine
                .open_as_owner(&setup, Some(&owned), &me, &folder)
                .await
                .map_err(|error| match error {
                    Error::AlreadyOnThisComputer | Error::AlreadyARegister(_) | Error::OtherRegister
                        if owned.needs_pending_folder =>
                    {
                        Problem::new(
                            "already-on-this-computer",
                            "Choose the same folder and use the same setup code as when you first tried to open this register.",
                        )
                    }
                    other => Problem::from(other),
                })
        }
        .await
        .inspect_err(|_| {
            if let Ok(check) = lock(&self.owned).require(check_id) {
                check.checked = Some((setup, owned));
            }
        })?;
        self.forget_owned_check(check_id);
        let members_confirmed = opened.member_rights == MemberRights::Confirmed;
        let storage_problems = (opened.storage_problems.iter())
            .map(ToString::to_string)
            .collect();
        Ok(OwnerAccessReplaced {
            register: self.add(folder, opened.register),
            storage_problems,
            members_confirmed,
        })
    }

    /// For the owner of the register in `folder`, which is in the list: how to get a setup code
    /// that gives this computer, named `computer`, owner access again.
    pub fn owner_access_setup(
        &self,
        folder: &Path,
        mode: OwnerAccessMode,
        computer: Option<&str>,
    ) -> Result<StorageSetup, Problem> {
        let folder = self.listed(folder)?;
        Ok(self.engine.owner_access_setup(&folder, mode, computer)?)
    }

    pub fn check_owner_setup_code(&self, folder: &Path, code: &str) -> Result<u64, Problem> {
        let mut attempts = lock(&self.setups);
        attempts.replacement = None;
        let folder = self.listed(folder)?;
        let register = engine::register_in(&folder)?;
        let setup = self.setup(code)?;
        attempts.next_id += 1;
        let id = attempts.next_id;
        attempts.replacement = Some(Replacement {
            id,
            setup,
            folder,
            register,
        });
        Ok(id)
    }

    pub async fn replace_owner_access(
        &self,
        id: u64,
        folder: &Path,
    ) -> Result<OwnerAccessReplaced, Problem> {
        let _saving = self.saving.lock().await;
        let folder = self.listed(folder)?;
        let register = engine::register_in(&folder)?;
        let setup = lock(&self.setups)
            .replacement
            .as_ref()
            .filter(|attempt| {
                attempt.id == id && attempt.folder == folder && attempt.register == register
            })
            .map(|attempt| attempt.setup.clone())
            .ok_or_else(|| Problem::new("setup-code-invalid", "Paste the new setup code again."))?;
        let replaced = self.engine.replace_owner_access(&folder, &setup).await?;
        self.forget_setup_code(id);
        let members_confirmed = replaced.member_rights == MemberRights::Confirmed;
        let info = self.reopened(&folder, replaced.register);
        Ok(OwnerAccessReplaced {
            register: info,
            members_confirmed,
            storage_problems: (replaced.storage_problems.iter())
                .map(ToString::to_string)
                .collect(),
        })
    }

    pub async fn create(
        &self,
        id: u64,
        name: &str,
        my_name: &str,
        folder: &Path,
        trash_retention: TrashRetention,
    ) -> Result<RegisterInfo, Problem> {
        let _saving = self.saving.lock().await;
        let (setup, picked) = {
            let mut attempts = lock(&self.setups);
            let attempt = attempts.creation(id)?;
            (attempt.setup.clone(), attempt.picked.require(folder)?)
        };
        let folder = self.new_register_folder(picked)?;
        let register = (self.engine)
            .create_register(&setup, name, my_name, &folder)
            .await?;
        self.forget_setup_code(id);
        // The register exists either way; if this fails it keeps the default, which the owner
        // sees and can change in its settings.
        if trash_retention != TrashRetention::DEFAULT {
            let _ = register.set_trash_retention(trash_retention).await;
        }
        Ok(self.add(folder, register))
    }

    /// For the owner: who has access besides them.
    pub async fn members(&self, id: RegisterId) -> Result<Vec<Member>, Problem> {
        Ok(self.get(id)?.members().await?)
    }

    /// For the owner: the computers with owner access.
    pub async fn owner_devices(&self, id: RegisterId) -> Result<OwnerDevices, Problem> {
        Ok(self.get(id)?.owner_devices().await?)
    }

    /// For the owner: ends one computer's owner access. After ending this computer's, the
    /// register stays in the list without access, as after losing it.
    pub async fn end_owner_device(&self, id: RegisterId, device: &str) -> Result<Ended, Problem> {
        let ended = self.get(id)?.end_owner_device(device).await?;
        if ended == Ended::ThisComputer {
            let folder = (lock(&self.entries).iter()).find_map(|entry| match &entry.state {
                State::Open { register, .. } if register.info().id == id => {
                    Some(entry.folder.clone())
                }
                _ => None,
            });
            if let Some(folder) = folder {
                let fresh = self.entry(folder.clone());
                if let Some(entry) = (lock(&self.entries).iter_mut()).find(|e| e.folder == folder) {
                    *entry = fresh;
                }
                self.saved();
            }
        }
        Ok(ended)
    }

    /// For the owner: deletes the member's access at the storage provider.
    pub async fn remove_access(&self, id: RegisterId, member: MemberId) -> Result<(), Problem> {
        Ok(self.get(id)?.revoke(member).await?)
    }
}
