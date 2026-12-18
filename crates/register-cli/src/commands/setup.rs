use register_core::engine::{self, Engine, Error, OwnerSetup, local};

use crate::args::{Cli, Create, Join, SetupStorage};
use crate::out::Out;
use crate::{Input, Outcome};

impl SetupStorage {
    pub(super) fn run(&self, out: &Out) -> Outcome {
        let Self { provider, computer } = self;
        let setup = engine::storage_setup((*provider).into(), computer.as_deref())?;
        out.print(&setup, |s| {
            format!(
                "Open {} and run:\n\n{}\n\nThen create the register with the setup code it prints.",
                s.url, s.command
            )
        });
        Ok(())
    }
}

impl Create {
    pub(super) async fn run(
        &self,
        cli: &Cli,
        engine: &Engine,
        out: &Out,
        mut input: Input<'_>,
    ) -> Outcome {
        let Self { folder, name, me } = self;
        let setup = match cli.local_storage {
            Some(_) => local::setup(),
            None => {
                OwnerSetup::parse(input.read_code("setup code")?.expose()).map_err(Error::from)?
            }
        };
        let register = engine.create_register(&setup, name, me, folder).await?;
        out.print(&register.info(), |info| format!("Created {}", info.name));
        Ok(())
    }
}

impl Join {
    pub(super) async fn run(&self, engine: &Engine, out: &Out, mut input: Input<'_>) -> Outcome {
        let Self { folder, check } = self;
        let code = input.read_code("invite code")?;
        if *check {
            let details = engine.invite_details(code.expose(), input.passphrase)?;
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
                .join_register(code.expose(), input.passphrase, folder)
                .await?;
            out.print(&register.info(), |info| {
                format!("Joined {} as {}", info.name, info.me.name)
            });
        }
        Ok(())
    }
}

pub(super) async fn join_again(
    cli: &Cli,
    engine: &Engine,
    out: &Out,
    mut input: Input<'_>,
) -> Outcome {
    let code = input.read_code("invite code")?;
    let register = engine
        .join_again(&cli.register, code.expose(), input.passphrase)
        .await?;
    out.print(&register.info(), |info| {
        format!("Joined {} again as {}", info.name, info.me.name)
    });
    Ok(())
}
