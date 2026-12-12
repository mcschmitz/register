//! Sharing a folder for the first time, in two steps: [`Register::start_add`] claims the folder
//! and records the note on this computer; [`Register::finish_add`] uploads the files and
//! creates version 1, which is when the project comes into existence for everyone. Adds take
//! turns, one at a time, and one that is waiting or uploading can be cancelled.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};
use ulid::Ulid;

use super::state::{self, AddingFile};
use super::{Register, Result, VersionsError, local_dir_name, project_name, same_name};
use crate::access::resolves_into_local_dir;
use crate::model::{ProjectId, Version};
use crate::scan::IgnoreRules;
use crate::store::Progress;

/// How many adds upload at once. One upload already moves several files in parallel and fills
/// a home connection, so a second one would only slow the first down.
const ADDS_AT_ONCE: usize = 1;

#[derive(Debug)]
pub(super) struct AddQueue {
    turns: std::sync::Arc<Semaphore>,
    cancels: Mutex<HashMap<ProjectId, watch::Sender<bool>>>,
    /// Keeps two adds from claiming the same folder.
    claiming: tokio::sync::Mutex<()>,
}

impl Default for AddQueue {
    fn default() -> Self {
        Self {
            turns: std::sync::Arc::new(Semaphore::new(ADDS_AT_ONCE)),
            cancels: Mutex::default(),
            claiming: tokio::sync::Mutex::default(),
        }
    }
}

impl AddQueue {
    fn cancelled(&self, project: ProjectId) -> watch::Receiver<bool> {
        let mut cancels = self.cancels.lock().unwrap_or_else(PoisonError::into_inner);
        let sender = cancels
            .entry(project)
            .or_insert_with(|| watch::channel(false).0);
        sender.subscribe()
    }

    fn cancel(&self, project: ProjectId) {
        let cancels = self.cancels.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(sender) = cancels.get(&project) {
            sender.send_replace(true);
        }
    }

    fn forget(&self, project: ProjectId) {
        let mut cancels = self.cancels.lock().unwrap_or_else(PoisonError::into_inner);
        cancels.remove(&project);
    }
}

/// A folder being shared for the first time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Adding {
    pub project: ProjectId,
    /// The project folder inside the register, spelled as on this computer.
    pub folder: String,
    pub message: String,
}

/// This add's turn to upload, held until dropped.
#[derive(Debug)]
pub struct AddTurn {
    project: ProjectId,
    cancelled: watch::Receiver<bool>,
    _permit: OwnedSemaphorePermit,
}

impl Register {
    /// Claims `folder`, a folder directly inside the register, for a new project with `message`
    /// as the note of its version 1, and returns the project's id. Nothing is stored yet. A
    /// folder whose add has not finished keeps its project.
    pub async fn start_add(&self, folder: &str, message: &str) -> Result<ProjectId> {
        let name = project_name(folder)?;
        let path = self.root.join(folder);
        if resolves_into_local_dir(&self.root, &path) {
            return Err(local_dir_name(folder));
        }
        let is_folder = (tokio::fs::symlink_metadata(&path).await).is_ok_and(|m| m.is_dir());
        if !is_folder {
            return Err(VersionsError::FolderNotFound(folder.to_owned()));
        }
        let _claiming = self.adds.claiming.lock().await;
        let earlier = self.adding().await?.into_iter();
        if let Some(adding) = earlier.into_iter().find(|a| same_name(&a.folder, folder)) {
            return Ok(adding.project);
        }
        if state::folders(&self.root, None)
            .await?
            .iter()
            .any(|existing| same_name(existing, folder))
        {
            return Err(VersionsError::AlreadyAProject(folder.to_owned()));
        }
        self.refuse_taken_name(&name, None).await?;
        let project = ProjectId(Ulid::new());
        let adding = AddingFile {
            folder: folder.to_owned(),
            message: message.to_owned(),
        };
        state::save_adding(&self.root, project, Some(&adding)).await?;
        Ok(project)
    }

