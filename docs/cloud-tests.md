# Testing real storage

[Cloud storage](../.github/workflows/cloud-storage.yml) runs after each push to `main`,
including merges. You can also choose a trusted revision under **Actions → Cloud storage →
Run workflow**. Pull requests, pushes to `development` and release tags never start the tests.

The workflow skips a provider with a notice if its secret is unavailable. Once selected,
a live test requires a valid `REGISTER_TEST_SETUP` for that provider. Missing, empty or
malformed input and codes for the wrong provider fail before the test contacts storage.
The error never includes the code.

Before tagging, [verify the latest run and the release check](releasing.md#version) for the
same commit on `main`. If you added a secret after a skipped test, run **Cloud storage** again
on that commit. Wait for the new run to pass before retrying the release check.

## Set up once

Use a separate test account at each provider. Never use storage that holds anyone's work,
the public update bucket or credentials that administer the whole account. Requests,
downloads and retained files can cost money. Each run uploads and downloads about 80 MiB
per provider.

1. From a trusted build, run `register setup-storage google` or `register setup-storage amazon`.
   Follow the [Google Cloud](../setup/google/README.md) or
   [Amazon](../setup/amazon/README.md) instructions in the test account's own terminal.
   Amazon requires a paid plan. Keep the bucket name for recovery.
2. In GitHub, open **Settings → Secrets and variables → Actions**. Paste the complete setup
   code straight into the matching repository secret below. Close the provider terminal and
   clear the clipboard. The workflow creates the register itself.
3. Start **Cloud storage** by hand. Check that the last step ran for each configured provider.
   There is no permanent test member. Adding owner computers, replacing owner access and
   checking the setup scripts still require the account holder's sign-in.

| Provider | Actions secret | Replace in the provider terminal with the matching setup script |
| --- | --- | --- |
| Google Cloud | `REGISTER_TEST_GOOGLE_SETUP` | `bash setup.sh --replace-owner-key BUCKET` |
| Amazon S3 | `REGISTER_TEST_AMAZON_SETUP` | `bash setup.sh --replace-owner-access BUCKET` |

If migrating from the three-secret Google workflow, finish its last manual check using
the [previous setup instructions](https://github.com/mcschmitz/register/blob/a2891292efe6c709e596dfe0db376ae07ff0d8ff9c5c195a2a8992851850dde6/setup/google/README.md#testing-against-a-real-bucket)
before switching workflows. In the test project remove the old `m-ci-member` account and its bucket
grant. Replace the owner key as above and remove the old `REGISTER_TEST_GCS_BUCKET`,
`REGISTER_TEST_GCS_OWNER_KEY` and `REGISTER_TEST_GCS_MEMBER_KEY` secrets. The old tests left
objects under random names outside the new test folder. Review those separately.

## If a code leaks

Cancel running tests, remove the affected GitHub secret and sign in to the test account.
Changing the GitHub secret alone leaves the leaked key usable.

- **Google Cloud** — Immediately disable `register-admin` in the test project. Deleting its key
  [leaves issued tokens valid](https://docs.cloud.google.com/iam/docs/keys-create-delete).
  Follow [Replace the owner key](threat-model.md#replace-the-owner-key) to investigate and
  undo changes before running the replacement command above. It re-enables the account.
- **Amazon S3** — Run the replacement command above with the exact bucket name to end access
  for all previous owner computers. Check for unexpected users under `/BUCKET/members/`,
  including users outside the members group.

Check member accounts, grants, stored files, provider logs and billing. Revoke
unexpected access separately. Once the account is safe, put the new code in the matching
secret and run **Cloud storage** by hand.

## What runs

Jobs for one provider take turns across all triggers. Each job passes only its provider's
setup secret to the [test workflow](../.github/workflows/test-storage.yml).
The build receives no setup code.
Only the prebuilt test executable gets the selected provider's code. It runs the CLI parser
and commands in one process with two temporary folders and separate in-memory keychains.
The owner creates a register and invites one member. The member joins, the owner shares
a project and the member downloads it. Both edit the same file. The member
finishes sharing version 2 before the owner tries to share from version 1. The test checks
that the owner's share is refused and updating keeps both edits. A separate core test has
both writers prepare version 2 before either publishes it.

Both people run the same storage contract as the emulators, including a 40 MiB multipart
transfer. The member also deletes an object the owner wrote and must be denied access to
member lists and bucket settings.

The test allows up to ten minutes each for a new member to join and list the project.
It retries access refusals during those checks and connection failures during polling.
The owner waits up to a minute for the member's ID and name to appear and two minutes for
the ID to disappear after removal. Invalid input, local errors and unexpected responses
fail immediately. A timeout reports the operation and the last result category.

Amazon must confirm all ten permissions for managing members before the test starts.
The test uses the app's three requests and bounded retries for throttling. It stops if
any permission remains unconfirmed.

Amazon must list this owner computer. Within a minute of removal, a new CLI listing must
fail and a fresh connection must be denied a read of the register. An S3 listing can lose
the reason for a refusal, so a generic storage failure counts only for the listing checks.
An existing connection can continue to read for longer.
On Google, an existing token can outlive removal. The test checks that the account disappears
from the service account list and Google stops publishing that key's
[public certificate](https://docs.cloud.google.com/iam/docs/keys-create-delete).
It checks both were present before removal.

The test refuses a bucket with a register at its root. It clears `register-ci/` before
starting and again on exit. It saves the member ID there before creating the member,
so the next run can finish revoking access after an interrupted invitation or removal.
Recovery repeats removal over 70 seconds because a newly created account can take time
to appear. Amazon can refuse to list a deleted user's keys. In that case recovery also
requires the owner to pass the member management checks and the member to be absent
from the group. The bucket's retention and lifecycle rules still apply to deleted objects
and unfinished multipart uploads.

## Offline checks

Run `cargo test --locked -p register-cli --bin register` for the same checks as the Ubuntu
pull request job. It runs the command sequence locally, checks how interrupted runs recover
and verifies that both live tests fail without setup. The live tests are ignored by
default. The regression test selects them in separate processes with `REGISTER_TEST_SETUP`
removed, so it cannot use a code from your environment.
