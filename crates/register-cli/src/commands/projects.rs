use register_core::engine::{self, Error, Register};
use serde_json::json;

use super::{conflict_choices, find};
use crate::out::Out;
use crate::text::{
    backup_text, change_preview_text, list_text, new_folder_text, share_preview_text, status_text,
    update_text, version_text,
};
use crate::{Failure, Outcome};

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

    let list = register.projects().await?;
    out.print(&list, list_text);
    Ok(())
}

    let (monitor, _control) = register.monitor(engine::Settings::default());
    let json = out.json;
    monitor
        .run(move |update| match json {
            true => println!("{}", json!(update)),
            false => println!("{}", update_text(&update)),
        })
        .await;
}

    let detail = register.project(find(register, project).await?).await?;
    out.print(&detail, status_text);
}

    let detail = register.project(find(register, project).await?).await?;
    out.print(&detail.versions, |versions| {
        let lines: Vec<String> = versions.iter().map(version_text).collect();
        lines.join("\n")
    });
}

    let folders = register.new_folders().await?;
    out.print(&folders, |folders| {
        let lines: Vec<String> = (folders.iter()).map(new_folder_text).collect();
        lines.join("\n")
    });
}

    pub(super) async fn run(
        register: &Register,
        out: &Out,
        progress: engine::OnProgress<'_>,
    ) -> Outcome {
            folder,
            message,
            preview,
        let shown = register.preview_add(folder).await?;
        if *preview {
            out.print(&shown, share_preview_text);
        } else {
            out.warn(&shown.warnings);
            let added = register.add(folder, message, progress).await?;
            out.print(&added, |p| format!("Added {} as v1", p.name));
        }
    }
}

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

            project,
            message,
            preview,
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
}

            project,
            preview,
            keep_mine,
            take_theirs,
            to,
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
}

            project,
            version,
            message,
            preview,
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
}

            project,
            discard_unshared,
        let id = find(register, project).await?;
        let backup = register.free_up_space(id, *discard_unshared).await?;
        out.print(&backup, |b| {
            format!("Freed up space{}", backup_text(b.as_ref()))
        });
    }
}

        let id = find(register, project).await?;
        let version = register.trash(id, message).await?;
        out.print(&version, |v| format!("Moved to the trash as v{}", v.number));
    }
}

        let id = find(register, project).await?;
        let version = register.put_back(id, message).await?;
        out.print(&version, |v| format!("Put back as v{}", v.number));
    }
}
