mod compare;
mod leftovers;
mod owner;
mod projects;
mod setup;

use std::collections::BTreeMap;
use std::io::{IsTerminal, Read};
use std::sync::Arc;

use register_core::engine::{
    self, ConflictChoice, Engine, ProjectId, Register, RelPath, Secret, local,
};

use crate::args::{Cli, Command};
use crate::out::{Out, Reported};
use crate::{Failure, Outcome};

/// Read by `join` and `invite`; a passphrase on the command line would end up in shell history.
const PASSPHRASE_VARIABLE: &str = "REGISTER_PASSPHRASE";

pub(super) async fn run(cli: &Cli) -> Outcome {
    let engine = match (&cli.local_storage, &cli.local_keychain) {
        (Some(storage), Some(keys)) => Engine::new(
            Arc::new(local::Keys(keys.clone())),
            Arc::new(local::Folder(storage.clone())),
        ),
        _ => Engine::system(),
    };
    let out = if cli.json { Out::Json } else { Out::Text };
    run_with(cli, &engine, &out, read_input, passphrase).await
}

pub(super) async fn run_with(
    cli: &Cli,
    engine: &Engine,
    out: &Out,
    input: impl FnOnce(&str) -> Result<String, Failure>,
    passphrase: fn() -> Option<Secret>,
) -> Outcome {
    let progress = |progress: engine::Progress| out.progress(progress);
    let progress = Reported::new(&progress);
    let progress = &|p| progress.report(p);
    match &cli.command {
        Command::SetupStorage(args) => args.run(out)?,
        Command::Create(args) => args.run(cli, engine, out, input).await?,
        Command::Join(args) => args.run(engine, out, input, passphrase().as_ref()).await?,
        Command::JoinAgain => setup::join_again(cli, engine, out, passphrase().as_ref()).await?,
        Command::ReplaceOwnerAccess(args) => args.run(cli, engine, out).await?,
        Command::OpenAsOwner(args) => args.run(cli, engine, out).await?,
        command => {
            let register = engine.open(&cli.register)?;
            on_register(&register, command, out, progress, passphrase).await?;
        }
    }
    Ok(())
}

async fn on_register(
    register: &Register,
    command: &Command,
    out: &Out,
    progress: engine::OnProgress<'_>,
    passphrase: fn() -> Option<Secret>,
) -> Outcome {
    match command {
        Command::SetupStorage { .. }
        | Command::Create { .. }
        | Command::Join { .. }
        | Command::JoinAgain
        | Command::ReplaceOwnerAccess { .. }
        | Command::OpenAsOwner { .. } => {}
        Command::Info => projects::info(register, out),
        Command::List => projects::list(register, out).await?,
        Command::Watch => projects::watch(register, out).await,
        Command::Status { project } => projects::status(register, project, out).await?,
        Command::History { project } => projects::history(register, project, out).await?,
        Command::Folders => projects::folders(register, out).await?,
        Command::Add(args) => args.run(register, out, progress).await?,
        Command::Download { project } => {
            projects::download(register, project, out, progress).await?;
        }
        Command::Compare(args) => args.run(register, out, progress).await?,
        Command::Share(args) => args.run(register, out, progress).await?,
        Command::Update(args) => args.run(register, out, progress).await?,
        Command::Restore(args) => args.run(register, out, progress).await?,
        Command::Free(args) => args.run(register, out).await?,
        Command::Trash(args) => args.run(register, out).await?,
        Command::PutBack(args) => args.run(register, out).await?,
        Command::Backups => leftovers::backups(register, out).await?,
        Command::RemoveBackup { id } => leftovers::remove_backup(register, id, out).await?,
        Command::Staged => leftovers::staged(register, out).await?,
        Command::RemoveStaged { project } => {
            leftovers::remove_staged(register, project, out).await?;
        }
        Command::Invite(args) => args.run(register, out, passphrase().as_ref()).await?,
        Command::Members => owner::members(register, out).await?,
        Command::Revoke { member } => owner::revoke(register, member, out).await?,
        Command::Devices => owner::devices(register, out).await?,
        Command::EndDevice { device } => owner::end_device(register, device, out).await?,
    }
    Ok(())
}

/// A project id, or the name of a project that is not in the trash.
async fn find(register: &Register, project: &str) -> Result<ProjectId, Failure> {
    if let Ok(id) = ulid::Ulid::from_string(project) {
        return Ok(ProjectId(id));
    }
    let list = register.projects().await?;
    let named: Vec<_> = (list.projects.iter())
        .filter(|p| p.name.to_lowercase() == project.to_lowercase())
        .collect();
    let preferred = match &named[..] {
        [only] => Some(only),
        several => {
            let mut active = several.iter().filter(|p| !p.latest.deleted);
            match (active.next(), active.next()) {
                (Some(only), None) => Some(only),
                _ => None,
            }
        }
    };
    preferred
        .map(|p| p.id)
        .ok_or_else(|| Failure(format!("there is no single project named {project:?}")))
}

fn read_input(what: &str) -> Result<String, Failure> {
    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        eprintln!("Paste the {what}, then press Ctrl-D:");
    }
    let mut text = String::new();
    stdin.read_to_string(&mut text)?;
    Ok(text)
}

fn passphrase() -> Option<Secret> {
    std::env::var(PASSPHRASE_VARIABLE).ok().map(Secret::new)
}

fn conflict_choices(
    keep_mine: &[String],
    take_theirs: &[String],
) -> Result<BTreeMap<RelPath, ConflictChoice>, Failure> {
    let mut choices = BTreeMap::new();
    for (paths, choice) in [
        (keep_mine, ConflictChoice::KeepMine),
        (take_theirs, ConflictChoice::TakeTheirs),
    ] {
        for path in paths {
            let path = RelPath::new(path)
                .map_err(|e| Failure(format!("{path:?} is not a project path: {e}")))?;
            choices.insert(path, choice);
        }
    }
    Ok(choices)
}
