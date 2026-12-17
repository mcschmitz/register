#!/usr/bin/env bash
# Run in Google Cloud Shell. Creates a project that holds only a Register bucket and the app's
# admin service account, then prints the setup code to paste into the Register app.
# The app embeds this file in the command it asks the owner to paste (provision::google).
# Usage: bash setup.sh [region]
#        bash setup.sh --replace-owner-key [BUCKET]   (an existing register's new owner key;
#                                                      without BUCKET, asks which register)
#        bash setup.sh --setup-code BUCKET KEY_FILE   (only prints a code; used for test fixtures)
set -euo pipefail
umask 077

# The app parses this in crates/register-core/src/provision/setup.rs.
setup_code() {
  python3 - "$1" "$2" <<'PY'
import base64, json, sys, zlib
with open(sys.argv[2]) as key:
    payload = {"provider": "gcs", "bucket": sys.argv[1], "service_account_key": key.read()}
packed = zlib.compress(json.dumps(payload, separators=(",", ":")).encode(), 9)
print("register-setup1-" + base64.b32encode(packed).decode().rstrip("=").lower())
PY
}

if [[ "${1:-}" == --setup-code ]]; then
  setup_code "$2" "$3"
  exit
fi

say() { printf '\n%s\n' "$*"; }
fail() { printf '\n%s\n' "$*" >&2; exit 1; }

signed_in() {
  local account
  account=$(gcloud config get-value account 2>/dev/null || true)
  [[ -n "$account" ]] || fail "Cloud Shell is not signed in. Reload the page and allow Cloud Shell to use your account."
}

no_keys_allowed() {
  fail "Your Google account does not allow app keys. If your account belongs to a company or school, ask its administrator to allow service account keys for project $1, then run this again."
}

# The name of the register in storage $1, without anything a terminal would act on, or nothing when
# it cannot be read. Fails when the storage holds no register: register.json is not in it.
register_name() {
  local json="" listed
  if ! json=$(gcloud storage cat "gs://$1/register.json" 2>/dev/null); then
    if listed=$(gcloud storage ls "gs://$1" 2>/dev/null) && ! grep -qxF "gs://$1/register.json" <<<"$listed"; then
      return 1
    fi
  fi
  python3 -c '
import json, sys
try:
    name = str(json.load(sys.stdin)["name"])
except Exception:
    name = ""
print("".join(c for c in name if c.isprintable())[:60])
' <<<"$json"
}

# The bucket of one of the signed-in account's registers, and its name: the projects the setup made
# that hold Register's owner account and a register. Asks which one when there are several.
find_storage() {
  local projects project name
  local found=() names=()
  projects=$(gcloud projects list --filter='projectId:register-*' --format='value(projectId)' 2>/dev/null) ||
    fail "Your Google Cloud projects could not be listed. Reload the page and try again."
  for project in $projects; do
    [[ "$project" =~ ^[a-z0-9_-]{3,63}$ ]] || continue
    gcloud iam service-accounts describe "register-admin@$project.iam.gserviceaccount.com" --project="$project" >/dev/null 2>&1 || continue
    if name=$(register_name "$project"); then
      found+=("$project")
      names+=("$name")
    else
      say "Register storage $project holds no register yet, so there is nothing in it to open." >&2
    fi
  done
  case ${#found[@]} in
    0) fail "No register was found in this Google account. Check that you are signed in with the Google account that set up the register." ;;
    1) storage="${found[0]}" storage_name="${names[0]}" ;;
    *)
      say "Which register? Type its number:" >&2
      local choices=() i
      for i in "${!found[@]}"; do choices+=("${names[$i]:-(name unreadable)} (${found[$i]})"); done
      local choice=""
      select choice in "${choices[@]}"; do [[ -n "$choice" ]] && break; done
      [[ -n "$choice" ]] || fail "No register was chosen. Nothing was changed."
      storage="${found[$((REPLY - 1))]}" storage_name="${names[$((REPLY - 1))]}" ;;
  esac
}

