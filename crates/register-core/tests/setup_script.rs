//! `setup/google/setup.sh --replace-owner-key` against a stand-in for `gcloud` that keeps the
//! owner account's keys in a folder. What Google itself does with these commands is not checked.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use register_core::engine::{Credential, OwnerSetup, Storage};

const SCRIPT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../setup/google/setup.sh");
const BUCKET: &str = "register-band-k3x9";

/// Logs each call to `calls`; keys are files in `keys/`, a turned-off account is `disabled`.
const FAKE_GCLOUD: &str = r#"#!/usr/bin/env bash
set -euo pipefail
state="$FAKE_GCLOUD_STATE"
echo "$*" >>"$state/calls"
admin="register-admin@register-band-k3x9.iam.gserviceaccount.com"
case "$1 $2 $3" in
  "config get-value account") echo owner@example.com ;;
  "iam service-accounts describe")
    [[ "$4" == "$admin" ]] || exit 1
    [[ -e "$state/disabled" ]] && echo True || true ;;
  "iam service-accounts enable") rm -f "$state/disabled" ;;
  "iam service-accounts keys")
    case "$4" in
      list) ls "$state/keys" ;;
      delete) rm "$state/keys/$5" ;;
      create)
        id="key$(cat "$state/made" 2>/dev/null || echo 0)"
        echo $((${id#key} + 1)) >"$state/made"
        touch "$state/keys/$id"
        printf '{"type":"service_account","project_id":"register-band-k3x9","private_key_id":"%s","private_key":"-----BEGIN PRIVATE KEY-----\\nfake\\n-----END PRIVATE KEY-----\\n","client_email":"%s","token_uri":"https://oauth2.googleapis.com/token"}' "$id" "$admin" >"$5" ;;
      *) exit 2 ;;
    esac ;;
  *) exit 2 ;;
esac
"#;

fn run(state: &Path) -> Output {
    let bin = state.join("bin");
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    Command::new("bash")
        .args([SCRIPT, "--replace-owner-key", BUCKET])
        .env("PATH", path)
        .env("FAKE_GCLOUD_STATE", state)
        .output()
        .unwrap()
}

fn keys(state: &Path) -> Vec<String> {
    let mut keys: Vec<String> = (fs::read_dir(state.join("keys")).unwrap())
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    keys.sort();
    keys
}

/// The bucket and the key id in the setup code the run printed.
fn printed(output: &Output) -> (String, String) {
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let code = (stdout.lines())
        .find(|line| line.starts_with("register-setup1-"))
        .unwrap();
    let setup = OwnerSetup::parse(code).unwrap();
    let Credential::GcsServiceAccountKey(key) = setup.credential else {
        panic!("not a Google key");
    };
    let key: serde_json::Value = serde_json::from_str(key.expose()).unwrap();
    (
        Storage::of(&setup.location).name,
        key["private_key_id"].as_str().unwrap().to_owned(),
    )
}

#[test]
fn replacing_the_owner_key_leaves_one_new_key_on_a_working_account_and_can_be_repeated() {
    let state = tempfile::tempdir().unwrap();
    let state = state.path();
    fs::create_dir_all(state.join("bin")).unwrap();
    fs::create_dir_all(state.join("keys")).unwrap();
    let gcloud = state.join("bin/gcloud");
    fs::write(&gcloud, FAKE_GCLOUD).unwrap();
    fs::set_permissions(&gcloud, fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(state.join("keys/leaked"), "").unwrap();
    fs::write(state.join("keys/older"), "").unwrap();
    fs::write(state.join("disabled"), "").unwrap();

    let first = run(state);
    let first_keys = keys(state);
    let again = run(state);

    assert_eq!(printed(&first), (BUCKET.to_owned(), "key0".to_owned()));
    assert_eq!(first_keys, ["key0"]);
    let said = String::from_utf8_lossy(&first.stdout);
    assert!(said.contains("Removed 2 old key(s)"), "{said}");
    assert!(said.contains("back on"), "{said}");
    assert_eq!(printed(&again), (BUCKET.to_owned(), "key1".to_owned()));
    assert_eq!(keys(state), ["key1"]);
    assert!(!state.join("disabled").exists());
    let calls = fs::read_to_string(state.join("calls")).unwrap();
    for call in calls.lines() {
        let owner_account =
            call.starts_with("iam service-accounts ") && call.contains("register-admin@");
        assert!(
            owner_account || call == "config get-value account",
            "{call}"
        );
    }
}
