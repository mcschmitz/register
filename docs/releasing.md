# Releasing

## Is signing needed?

No. Signing is optional, and everything below works without it.

- A copy built on the computer that runs it (`pnpm --filter @register/desktop tauri build`)
  opens without any warning: macOS and Windows only warn about apps downloaded from the
  internet.
- An unsigned `.dmg` attached to a GitHub release works. The first time it is opened, the person
  confirms it once with *Open Anyway* (see "What people see without signing"); on Windows it is
  *More info → Run anyway*.
- The releases of a private repository can only be downloaded by people who have access to that
  repository, signed in to GitHub. Members of a register who are not collaborators need the
  files from somewhere else: the download page under "Publishing the update files".

Signing only takes those one-time warnings away for people who download the app.

## Version

The app has one version number: `version` under `[workspace.package]` in the root `Cargo.toml`.
The window, the installers and the update check all read it from there.

Versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html), `major.minor.patch`:

- **Patch** (0.1.0 → 0.1.1): fixes only. Everyone can keep working together whatever patch they
  have.
- **Minor** (0.1.1 → 0.2.0): something new that copies of the previous version still work next
  to.
- **Major** (1.4.0 → 2.0.0): a breaking change. For Register that means a new version writes
  something to a register or to a register's folder that the previous version cannot read
  (`FORMAT_VERSION` goes up), so everyone in a register has to update together, or a feature
  people rely on is removed.
- Before 1.0.0 the minor number takes the place of the major: a breaking change raises it
  (0.1.3 → 0.2.0), and anything else may be a patch.

[CHANGELOG.md](../CHANGELOG.md) lists what each version changed, in the
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format. A pull request that changes
something people will notice adds a line under `Unreleased`.

To release:

1. In a pull request into `development`: change the version in `Cargo.toml` (and let
   `cargo check` update `Cargo.lock`); in `CHANGELOG.md` rename `Unreleased` to the version with
   today's date, start a new empty `Unreleased` above it and update the links at the bottom.
   Promote it to `main`.
2. After merging to `main`, check out the release commit. In Actions, open the latest
   [Cloud storage](cloud-tests.md) run on `main` for that SHA. Check that the run passed and
   that **Test google_cloud storage** and **Test amazon storage** each passed where configured.
   Confirm any skips against the repository's Actions secret names.
3. Before tagging, run the same read-only check as **Desktop app** from that checkout with
   `gh` signed in and `jq` installed. Set each flag to `true` if its test secret is configured
   and `false` otherwise. Never pass setup codes. With both providers configured, run

   ```sh
   GITHUB_REPOSITORY=mcschmitz/register GITHUB_SHA="$(git rev-parse HEAD)" \
     GOOGLE=true AMAZON=true bash .github/check-cloud-storage.sh
   ```

   Match the reported run ID and SHA to the run you inspected. A missing, skipped or failed
   required step blocks the release. With neither provider configured, the check reports a
   skip. Record which live checks are still outstanding.
4. Once the full checks also pass, tag that commit `v<version>` and push the tag with
   `git tag v0.2.0 && git push origin v0.2.0`. **Desktop app** checks the version, verifies
   the tag is on `main` and repeats the cloud check using the providers configured at release
   time. If you tagged early, rerun **Desktop app** after the tests pass.
   The workflow builds the macOS disk image and the Windows installer and publishes them
   with this version's section of `CHANGELOG.md` as release notes. With updates enabled, it
   attaches the signed update files and `latest.json` to the release. An optional Google Cloud
   bucket also gets a download page.

Copies configured for updates see a release on their next check after the update files are
published. To take a bad release back from a Google Cloud bucket, see "Taking a release back".

Starting **Desktop app** by hand, for any branch or tag, builds the same files, signed as far as
the secrets allow, and keeps them as the run's artifacts for 14 days, without a release. With
a Google Cloud bucket configured, ticking *Also upload the files under rehearsal/…* uploads them for a
look, announcing nothing (see "Rehearsal").

| System | File | Notes |
| --- | --- | --- |
| macOS 12 or later, Apple silicon and Intel | `Register_<version>_universal.dmg` | One app for both kinds of Mac. |
| Windows 10 and 11, 64-bit | `Register_<version>_x64-setup.exe` | Installs for the current user; no administrator rights. |

Files built without a signing certificate have `_unsigned` before the extension.

### Windows: WebView2

