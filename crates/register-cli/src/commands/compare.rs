use register_core::engine::{self, AbsentAnswer, FolderComparison, Register, RelPath, Settled};
use register_core::model::ContentHash;

use super::{conflict_choices, find};
use crate::args::{Absent, Compare};
use crate::out::Out;
use crate::text::{Compared, backup_text, comparison_text, list};
use crate::{Failure, Outcome};

impl Compare {
    pub(super) async fn run(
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
            return Err(Failure::Command(format!(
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
        return Err(Failure::Command(
            "--absent is only for a project's folder that came back after it \
             was missing"
                .to_owned(),
        ));
    }
    let code = missing_code(lacking);
    match given {
        Some(given) if given == code => Ok(()),
        None if lacking.is_empty() => Ok(()),
        Some(_) => Err(Failure::Command(format!(
            "the files the folder lacks changed since it was compared; \
             compare it again. It lacks now: {}",
            match lacking.is_empty() {
                true => "nothing".to_owned(),
                false => format!("{} (code {code})", list(lacking)),
            }
        ))),
        None => Err(Failure::Command(
            "add --missing with the code `register compare` printed, to \
             confirm which files the answer is for"
                .to_owned(),
        )),
    }
}

/// A short code for a set of paths, so that an answer can name the files it was shown.
fn missing_code(paths: &[RelPath]) -> String {
    let mut sorted: Vec<&str> = paths.iter().map(RelPath::as_str).collect();
    sorted.sort_unstable();
    let digest = ContentHash::of(sorted.join("\n").as_bytes()).to_string();
    digest.chars().take(8).collect()
}