    /// Every folder whose add has not finished. One whose version 1 is recorded on this
    /// computer is finished, and its record is removed.
    pub async fn adding(&self) -> Result<Vec<Adding>> {
        let mut found = Vec::new();
        for (project, adding) in state::adding(&self.root).await? {
            let shared = state::load(&self.root, project)
                .await
                .is_ok_and(|state| state.is_some_and(|state| state.checked_out.is_some()));
            if shared {
                state::save_adding(&self.root, project, None).await?;
                continue;
            }
            found.push(Adding {
                project,
                folder: adding.folder,
                message: adding.message,
            });
        }
        found.sort_by_key(|adding| adding.project);
        Ok(found)
    }

    /// Waits until no other add uploads. Fails with [`VersionsError::Cancelled`] when this
    /// add is cancelled meanwhile.
    pub async fn add_turn(&self, project: ProjectId) -> Result<AddTurn> {
        let mut cancelled = self.adds.cancelled(project);
        let turns = self.adds.turns.clone();
        tokio::select! {
            permit = turns.acquire_owned() => Ok(AddTurn {
                project,
                cancelled,
                _permit: permit.map_err(|_| VersionsError::Cancelled)?,
            }),
            () = until_cancelled(&mut cancelled) => Err(VersionsError::Cancelled),
        }
    }

    /// Uploads the folder an add claimed and creates its version 1. Content already stored by
    /// an earlier attempt is not sent again. Until the upload is done, cancelling stops it
    /// with [`VersionsError::Cancelled`]; after that, the add finishes.
    pub async fn finish_add(
        &self,
        turn: &mut AddTurn,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<Version> {
        let project = turn.project;
        let mut copy = self.working_copy(project).await?;
        if let Some(version) = copy.checked_out().cloned() {
            state::save_adding(&self.root, project, None).await?;
            return Ok(version);
        }
        let adding = (state::load_adding(&self.root, project).await?)
            .ok_or(VersionsError::ProjectNotFound)?;
        let name = project_name(&adding.folder)?;
        self.refuse_taken_name(&name, Some(project)).await?;
        let cancelled = until_cancelled(&mut turn.cancelled);
        let version = copy
            .add(
                &adding.folder,
                name,
                &adding.message,
                rules,
                progress,
                cancelled,
            )
            .await?;
        state::save_adding(&self.root, project, None).await?;
        self.adds.forget(project);
        Ok(version)
    }

    /// Stops an add that is waiting or uploading and forgets it on this computer. The folder
    /// is not touched. False when its version 1 was created before it could stop; the project
    /// then stays.
    pub async fn cancel_add(&self, project: ProjectId) -> Result<bool> {
        self.adds.cancel(project);
        let cancelled = async {
            let copy = self.working_copy(project).await?;
            let shared = copy.checked_out().is_some();
            if !shared {
                state::save_adding(&self.root, project, None).await?;
            }
            Ok(!shared)
        }
        .await;
        self.adds.forget(project);
        cancelled
    }

    /// Claims a folder and shares it as version 1 in one go.
    pub async fn add_project(
        &self,
        folder: &str,
        message: &str,
        rules: &IgnoreRules,
        progress: Progress<'_>,
    ) -> Result<Version> {
        let project = self.start_add(folder, message).await?;
        let mut turn = self.add_turn(project).await?;
        self.finish_add(&mut turn, rules, progress).await
    }

    pub(super) async fn refuse_taken_name(&self, name: &str, own: Option<ProjectId>) -> Result<()> {
        let taken = (self.projects().await?.projects.iter()).any(|project| {
            Some(project.id) != own && !project.trashed && same_name(&project.name, name)
        });
        if taken {
            return Err(VersionsError::NameTaken(name.to_owned()));
        }
        Ok(())
    }
}

/// Never resolves when nothing can cancel any more.
async fn until_cancelled(cancelled: &mut watch::Receiver<bool>) {
    if cancelled.wait_for(|cancelled| *cancelled).await.is_err() {
        std::future::pending::<()>().await;
    }
}