Register's window uses Microsoft's WebView2, which is part of Windows 11 and of every supported
Windows 10. The installer only checks for it and, if it is missing, downloads Microsoft's small
WebView2 installer and runs it silently. Run without administrator rights, that installer puts
WebView2 in the user's profile, so the whole installation still needs none. Bundling WebView2
instead would add about 127 MB to every download for machines that almost never exist, and
Register needs the internet anyway.

## What people see without signing

This is the state until the certificates below exist.

- **macOS**: the app carries only an ad hoc signature. Opening it the first time shows
  "“Register” Not Opened. Apple could not verify “Register” is free of malware…" with *Done* and
  *Move to Trash*. The person opens *System Settings → Privacy & Security*, scrolls down, clicks
  *Open Anyway* next to the message about Register and confirms with their Mac password. After
  that it opens normally, until the next version replaces it.
- **Windows**: the browser may say the file "isn't commonly downloaded". Starting the installer
  shows "Windows protected your PC" (SmartScreen) with "Unknown publisher"; the person clicks
  *More info*, then *Run anyway*. Windows 11 with Smart App Control turned on blocks unsigned apps
  outright, and only turning Smart App Control off gets around it. Each new version starts over.

## Signing for macOS

What the owner obtains:

1. **Apple Developer Program** membership, 99 USD a year (or the local price), as an individual,
   with the Apple Account that will hold the certificate. The free account cannot notarize.
2. A **Developer ID Application** certificate (not "Apple Development" or "Apple
   Distribution"), created by the account holder under *Certificates, Identifiers & Profiles*.
   On a Mac: *Keychain Access → Certificate Assistant → Request a Certificate From a Certificate
   Authority*, saved to disk; upload it, download the `.cer`, open it, then in Keychain Access
   export the certificate with its private key as a `.p12` with a password. Without a Mac the
   request and the `.p12` can be made with `openssl`.
3. A **notarization credential**: an App Store Connect API key. In App Store Connect, *Users and
   Access → Integrations → Team Keys*, add a key with the *Developer* role. Note the Issuer ID and
   the Key ID and download the `.p8` file (possible only once).

Repository secrets (*Settings → Secrets and variables → Actions → Secrets*):

| Secret | Value |
| --- | --- |
| `APPLE_CERTIFICATE` | the `.p12` as one line of base64: `openssl base64 -A -in certificate.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | the `.p12`'s password |
| `APPLE_API_ISSUER` | the Issuer ID |
| `APPLE_API_KEY` | the Key ID |
| `APPLE_API_KEY_P8` | the whole content of the `.p8` file |

With all five the workflow signs the app, has Apple notarize it and the disk image, and staples
the result, so the app opens without any warning, also offline. With some but not all, the build
stops and names what is missing.

## Signing for Windows

Since 2023 a code signing certificate's key has to live in hardware or in the issuer's cloud
service, so a certificate file in a secret is no longer an option. Since 2024 no kind of
certificate removes the SmartScreen warning at once: reputation builds up with downloads of files
signed by the same publisher, and it carries over to later versions, which unsigned files never
do. The realistic options today:

| Option | Rough cost | Who can get it | SmartScreen |
| --- | --- | --- | --- |
| **Azure Artifact Signing** (formerly Trusted Signing) | 9.99 USD a month plus a paid Azure subscription | Organizations in the USA, Canada, the EU and the UK; individuals only in the USA and Canada (check Microsoft's current list) | Warning until reputation builds; then none, also for new versions |
| **OV or individual (IV) certificate** with the issuer's cloud signing (for example SSL.com eSigner, DigiCert KeyLocker, Certum) | about 130 to 400 USD a year, depending on issuer and cloud signing fees; at most 458 days per certificate | Individuals and companies in most countries, after identity checks | Same as above |
| **EV certificate** | about 300 to 700 USD a year | Registered companies | Same as above since 2024, so no longer worth the price |
| **Nothing** | free | everyone | Warning for every version, and blocked by Smart App Control |

The workflow is wired for **Artifact Signing**: it is the cheapest, renews its short-lived
certificates by itself and needs no hardware. If the owner is not eligible, an OV or IV
certificate with cloud signing is the next choice; its issuer's signing tool then replaces the
`signCommand` in the "Prepare signing for Windows" step of `.github/workflows/desktop-app.yml`.

For Artifact Signing the owner creates, in the Azure portal: an Artifact Signing account, an
identity validation, a certificate profile of type *Public Trust*, and an app registration
(Microsoft Entra ID → *App registrations*) with a client secret. The app registration gets the
*Certificate Profile Signer* role on the account.

| Kind | Name | Value |
| --- | --- | --- |
| Secret | `AZURE_TENANT_ID` | the app registration's *Directory (tenant) ID* |
| Secret | `AZURE_CLIENT_ID` | its *Application (client) ID* |
| Secret | `AZURE_CLIENT_SECRET` | the client secret's value |
| Variable | `ARTIFACT_SIGNING_ENDPOINT` | the account's region endpoint, for example `https://weu.codesigning.azure.net` |
| Variable | `ARTIFACT_SIGNING_ACCOUNT` | the account's name |
| Variable | `ARTIFACT_SIGNING_PROFILE` | the certificate profile's name |

Variables are under *Settings → Secrets and variables → Actions → Variables*. The client secret
expires (at most after two years) and has to be renewed in Azure and in the repository.

## Updates

The first version handed to anyone must already be built with the update key and address, or
that copy never updates itself: a build without them has no update check, and only a new install
by hand fixes that. 0.1.0 was built without them.

The app looks for a newer version when it starts and every 12 hours. When there is one it says
so in a bar at the top of the window; nothing is downloaded until the person clicks *Install…*
and then *Install and restart*. The download is checked against the update key's public half,
which is built into the app, before anything is replaced, and its signature must name the version
announced, so an old release cannot be passed off as a new one. On Windows the installer runs
with a progress bar only; on macOS the app is replaced in place. The app then restarts.

### Update key

The owner makes it once, on their own Mac, from this repository. The script makes the key and
sets the repository's secrets and variables with the `gh` command (it must be installed and
signed in); without it, the script says what to set by hand. It never prints the key or its
password.

