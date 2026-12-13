//! `setup/releases/setup.sh` against a stand-in for `gcloud` that remembers what exists, and
//! `setup/releases/update-key.sh` against stand-ins for `pnpm` and `gh`. What Google, the Tauri
//! tool and GitHub do with these commands is not checked.
#![cfg(unix)]

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

const SETUP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../setup/releases/setup.sh");
const UPDATE_KEY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../setup/releases/update-key.sh"
);

/// Logs each call to `calls`; what exists is a file in the state folder. With `forbid-public`
/// present, making the bucket public fails the way an organization rule does.
const FAKE_GCLOUD: &str = r#"#!/usr/bin/env bash
set -euo pipefail
state="$FAKE_STATE"
echo "$*" >>"$state/calls"
has() { [[ -e "$state/$1" ]]; }
case "$1 $2" in
  "config get-value") echo owner@example.com ;;
  "projects describe") has project ;;
  "projects create") touch "$state/project" ;;
  "billing accounts") echo billingAccounts/AAA ;;
  "billing projects") [[ "$3" == describe ]] && echo True || true ;;
  "services enable") ;;
  "storage buckets")
    case "$3" in
      describe) has bucket ;;
      create) touch "$state/bucket" ;;
      update) ;;
      add-iam-policy-binding)
        if [[ "$*" == *allUsers* ]] && has forbid-public; then
          echo "ERROR: One or more users named in the policy do not belong to a permitted customer." >&2
          exit 1
        fi ;;
    esac ;;
  "iam service-accounts")
    case "$3" in
      describe) has service-account ;;
      create) touch "$state/service-account" ;;
      add-iam-policy-binding) ;;
    esac ;;
  "iam workload-identity-pools")
    case "$3" in
      describe) has pool && echo projects/123456/locations/global/workloadIdentityPools/github ;;
      create) touch "$state/pool" ;;
      providers)
        case "$4" in
          describe) has provider && echo projects/123456/locations/global/workloadIdentityPools/github/providers/register ;;
          create-oidc) touch "$state/provider" ;;
          update-oidc) ;;
        esac ;;
    esac ;;
  *) echo "unexpected: $*" >&2; exit 2 ;;
esac
"#;

