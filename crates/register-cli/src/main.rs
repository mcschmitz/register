use std::collections::BTreeMap;
use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use clap::{Parser, Subcommand, ValueEnum};
use register_core::engine::{
    self, AbsentAnswer, AbsentFiles, BackupInfo, ChangePreview, ConflictChoice, Engine, Error,
    FileChange, FileProblem, FolderComparison, OwnerSetup, Phase, ProjectId, ProjectStatus,
    ProjectSummary, Register, RelPath, Secret, Settled, SharePreview, StorageProvider, VersionInfo,
    Warning, local,
};
use register_core::model::ContentHash;
use serde::Serialize;
use serde_json::json;

/// Read by `join` and `invite`; a passphrase on the command line would end up in shell history.
const PASSPHRASE_VARIABLE: &str = "REGISTER_PASSPHRASE";

#[derive(Parser)]
#[command(name = "register", version, about = "Versioned shared project folders")]
struct Cli {
    /// The register folder to work in.
    #[arg(long, short = 'C', global = true, default_value = ".")]
    register: PathBuf,

    /// Print results as JSON.
    #[arg(long, global = true)]
    json: bool,

    /// Use this folder as the storage of local registers, for trying Register out without a
    /// cloud account.
    #[arg(long, global = true, requires = "local_keychain")]
    local_storage: Option<PathBuf>,

    /// With --local-storage: where this simulated computer records which local registers it
    /// has joined. Use one per simulated member.
    #[arg(long, global = true, requires = "local_storage")]
    local_keychain: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show how to set up storage for a new register.
    SetupStorage {
        provider: Provider,
        /// The name your other computers show for this one, where the storage keeps it.
        #[arg(long)]
        computer: Option<String>,
    },
    /// Make FOLDER a new register. Reads the setup code from standard input.
    Create {
        folder: PathBuf,
        #[arg(long)]
        name: String,
        /// Your name, as other members see it.
        #[arg(long)]
        me: String,
    },
    /// Join a register with FOLDER as its folder. Reads the invite code from standard input
    /// and its passphrase, if any, from REGISTER_PASSPHRASE.
    Join {
        folder: PathBuf,
        /// Only show where the invite code leads.
        #[arg(long)]
        check: bool,
    },
    /// For a member whose access stopped working: join the register in --register again with a
    /// new invite code to it, read from standard input like `join`.
    JoinAgain,
    /// Show the register.
    Info,
    /// List the projects.
    List,
    /// Watch the register: tell others while you have unshared changes, and report newer
    /// versions and who is working on what. Runs until stopped.
    Watch,
    /// Show a project's state and the changes in its folder.
    Status { project: String },
    /// List a project's versions.
    History { project: String },
    /// List folders in the register that are not projects yet.
    Folders,
    /// Make a folder in the register a project and share it.
    Add {
        folder: String,
        #[arg(long, short, default_value = "")]
        message: String,
        #[arg(long)]
        preview: bool,
    },
    /// Download a project that is not on this computer.
    Download { project: String },
    /// Compare a folder in the register that has a project's name, while the project is not on
    /// this computer, with the shared version. A project's folder that is back with other
    /// files after it was missing is compared with the version on this computer instead, and
    /// so is --folder for a project whose folder is missing. Changes nothing unless --use is
    /// given, except that a project's own folder found just as it was, also one named with
    /// --folder, becomes its folder at once.
    Compare(Compare),
    /// Share the changes in a project's folder as a new version.
    Share {
        project: String,
        #[arg(long, short, default_value = "")]
        message: String,
        #[arg(long)]
        preview: bool,
    },
    /// Get the latest version. Conflicts keep both files unless chosen otherwise.
    Update {
        project: String,
        #[arg(long)]
        preview: bool,
        /// Keep this computer's file for a conflicting path.
        #[arg(long, value_name = "PATH")]
        keep_mine: Vec<String>,
        /// Take the newer version's file for a conflicting path.
        #[arg(long, value_name = "PATH")]
        take_theirs: Vec<String>,
        /// The version a preview showed; by default the latest.
        #[arg(long, value_name = "VERSION")]
        to: Option<u64>,
    },
    /// Make the folder match an old version and share that as a new version.
    Restore {
        project: String,
        version: u64,
        #[arg(long, short, default_value = "")]
        message: String,
        #[arg(long)]
        preview: bool,
    },
    /// Remove a project's files from this computer.
    Free {
        project: String,
        /// Also when the folder has unshared changes; they are kept in a backup.
        #[arg(long)]
        discard_unshared: bool,
    },
    /// Move a project to the trash for every member.
    Trash {
        project: String,
        #[arg(long, short, default_value = "")]
        message: String,
    },
    /// Bring a project back from the trash.
    PutBack {
        project: String,
        #[arg(long, short, default_value = "")]
        message: String,
    },
    /// List files the app moved aside because their content was not shared.
    Backups,
    /// Delete a backup for good.
    RemoveBackup { id: String },
    /// List content left over by interrupted operations.
    Staged,
    /// Delete a project's leftover content.
    RemoveStaged { project: String },
    /// For the owner: give a new member access and write their invite code to FILE, which
    /// must not exist yet. Protects the code with REGISTER_PASSPHRASE when it is set.
    Invite {
        name: String,
        #[arg(long)]
        file: PathBuf,
    },
    /// For the owner: list the members.
    Members,
    /// For the owner: take a member's access away.
    Revoke { member: String },
    /// For the owner: list the computers with owner access, this one marked.
    Devices,
    /// For the owner: end the owner access of one of the computers `register devices` lists.
    /// Ending this computer's makes it forget the access. Adding a computer, or replacing the
    /// owner access of all of them, is done in the storage provider's terminal.
    EndDevice { device: String },
    /// For the owner: give this computer new owner access, after the old one leaked, stopped
    /// working or was lost. Reads the new setup code from standard input.
    ReplaceOwnerAccess {
        /// Only show how to get the new setup code.
        #[arg(long)]
        steps: bool,
        /// With --steps: keep the owner access of your other computers, where the storage
        /// allows it, as after this computer was ended. Without it the command ends owner access
        /// on every computer, as after a lost computer or a leaked code.
        #[arg(long, requires = "steps")]
        keep_others: bool,
        /// With --steps: the name your other computers show for this one, where the storage
        /// keeps it.
        #[arg(long, requires = "steps")]
        computer: Option<String>,
    },
    /// For the owner: open a register you own on this computer, which does not have it yet,
    /// with FOLDER as its folder, after the computer that had it was lost. Reads a setup code
    /// from standard input. Making that code ends your owner access on every other computer.
    ///
    /// A setup code is your owner access: whoever has one that still works can open your
    /// register as its owner. Paste only a code you made yourself, in your own account. A code
    /// someone else sent you can lead you into their storage, and what you share there is
    /// theirs.
    OpenAsOwner {
        #[arg(required_unless_present = "steps")]
        folder: Option<PathBuf>,
        /// Only show how to get the setup code.
        #[arg(long, conflicts_with = "folder")]
        steps: bool,
        /// With --steps: where the register is stored.
        #[arg(long, value_enum, default_value = "google", requires = "steps")]
        provider: Provider,
        /// With --steps: keep the owner access of your other computers, where the storage
        /// allows it. Without it the command ends owner access on every other computer.
        #[arg(long, requires = "steps")]
        keep_others: bool,
        /// With --steps: the name your other computers show for this one, where the storage
        /// keeps it.
        #[arg(long, requires = "steps")]
        computer: Option<String>,
        /// Only show the register the code leads to and who you can be in it.
        #[arg(long, conflicts_with_all = ["as_member", "me"])]
        check: bool,
        /// Be the person with this id from `--check`, so your versions stay yours.
        #[arg(long = "as", value_name = "MEMBER_ID", conflicts_with = "me")]
        as_member: Option<String>,
        /// Be someone new in the register, with this name.
        #[arg(long, value_name = "NAME")]
        me: Option<String>,
    },
}

