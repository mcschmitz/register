#!/usr/bin/env bash
# Writes changed=false to the step output when main has no changes outside documentation since the
# last nightly run of the calling workflow that finished. Cancelled runs do not count, and when
# no earlier run exists or the comparison fails, it reports a change.
set -euo pipefail

workflow=$(basename "${GITHUB_WORKFLOW_REF%%@*}")
last=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/$workflow/runs?event=schedule&branch=main&status=completed&per_page=20" \
  --jq '[.workflow_runs[] | select(.conclusion == "success" or .conclusion == "failure")][0].head_sha // ""')

changed=true
if [ -n "$last" ] &&
  code_files=$(gh api "repos/$GITHUB_REPOSITORY/compare/$last...$GITHUB_SHA" \
    --jq '[(.files // [])[].filename | select(test("^docs/|\\.md$") | not)] | length') &&
  [ "$code_files" = 0 ]; then
  changed=false
fi

echo "Last finished nightly: ${last:-none}. Changed since: $changed."
echo "changed=$changed" >> "$GITHUB_OUTPUT"
