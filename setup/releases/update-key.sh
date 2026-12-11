#!/usr/bin/env bash
# Run on your Mac, in the folder of Register. Makes the key that signs updates (once) and puts it
# and the other update settings into the repository's settings with the gh command. Without gh,
# or when it is not signed in, it says what to set by hand. It never prints the key or its password.
# Usage: bash setup/releases/update-key.sh [--bucket NAME --provider NAME --service-account EMAIL]
set -euo pipefail
umask 077

repository="${REGISTER_REPOSITORY:-mcschmitz/register}"
key="${REGISTER_UPDATE_KEY:-$HOME/.tauri/register-updates.key}"
bucket="" provider="" service_account=""

fail() { printf '\n%s\n' "$*" >&2; exit 1; }

while [[ $# -gt 0 ]]; do
  case "$1" in
    --bucket) bucket="${2:-}"; shift 2 ;;
    --provider) provider="${2:-}"; shift 2 ;;
    --service-account) service_account="${2:-}"; shift 2 ;;
    *) fail "Unknown option $1. See the top of this file." ;;
  esac
done

[[ -f pnpm-workspace.yaml ]] || fail "Run this in the folder of Register (the one with pnpm-workspace.yaml)."
command -v pnpm >/dev/null || fail "pnpm is not installed. See the README for how to set up the project."

if [[ -f "$key" ]]; then
  echo "The update key $key exists and is kept as it is."
  read -r -s -p "Its password: " password
  echo
  [[ -n "$password" ]] || fail "The password is empty."
else
  echo "Making the key that signs updates. Choose a password and keep it with the key."
  read -r -s -p "New password: " password
  echo
  read -r -s -p "Again: " again
  echo
  [[ -n "$password" ]] || fail "The password is empty."
  [[ "$password" == "$again" ]] || fail "The two passwords differ. Nothing was made."
  mkdir -p "$(dirname "$key")"
  pnpm --filter @register/desktop tauri signer generate --write-keys "$key" --password "$password" >/dev/null
  [[ -f "$key" && -f "$key.pub" ]] || fail "The key was not made."
fi

settings_by_hand() {
  echo
  echo "Set these by hand in the repository (Settings, Secrets and variables, Actions):"
  echo "  Secret   TAURI_SIGNING_PRIVATE_KEY           the whole content of $key"
  echo "  Secret   TAURI_SIGNING_PRIVATE_KEY_PASSWORD  the password you chose"
  echo "  Variable UPDATE_PUBLIC_KEY                   the whole content of $key.pub:"
  cat "$key.pub"
  if [[ -n "$bucket" ]]; then
    echo "  Variable UPDATE_BUCKET                       $bucket"
    echo "  Variable UPDATE_URL                          https://storage.googleapis.com/$bucket/latest.json"
  fi
  if [[ -n "$provider" ]]; then echo "  Variable UPDATE_IDENTITY_PROVIDER            $provider"; fi
  if [[ -n "$service_account" ]]; then echo "  Variable UPDATE_SERVICE_ACCOUNT              $service_account"; fi
}

if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
  gh secret set TAURI_SIGNING_PRIVATE_KEY --repo "$repository" <"$key"
  printf '%s' "$password" | gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo "$repository"
  gh variable set UPDATE_PUBLIC_KEY --repo "$repository" <"$key.pub"
  if [[ -n "$bucket" ]]; then
    gh variable set UPDATE_BUCKET --repo "$repository" --body "$bucket"
    gh variable set UPDATE_URL --repo "$repository" --body "https://storage.googleapis.com/$bucket/latest.json"
  fi
  if [[ -n "$provider" ]]; then gh variable set UPDATE_IDENTITY_PROVIDER --repo "$repository" --body "$provider"; fi
  if [[ -n "$service_account" ]]; then gh variable set UPDATE_SERVICE_ACCOUNT --repo "$repository" --body "$service_account"; fi
  echo
  echo "The repository's update settings are set."
else
  echo
  echo "The gh command is not installed or not signed in (gh auth login), so nothing was set."
  settings_by_hand
fi

echo
echo "The update key is in $key (private) and $key.pub (public)."
echo "Back up the private key file and its password somewhere safe now: without them no installed copy can ever be updated again."