# After the owner key leaked or was lost: removes every key of the owner account, turns the account
# back on if it was turned off, and prints a setup code with one new key. Leaves the storage and the
# members alone. Running it again replaces the key it made before.
replace_owner_key() {
  local bucket="$1"
  if [[ -z "$bucket" ]]; then
    signed_in
    local storage storage_name
    find_storage
    bucket="$storage"
    if [[ -n "$storage_name" ]]; then
      say "Register storage $bucket holds the register \"$storage_name\"."
    else
      say "Register storage $bucket holds a register whose name cannot be read."
    fi
    echo "Going on ends Register's owner access to it on every other computer: only the computer you paste the new code into will be the owner's."
    local answer=""
    read -r -p "Type yes to go on: " answer || true
    [[ "$answer" == yes ]] || fail "Nothing was changed."
  fi
  [[ "$bucket" =~ ^[a-z0-9_-]{3,63}$ ]] || fail "\"$bucket\" is not the name of Register storage. Copy the command from the Register app again."
  # The setup gives the project the bucket's name.
  local project="$bucket"
  local admin="register-admin@$project.iam.gserviceaccount.com"
  signed_in
  local disabled
  disabled=$(gcloud iam service-accounts describe "$admin" --project="$project" --format='value(disabled)' 2>/dev/null) ||
    fail "Register's owner access for storage $bucket was not found. Check that you are signed in with the Google account that set up this register."

  say "Removing every key of Register's owner access ..."
  local keys key removed=0
  keys=$(gcloud iam service-accounts keys list --iam-account="$admin" --project="$project" --managed-by=user --format='value(name.basename())')
  for key in $keys; do
    gcloud iam service-accounts keys delete "$key" --iam-account="$admin" --project="$project" --quiet
    removed=$((removed + 1))
  done
  local turned_on=false
  if [[ "$disabled" == [Tt]rue ]]; then
    say "Turning Register's owner access back on ..."
    gcloud iam service-accounts enable "$admin" --project="$project" --quiet
    turned_on=true
  fi

  work=$(mktemp -d)
  trap 'rm -rf "$work"' EXIT
  gcloud iam service-accounts keys create "$work/key.json" --iam-account="$admin" --project="$project" --quiet 2>/dev/null ||
    no_keys_allowed "$project"

  say "Done. What changed:"
  echo "- Removed $removed old key(s). Setup codes printed before no longer work."
  if $turned_on; then
    echo "- Turned Register's owner access back on; it had been turned off."
  fi
  echo "- Made one new key, in the setup code below. Register works as the owner only on the computer you paste it into."
  echo "Your files, the storage settings and the people with access were not changed."
  say "Copy the whole setup code below into Register: in the register's Settings under \"Replace owner access\", or under \"Open a register you own\" on a computer that does not have it. Keep it to yourself: whoever has it can open your register as its owner. Close this window afterwards."
  echo
  setup_code "$bucket" "$work/key.json"
  echo
}

if [[ "${1:-}" == --replace-owner-key ]]; then
  replace_owner_key "${2:-}"
  exit
fi

region="${1:-}"
if [[ -z "$region" ]]; then
  say "Where should your files be stored? Pick the place closest to you and the people you share with."
  select _ in "Europe (Belgium)" "Europe (Frankfurt)" "North America (Iowa, includes a small free allowance)" "Asia (Tokyo)" "Australia (Sydney)"; do
    case "$REPLY" in
      1) region=europe-west1 ;;
      2) region=europe-west3 ;;
      3) region=us-central1 ;;
      4) region=asia-northeast1 ;;
      5) region=australia-southeast1 ;;
      *) continue ;;
    esac
    break
  done
  [[ -n "$region" ]] || fail "No place was chosen. Nothing was changed."
fi

signed_in

suffix=$(LC_ALL=C tr -dc 'a-z0-9' </dev/urandom | head -c 8 || true)
project="register-$suffix"
bucket="register-$suffix"
admin="register-admin@$project.iam.gserviceaccount.com"

billing=$(gcloud billing accounts list --filter=open=true --format='value(name)')
if [[ -z "$billing" ]]; then
  fail "Google needs a payment method before it stores files. Open https://console.cloud.google.com/billing/create, add one, then run this again."
fi
if [[ $(wc -l <<<"$billing") -gt 1 ]]; then
  say "You have more than one billing account. Which one should pay for Register?"
  accounts=()
  while IFS= read -r account; do accounts+=("$account"); done <<<"$billing"
  billing=""
  select billing in "${accounts[@]}"; do [[ -n "$billing" ]] && break; done
  [[ -n "$billing" ]] || fail "No billing account was chosen. Nothing was changed."
fi

say "Creating project $project ..."
gcloud projects create "$project" --name="Register" --quiet
gcloud billing projects link "$project" --billing-account="$billing" --quiet >/dev/null
# Resource Manager answers whether Register's owner access may create member accounts.
gcloud services enable storage.googleapis.com iam.googleapis.com cloudresourcemanager.googleapis.com --project="$project" --quiet

say "Creating storage $bucket in $region ..."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cat >"$work/lifecycle.json" <<'JSON'
{"rule": [{"action": {"type": "AbortIncompleteMultipartUpload"}, "condition": {"age": 7}}]}
JSON
gcloud storage buckets create "gs://$bucket" --project="$project" --location="$region" \
  --default-storage-class=STANDARD --uniform-bucket-level-access --public-access-prevention \
  --soft-delete-duration=7d --lifecycle-file="$work/lifecycle.json" --quiet

say "Giving the Register app its own limited access ..."
# Only on this project: create and list member accounts.
gcloud iam roles create registerAccounts --project="$project" --stage=GA --quiet \
  --title="Register: create and list members" \
  --permissions=iam.serviceAccounts.create,iam.serviceAccounts.list >/dev/null
# Granted under a condition that leaves out the app's own account: issue member keys and delete
# member accounts, so a leaked key cannot make itself new keys or delete itself.
gcloud iam roles create registerMemberKeys --project="$project" --stage=GA --quiet \
  --title="Register: issue member keys and remove members" \
  --permissions=iam.serviceAccountKeys.create,iam.serviceAccounts.delete >/dev/null
