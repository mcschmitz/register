//! Newer versions of the app: found through the updater plugin, installed only when the person
//! asks for it. Builds without the updater's configuration (see `docs/releasing.md`) never look.

use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::problem::Problem;

/// Whether this build was given an update address and the key its updates are signed with.
pub fn configured(config: &tauri::Config) -> bool {
    config.plugins.0.contains_key("updater")
}

pub struct Updates {
    enabled: bool,
    /// The update last found, kept until a later check replaces it.
    found: Mutex<Option<Update>>,
}

impl Updates {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            found: Mutex::new(None),
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum UpdateCheck {
    Off,
    UpToDate,
    #[serde(rename_all = "camelCase")]
    Available {
        version: String,
        notes: Option<String>,
    },
}

#[tauri::command]
pub async fn check_for_update(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> Result<UpdateCheck, Problem> {
    if !updates.enabled {
        return Ok(UpdateCheck::Off);
    }
    let found = app
        .updater()
        .map_err(|_| check_failed())?
        .check()
        .await
        .map_err(|_| check_failed())?;
    let answer = match &found {
        None => UpdateCheck::UpToDate,
        Some(update) => UpdateCheck::Available {
            version: update.version.clone(),
            notes: update.body.clone().filter(|notes| !notes.trim().is_empty()),
        },
    };
    *updates.found.lock().unwrap_or_else(|e| e.into_inner()) = found;
    Ok(answer)
}

/// Downloads the update found last, checks its signature, installs it and starts the new
/// version. Only returns when that fails.
#[tauri::command]
pub async fn install_update(app: AppHandle, updates: State<'_, Updates>) -> Result<(), Problem> {
    let update = updates
        .found
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .ok_or_else(|| {
            Problem::new(
                "update-gone",
                "There’s no newer version to install right now. Check again later.",
            )
        })?;
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(install_failed)?;
    app.restart()
}

fn install_failed(error: tauri_plugin_updater::Error) -> Problem {
    use tauri_plugin_updater::Error as E;
    match error {
        E::Minisign(_)
        | E::Base64(_)
        | E::SignatureUtf8(_)
        | E::SignedVersionMismatch { .. }
        | E::MissingSignedVersion => Problem::new(
            "update-not-genuine",
            "The download didn’t pass the check that it comes from Register’s publisher, so \
             nothing was installed. Keep using this version and try again later.",
        ),
        _ => Problem::new(
            "update-failed",
            "The new version couldn’t be installed. Check the internet connection and try \
             again later.",
        ),
    }
}

fn check_failed() -> Problem {
    Problem::new(
        "update-check-failed",
        "Couldn’t find out whether there’s a newer version. Check the internet connection and \
         try again later.",
    )
}
