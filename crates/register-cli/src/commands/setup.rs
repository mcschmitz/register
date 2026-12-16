use register_core::engine::{self, Engine, Error, OwnerSetup, local};

use super::{passphrase, read_input};
use crate::Outcome;
use crate::args::{Cli, Command};
use crate::out::Out;

pub(super) async fn run(cli: &Cli, engine: &Engine, out: &Out) -> Outcome {
    match &cli.command {
        Command::SetupStorage { provider, computer } => {
            let setup = engine::storage_setup((*provider).into(), computer.as_deref())?;
            out.print(&setup, |s| {
                format!(
                    "Open {} and run:\n\n{}\n\nThen create the register with the setup code it prints.",
                    s.url, s.command
                )
            });
        }
        Command::Create { folder, name, me } => {
            let setup = match cli.local_storage {
                Some(_) => local::setup(),
                None => OwnerSetup::parse(&read_input("setup code")?).map_err(Error::from)?,
            };
            let register = engine.create_register(&setup, name, me, folder).await?;
            out.print(&register.info(), |info| format!("Created {}", info.name));
        }
        Command::Join { folder, check } => {
            let code = read_input("invite code")?;
            let passphrase = passphrase();
            if *check {
                let details = engine.invite_details(&code, passphrase.as_ref())?;
                out.print(&details, |d| {
                    format!(
                        "Joins {} as {}; its files are kept {}",
                        d.register_name,
                        d.member.name,
                        d.storage.describe()
                    )
                });
            } else {
                let register = engine
                    .join_register(&code, passphrase.as_ref(), folder)
                    .await?;
                out.print(&register.info(), |info| {
                    format!("Joined {} as {}", info.name, info.me.name)
                });
            }
        }
        Command::JoinAgain => {
            let code = read_input("invite code")?;
            let register = engine
                .join_again(&cli.register, &code, passphrase().as_ref())
                .await?;
            out.print(&register.info(), |info| {
                format!("Joined {} again as {}", info.name, info.me.name)
            });
        }
        _ => unreachable!("only the commands that make or join a register come here"),
    }
    Ok(())
}
