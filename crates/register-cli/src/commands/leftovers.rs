use register_core::engine::Register;
use serde_json::json;

use super::find;
use crate::Outcome;
use crate::out::Out;
use crate::text::size;

pub(super) async fn backups(register: &Register, out: &Out) -> Outcome {
    let backups = register.backups().await?;
    out.print(&backups, |backups| {
        let lines: Vec<String> = (backups.iter())
            .map(|b| format!("{}  {}  {}", b.id, size(b.size_bytes), b.folder.display()))
            .collect();
        lines.join("\n")
    });
    Ok(())
}

pub(super) async fn remove_backup(register: &Register, id: &str, out: &Out) -> Outcome {
    register.remove_backup(id).await?;
    out.print(&json!({}), |_| format!("Removed backup {id}"));
    Ok(())
}

pub(super) async fn staged(register: &Register, out: &Out) -> Outcome {
    let staged = register.staged().await?;
    out.print(&staged, |staged| {
        let lines: Vec<String> = (staged.iter())
            .map(|s| format!("{}  {}", s.project, size(s.size_bytes)))
            .collect();
        lines.join("\n")
    });
    Ok(())
}

pub(super) async fn remove_staged(register: &Register, project: &str, out: &Out) -> Outcome {
    register
        .remove_staged(find(register, project).await?)
        .await?;
    out.print(&json!({}), |_| "Removed".into());
    Ok(())
}