```bash
bash setup/releases/update-key.sh
```

By hand, the key is made with:

```bash
pnpm --filter @register/desktop tauri signer generate -w ~/.tauri/register-updates.key
```

It asks for a password and writes `register-updates.key` (private) and
`register-updates.key.pub` (public). Keep a backup of the private key and its password somewhere
safe: without them no installed copy can ever be updated again, and everyone has to reinstall by
hand.

| Kind | Name | Value |
| --- | --- | --- |
| Secret | `TAURI_SIGNING_PRIVATE_KEY` | the whole content of `register-updates.key` |
| Secret | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | its password |
| Variable | `UPDATE_PUBLIC_KEY` | the whole content of `register-updates.key.pub` |
| Variable | `UPDATE_URL` | the `https://` address where `latest.json` will be, ending in `/latest.json`; with the update bucket below, `https://storage.googleapis.com/<bucket>/latest.json` |

`UPDATE_URL` is the one setting that decides where updates come from, and it is built into every
copy handed out: it cannot be changed for those copies later. Without the private key
the build has no update check, and *Settings → About Register* says "This copy of Register
doesn't look for newer versions". With the key but without the two variables, the build stops.

### Update files

With the key set, a build also makes `latest.json` and `.sig` files. The update address needs
`latest.json` and, at the addresses it names, the two files it lists:
`Register_<version>_universal.app.tar.gz` and `Register_<version>_x64-setup.exe` (with
`_unsigned` if they were). The `.sig` files are already inside `latest.json`. Uploaded by hand,
the two files go first and `latest.json` last, so no app finds an announcement before its files.

### Where to publish them

Register uses this public repository's GitHub Releases. After setting up the update key,
set `UPDATE_URL` to `https://github.com/mcschmitz/register/releases/latest/download/latest.json`.
Leave `UPDATE_BUCKET`, `UPDATE_IDENTITY_PROVIDER` and `UPDATE_SERVICE_ACCOUNT` unset.
The workflow includes the update files in the release and points the manifest at the
[latest release assets](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases).
The repository must stay public for installed copies to fetch them.

To check a build before tagging, run **Desktop app** on the release branch with the rehearsal
box unchecked. Download the `release-<version>` artifact and check that `latest.json` names the
expected version and files for both Mac architectures and Windows. Verify the signatures
against the update public key. This run does not change the live release. Testing installation
through the app requires an older copy with updates enabled and a newer published version.

