#!/usr/bin/env bash
set -euo pipefail

case "$GOOGLE:$AMAZON" in
  false:false)
    echo "::notice::Skipping the cloud check because neither provider has test storage configured."
    exit 0
    ;;
  true:true | true:false | false:true) ;;
  *)
    echo "::error::Set GOOGLE and AMAZON to true or false."
    exit 1
    ;;
esac

actions="repos/$GITHUB_REPOSITORY/actions"
run=$(gh api "$actions/workflows/cloud-storage.yml/runs?branch=main&head_sha=$GITHUB_SHA&per_page=1" |
  jq -r --arg sha "$GITHUB_SHA" '.workflow_runs[0] |
    select(.head_branch == "main" and .head_sha == $sha and .conclusion == "success") | .id // empty')
if [ -z "$run" ]; then
  echo "::error::Cloud storage must pass on main for $GITHUB_SHA before release."
  exit 1
fi

passed=$(gh api "$actions/runs/$run/jobs" |
  jq -r '.jobs[].steps[]? | select(.conclusion == "success") | .name')
require_test() {
  if ! grep -Fxq "Test $1 storage" <<< "$passed"; then
    echo "::error::Missing a successful $1 test. Run Cloud storage on main for $GITHUB_SHA and retry."
    exit 1
  fi
}
if [ "$GOOGLE" = true ]; then require_test google_cloud; fi
if [ "$AMAZON" = true ]; then require_test amazon; fi
echo "Cloud storage run $run passed the required tests on main for $GITHUB_SHA."
