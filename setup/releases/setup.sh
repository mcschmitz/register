#!/usr/bin/env bash
# Run once in Google Cloud Shell. Creates the public storage that Register downloads its updates
# from, lets this repository's tagged builds write to it without any stored password, and prints
# the settings to put into the repository. Safe to run again: it finds what it made before.
# Usage: bash setup.sh [region]
# REGISTER_REPOSITORY (default mcschmitz/register) is the only repository allowed to write.
set -euo pipefail
umask 077

repository="${REGISTER_REPOSITORY:-mcschmitz/register}"
pool=github
provider=register
service_account_name=register-releases

say() { printf '\n%s\n' "$*"; }
fail() { printf '\n%s\n' "$*" >&2; exit 1; }
quiet() { "$@" >/dev/null 2>&1; }

account=$(gcloud config get-value account 2>/dev/null || true)
[[ -n "$account" ]] || fail "Cloud Shell is not signed in. Reload the page and allow Cloud Shell to use your account."

# One set of storage per Google account: running this again finds it.
suffix=$(printf '%s' "$account" | sha256sum | cut -c1-8)
project="register-releases-$suffix"
bucket="$project"
service_account="$service_account_name@$project.iam.gserviceaccount.com"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

if ! quiet gcloud projects describe "$project"; then
  billing=$(gcloud billing accounts list --filter=open=true --format='value(name)')
  if [[ -z "$billing" ]]; then
    fail "Google needs a payment method before it stores files. Open https://console.cloud.google.com/billing/create, add one, then run this again."
  fi
  if [[ $(wc -l <<<"$billing") -gt 1 ]]; then
    say "You have more than one billing account. Which one should pay for the update storage?"
    accounts=()
    while IFS= read -r line; do accounts+=("$line"); done <<<"$billing"
    select billing in "${accounts[@]}"; do [[ -n "$billing" ]] && break; done
  fi
  say "Creating project $project ..."
  gcloud projects create "$project" --name="Register updates" --quiet
  gcloud billing projects link "$project" --billing-account="$billing" --quiet >/dev/null
else
  say "Project $project exists; checking it ..."
  if [[ $(gcloud billing projects describe "$project" --format='value(billingEnabled)') != [Tt]rue ]]; then
    fail "Project $project has no payment method linked. Open https://console.cloud.google.com/billing/linkedaccount?project=$project, link one, then run this again."
  fi
fi
gcloud services enable storage.googleapis.com iam.googleapis.com iamcredentials.googleapis.com sts.googleapis.com \
  --project="$project" --quiet ||
  fail "Google would not turn on the services that storing and signing in need for project $project. Wait a minute and run this again; if it keeps failing, check that the project has a payment method."

if ! quiet gcloud storage buckets describe "gs://$bucket"; then
  region="${1:-}"
  if [[ -z "$region" ]]; then
    say "Where should the update files be stored? Anyone can download them from anywhere; pick the place closest to you."
    select _ in "Europe (Belgium)" "Europe (Frankfurt)" "North America (Iowa)" "Asia (Tokyo)" "Australia (Sydney)"; do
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
  fi
  say "Creating storage $bucket in $region ..."
  gcloud storage buckets create "gs://$bucket" --project="$project" --location="$region" \
    --default-storage-class=STANDARD --uniform-bucket-level-access --no-public-access-prevention --quiet
fi
# Rehearsal files are for looking at once; they remove themselves.
cat >"$work/lifecycle.json" <<'JSON'
{"rule": [
  {"action": {"type": "Delete"}, "condition": {"age": 7, "matchesPrefix": ["rehearsal/"]}},
  {"action": {"type": "AbortIncompleteMultipartUpload"}, "condition": {"age": 7}}
]}
JSON
gcloud storage buckets update "gs://$bucket" --lifecycle-file="$work/lifecycle.json" --quiet >/dev/null

say "Letting anyone download from it ..."
if ! gcloud storage buckets add-iam-policy-binding "gs://$bucket" --member=allUsers \
  --role=roles/storage.objectViewer --quiet >/dev/null 2>"$work/error"; then
  fail "Your Google account does not allow storage that anyone can download from. If it belongs to a company or school, ask its administrator to allow public access for project $project (the organization rules \"Public access prevention\" and \"Domain restricted sharing\"), then run this again. Google said: $(head -c 400 "$work/error")"
fi

say "Creating the identity that publishes updates ..."
quiet gcloud iam service-accounts describe "$service_account" --project="$project" ||
  gcloud iam service-accounts create "$service_account_name" --project="$project" \
    --display-name="Register updates" --quiet
for attempt in 1 2 3 4 5 6; do
  # A new service account can take a minute to become visible.
  if gcloud storage buckets add-iam-policy-binding "gs://$bucket" --member="serviceAccount:$service_account" \
    --role=roles/storage.objectAdmin --quiet >/dev/null 2>&1; then
    break
  fi
  [[ $attempt -lt 6 ]] || fail "Access for the publishing identity could not be set up. Run this again."
  sleep $((attempt * 10))
done

say "Letting builds of $repository, and only that repository, act as that identity ..."
quiet gcloud iam workload-identity-pools describe "$pool" --project="$project" --location=global ||
  gcloud iam workload-identity-pools create "$pool" --project="$project" --location=global \
    --display-name="GitHub Actions" --quiet
pool_name=$(gcloud iam workload-identity-pools describe "$pool" --project="$project" --location=global --format='value(name)')
mapping="google.subject=assertion.sub,attribute.actor=assertion.actor,attribute.repository=assertion.repository,attribute.repository_owner=assertion.repository_owner"
condition="assertion.repository == '$repository'"
if quiet gcloud iam workload-identity-pools providers describe "$provider" --project="$project" \
  --location=global --workload-identity-pool="$pool"; then
  gcloud iam workload-identity-pools providers update-oidc "$provider" --project="$project" \
    --location=global --workload-identity-pool="$pool" --attribute-mapping="$mapping" \
    --attribute-condition="$condition" --quiet >/dev/null
else
  gcloud iam workload-identity-pools providers create-oidc "$provider" --project="$project" \
    --location=global --workload-identity-pool="$pool" --display-name="Register builds" \
    --issuer-uri="https://token.actions.githubusercontent.com" --attribute-mapping="$mapping" \
    --attribute-condition="$condition" --quiet >/dev/null
fi
provider_name=$(gcloud iam workload-identity-pools providers describe "$provider" --project="$project" \
  --location=global --workload-identity-pool="$pool" --format='value(name)')
gcloud iam service-accounts add-iam-policy-binding "$service_account" --project="$project" \
  --role=roles/iam.workloadIdentityUser \
  --member="principalSet://iam.googleapis.com/$pool_name/attribute.repository/$repository" --quiet >/dev/null

say "Done. These are the repository's settings (Settings, Secrets and variables, Actions, Variables). Google can take up to five minutes to let the first build in."
echo
echo "UPDATE_BUCKET=$bucket"
echo "UPDATE_IDENTITY_PROVIDER=$provider_name"
echo "UPDATE_SERVICE_ACCOUNT=$service_account"
echo "UPDATE_URL=https://storage.googleapis.com/$bucket/latest.json"
say "On your Mac, in the folder of Register, this makes the update key and sets all of them for you:"
echo
echo "bash setup/releases/update-key.sh --bucket $bucket --provider $provider_name --service-account $service_account"
say "The page to send to new members, once the first version is published: https://storage.googleapis.com/$bucket/index.html"
