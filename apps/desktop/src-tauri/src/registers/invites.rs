use std::fs;
use std::io;
use std::path::Path;

use register_core::engine::{InviteCode, InviteDetails, RegisterId, RegisterInfo, Secret, local};
use serde::{Deserialize, Serialize};

use super::{Registers, lock};
use crate::passphrase;
use crate::problem::Problem;

pub(super) struct PendingInvite {
    code: Secret,
    passphrase: Option<Secret>,
}

/// An invite the owner just made, kept until they have copied or saved it.
pub(super) struct CreatedInvite {
    register: String,
    member: String,
    code: InviteCode,
    passphrase: Option<Secret>,
}

/// What the window learns about an invite it asked for. The code itself stays here.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteMade {
    pub member: String,
    /// Shown once, to be sent separately from the code. Only the window's answer serializes it.
    #[serde(serialize_with = "expose_secret")]
    pub passphrase: Option<Secret>,
    pub code_length: usize,
}

fn expose_secret<S: serde::Serializer>(
    secret: &Option<Secret>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_some(&secret.as_ref().map(Secret::expose))
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InvitePart {
    Code,
    Passphrase,
}

impl Registers {
    /// For the owner: gives `name` access and keeps their invite code for
    /// [`Self::created_invite`]. With `passphrase`, Register makes one up.
    pub async fn invite(
        &self,
        id: RegisterId,
        name: &str,
        passphrase: bool,
    ) -> Result<InviteMade, Problem> {
        *lock(&self.created) = None;
        let register = self.get(id)?;
        let passphrase = match passphrase {
            true => Some(passphrase::generate()?),
            false => None,
        };
        let code = register.invite(name, passphrase.as_ref()).await?;
        let made = InviteMade {
            member: name.trim().to_owned(),
            passphrase: passphrase.clone(),
            code_length: code.expose().len(),
        };
        *lock(&self.created) = Some(CreatedInvite {
            register: register.info().name,
            member: made.member.clone(),
            code,
            passphrase,
        });
        Ok(made)
    }

    /// Part of the invite last made, for the clipboard.
    pub fn created_invite(&self, part: InvitePart) -> Result<Secret, Problem> {
        let created = lock(&self.created);
        let created = created.as_ref().ok_or_else(Problem::invite_gone)?;
        match part {
            InvitePart::Code => Ok(Secret::new(created.code.expose())),
            InvitePart::Passphrase => created.passphrase.clone().ok_or_else(Problem::invite_gone),
        }
    }

    /// A file name for the invite last made, from names the owner typed.
    pub fn created_invite_file_name(&self) -> Result<String, Problem> {
        let created = lock(&self.created);
        let created = created.as_ref().ok_or_else(Problem::invite_gone)?;
        Ok(invite_file_name(&created.register, &created.member))
    }

    /// Writes the invite code last made to `path`, readable only by this user where the system
    /// allows.
    pub fn save_created_invite(&self, path: &Path) -> Result<(), Problem> {
        let code = self.created_invite(InvitePart::Code)?;
        write_private(path, format!("{}\n", code.expose()).as_bytes()).map_err(|e| {
            Problem::new(
                "file-problem",
                format!(
                    "The invite couldn’t be saved there ({e}). Choose another place, or copy the \
                     code instead."
                ),
            )
        })
    }

    pub fn forget_created_invite(&self) {
        *lock(&self.created) = None;
    }

    /// Where an invite code leads. The code is kept for [`Self::join`] until the next check.
    pub fn check_invite(
        &self,
        code: &str,
        passphrase: Option<&str>,
    ) -> Result<InviteDetails, Problem> {
        let passphrase = passphrase.filter(|p| !p.is_empty()).map(Secret::new);
        *lock(&self.invite) = None;
        let details = self.engine.invite_details(code, passphrase.as_ref())?;
        if self.trial && !local::is_local(&details.storage) {
            return Err(Problem::trial_only());
        }
        *lock(&self.invite) = Some(PendingInvite {
            code: Secret::new(code),
            passphrase,
        });
        Ok(details)
    }

    pub fn forget_invite(&self) {
        *lock(&self.invite) = None;
    }

    /// Joins with the invite code last checked.
    pub async fn join(&self, folder: &Path) -> Result<RegisterInfo, Problem> {
        let folder = self.new_register_folder(folder)?;
        let invite = lock(&self.invite).take().ok_or_else(|| {
            Problem::new(
                "invite-code-invalid",
                "Paste the invite code again, then check where it leads.",
            )
        })?;
        let joined = (self.engine)
            .join_register(invite.code.expose(), invite.passphrase.as_ref(), &folder)
            .await;
        match joined {
            Ok(register) => Ok(self.add(folder, register)),
            Err(e) => {
                *lock(&self.invite) = Some(invite);
                Err(e.into())
            }
        }
    }

    /// For a member of the register in `folder`, which is in the list: makes the invite code last
    /// checked this computer's access to it, and opens the register as the invited member. The
    /// code is kept when this fails, to try again.
    pub async fn join_again(&self, folder: &Path) -> Result<RegisterInfo, Problem> {
        let folder = self.listed(folder)?;
        let invite = lock(&self.invite).take().ok_or_else(|| {
            Problem::new(
                "invite-code-invalid",
                "Paste the new invite code again, then check where it leads.",
            )
        })?;
        let joined = (self.engine)
            .join_again(&folder, invite.code.expose(), invite.passphrase.as_ref())
            .await;
        match joined {
            Ok(register) => Ok(self.reopened(&folder, register)),
            Err(e) => {
                *lock(&self.invite) = Some(invite);
                Err(e.into())
            }
        }
    }
}

/// Keeps letters, digits, spaces and dashes of names the owner typed, so the suggestion is a
/// valid file name everywhere.
fn invite_file_name(register: &str, member: &str) -> String {
    let clean = |name: &str| -> String {
        let kept: String = (name.chars())
            .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
            .take(40)
            .collect();
        kept.trim().to_owned()
    };
    match (clean(register), clean(member)) {
        (register, member) if !register.is_empty() && !member.is_empty() => {
            format!("Invite to {register} for {member}.txt")
        }
        (_, member) if !member.is_empty() => format!("Invite for {member}.txt"),
        _ => "Register invite.txt".to_owned(),
    }
}

/// On Unix the mode is set whether or not the file existed. Windows has no mode bits: a new file
/// takes the access rules of its folder and an existing one keeps its own.
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    io::Write::write_all(&mut file, bytes)
}
