use register_core::engine::{self, Error, Register};
use serde_json::json;

use super::{conflict_choices, find};
use crate::args::{Add, Free, PutBack, Restore, Share, Trash, Update};
use crate::out::Out;
use crate::text::{
    backup_text, change_preview_text, list_text, new_folder_text, share_preview_text, status_text,
    update_text, version_text,
};
use crate::{Failure, Outcome};

pub(super) fn info(register: &Register, out: &Out) {
    out.print(&register.info(), |info| {
        let role = if info.is_owner { "owner" } else { "member" };
        format!(
            "{}\nfolder: {}\nme: {} ({role})\nstorage: {}",
            info.name,
            info.folder.display(),
            info.me.name,
            info.storage.summary()
        )
    });
}

pub(super) async fn list(register: &Register, out: &Out) -> Outcome {
    let list = register.projects().await?;
    out.print(&list, list_text);
    Ok(())
}

pub(super) async fn watch(register: &Register, out: &Out) {
    let (monitor, _control) = register.monitor(engine::Settings::default());
    let json = matches!(out, Out::Json);
    monitor
        .run(move |update| match json {
            true => println!("{}", json!(update)),
            false => println!("{}", update_text(&update)),
        })
        .await;
}

pub(super) async fn status(register: &Register, project: &str, out: &Out) -> Outcome {
    let detail = register.project(find(register, project).await?).await?;
    out.print(&detail, status_text);
    Ok(())
}

pub(super) async fn history(register: &Register, project: &str, out: &Out) -> Outcome {
    let detail = register.project(find(register, project).await?).await?;
    out.print(&detail.versions, |versions| {
        let lines: Vec<String> = versions.iter().map(version_text).collect();
        lines.join("\n")
    });
    Ok(())
}

pub(super) async fn folders(register: &Register, out: &Out) -> Outcome {
    let folders = register.new_folders().await?;
    out.print(&folders, |folders| {
        let lines: Vec<String> = (folders.iter()).map(new_folder_text).collect();
        lines.join("\n")
    });
    Ok(())
}

impl Add {
    pub(super) async fn run(
        &self,
        register: &Register,
        out: &Out,
        progress: engine::OnProgress<'_>,
    ) -> Outcome {
        let Self {
            folder,
            message,
            preview,
        } = self;
        let shown = register.preview_add(folder).await?;
        if *preview {
            out.print(&shown, share_preview_text);
        } else {
            out.warn(&shown.warnings);
            let added = register.add(folder, message, progress).await?;
            out.print(&added, |p| format!("Added {} as v1", p.name));
        }
        Ok(())
    }
}

pub(super) async fn download(
    register: &Register,
    project: &str,
    out: &Out,
    progress: engine::OnProgress<'_>,
) -> Outcome {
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
    Ok(())
}

impl Share {
    pub(super) async fn run(
        &self,
        register: &Register,
        out: &Out,
        progress: engine::OnProgress<'_>,
    ) -> Outcome {
        let Self {
            project,
            message,
            preview,
        } = self;
        let id = find(register, project).await?;
        let shown = register.preview_share(id).await?;
        if *preview {
            out.print(&shown, share_preview_text);
        } else {
            out.warn(&shown.warnings);
            let version = register.share(id, message, progress).await?;
            out.print(&version, |v| format!("Shared v{}", v.number));
        }
        Ok(())
    }
}

impl Update {
    pub(super) async fn run(
        &self,
        register: &Register,
        out: &Out,
        progress: engine::OnProgress<'_>,
    ) -> Outcome {
        let Self {
            project,
            preview,
            keep_mine,
            take_theirs,
            to,
        } = self;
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
        Ok(())
    }
}

impl Restore {
    pub(super) async fn run(
        &self,
        register: &Register,
        out: &Out,
        progress: engine::OnProgress<'_>,
    ) -> Outcome {
        let Self {
            project,
            version,
            message,
            preview,
        } = self;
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
        Ok(())
    }
}

impl Free {
    pub(super) async fn run(&self, register: &Register, out: &Out) -> Outcome {
        let Self {
            project,
            discard_unshared,
        } = self;
        let id = find(register, project).await?;
        let backup = register.free_up_space(id, *discard_unshared).await?;
        out.print(&backup, |b| {
            format!("Freed up space{}", backup_text(b.as_ref()))
        });
        Ok(())
    }
}

impl Trash {
    pub(super) async fn run(&self, register: &Register, out: &Out) -> Outcome {
        let Self { project, message } = self;
        let id = find(register, project).await?;
        let version = register.trash(id, message).await?;
        out.print(&version, |v| format!("Moved to the trash as v{}", v.number));
        Ok(())
    }
}

impl PutBack {
    pub(super) async fn run(&self, register: &Register, out: &Out) -> Outcome {
        let Self { project, message } = self;
        let id = find(register, project).await?;
        let version = register.put_back(id, message).await?;
        out.print(&version, |v| format!("Put back as v{}", v.number));
        Ok(())
    }
}
