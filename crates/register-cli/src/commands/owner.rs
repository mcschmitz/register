use std::io::Write;

use register_core::engine::{self, Engine, Error, OwnerSetup, Register, local};
use serde_json::json;

use crate::args::{Cli, Invite, OpenAsOwner, ReplaceOwnerAccess};
use crate::out::Out;
use crate::text::{OWN_SETUP_CODE_ONLY, devices_text, others_after};
use crate::{Failure, Input, Outcome};

impl ReplaceOwnerAccess {
    pub(super) async fn run(
        &self,
        cli: &Cli,
        engine: &Engine,
        out: &Out,
        mut input: Input<'_>,
    ) -> Outcome {
        match self {
            Self {
                steps: true,
                keep_others,
                computer,
            } => {
                let mode = owner_access_mode(*keep_others);
                let setup = engine.owner_access_setup(&cli.register, mode, computer.as_deref())?;
                out.print(&setup, |s| {
                    format!(
                        "Open {} and run:\n\n{}\n\n{} Then run `register replace-owner-access` with \
                         the setup code it prints.",
                        s.url,
                        s.command,
                        others_after(mode)
                    )
                });
            }
            Self { steps: false, .. } => {
                let setup = match cli.local_storage {
                    Some(_) => local::setup(),
                    None => OwnerSetup::parse(input.read_code("new setup code")?.expose())
                        .map_err(Error::from)?,
                };
                let replaced = engine.replace_owner_access(&cli.register, &setup).await?;
                let done = format!(
                    "Replaced the owner access of {}",
                    replaced.register.info().name
                );
                out.owner_access_replaced(&replaced, done);
            }
        }
        Ok(())
    }
}

impl OpenAsOwner {
    pub(super) async fn run(
        &self,
        cli: &Cli,
        engine: &Engine,
        out: &Out,
        mut input: Input<'_>,
    ) -> Outcome {
        match self {
            Self {
                steps: true,
                provider,
                keep_others,
                computer,
                ..
            } => {
                let mode = owner_access_mode(*keep_others);
                let setup =
                    engine::owner_access_steps((*provider).into(), mode, computer.as_deref())?;
                out.print(&setup, |s| {
                    format!(
                        "Open {} and run:\n\n{}\n\n{} Then run `register open-as-owner FOLDER \
                         --check` with the setup code it prints.",
                        s.url,
                        s.command,
                        others_after(mode)
                    )
                });
            }
            Self {
                folder: Some(folder),
                check,
                as_member,
                me,
                ..
            } => {
                let me = match (as_member, me) {
                    (Some(id), _) => Some(engine::Identity::Known(engine::MemberId(
                        ulid::Ulid::from_string(id)
                            .map_err(|_| Failure::Command(format!("{id:?} is not a member id")))?,
                    ))),
                    (None, Some(name)) => Some(engine::Identity::New(name.clone())),
                    (None, None) if *check => None,
                    (None, None) => {
                        return Err(Failure::Command(
                            "choose who you are with --as MEMBER_ID or --me NAME; --check lists \
                             the names this register's history shows"
                                .into(),
                        ));
                    }
                };
                let setup = match cli.local_storage {
                    Some(_) => local::setup(),
                    None => {
                        if input.terminal {
                            eprintln!("{OWN_SETUP_CODE_ONLY}");
                        }
                        OwnerSetup::parse(input.read_code("setup code")?.expose())
                            .map_err(Error::from)?
                    }
                };
                match me {
                    Some(me) => {
                        let opened = engine.open_as_owner(&setup, None, &me, folder).await?;
                        let info = opened.register.info();
                        let done = format!(
                            "Opened {} as its owner on this computer, as {}",
                            info.name, info.me.name
                        );
                        out.owner_access_replaced(&opened, done);
                    }
                    None => out.owned_register(&engine.owned_register(&setup).await?),
                }
            }
            Self { .. } => unreachable!("clap requires a folder without --steps"),
        }
        Ok(())
    }
}

impl Invite {
    pub(super) async fn run(&self, register: &Register, out: &Out, input: Input<'_>) -> Outcome {
        let Self { name, file } = self;
        let shown = file
            .to_str()
            .ok_or_else(|| Failure::Command("the file name must be plain text (UTF-8)".into()))?;
        let mut target = create_private(file)?;
        let (member, code) = match register.invite_member(name, input.passphrase).await {
            Ok(made) => made,
            Err(error) => {
                drop(target);
                let _ = std::fs::remove_file(file);
                return Err(error.into());
            }
        };
        if let Err(error) = writeln!(target, "{}", code.expose()).and_then(|()| target.sync_all()) {
            drop(target);
            let _ = std::fs::remove_file(file);
            return Err(Failure::Command(match register.revoke(member).await {
                Ok(()) => {
                    format!("could not write {shown}: {error}. The new access was removed.")
                }
                Err(revoke) => format!(
                    "could not write {shown}: {error}. The new access could not be removed \
                     either ({revoke}); remove member {} with `register revoke`.",
                    member.0
                ),
            }));
        }
        out.print(&json!({ "file": shown }), |_| {
            format!("Wrote the invite code to {shown}")
        });
        Ok(())
    }
}

pub(super) async fn members(register: &Register, out: &Out) -> Outcome {
    let members = register.members().await?;
    out.print(&members, |members| {
        let lines: Vec<String> = (members.iter())
            .map(|m| format!("{}  {}", m.id, m.name))
            .collect();
        lines.join("\n")
    });
    Ok(())
}

pub(super) async fn revoke(register: &Register, member: &str, out: &Out) -> Outcome {
    let id = ulid::Ulid::from_string(member)
        .map_err(|_| Failure::Command(format!("{member:?} is not a member id")))?;
    register.revoke(engine::MemberId(id)).await?;
    out.print(&json!({}), |_| "Revoked".into());
    Ok(())
}

pub(super) async fn devices(register: &Register, out: &Out) -> Outcome {
    let devices = register.owner_devices().await?;
    out.print(&devices, devices_text);
    Ok(())
}

pub(super) async fn end_device(register: &Register, device: &str, out: &Out) -> Outcome {
    let ended = register.end_owner_device(device).await?;
    out.print(&json!({ "ended": ended }), |_| match ended {
        engine::Ended::AnotherComputer => format!("Ended the owner access of {device}"),
        engine::Ended::ThisComputer => "This computer is no longer one of the owner's. \
            The register opens here again once you add this computer in the storage \
            provider's terminal: `register replace-owner-access --steps --keep-others` \
            shows the command, which leaves your other computers their owner access."
            .into(),
    });
    Ok(())
}

/// Fails when the file exists, so an earlier invite is never overwritten. Opened before the
/// member is made, so a bad path leaves no access behind.
fn create_private(path: &std::path::Path) -> Result<std::fs::File, Failure> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .map_err(|e| Failure::Command(format!("could not create {}: {e}", path.display())))
}

fn owner_access_mode(keep_others: bool) -> engine::OwnerAccessMode {
    match keep_others {
        true => engine::OwnerAccessMode::AddOne,
        false => engine::OwnerAccessMode::ReplaceAll,
    }
}
