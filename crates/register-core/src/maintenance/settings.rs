use super::{Maintenance, Result};
use crate::model::{FORMAT_VERSION, SettingsRecord, TrashRetention};
use crate::store::{CreateOutcome, StoreError, keys};

/// Each try loses only to another device of the owner changing the setting at that moment.
const SET_ATTEMPTS: usize = 5;

impl Maintenance {
    /// From the latest settings record this app can read; the default when there is none.
    pub async fn trash_retention(&self) -> Result<TrashRetention> {
        let store = self.register.store();
        for number in self.setting_numbers().await?.into_iter().rev() {
            match store
                .read_json::<SettingsRecord>(&keys::setting(number))
                .await
            {
                Ok(record) if (1..=FORMAT_VERSION).contains(&record.format) => {
                    return Ok(record.trash_retention.clamped());
                }
                Ok(_)
                | Err(
                    StoreError::InvalidJson { .. }
                    | StoreError::TooLarge(_)
                    | StoreError::NotFound(_),
                ) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(TrashRetention::DEFAULT)
    }

    /// Adds a settings record after the latest. When another device adds one at the same
    /// moment, this one follows it, so the later change is the one in effect.
    pub async fn set_trash_retention(&self, retention: TrashRetention) -> Result<TrashRetention> {
        let record = SettingsRecord {
            format: FORMAT_VERSION,
            trash_retention: retention.clamped(),
        };
        let store = self.register.store();
        let mut created = CreateOutcome::AlreadyExists;
        for _ in 0..SET_ATTEMPTS {
            let next = self.setting_numbers().await?.last().map_or(1, |n| n + 1);
            created = store.create_json(&keys::setting(next), &record).await?;
            if created == CreateOutcome::Created {
                break;
            }
        }
        match created {
            CreateOutcome::Created => Ok(record.trash_retention),
            CreateOutcome::AlreadyExists => Err(StoreError::AlreadyExists(keys::settings()).into()),
        }
    }

    async fn setting_numbers(&self) -> Result<Vec<u64>> {
        let listing = self.register.store().list(&keys::settings()).await?;
        let mut numbers: Vec<u64> = (listing.objects.iter())
            .filter_map(|object| {
                let number = keys::version_number(&object.location)?;
                (number > 0 && object.location == keys::setting(number)).then_some(number)
            })
            .collect();
        numbers.sort_unstable();
        Ok(numbers)
    }
}
