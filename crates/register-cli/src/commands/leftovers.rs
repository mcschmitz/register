use register_core::engine::Register;
use serde_json::json;

use super::find;
use crate::Outcome;
use crate::args::Command;
use crate::out::Out;
use crate::text::size;

pub(super) async fn run(register: &Register, command: &Command, out: &Out) -> Outcome {
    match command {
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
        _ => unreachable!("only the commands on backups and leftover content come here"),
    }
    Ok(())
}
