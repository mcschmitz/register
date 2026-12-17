use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use register_core::engine::{AbsentFiles, StorageProvider};

#[derive(Parser)]
#[command(name = "register", version, about = "Versioned shared project folders")]
pub(super) struct Cli {
    /// The register folder to work in.
    #[arg(long, short = 'C', global = true, default_value = ".")]
    pub(super) register: PathBuf,

    /// Print results as JSON.
    #[arg(long, global = true)]
    pub(super) json: bool,

    /// Use this folder as the storage of local registers, for trying Register out without a
    /// cloud account.
    #[arg(long, global = true, requires = "local_keychain")]
    pub(super) local_storage: Option<PathBuf>,

    /// With --local-storage: where this simulated computer records which local registers it
    /// has joined. Use one per simulated member.
    #[arg(long, global = true, requires = "local_storage")]
    pub(super) local_keychain: Option<PathBuf>,

    #[command(subcommand)]
    pub(super) command: Command,
}

#[derive(Subcommand)]
pub(super) enum Command {
    /// Show how to set up storage for a new register.
    SetupStorage(SetupStorage),
    /// Make FOLDER a new register. Reads the setup code from standard input.
    Create(Create),
    /// Join a register with FOLDER as its folder. Reads the invite code from standard input
    /// and its passphrase, if any, from REGISTER_PASSPHRASE.
    Join(Join),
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
    Add(Add),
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
    Share(Share),
    /// Get the latest version. Conflicts keep both files unless chosen otherwise.
    Update(Update),
    /// Make the folder match an old version and share that as a new version.
    Restore(Restore),
    /// Remove a project's files from this computer.
    Free(Free),
    /// Move a project to the trash for every member.
    Trash(Trash),
    /// Bring a project back from the trash.
    PutBack(PutBack),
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
    Invite(Invite),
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
    /// working or was lost. Reads the new setup code from standard input. Paste only a code
    /// you made yourself in your own account.
    ReplaceOwnerAccess(ReplaceOwnerAccess),
    /// For the owner: open a register you own on this computer, which does not have it yet,
    /// with FOLDER as its folder. Reads a setup code from standard input.
    ///
    /// By default the setup command ends owner access on all computers. Use that after losing
    /// a computer or leaking a code. On Amazon, --steps --provider amazon --keep-others adds
    /// this computer and keeps owner access on the others. Google Cloud always replaces all
    /// owner access.
    ///
    /// A setup code is your owner access: whoever has one that still works can open your
    /// register as its owner. Paste only a code you made yourself, in your own account. A code
    /// someone else sent you can lead you into their storage, and what you share there is
    /// theirs.
    OpenAsOwner(OpenAsOwner),
}

#[derive(clap::Args)]
pub(super) struct SetupStorage {
    pub(super) provider: Provider,
    /// The name your other computers show for this one, where the storage keeps it.
    #[arg(long)]
    pub(super) computer: Option<String>,
}

#[derive(clap::Args)]
pub(super) struct Create {
    pub(super) folder: PathBuf,
    #[arg(long)]
    pub(super) name: String,
    /// Your name, as other members see it.
    #[arg(long)]
    pub(super) me: String,
}

#[derive(clap::Args)]
pub(super) struct Join {
    pub(super) folder: PathBuf,
    /// Only show where the invite code leads.
    #[arg(long)]
    pub(super) check: bool,
}

#[derive(clap::Args)]
pub(super) struct Add {
    pub(super) folder: String,
    #[arg(long, short, default_value = "")]
    pub(super) message: String,
    #[arg(long)]
    pub(super) preview: bool,
}

#[derive(clap::Args)]
pub(super) struct Compare {
    pub(super) project: String,
    /// For a project whose folder is missing: another folder directly in the register,
    /// such as the project's folder under a new name, which becomes its folder on this
    /// computer. The name others see does not change.
    #[arg(long, value_name = "FOLDER")]
    pub(super) folder: Option<String>,
    /// Then make the folder the project's folder: add the shared files it lacks and settle
    /// the files that differ (both kept unless chosen otherwise). Its other files stay as
    /// unshared changes.
    #[arg(long = "use")]
    pub(super) use_folder: bool,
    /// With --use: keep this computer's file for a path that differs.
    #[arg(long, value_name = "PATH", requires = "use_folder")]
    pub(super) keep_mine: Vec<String>,
    /// With --use: take the shared file for a path that differs; yours goes to a backup.
    #[arg(long, value_name = "PATH", requires = "use_folder")]
    pub(super) take_theirs: Vec<String>,
    /// With --use: the version a comparison showed; by default the latest.
    #[arg(long, value_name = "VERSION", requires = "use_folder")]
    pub(super) to: Option<u64>,
    /// With --use, for a folder that is back: whether the files it lacks come back from the
    /// version or stay removed. Needed when it lacks any, with --missing.
    #[arg(long, value_enum, requires = "use_folder")]
    pub(super) absent: Option<Absent>,
    /// With --absent: the code `register compare` printed for the files the folder lacks,
    /// so that the answer applies to those files only.
    #[arg(long, value_name = "CODE", requires = "absent")]
    pub(super) missing: Option<String>,
}