const FAKE_PNPM: &str = r#"#!/usr/bin/env bash
set -euo pipefail
echo "$*" >>"$FAKE_STATE/pnpm_calls"
while [[ $# -gt 0 ]]; do
  [[ "$1" == --write-keys ]] && key="$2"
  shift
done
echo "FAKE-PRIVATE-KEY" >"$key"
echo "FAKE-PUBLIC-KEY" >"$key.pub"
echo "Your keypair was generated successfully"
"#;

/// Records secrets and variables as `NAME=value` lines in `settings`.
const FAKE_GH: &str = r#"#!/usr/bin/env bash
set -euo pipefail
if [[ "$1 $2" == "auth status" ]]; then [[ -e "$FAKE_STATE/gh-signed-in" ]]; exit; fi
name="$3"
body=""
shift 3
while [[ $# -gt 0 ]]; do
  [[ "$1" == --body ]] && body="$2"
  shift
done
[[ -n "$body" ]] || body=$(cat)
echo "$name=$body" >>"$FAKE_STATE/settings"
"#;

fn executable(path: &Path, content: &str) {
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn stand_ins(state: &Path, tools: &[(&str, &str)]) {
    fs::create_dir_all(state.join("bin")).unwrap();
    for (name, script) in tools {
        executable(&state.join("bin").join(name), script);
    }
}

fn run(script: &str, args: &[&str], state: &Path, home: &Path, input: &str) -> Output {
    let path = format!(
        "{}:{}",
        state.join("bin").display(),
        std::env::var("PATH").unwrap()
    );
    let mut child = Command::new("bash")
        .arg(script)
        .args(args)
        .current_dir(home)
        .env("PATH", path)
        .env("HOME", home)
        .env("FAKE_STATE", state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn calls(state: &Path) -> Vec<String> {
    (fs::read_to_string(state.join("calls")).unwrap_or_default())
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn setting_up_the_update_storage_twice_makes_everything_once_and_prints_the_same_settings() {
    let state = tempfile::tempdir().unwrap();
    let state = state.path();
    stand_ins(state, &[("gcloud", FAKE_GCLOUD)]);

    let first = run(SETUP, &["europe-west1"], state, state, "");
    let after_first = calls(state).len();
    let again = run(SETUP, &["europe-west1"], state, state, "");

    assert!(first.status.success(), "{}", said(&first));
    let setting = |output: &Output, name: &str| {
        let text = said(output);
        let line = text.lines().find(|line| line.starts_with(name)).unwrap();
        line[name.len()..].to_owned()
    };
    let bucket = setting(&first, "UPDATE_BUCKET=");
    assert!(bucket.starts_with("register-releases-"), "{bucket}");
    assert_eq!(
        setting(&first, "UPDATE_IDENTITY_PROVIDER="),
        "projects/123456/locations/global/workloadIdentityPools/github/providers/register"
    );
    assert_eq!(
        setting(&first, "UPDATE_SERVICE_ACCOUNT="),
        format!("register-releases@{bucket}.iam.gserviceaccount.com")
    );
    assert_eq!(
        setting(&first, "UPDATE_URL="),
        format!("https://storage.googleapis.com/{bucket}/latest.json")
    );
    for name in [
        "UPDATE_BUCKET=",
        "UPDATE_IDENTITY_PROVIDER=",
        "UPDATE_SERVICE_ACCOUNT=",
        "UPDATE_URL=",
    ] {
        assert_eq!(setting(&first, name), setting(&again, name));
    }

    let first_calls = &calls(state)[..after_first];
    let wanted = |part: &str| first_calls.iter().any(|call| call.contains(part));
    assert!(wanted(
        "--member=allUsers --role=roles/storage.objectViewer"
    ));
    assert!(wanted(&format!(
        "gs://{bucket} --member=serviceAccount:register-releases@{bucket}.iam.gserviceaccount.com --role=roles/storage.objectAdmin"
    )));
    assert!(wanted(
        "--attribute-condition=assertion.repository == 'mcschmitz/register'"
    ));
    assert!(wanted(
        "--member=principalSet://iam.googleapis.com/projects/123456/locations/global/workloadIdentityPools/github/attribute.repository/mcschmitz/register"
    ));
    let created = |calls: &[String]| calls.iter().filter(|call| call.contains(" create")).count();
    assert_eq!(created(first_calls), 5, "{first_calls:?}");
    assert_eq!(created(&calls(state)[after_first..]), 0);
}

#[test]
fn setting_up_stops_before_creating_access_when_the_account_forbids_public_storage() {
    let state = tempfile::tempdir().unwrap();
    let state = state.path();
    stand_ins(state, &[("gcloud", FAKE_GCLOUD)]);
    fs::write(state.join("forbid-public"), "").unwrap();

    let output = run(SETUP, &["europe-west1"], state, state, "");

    assert!(!output.status.success());
    assert!(
        said(&output).contains("does not allow storage that anyone can download"),
        "{}",
        said(&output)
    );
    assert!(!state.join("service-account").exists());
    assert!(!state.join("pool").exists());
}

fn key_files(home: &Path) -> (String, String) {
    let key = home.join(".tauri/register-updates.key");
    (
        key.display().to_string(),
        fs::read_to_string(key.with_extension("key.pub")).unwrap_or_default(),
    )
}

#[test]
fn the_update_key_goes_into_the_repository_settings_without_being_printed() {
    let state = tempfile::tempdir().unwrap();
    let state = state.path();
    stand_ins(state, &[("pnpm", FAKE_PNPM), ("gh", FAKE_GH)]);
    fs::write(state.join("gh-signed-in"), "").unwrap();
    fs::write(state.join("pnpm-workspace.yaml"), "").unwrap();
    let args = [
        "--bucket",
        "register-releases-1a2b3c4d",
        "--provider",
        "projects/1/locations/global/workloadIdentityPools/github/providers/register",
        "--service-account",
        "register-releases@p.iam.gserviceaccount.com",
    ];

    let output = run(UPDATE_KEY, &args, state, state, "hunter2\nhunter2\n");
    let again = run(UPDATE_KEY, &args, state, state, "hunter2\n");

    assert!(output.status.success(), "{}", said(&output));
    for text in [said(&output), said(&again)] {
        assert!(!text.contains("FAKE-PRIVATE-KEY") && !text.contains("hunter2"));
        assert!(text.contains(&key_files(state).0) && text.contains("Back up"));
    }
    let settings = fs::read_to_string(state.join("settings")).unwrap();
    let first_run: Vec<&str> = settings.lines().take(7).collect();
    assert_eq!(
        first_run,
        [
            "TAURI_SIGNING_PRIVATE_KEY=FAKE-PRIVATE-KEY",
            "TAURI_SIGNING_PRIVATE_KEY_PASSWORD=hunter2",
            "UPDATE_PUBLIC_KEY=FAKE-PUBLIC-KEY",
            "UPDATE_BUCKET=register-releases-1a2b3c4d",
            "UPDATE_URL=https://storage.googleapis.com/register-releases-1a2b3c4d/latest.json",
            "UPDATE_IDENTITY_PROVIDER=projects/1/locations/global/workloadIdentityPools/github/providers/register",
            "UPDATE_SERVICE_ACCOUNT=register-releases@p.iam.gserviceaccount.com",
        ]
    );
    let made = fs::read_to_string(state.join("pnpm_calls")).unwrap();
    assert_eq!(made.lines().count(), 1, "the key is made only once");
}

#[test]
fn without_a_signed_in_gh_the_update_key_script_says_what_to_set_by_hand() {
    let state = tempfile::tempdir().unwrap();
    let state = state.path();
    stand_ins(state, &[("pnpm", FAKE_PNPM), ("gh", FAKE_GH)]);
    fs::write(state.join("pnpm-workspace.yaml"), "").unwrap();

    let output = run(UPDATE_KEY, &[], state, state, "hunter2\nhunter2\n");

    assert!(output.status.success(), "{}", said(&output));
    let text = said(&output);
    assert!(
        text.contains("TAURI_SIGNING_PRIVATE_KEY_PASSWORD") && text.contains("FAKE-PUBLIC-KEY")
    );
    assert!(!text.contains("FAKE-PRIVATE-KEY") && !text.contains("hunter2"));
    assert!(!state.join("settings").exists());
}