| Option | Cost | What becomes public | What CI needs |
| --- | --- | --- | --- |
| A Google Cloud Storage bucket with public read, in its own project | storage of a few installers; downloads about 0.12 USD per GB, about 15 MB per person per update (check Google's price list) | the installers and version numbers | nothing stored: the build signs in with its own identity token |
| A public repository holding only releases | free | the installers, version numbers and release notes; no source | a token that may write that repository's releases, which expires |
| This public repository’s releases | free | all source code, its history, issues, pull requests and workflow logs | nothing new |

The installers hold no secrets: every register is protected by its own invite codes, so anyone
being able to download the app is harmless.

### Publishing the update files

The following one-time setup applies only to the optional Google Cloud bucket.

1. Open Google Cloud Shell. Use its *⋮* menu, *Upload*, to upload `setup/releases/setup.sh` from this computer,
   or open its editor, make a file `setup.sh` and paste the content. Run `bash setup.sh`. It makes a
   project and a bucket that anyone can download from, an identity for this repository's builds
   and its restriction to this repository, then prints the settings. It stops with a message if
   the Google account forbids public storage. See `setup/releases/README.md`.
2. On the Mac, run the command the script printed, `bash setup/releases/update-key.sh --bucket …`.
   It makes the update key and sets everything below. Without `gh` it prints what to set by hand.
3. Optionally, rehearse once (below).

Then, for every release: push the tag, nothing else.

| Kind | Name | Value |
| --- | --- | --- |
| Variable | `UPDATE_BUCKET` | the bucket's name |
| Variable | `UPDATE_IDENTITY_PROVIDER` | `projects/<number>/locations/global/workloadIdentityPools/<pool>/providers/<provider>` |
| Variable | `UPDATE_SERVICE_ACCOUNT` | the email address of the identity that may write to the bucket |

With none of the three, the workflow skips the bucket upload. With some but not
all, or without the update key and its two variables, the build stops at the start and names what
is missing. `UPDATE_URL` is `https://storage.googleapis.com/<bucket>/latest.json` unless the owner
prefers an address on a domain of their own: then that address must serve the bucket's
`latest.json` (a redirect or a proxy to it), the build only prints a notice, and storage can be
moved later without stranding installed copies. The addresses inside `latest.json` keep pointing
at the bucket's files.

On a tag the workflow signs in to Google with the run's identity token, which only a run of this
repository can get, and writes in this order, so no installed copy sees an announcement before
its files:

1. `<version>/<files>`: the installers and update archives, cached for a year. They are not
   changed once published.
2. `<version>/latest.json` and `<version>/index.html`: copies kept for taking a release back.
3. `index.html`: the download page for new members, with links to the current Mac and Windows
   installers; send them `https://storage.googleapis.com/<bucket>/index.html`.
4. `latest.json`, last: what installed copies read. It names the files of its own version's
   folder, so it stays right when the next version is published.

`latest.json` and the pages are served with `Cache-Control: no-cache`, so a new version is seen at
the next check. Google caches public files for an hour unless told otherwise. A run that failed
part way can be started again ("Re-run failed jobs") and writes the same files again; a version
whose `latest.json` is already live is not written a second time, so a changed build needs a new
version number.

On a tag, the `publish` job publishes the GitHub release before `upload-updates` starts.
A failed upload can therefore leave a release available for manual download while installed
copies still see the previous version. The notes come from the version's section of
`CHANGELOG.md`. Re-running replaces a draft left by a failed attempt and leaves a published
release alone.

#### Rehearsal

*Actions → Desktop app → Run workflow* with *Also upload the files under rehearsal/…* ticked
builds like a release and uploads under `rehearsal/<version>/` in the bucket. It does not touch
`latest.json` or `index.html` and publishes no release. Look at the files at
`https://storage.googleapis.com/<bucket>/rehearsal/<version>/`; they delete themselves after a
week. To test an actual update, install a build configured for updates and publish a higher
version signed with the same key at the configured address. Version 0.1.0 cannot be the
starting build because it has no update check.

#### Taking a release back

Put the previous version's manifest and page back, in Cloud Shell, with the project owner's
account:

```bash
gcloud storage cp gs://<bucket>/<previous version>/latest.json gs://<bucket>/latest.json --cache-control=no-cache
gcloud storage cp gs://<bucket>/<previous version>/index.html gs://<bucket>/index.html --cache-control=no-cache
```

Copies that have not updated yet stop seeing the bad version at once. Copies that already
updated keep it: ship a fixed version with a higher number. The bad version's folder can stay.

#### How access is restricted

The builds act as the bucket's identity only when the run's token says it comes from the
repository set up in `setup/releases/setup.sh` (`mcschmitz/register`); the identity can write
objects in that one bucket and nothing else. Tags are not part of that condition: only a tag run
(or the rehearsal) publishes, because the workflow says so. The setup of the identity provider
follows the README of the `google-github-actions/auth` action; the claims it uses (`repository`,
`repository_owner`) are the ones that README shows.