#[derive(clap::Args)]
pub(super) struct Share {
    pub(super) project: String,
    #[arg(long, short, default_value = "")]
    pub(super) message: String,
    #[arg(long)]
    pub(super) preview: bool,
}

#[derive(clap::Args)]
pub(super) struct Update {
    pub(super) project: String,
    #[arg(long)]
    pub(super) preview: bool,
    /// Keep this computer's file for a conflicting path.
    #[arg(long, value_name = "PATH")]
    pub(super) keep_mine: Vec<String>,
    /// Take the newer version's file for a conflicting path.
    #[arg(long, value_name = "PATH")]
    pub(super) take_theirs: Vec<String>,
    /// The version a preview showed; by default the latest.
    #[arg(long, value_name = "VERSION")]
    pub(super) to: Option<u64>,
}

#[derive(clap::Args)]
pub(super) struct Restore {
    pub(super) project: String,
    pub(super) version: u64,
    #[arg(long, short, default_value = "")]
    pub(super) message: String,
    #[arg(long)]
    pub(super) preview: bool,
}

#[derive(clap::Args)]
pub(super) struct Free {
    pub(super) project: String,
    /// Also when the folder has unshared changes; they are kept in a backup.
    #[arg(long)]
    pub(super) discard_unshared: bool,
}

#[derive(clap::Args)]
pub(super) struct Trash {
    pub(super) project: String,
    #[arg(long, short, default_value = "")]
    pub(super) message: String,
}

#[derive(clap::Args)]
pub(super) struct PutBack {
    pub(super) project: String,
    #[arg(long, short, default_value = "")]
    pub(super) message: String,
}

#[derive(clap::Args)]
pub(super) struct Invite {
    pub(super) name: String,
    #[arg(long)]
    pub(super) file: PathBuf,
}

#[derive(clap::Args)]
pub(super) struct ReplaceOwnerAccess {
    /// Only show how to get the new setup code.
    #[arg(long)]
    pub(super) steps: bool,
    /// With --steps on Amazon, add this computer and keep owner access on the others.
    /// By default the setup command ends owner access on all computers. Use that after
    /// losing a computer or leaking a code. Google Cloud only replaces all owner access.
    #[arg(long, requires = "steps")]
    pub(super) keep_others: bool,
    /// With --steps: the name your other computers show for this one, where the storage
    /// keeps it.
    #[arg(long, requires = "steps")]
    pub(super) computer: Option<String>,
}

#[derive(clap::Args)]
pub(super) struct OpenAsOwner {
    #[arg(required_unless_present = "steps")]
    pub(super) folder: Option<PathBuf>,
    /// Only show how to get the setup code.
    #[arg(long, conflicts_with = "folder")]
    pub(super) steps: bool,
    /// With --steps: where the register is stored.
    #[arg(long, value_enum, default_value = "google", requires = "steps")]
    pub(super) provider: Provider,
    /// With --steps --provider amazon, add this computer and keep owner access on the others.
    #[arg(long, requires = "steps")]
    pub(super) keep_others: bool,
    /// With --steps: the name your other computers show for this one, where the storage
    /// keeps it.
    #[arg(long, requires = "steps")]
    pub(super) computer: Option<String>,
    /// Only show the register the code leads to and who you can be in it.
    #[arg(long, conflicts_with_all = ["as_member", "me"])]
    pub(super) check: bool,
    /// Be the person with this id from `--check`, so your versions stay yours.
    #[arg(long = "as", value_name = "MEMBER_ID", conflicts_with = "me")]
    pub(super) as_member: Option<String>,
    /// Be someone new in the register, with this name.
    #[arg(long, value_name = "NAME")]
    pub(super) me: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
pub(super) enum Absent {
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
pub(super) enum Provider {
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
