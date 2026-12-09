use std::collections::HashSet;

use chrono::{DateTime, Utc};
use futures::{StreamExt, TryStreamExt, stream};
use ulid::Ulid;

use super::plan::{self, Content, Erasure, Plan};
use super::{Maintenance, MaintenanceError, Request, Result, StorageTime};
use crate::store::{StoreError, keys};

const PARALLEL_CHANGES: usize = 8;

impl Maintenance {
    /// What [`run`](Self::run) would do at `now`, without changing anything.
    pub async fn preview(&self, request: Request, now: DateTime<Utc>) -> Result<Plan> {
        let survey = self.survey().await?;
        let erasures = plan::select(&survey, request, now)?;
        Ok(plan::plan(&survey, erasures, &HashSet::new(), now))
    }

    /// Puts back content that versions refer to, then erases what `request` asks for and moves
    /// content nothing refers to any more to `erasing/`, and deletes for good what has been
    /// there long enough. Returns the versions erased and the content moved.
    ///
    /// Without permission to delete, or while a version cannot be read, only puts content
    /// back; an explicit request then fails.
    pub async fn run(&self, request: Request, time: StorageTime) -> Result<Plan> {
        let survey = self.survey().await?;
        let erasures = plan::select(&survey, request, time.now)?;
        let first = plan::plan(&survey, erasures, &HashSet::new(), time.now);
        self.put_back(&first).await?;
        let refused = if !first.blocked.is_empty() {
            Some(MaintenanceError::Blocked(first.blocked.clone()))
        } else if !time.can_delete {
            Some(MaintenanceError::CannotDelete)
        } else {
            None
        };
        if let Some(refused) = refused {
            return match request {
                Request::Expired => Ok(Plan::default()),
                _ => Err(refused),
            };
        }
        for erasure in &first.erasures {
            self.erase_versions(erasure).await?;
        }
        // Read again: a version created meanwhile may refer to content the first plan would
        // have moved.
        let survey = self.survey().await?;
        let second = plan::plan(&survey, Vec::new(), &first.erased_content, time.now);
        self.put_back(&second).await?;
        if !second.blocked.is_empty() {
            return Ok(Plan {
                erasures: first.erasures,
                blocked: second.blocked,
                ..Plan::default()
            });
        }
        // Owned items keep the future `Send`, so applications can run it on any thread.
        stream::iter(second.quarantine.clone())
            .map(|content| self.move_to_erasing(content))
            .buffer_unordered(PARALLEL_CHANGES)
            .try_collect::<()>()
            .await?;
        let store = self.register.store();
        for key in &second.delete {
            store.delete(key).await?;
        }
        Ok(Plan {
            erasures: first.erasures,
            ..second
        })
    }

    /// Only creates objects, so it runs even when nothing may be deleted.
    async fn put_back(&self, plan: &Plan) -> Result<()> {
        let store = self.register.store();
        for (hash, copies) in &plan.repair {
            for copy in copies {
                match store
                    .copy_new(&keys::erasing_copy(hash, *copy), &keys::blob(hash))
                    .await
                {
                    Ok(_) => break,
                    Err(StoreError::NotFound(_)) => continue,
                    Err(e) => return Err(e.into()),
                }
            }
        }
        for (hash, copy) in &plan.mark {
            store
                .create_json(&keys::erasing_gone(hash, *copy), &())
                .await?;
        }
        Ok(())
    }

    /// Oldest first and the latest last, so that until the end the project stays in the trash
    /// and its time there stays run out, and an interrupted erase is finished by the next pass.
    async fn erase_versions(&self, erasure: &Erasure) -> Result<()> {
        let store = self.register.store();
        let (latest, older) = match (erasure.whole, erasure.numbers.split_last()) {
            (true, Some((latest, older))) => (Some(*latest), older),
            _ => (None, &erasure.numbers[..]),
        };
        for number in older {
            store
                .delete(&keys::version(erasure.project, *number))
                .await?;
        }
        let Some(latest) = latest else {
            return Ok(());
        };
        // A project brought back meanwhile keeps its trash marker, so that its new latest
        // version still has the one before it. Records that appeared below the marker were not
        // read; the next pass reads them and finishes.
        let listed = store.list(&keys::versions(erasure.project)).await?;
        let only_marker = (listed.objects.iter())
            .filter_map(|object| keys::version_key(&object.location))
            .all(|(_, number)| number == latest);
        if only_marker {
            store
                .delete(&keys::version(erasure.project, latest))
                .await?;
        }
        Ok(())
    }

    /// The original is deleted only once this pass's own copy of it is in place, and the
    /// copy's quarantine starts after the deletion.
    async fn move_to_erasing(&self, content: Content) -> Result<()> {
        let store = self.register.store();
        let original = keys::blob(&content.hash);
        let id = Ulid::new();
        let copy = keys::erasing_copy(&content.hash, id);
        match store.copy_new(&original, &copy).await {
            Ok(_) => {}
            Err(StoreError::NotFound(_)) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
        let copied = store.head(&copy).await?;
        if copied.map(|meta| meta.size) != Some(content.size) {
            return Ok(());
        }
        store.delete(&original).await?;
        store
            .create_json(&keys::erasing_gone(&content.hash, id), &())
            .await?;
        Ok(())
    }
}