# Only on the bucket: everything with files. Not deleting the bucket or changing its settings.
gcloud iam roles create registerBucket --project="$project" --stage=GA --quiet \
  --title="Register: work with the bucket's files" \
  --permissions=storage.buckets.get,storage.buckets.getIamPolicy,storage.objects.create,storage.objects.delete,storage.objects.get,storage.objects.list,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts,storage.multipartUploads.list >/dev/null
# Granted under a condition that allows changing only who holds the member role.
gcloud iam roles create registerMemberAccess --project="$project" --stage=GA --quiet \
  --title="Register: give and take the member role" \
  --permissions=storage.buckets.setIamPolicy >/dev/null
# Granted to each member on the bucket: read, list, add and erase files. The XML API that the app
# uploads through needs the multipart permissions.
gcloud iam roles create registerMemberFiles --project="$project" --stage=GA --quiet \
  --title="Register: a member's access to files" \
  --permissions=storage.objects.get,storage.objects.list,storage.objects.create,storage.objects.delete,storage.multipartUploads.create,storage.multipartUploads.abort,storage.multipartUploads.listParts >/dev/null
gcloud iam service-accounts create register-admin --project="$project" \
  --display-name="Register owner app" --quiet
# The condition names the app's account by its number, which is how Google names it there; a new
# account can take a minute to become visible.
for attempt in 1 2 3 4 5 6; do
  admin_number=$(gcloud iam service-accounts describe "$admin" --project="$project" \
    --format='value(uniqueId)' 2>/dev/null) && [[ -n "$admin_number" ]] && break
  [[ $attempt -lt 6 ]] || fail "Access for the Register app could not be set up. Run this again."
  sleep $((attempt * 10))
done
python3 - "$work" "$admin_number" "$admin" "projects/$project/roles/registerMemberFiles" <<'PY'
import json, os, sys
work, number, address, member_role = sys.argv[1:]
own = " || ".join([
    f"resource.name.endsWith('/serviceAccounts/{number}')",
    f"resource.name.endsWith('/serviceAccounts/{address}')",
    f"resource.name.extract('/serviceAccounts/{{account}}/') == '{number}'",
    f"resource.name.extract('/serviceAccounts/{{account}}/') == '{address}'",
])
conditions = {
    "not-itself.json": {"title": "Not the Register app's own account", "expression": f"!({own})"},
    "member-role.json": {
        "title": "Only the member role",
        "expression": f"api.getAttribute('iam.googleapis.com/modifiedGrantsByRole', []).hasOnly(['{member_role}'])",
    },
}
for name, condition in conditions.items():
    with open(os.path.join(work, name), "w") as file:
        json.dump(condition, file)
PY
for attempt in 1 2 3 4 5 6; do
  if gcloud projects add-iam-policy-binding "$project" --member="serviceAccount:$admin" \
      --role="projects/$project/roles/registerAccounts" --condition=None --quiet >/dev/null 2>&1 &&
    gcloud projects add-iam-policy-binding "$project" --member="serviceAccount:$admin" \
      --role="projects/$project/roles/registerMemberKeys" \
      --condition-from-file="$work/not-itself.json" --quiet >/dev/null 2>&1 &&
    gcloud storage buckets add-iam-policy-binding "gs://$bucket" --member="serviceAccount:$admin" \
      --role="projects/$project/roles/registerBucket" --condition=None --quiet >/dev/null 2>&1 &&
    gcloud storage buckets add-iam-policy-binding "gs://$bucket" --member="serviceAccount:$admin" \
      --role="projects/$project/roles/registerMemberAccess" \
      --condition-from-file="$work/member-role.json" --quiet >/dev/null 2>&1; then
    break
  fi
  # A new service account can take a minute to become visible.
  [[ $attempt -lt 6 ]] || fail "Access for the Register app could not be set up. Run this again."
  sleep $((attempt * 10))
done

say "Keeping a record of which access changes files ..."
# Cloud Storage logs who creates and deletes files only when data-write audit logs are on. They
# go to the project's own log, kept 30 days.
gcloud projects get-iam-policy "$project" --format=json >"$work/policy.json"
python3 - "$work/policy.json" <<'PY'
import json, sys
with open(sys.argv[1]) as file:
    policy = json.load(file)
configs = policy.setdefault("auditConfigs", [])
storage = next((c for c in configs if c.get("service") == "storage.googleapis.com"), None)
if storage is None:
    storage = {"service": "storage.googleapis.com", "auditLogConfigs": []}
    configs.append(storage)
logs = storage.setdefault("auditLogConfigs", [])
if not any(log.get("logType") == "DATA_WRITE" for log in logs):
    logs.append({"logType": "DATA_WRITE"})
with open(sys.argv[1], "w") as file:
    json.dump(policy, file)
PY
gcloud projects set-iam-policy "$project" "$work/policy.json" --quiet >/dev/null

gcloud iam service-accounts keys create "$work/key.json" --iam-account="$admin" --quiet 2>/dev/null ||
  no_keys_allowed "$project"

say "Done. Copy the whole setup code below into the Register app. Keep it to yourself: it gives full access to your Register storage. Close this window afterwards."
echo
setup_code "$bucket" "$work/key.json"
echo