#[derive(clap::Args)]
struct Compare {
    project: String,
    /// For a project whose folder is missing: another folder directly in the register,
    /// such as the project's folder under a new name, which becomes its folder on this
    /// computer. The name others see does not change.
    #[arg(long, value_name = "FOLDER")]
    folder: Option<String>,
    /// Then make the folder the project's folder: add the shared files it lacks and settle
    /// the files that differ (both kept unless chosen otherwise). Its other files stay as
    /// unshared changes.
    #[arg(long = "use")]
    use_folder: bool,
    /// With --use: keep this computer's file for a path that differs.
    #[arg(long, value_name = "PATH", requires = "use_folder")]
    keep_mine: Vec<String>,
    /// With --use: take the shared file for a path that differs; yours goes to a backup.
    #[arg(long, value_name = "PATH", requires = "use_folder")]
    take_theirs: Vec<String>,
    /// With --use: the version a comparison showed; by default the latest.
    #[arg(long, value_name = "VERSION", requires = "use_folder")]
    to: Option<u64>,
    /// With --use, for a folder that is back: whether the files it lacks come back from the
    /// version or stay removed. Needed when it lacks any, with --missing.
    #[arg(long, value_enum, requires = "use_folder")]
    absent: Option<Absent>,
    /// With --absent: the code `register compare` printed for the files the folder lacks,
    /// so that the answer applies to those files only.
    #[arg(long, value_name = "CODE", requires = "absent")]
    missing: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Absent {
    BringBack,
    KeepRemoved,
}

impl From<Absent> for AbsentFiles {
    fn from(absent: Absent) -> Self {
        match absent {
            Absent::BringBack => Self::BringBack,
            Absent::KeepRemoved => Self::KeepRemoved,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Provider {
    Google,
    Amazon,
    Azure,
}

impl From<Provider> for StorageProvider {
    fn from(provider: Provider) -> Self {
        match provider {
            Provider::Google => Self::Google,
            Provider::Amazon => Self::Amazon,
            Provider::Azure => Self::Azure,
        }
    }
}

const OWN_SETUP_CODE_ONLY: &str = "A setup code is your owner access: whoever has one that \
    still works can open your register as its owner. Paste only a code you made yourself, in \
    your own account. A code someone else sent you can lead you into their storage.";

struct Failure(String);

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        let mut lines = vec![error.to_string()];
        if let Error::BlockedByFiles(problems) = &error {
            lines.extend(problems.iter().map(problem_text));
        }
        Self(lines.join("\n"))
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        Self(format!("could not read the input: {error}"))
    }
}

type Outcome = Result<(), Failure>;

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(&cli).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure(message)) => {
            if cli.json {
                println!("{}", json!({ "error": message }));
            } else {
                eprintln!("register: {message}");
            }
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: &Cli) -> Outcome {
    let engine = match (&cli.local_storage, &cli.local_keychain) {
        (Some(storage), Some(keys)) => Engine::new(
            Arc::new(local::Keys(keys.clone())),
            Arc::new(local::Folder(storage.clone())),
        ),
        _ => Engine::system(),
    };
    let out = Out { json: cli.json };
    let progress = |progress: engine::Progress| out.progress(progress);
    let progress = Reported::new(&progress);
    let progress = &|p| progress.report(p);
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
        Command::ReplaceOwnerAccess {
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
        Command::ReplaceOwnerAccess { steps: false, .. } => {
            let setup = match cli.local_storage {
                Some(_) => local::setup(),
                None => OwnerSetup::parse(&read_input("new setup code")?).map_err(Error::from)?,
            };
            let replaced = engine.replace_owner_access(&cli.register, &setup).await?;
            let done = format!(
                "Replaced the owner access of {}",
                replaced.register.info().name
            );
            out.owner_access_replaced(&replaced, done);
        }
        Command::OpenAsOwner {
            steps: true,
            provider,
            keep_others,
            computer,
            ..
        } => {
            let mode = owner_access_mode(*keep_others);
            let setup = engine::owner_access_steps((*provider).into(), mode, computer.as_deref())?;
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
        Command::OpenAsOwner {
            folder: Some(folder),
            check,
            as_member,
            me,
            ..
        } => {
            let me = match (as_member, me) {
                (Some(id), _) => Some(engine::Identity::Known(engine::MemberId(
                    ulid::Ulid::from_string(id)
                        .map_err(|_| Failure(format!("{id:?} is not a member id")))?,
                ))),
                (None, Some(name)) => Some(engine::Identity::New(name.clone())),
                (None, None) if *check => None,
                (None, None) => {
                    return Err(Failure(
                        "choose who you are with --as MEMBER_ID or --me NAME; --check lists \
                         the names this register's history shows"
                            .into(),
                    ));
                }
            };
            let setup = match cli.local_storage {
                Some(_) => local::setup(),
                None => {
                    if std::io::stdin().is_terminal() {
                        eprintln!("{OWN_SETUP_CODE_ONLY}");
                    }
                    OwnerSetup::parse(&read_input("setup code")?).map_err(Error::from)?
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
        Command::OpenAsOwner { .. } => unreachable!("clap requires a folder without --steps"),
        command => {
            let register = engine.open(&cli.register)?;
            on_register(&register, command, &out, progress).await?;
        }
    }
    Ok(())
}

async fn on_register(
    register: &Register,
    command: &Command,
    out: &Out,
    progress: engine::OnProgress<'_>,
) -> Outcome {
    match command {
        Command::SetupStorage { .. }
        | Command::Create { .. }
        | Command::Join { .. }
        | Command::JoinAgain
        | Command::ReplaceOwnerAccess { .. }
        | Command::OpenAsOwner { .. } => {}
        Command::Info => out.print(&register.info(), |info| {
            let role = if info.is_owner { "owner" } else { "member" };
            format!(
                "{}\nfolder: {}\nme: {} ({role})\nstorage: {}",
                info.name,
                info.folder.display(),
                info.me.name,
                info.storage.summary()
            )
        }),
        Command::List => {
            let list = register.projects().await?;
            out.print(&list, list_text);
        }
        Command::Watch => {
            let (monitor, _control) = register.monitor(engine::Settings::default());
            let json = out.json;
            monitor
                .run(move |update| match json {
                    true => println!("{}", json!(update)),
                    false => println!("{}", update_text(&update)),
                })
                .await;
        }
        Command::Status { project } => {
            let detail = register.project(find(register, project).await?).await?;
            out.print(&detail, status_text);
        }
        Command::History { project } => {
            let detail = register.project(find(register, project).await?).await?;
            out.print(&detail.versions, |versions| {
                let lines: Vec<String> = versions.iter().map(version_text).collect();
                lines.join("\n")
            });
        }
        Command::Folders => {
            let folders = register.new_folders().await?;
            out.print(&folders, |folders| {
                let lines: Vec<String> = (folders.iter()).map(new_folder_text).collect();
                lines.join("\n")
            });
        }
        Command::Add {
            folder,
            message,
            preview,
        } => {
            let shown = register.preview_add(folder).await?;
            if *preview {
                out.print(&shown, share_preview_text);
            } else {
                out.warn(&shown.warnings);
                let added = register.add(folder, message, progress).await?;
                out.print(&added, |p| format!("Added {} as v1", p.name));
            }
        }
        Command::Download { project } => {
            let applied = match register
                .download(find(register, project).await?, progress)
                .await
            {
                Err(Error::FolderNotEmpty(folder)) => {
                    return Err(Failure(format!(
                        "there is already a folder {folder:?} with other files in it; compare \
                         it with the shared version with `register compare {project:?}`, or \
                         rename it"
                    )));
                }
                applied => applied?,
            };
            out.print(&applied, |a| format!("Downloaded v{}", a.version));
        }
        Command::Compare(args) => args.run(register, out, progress).await?,
        Command::Share {
            project,
            message,
            preview,
        } => {
            let id = find(register, project).await?;
            let shown = register.preview_share(id).await?;
            if *preview {
                out.print(&shown, share_preview_text);
            } else {
                out.warn(&shown.warnings);
                let version = register.share(id, message, progress).await?;
                out.print(&version, |v| format!("Shared v{}", v.number));
            }
        }
        Command::Update {
            project,
            preview,
            keep_mine,
            take_theirs,
            to,
        } => {
            let id = find(register, project).await?;
            let choices = conflict_choices(keep_mine, take_theirs)?;
            if *preview {
                let shown = register.preview_update(id, &choices).await?;
                out.print(&shown, change_preview_text);
            } else {
                let to = match to {
                    Some(to) => *to,
                    None => register.preview_update(id, &choices).await?.target_version,
                };
                let applied = register.update(id, to, &choices, progress).await?;
                out.print(&applied, |a| {
                    format!("Now at v{}{}", a.version, backup_text(a.backup.as_ref()))
                });
            }
        }
        Command::Restore {
            project,
            version,
            message,
            preview,
        } => {
            let id = find(register, project).await?;
            if *preview {
                let shown = register.preview_restore(id, *version).await?;
                out.print(&shown, change_preview_text);
            } else {
                let restored = register.restore(id, *version, message, progress).await?;
                out.print(&restored, |r| {
                    let shared = match r.published {
                        true => format!("shared as v{}", r.version.number),
                        false => "the latest version already has this content".into(),
                    };
                    format!(
                        "Restored v{version}, {shared}{}",
                        backup_text(r.backup.as_ref())
                    )
                });
            }
        }
        Command::Free {
            project,
            discard_unshared,
        } => {
            let id = find(register, project).await?;
            let backup = register.free_up_space(id, *discard_unshared).await?;
            out.print(&backup, |b| {
                format!("Freed up space{}", backup_text(b.as_ref()))
            });
        }
        Command::Trash { project, message } => {
            let id = find(register, project).await?;
            let version = register.trash(id, message).await?;
            out.print(&version, |v| format!("Moved to the trash as v{}", v.number));
        }
        Command::PutBack { project, message } => {
            let id = find(register, project).await?;
            let version = register.put_back(id, message).await?;
            out.print(&version, |v| format!("Put back as v{}", v.number));
        }
        Command::Backups => {
            let backups = register.backups().await?;
            out.print(&backups, |backups| {
                let lines: Vec<String> = (backups.iter())
                    .map(|b| format!("{}  {}  {}", b.id, size(b.size_bytes), b.folder.display()))
                    .collect();
                lines.join("\n")
            });
        }
        Command::RemoveBackup { id } => {
            register.remove_backup(id).await?;
            out.print(&json!({}), |_| format!("Removed backup {id}"));
        }
        Command::Staged => {
            let staged = register.staged().await?;
            out.print(&staged, |staged| {
                let lines: Vec<String> = (staged.iter())
                    .map(|s| format!("{}  {}", s.project, size(s.size_bytes)))
                    .collect();
                lines.join("\n")
            });
        }
        Command::RemoveStaged { project } => {
            register
                .remove_staged(find(register, project).await?)
                .await?;
            out.print(&json!({}), |_| "Removed".into());
        }
        Command::Invite { name, file } => {
            let shown = file
                .to_str()
                .ok_or_else(|| Failure("the file name must be plain text (UTF-8)".into()))?;
            let mut target = create_private(file)?;
            let (member, code) = match register.invite_member(name, passphrase().as_ref()).await {
                Ok(made) => made,
                Err(error) => {
                    drop(target);
                    let _ = std::fs::remove_file(file);
                    return Err(error.into());
                }
            };
            if let Err(error) =
                writeln!(target, "{}", code.expose()).and_then(|()| target.sync_all())
            {
                drop(target);
                let _ = std::fs::remove_file(file);
                return Err(Failure(match register.revoke(member).await {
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
        }
        Command::Members => {
            let members = register.members().await?;
            out.print(&members, |members| {
                let lines: Vec<String> = (members.iter())
                    .map(|m| format!("{}  {}", m.id, m.name))
                    .collect();
                lines.join("\n")
            });
        }
        Command::Revoke { member } => {
            let id = ulid::Ulid::from_string(member)
                .map_err(|_| Failure(format!("{member:?} is not a member id")))?;
            register.revoke(engine::MemberId(id)).await?;
            out.print(&json!({}), |_| "Revoked".into());
        }
        Command::Devices => {
            let devices = register.owner_devices().await?;
            out.print(&devices, devices_text);
        }
        Command::EndDevice { device } => {
            let ended = register.end_owner_device(device).await?;
            out.print(&json!({ "ended": ended }), |_| match ended {
                engine::Ended::AnotherComputer => format!("Ended the owner access of {device}"),
                engine::Ended::ThisComputer => "This computer is no longer one of the owner's. \
                    The register opens here again once you add this computer in the storage \
                    provider's terminal: `register replace-owner-access --steps --keep-others` \
                    shows the command, which leaves your other computers their owner access."
                    .into(),
            });
        }
    }
    Ok(())
}

impl Compare {
    async fn run(
        &self,
        register: &Register,
        out: &Out,
        progress: engine::OnProgress<'_>,
    ) -> Outcome {
        let id = find(register, &self.project).await?;
        let folder = self.folder.as_deref();
        if !self.use_folder {
            let comparison = register.compare_folder(id, folder, progress).await?;
            let missing_code = (comparison.folder_returned && !comparison.only_shared.is_empty())
                .then(|| missing_code(&missing_paths(&comparison)));
            out.print(
                &Compared {
                    comparison,
                    missing_code,
                },
                comparison_text,
            );
            return Ok(());
        }

        // Choices and an answer about missing files apply to what this comparison finds.
        let compared = register
            .preview_folder(id, self.to, folder, progress)
            .await?;
        if let Some(to) = self.to
            && to != compared.target_version
        {
            return Err(Failure(format!(
                "the folder is compared with v{}, not v{to}",
                compared.target_version
            )));
        }
        let lacking = missing_paths(&compared);
        if self.absent.is_some() {
            confirm_missing(compared.folder_returned, &lacking, self.missing.as_deref())?;
        }
        let settled = Settled {
            to: compared.target_version,
            shown: compared.shown,
            choices: conflict_choices(&self.keep_mine, &self.take_theirs)?,
            absent: self.absent.map(|choice| AbsentAnswer {
                choice: choice.into(),
                files: lacking.clone(),
            }),
            folder: self.folder.clone(),
        };
        let applied = register.use_folder(id, settled, progress).await?;
        let missing_summary = match self.absent {
            Some(_) if lacking.is_empty() => String::new(),
            Some(Absent::BringBack) => format!("; brought back: {}", list(&lacking)),
            Some(Absent::KeepRemoved) => format!("; kept removed: {}", list(&lacking)),
            None => String::new(),
        };
        out.print(&applied, |a| {
            format!(
                "The folder is now the project's folder at v{}; your own files are \
                 unshared changes{missing_summary}{}",
                a.version,
                backup_text(a.backup.as_ref())
            )
        });
        Ok(())
    }
}

fn missing_paths(comparison: &FolderComparison) -> Vec<RelPath> {
    comparison
        .only_shared
        .iter()
        .map(|file| file.path.clone())
        .collect()
}

fn confirm_missing(returned: bool, lacking: &[RelPath], given: Option<&str>) -> Outcome {
    if !returned {
        return Err(Failure(
            "--absent is only for a project's folder that came back after it \
             was missing"
                .to_owned(),
        ));
    }
    let code = missing_code(lacking);
    match given {
        Some(given) if given == code => Ok(()),
        None if lacking.is_empty() => Ok(()),
        Some(_) => Err(Failure(format!(
            "the files the folder lacks changed since it was compared; \
             compare it again. It lacks now: {}",
            match lacking.is_empty() {
                true => "nothing".to_owned(),
                false => format!("{} (code {code})", list(lacking)),
            }
        ))),
        None => Err(Failure(
            "add --missing with the code `register compare` printed, to \
             confirm which files the answer is for"
                .to_owned(),
        )),
    }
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

/// Fails when the file exists, so an earlier invite is never overwritten. Opened before the
/// member is made, so a bad path leaves no access behind.
fn create_private(path: &std::path::Path) -> Result<std::fs::File, Failure> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(path)
        .map_err(|e| Failure(format!("could not create {}: {e}", path.display())))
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

struct Out {
    json: bool,
}

impl Out {
    fn owner_access_replaced(&self, replaced: &engine::OwnerAccessReplaced, done: String) {
        let result = json!({
            "register": replaced.register.info(),
            "storageProblems": problem_texts(&replaced.storage_problems),
            "membersConfirmed": replaced.member_rights == engine::MemberRights::Confirmed,
        });
        self.print(&result, |_| {
            done + &access_notes(&replaced.storage_problems, replaced.member_rights, "saved")
        });
    }

    fn owned_register(&self, owned: &engine::OwnedRegister) {
        let result = json!({
            "register": owned.register,
            "registerName": owned.register_name,
            "storage": owned.storage,
            "identities": owned.identities,
            "storageProblems": problem_texts(&owned.storage_problems),
            "membersConfirmed": owned.member_rights == engine::MemberRights::Confirmed,
        });
        self.print(&result, |_| {
            let mut lines = vec![format!(
                "Opens {} as its owner; its files are kept {}",
                owned.register_name,
                owned.storage.describe()
            )];
            if owned.identities.is_empty() {
                lines.push("Nobody shared a version yet; choose your name with --me.".into());
            } else {
                lines
                    .push("Who you can be: --as with the id, or --me NAME for someone new:".into());
                lines.extend(owned.identities.iter().map(|known| {
                    let versions = match known.versions {
                        1 => "1 version".to_owned(),
                        n => format!("{n} versions"),
                    };
                    format!(
                        "{}  {}  {versions}, the last on {}",
                        known.member.id,
                        known.member.name,
                        known.last_shared.utc_minutes()
                    )
                }));
            }
            lines.join("\n")
                + &access_notes(&owned.storage_problems, owned.member_rights, "accepted")
        });
    }

    fn print<T: Serialize>(&self, value: &T, text: impl FnOnce(&T) -> String) {
        if self.json {
            match serde_json::to_string_pretty(value) {
                Ok(json) => println!("{json}"),
                Err(e) => eprintln!("register: the result could not be written as JSON: {e}"),
            }
        } else {
            let text = text(value);
            if !text.is_empty() {
                println!("{text}");
            }
        }
    }

    fn warn(&self, warnings: &[Warning]) {
        if !self.json {
            for warning in warnings {
                eprintln!("warning: {}", warning_text(warning));
            }
        }
    }

    fn progress(&self, progress: engine::Progress) {
        if !self.json {
            eprintln!(
                "{}: {} of {} files, {} of {}",
                to_text(&progress.phase),
                progress.done_files,
                progress.total_files,
                size(progress.done_bytes),
                size(progress.total_bytes)
            );
        }
    }
}

/// Passes on progress only when the phase or the number of finished files changes.
struct Reported<'a> {
    inner: engine::OnProgress<'a>,
    last: Mutex<Option<(Phase, u64)>>,
}

impl<'a> Reported<'a> {
    fn new(inner: engine::OnProgress<'a>) -> Self {
        Self {
            inner,
            last: Mutex::new(None),
        }
    }

    fn report(&self, progress: engine::Progress) {
        let key = Some((progress.phase, progress.done_files));
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if *last != key {
            *last = key;
            (self.inner)(progress);
        }
    }
}

fn owner_access_mode(keep_others: bool) -> engine::OwnerAccessMode {
    match keep_others {
        true => engine::OwnerAccessMode::AddOne,
        false => engine::OwnerAccessMode::ReplaceAll,
    }
}

fn others_after(mode: engine::OwnerAccessMode) -> &'static str {
    match mode {
        engine::OwnerAccessMode::AddOne => {
            "It gives this computer owner access and leaves your other computers theirs."
        }
        engine::OwnerAccessMode::ReplaceAll => {
            "It ends your owner access on every other computer: use it after a computer was \
             lost or a setup code may have leaked."
        }
    }
}

fn devices_text(devices: &engine::OwnerDevices) -> String {
    let mut lines: Vec<String> = (devices.devices.iter())
        .map(|device| {
            let mut line = format!(
                "{}  {}",
                device.id,
                device.name.as_deref().unwrap_or("(no name)")
            );
            if let Some(added) = device.added {
                line.push_str(&format!(", added {}", added.local_date()));
            }
            if device.this_computer {
                line.push_str("  (this computer)");
            }
            line
        })
        .collect();
    lines.push(match devices.ending_takes_effect {
        engine::EndingTakesEffect::WithinAMinute => {
            "Ending a computer's owner access takes effect within a minute.".into()
        }
        engine::EndingTakesEffect::WithinAnHour => {
            "Ending a computer's owner access can take up to an hour to take effect.".into()
        }
    });
    lines.join("\n")
}

fn list_text(list: &engine::ProjectList) -> String {
    let mut lines: Vec<String> = (list.projects.iter())
        .map(|p| {
            let local = p.local_version.map(|v| format!(", here v{v}"));
            let local = local.or_else(|| p.existing_folder.then(|| ", folder here".to_owned()));
            format!(
                "{}  v{}  {}{}{}{}",
                p.name,
                p.latest.number,
                to_text(&p.status),
                local.unwrap_or_default(),
                missing_text(p),
                activity_text(&p.activity)
            )
        })
        .collect();
    lines.extend(
        list.unreadable
            .iter()
            .map(|p| format!("{}  {}", p.id, p.reason)),
    );
    lines.join("\n")
}

fn status_text(d: &engine::ProjectDetail) -> String {
    let mut lines = vec![
        format!("{}  {}", d.summary.name, to_text(&d.summary.status)),
        format!("latest: {}", version_text(&d.summary.latest)),
    ];
    lines[0] += &activity_text(&d.summary.activity);
    if let Some(local) = d.summary.local_version {
        lines.push(format!("here: v{local}"));
    }
    if d.summary.existing_folder {
        lines.push(format!(
            "a folder {:?} is here; `compare` it with the shared version",
            d.summary.name
        ));
    }
    if d.summary.status == ProjectStatus::FolderReturned {
        lines.push(format!(
            "The folder {:?} is back but differs from v{}, the version on this \
             computer. Nothing uses it until you `compare` it with that version; \
             to keep it out, rename it.",
            folder_name(&d.summary),
            d.summary.local_version.unwrap_or_default(),
        ));
    }
    if d.summary.status == ProjectStatus::FolderMissing {
        lines.push(format!(
            "There is no folder {:?} in the register folder anymore. If it was renamed \
             or moved, give it its old name back inside the register folder. If it was \
             deleted, download the project again: a new folder {:?} gets the latest \
             version, and nothing else changes.",
            folder_name(&d.summary),
            d.summary.name,
        ));
        lines.push(format!(
            "If it is in the register folder under another name, use it there: \
             `register compare {:?} --folder NAME`; the name others see stays.",
            d.summary.name
        ));
    }
    lines.extend(d.local_file_changes.iter().map(change_text));
    lines.extend(d.problems.iter().map(problem_text));
    lines.join("\n")
}

fn new_folder_text(f: &engine::NewFolder) -> String {
    let hint = (f.missing_project.as_ref()).map(|project| {
        format!(
            "  (holds the files of {project:?}, whose folder is missing; to \
             keep it as that project, give it its old name back or use it \
             with `register compare {project:?} --folder {:?}`)",
            f.name
        )
    });
    format!(
        "{}  {} files, {}{}",
        f.name,
        f.file_count,
        size(f.size_bytes),
        hint.unwrap_or_default()
    )
}

fn folder_name(project: &ProjectSummary) -> String {
    (project.folder.as_deref())
        .and_then(|folder| folder.file_name())
        .map_or_else(
            || project.name.clone(),
            |name| name.to_string_lossy().into_owned(),
        )
}

fn missing_text(project: &ProjectSummary) -> String {
    let folder = folder_name(project);
    if project.folder.is_some() && folder != project.name {
        return match project.status {
            ProjectStatus::FolderMissing => format!(", no folder {folder:?}"),
            _ => format!(", in folder {folder:?}"),
        };
    }
    match project.status {
        ProjectStatus::FolderMissing => format!(", no folder {:?}", folder_name(project)),
        ProjectStatus::FolderReturned => {
            format!(", folder {:?} is back; compare it", folder_name(project))
        }
        _ => String::new(),
    }
}

/// The JSON name of a value, such as "up-to-date".
fn to_text<T: Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => text,
        _ => String::new(),
    }
}

fn problem_texts(problems: &[engine::BucketProblem]) -> Vec<String> {
    problems.iter().map(ToString::to_string).collect()
}

/// What the owner should know about new owner access, each on a line of its own.
fn access_notes(
    problems: &[engine::BucketProblem],
    rights: engine::MemberRights,
    kept: &str,
) -> String {
    let mut notes = String::new();
    if !problems.is_empty() {
        notes += &format!(
            "\nThe storage is not set up safely: {}. Restore these settings at the provider.",
            problem_texts(problems).join(", ")
        );
    }
    if rights == engine::MemberRights::Unconfirmed {
        notes += &format!(
            "\nThe provider could not say whether this access can invite and remove members. It \
             is {kept} anyway. If inviting or removing a member keeps failing, the user guide \
             explains what to check."
        );
    }
    notes
}

fn version_text(v: &VersionInfo) -> String {
    let mut text = format!(
        "v{}  {}  {}",
        v.number,
        v.published_at.unwrap_or(v.created_at).utc_minutes(),
        v.author.name
    );
    if v.deleted {
        text += "  moved to the trash";
    }
    if let Some(from) = v.restored_from {
        text += &format!("  restored v{from}");
    }
    let c = &v.changes;
    text += &format!("  +{} ~{} -{}", c.added, c.changed, c.removed);
    if !v.message.is_empty() {
        text += &format!("  {}", v.message);
    }
    text
}

fn activity_text(activity: &[engine::Activity]) -> String {
    let working: Vec<String> = (activity.iter())
        .map(|a| format!("{} working since {}", a.member.name, a.since.utc_minutes()))
        .collect();
    working.iter().map(|w| format!("  {w}")).collect()
}

fn update_text(update: &engine::ActivityUpdate) -> String {
    use engine::ActivityUpdate as U;
    match update {
        U::Watching { watching: true } => "watching the register folder".into(),
        U::Watching { watching: false } => {
            "cannot watch the register folder; checking it regularly".into()
        }
        U::LocalChanges {
            project,
            has_changes,
            others,
        } => format!(
            "{project}: {}{}",
            if *has_changes {
                "unshared changes"
            } else {
                "no unshared changes"
            },
            activity_text(others)
        ),
        U::Polled {
            latest_changed,
            newer_versions,
            activity_changed,
        } => {
            let mut lines: Vec<String> = (latest_changed.iter())
                .map(|l| format!("{}: latest is v{}", l.project, l.latest))
                .collect();
            lines.extend(newer_versions.iter().map(|n| {
                format!(
                    "{}: v{} is newer than v{} here",
                    n.project, n.latest, n.local_version
                )
            }));
            lines.extend(activity_changed.iter().map(|a| match a.others.is_empty() {
                true => format!("{}: nobody else is working on it", a.project),
                false => format!("{}:{}", a.project, activity_text(&a.others)),
            }));
            lines.join("\n")
        }
        U::Failed {
            project: Some(project),
            reason,
        } => format!("{project}: {reason}"),
        U::Failed {
            project: None,
            reason,
        } => reason.clone(),
    }
}

fn change_text(change: &FileChange) -> String {
    format!("{:>8}  {}", to_text(&change.kind), change.path)
}

fn problem_text(problem: &FileProblem) -> String {
    let other = problem.other_path.as_ref().map(|o| format!(" and {o}"));
    format!(
        " problem  {}{}: {}",
        problem.path,
        other.unwrap_or_default(),
        to_text(&problem.reason)
    )
}

fn warning_text(warning: &Warning) -> String {
    match warning {
        Warning::SampleOutsideProject { set, sample, pack } => match pack {
            Some(pack) => format!("{set}: {sample} comes from the Live Pack {pack}"),
            None => format!("{set}: {sample} is outside the project"),
        },
        Warning::SampleMissing { set, sample } => format!("{set}: {sample} is missing"),
        Warning::SetUnreadable { set, reason } => format!("{set} could not be read: {reason}"),
    }
}

fn share_preview_text(p: &SharePreview) -> String {
    let mut lines = vec![format!(
        "v{}: up to {} to upload",
        p.next_version,
        size(p.upload_bytes)
    )];
    lines.extend(p.changes.iter().map(change_text));
    lines.extend(p.problems.iter().map(problem_text));
    lines.extend((p.warnings.iter()).map(|w| format!(" warning  {}", warning_text(w))));
    lines.join("\n")
}

fn change_preview_text(p: &ChangePreview) -> String {
    let mut lines = vec![format!(
        "v{}: up to {} to download",
        p.target_version,
        size(p.download_bytes)
    )];
    lines.extend(p.changes.iter().map(change_text));
    for conflict in &p.conflicts {
        let copy = conflict
            .copy
            .as_ref()
            .map(|c| format!(", yours kept as {c}"));
        lines.push(format!(
            "conflict  {} ({}{})",
            conflict.path,
            to_text(&conflict.choice),
            copy.unwrap_or_default()
        ));
    }
    lines.extend(p.backed_up.iter().map(|path| format!("  backup  {path}")));
    lines.extend(p.kept_local.iter().map(|path| format!("    kept  {path}")));
    lines.join("\n")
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

fn list(paths: &[RelPath]) -> String {
    let paths: Vec<&str> = paths.iter().map(RelPath::as_str).collect();
    paths.join(", ")
}

/// A comparison as the command shows it, with the code for the files a folder that came back
/// lacks, which `--missing` gives back.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Compared {
    #[serde(flatten)]
    comparison: FolderComparison,
    #[serde(skip_serializing_if = "Option::is_none")]
    missing_code: Option<String>,
}

/// A short code for a set of paths, so that an answer can name the files it was shown.
fn missing_code(paths: &[RelPath]) -> String {
    let mut sorted: Vec<&str> = paths.iter().map(RelPath::as_str).collect();
    sorted.sort_unstable();
    let digest = ContentHash::of(sorted.join("\n").as_bytes()).to_string();
    digest.chars().take(8).collect()
}

fn comparison_text(shown: &Compared) -> String {
    let c = &shown.comparison;
    if c.reconnected {
        return format!(
            "the folder {:?} is as this computer had it at v{}; it is the project's folder on \
             this computer now",
            c.folder, c.target_version
        );
    }
    let only_shared = match c.folder_returned {
        true => "not in the folder",
        false => "only shared",
    };
    let mut lines = vec![format!(
        "compared with v{}: {} the same, {} {only_shared}, {} only here, {} different; up to {} \
         to download",
        c.target_version,
        c.same.len(),
        c.only_shared.len(),
        c.only_here.len(),
        c.conflicts.len(),
        size(c.download_bytes)
    )];
    if !c.in_common && c.folder_returned {
        lines.push(format!(
            "nothing in this folder is in v{}; if it is another project, rename it",
            c.target_version
        ));
    } else if !c.in_common {
        lines.push(
            "nothing in this folder is in the shared version; if it is another project, rename \
             it and download the shared one instead"
                .to_owned(),
        );
    }
    if let Some(code) = &shown.missing_code {
        lines.push(format!(
            "the folder lacks files of this version; with --use, say whether they come back \
             (--absent bring-back) or stay removed (--absent keep-removed), with --missing {code}"
        ));
    }
    lines.extend(c.only_shared.iter().map(|f| format!("+ {}", f.path)));
    lines.extend(
        c.only_here
            .iter()
            .map(|f| format!("  {}  (only here, stays)", f.path)),
    );
    for conflict in &c.conflicts {
        let copy = conflict
            .copy
            .as_ref()
            .map(|c| format!(", yours kept as {c}"));
        lines.push(format!(
            "~ {}  (different; {}{})",
            conflict.path,
            to_text(&conflict.choice),
            copy.unwrap_or_default()
        ));
    }
    lines.join("\n")
}

fn backup_text(backup: Option<&BackupInfo>) -> String {
    backup
        .map(|b| format!("; unshared files were moved to {}", b.folder.display()))
        .unwrap_or_default()
}

fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}
