# Update storage for Register's own releases

Where installed copies of Register find new versions, and where new members download the app.
`docs/releasing.md` ("Publishing the update files") is the guide; this is what the scripts do.

## `setup.sh` (once, in Google Cloud Shell)

The repository is private, so Cloud Shell cannot fetch the file by address: use Cloud Shell's
*⋮* menu, *Upload*, or open its editor, make a file `setup.sh` and paste the content. Then run
`bash setup.sh`. It asks which Google account's payment method pays, and where to store the files.
Running it again finds what it made and repairs it.

It creates, in a project of its own (`register-releases-<8 letters from your account>`):

- a bucket with the same name, where anyone can download files and nobody but the identity below
  can write. Files under `rehearsal/` delete themselves after 7 days.
- a service account `register-releases` that may create and replace files in that one bucket
  (Storage Object Admin on the bucket; with uniform access its extra rights do nothing) and nothing else.
- a Workload Identity pool `github` with a provider `register` and a binding, so that builds of
  `mcschmitz/register` (set `REGISTER_REPOSITORY` to use another) can act as that service account
  with the identity token every workflow run gets. Nothing is stored in the repository for it.

It prints `UPDATE_BUCKET`, `UPDATE_IDENTITY_PROVIDER`, `UPDATE_SERVICE_ACCOUNT` and `UPDATE_URL`
and the command that sets them. It stops with a message when the Google account's organization
forbids public storage; ask its administrator to allow public access for the project.

Google can take up to five minutes to let a new identity in.

## `update-key.sh` (once, on the owner's Mac)

Makes the key that signs updates, in `~/.tauri/register-updates.key`, and sets the repository's
secrets and variables with `gh`. Never prints the key or its password. Back both up.

## Cost

The bucket holds a few installers per version (storage costs cents a month) and every update
downloads about 15 MB per person. Google's current price list for storage and for downloads out
of Google Cloud decides the rest; `docs/releasing.md` uses about 0.12 USD per GB.
