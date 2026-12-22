# Threat model

For the owner of a register: who could do harm, what Register stops, what it only makes
smaller, and what it leaves to you. Commands are for Google Cloud; run them in Cloud Shell signed
in with your own Google account, which owns the register's project. `BUCKET` and `PROJECT` are
the names the setup script printed (`register-…`). Storage at Amazon Web Services differs where
[On Amazon Web Services](#on-amazon-web-services) says; everything else holds for it too.

## What there is to take

- **Project files and their history.** Every member can read every project.
- **A member key.** It sits in each member's keychain and inside their invite code. It can read,
  list, create and delete every file in the bucket, so it can also replace one (delete, then
  create). It cannot change who has access, the bucket's settings, or files Google keeps after
  deletion.
- **The owner key.** It sits in the owner's keychain and inside the setup code. **A setup code
  is owner access:** whoever has one that still works can open your register as its owner on any
  computer, with nothing else from you. Since Register can open a register on another computer
  from a setup code alone, a leaked code is worth more than before. Keep it like a password and
  close Cloud Shell once you pasted it. It does
  everything a member key does, creates and deletes accounts and their keys, and gives or takes
  the member role on the bucket, to any Google account. It cannot make keys for itself or delete
  itself, give anyone any other role, take another role away, change the bucket's settings or
  delete the bucket. **Whoever has this key can give anyone a member's access.** It reaches
  nothing else in your Google account.
- **Members' computers.** The app writes other members' files into the register folder, and
  runs with the rights of the person using it.

Two things limit the damage in the bucket:

- **Soft delete.** Google keeps every deleted or replaced file for 7 days. Neither a member key
  nor the owner key can purge it or turn it off.
- **The audit log.** It records which account did what. Changes to access and to bucket
  settings are always logged and kept 400 days. File creations and deletions are logged only
  where the setup script turned data-write logs on: registers set up from this version on, or
  by hand (see [Recovery](#turn-on-the-record-of-who-changed-files)). Those entries are kept 30
  days. Reads are never logged.

## Adversaries

### Someone who gets an invite code

**Without a passphrase**, the code is the member key. The app starts every invite with a
passphrase and says plainly that an unprotected code lets whoever holds it join as that member
until the owner removes them.

- **They can:** join, read everything, and do whatever a hostile member can (next section).
- **Prevents:** the code reaches only this bucket and does not reveal the owner key.
- **Limits:** soft delete and the audit log; see "A member who turns hostile".
- **Not covered:**
  - Anything they downloaded stays with them.
  - Reads are not logged, so assume they have every project.
  - A copied code can stay in clipboard history (Windows can sync it to other devices) and in
    chat history.
  - A saved invite file is owner-only on Linux and macOS. On Windows it takes the access rules of
    the folder it is saved in, so anyone who can read that folder can read it, and a replaced file keeps its earlier
    readers. The dialog says so.
  - The command line writes the code to a file it creates and never prints it, so it stays out of
    terminal scrollback and logs.
- **Afterwards:** [After a leaked invite](#after-a-leaked-invite).

**With a passphrase**, they also need the passphrase.

- **Prevents:** the app makes up a 16-character passphrase, about 79 bits, and `age` slows
  each guess with scrypt, so guessing it is out of reach. This holds only while the passphrase
  travels by another channel than the code.
- **Not covered:**
  - A passphrase someone chose for the command line (`REGISTER_PASSPHRASE`) is only as strong
    as they made it.

### A member who turns hostile, or whose app is modified

The key does not know whether it is used by the app or by a script. Anything the key allows,
they can do, from any computer, whatever the app offers.

- **They can:**
  - Delete or replace any file or version record. A replaced record silently changes history
    for everyone who reads it later.
  - Write an erased record for any project. Every app then deletes that project's files at its
    next pass, within six hours.
  - Change the trash setting, which only the owner's app offers. It can go down to one day.
  - Publish under another member's name: author names are what each app says they are.
  - Publish hostile files (see "A hostile project").
  - Create objects by the thousand, so every app has more to list and the owner pays a little
    more.
- **Prevents:**
  - Every app checks what it reads.
  - A version record must match its key and use a known format. It must name a single valid
    folder that no file system takes for `.register`, and list sorted, unique, portable paths.
  - A file whose content does not match its hash is refused.
  - A download stops once more than the declared size arrives.
  - Activity events the storage received more than 12 hours ago are ignored.
  - The trash setting is brought into range: 1 to 365 days, or never.
- **Limits:**
  - **Soft delete:** what they delete or replace can be brought back for 7 days.
  - **The audit log:** for new registers, it names their account for each creation and
    deletion for 30 days.
  - An erase pass deletes only the project that has the erased record.
- **Not covered:**
  - Apps cannot tell a replaced version record from the original; there are no signatures.
  - What they downloaded stays with them.
  - Changes nobody notices within 7 days cannot be undone.
- **Afterwards:**
  - [Remove the member](#remove-a-member).
  - Read the audit log for their account.
  - [Restore](#undo-a-wrong-erase-or-a-deletion) what they deleted.
  - Check each project's history and restore an earlier version where needed.

### Someone who can write to the bucket

That is anyone holding a member key or the owner key, or a Google account you gave a role in
the project. At the file level they are a hostile member, possibly with no name in the app. What
every app does with what they write is the same: records and content are checked as above, and
nothing they write can make an app create, change or delete files outside the register folder.
With the owner key, see "A lost or leaked owner key".

### A compromised member computer

Malware running as the user.

- **It can:**
  - Read the member key from the keychain. Windows Credential Manager and the Secret Service on
    Linux hand it to any program the user runs; macOS asks unless the program is Register
    itself.
  - Read the app's memory.
  - Change the register folder, including `.register/`.
  - Read the clipboard and the keys typed, so a passphrase entered there is lost too.
  - On the owner's computer, take the owner key.
- **Prevents:**
  - Register keeps keys out of its configuration, logs, error messages and version records.
    Setup and invite codes contain keys. A saved invite can travel with backups or synced
    folders. Protect it with a passphrase and keep the passphrase separate.
  - Each key reaches only its own bucket.
- **Not covered:**
  - Keys are not wiped from memory. Anything that can read the app's memory can read the
    keychain the same way, so wiping would gain nothing.
  - Someone who can write a register's `.register/config.json`, for example in a folder synced
    by another service, can point that computer's key at another location. With a Google key
    the key itself only ever goes to Google.
- **Afterwards:**
  - [Remove that member](#remove-a-member), clean the computer, and invite them again.
  - If it was the owner's computer, see the next section.

### A lost or leaked owner key

- **They can:**
  - Everything in [What there is to take](#what-there-is-to-take).
  - Keep a member's access by creating keys for member accounts, by creating service accounts
    of their own with keys, or by giving any Google account the member role. Only accounts named
    `m-…` appear in the app's People screen.
  - Remove members.
  - A lost laptop exposes the key when its login, or its disk, can be read.
- **Prevents:** making keys for the owner account or deleting it, so replacing the owner key
  shuts them out of it; giving anyone any other role on the bucket or taking one away; turning
  soft delete off, changing other bucket settings or deleting the bucket, so what they delete can
  be brought back within the soft-delete window. It cannot touch other projects in your Google
  account, billing, or the project's own access settings.
- **Limits:** every change to accounts, keys, bucket access and bucket settings is in the audit
  log for 400 days, so you can see what they changed.
- **Not covered:**
  - What only the lost computer held: changes nobody shared yet and its backups. Register
    can open the register on another computer from a new setup code (see
    [Replace the owner key](#replace-the-owner-key), step 4), but those are gone with the
    computer.
  - Keys the holder made for member accounts, accounts they created and member roles they gave
    stay until you remove them (step 3 of the recovery).
  - Access the key already got from Google can outlive the key itself for a while; turning the
    owner account off (step 1 of the recovery) ends it within minutes.
  - Storage set up with Register 0.2.0 or earlier keeps the earlier, broader owner key: it can
    give any Google account, itself included, any role on the bucket, including roles that turn
    soft delete off or delete the bucket, and create keys for itself. Nothing switches such storage
    over; only setting it up again gives the narrower key described here.
- **Afterwards:** [Replace the owner key](#replace-the-owner-key). That deletes every key of
  the owner account and gives your app a new one once the app has checked that the new setup
  code is for the same storage and register.

### A crafted invite or setup code

Anyone can make a code without a passphrase that points at their own storage.

**A crafted invite** makes your app join their register.

- **Prevents:**
  - Before joining, the app shows the register's name and where it is stored: provider, bucket,
    and the host of a custom S3 or Azure address.
  - A Google key in the code must use only the fields and token address Google issues.
  - An S3 region or Azure account name must be a plain name, so the host shown is the host
    used.
  - Plain `http` is refused.
  - A code is read only up to 128 KiB, unpacked to at most 64 KiB, and checked like any input
    from a stranger.
  - It cannot replace the access of a register this computer already joined. Joining again, from
    that register's folder, takes only a code for the same register in the same storage, and
    only once that storage, read with the new key, holds that register.
- **Limits:** a crafted passphrase-protected code can make the app spend up to about 16 times
  the time and memory of opening a real one, once.
- **Not covered:** your judgement. What you share there is theirs, and what they publish is a
  hostile project.
- **Afterwards:** remove the register from the list and delete its folder. Your other registers
  are not affected.

**A crafted setup code** makes the owner's app create a register in their bucket with their key,
or open the register their bucket holds as if it were yours: its `register.json` can copy your
register's id and name. The app checks the bucket's settings, but a bucket someone else set up
can pass those checks. Everything you and your members put there is theirs.

- **Prevents:** a code cannot take the place of a register this computer already has. Opening
  one whose storage holds the id of such a register is refused, and that register's folder,
  settings and saved access stay as they were. Before opening, the app shows the register's name
  and where it is stored.
- **Not covered:** on a computer that does not have your register, such a code opens theirs
  under your register's name. **Only paste a setup code that you made yourself, in your own
  account, with your own Cloud Shell.** A setup code someone sent you is never needed: Register
  never asks for one that you did not make.

### A hostile project

A project another member, or anyone with a member key, published.

- **File and folder names:**
  - Paths are relative, without `..`, valid on every system, and without reserved names.
  - Paths that differ only by case are refused.
  - A project folder is one plain name that no file system takes for `.register`: not in
    another letter case, not with characters macOS HFS+ ignores, not a Windows short name such
    as `REGIST~1`.
  - A folder about to be claimed, and the folder in each local project record, must not
    resolve to `.register` or inside it, whatever name reached it.
  - Updates leave links in your project folder, and everything below them, untouched, and are
    refused when the version would change something there. That holds for links the project's
    ignore rules match, for junctions on Windows, and for a link put in a folder's place while
    an update runs: each move, write and deletion checks the folders on its way first. A project
    folder that is itself a link is refused.
  - Local files that would be replaced are moved to backups first.
- **Set files:**
  - Read up to 512 MB unpacked and 1024 elements deep, with no entity expansion.
  - References that make no sense are skipped.
  - A sample on a network share (`\\host\share\…`) is reported as outside the project without
    being looked for. On Windows, looking would make the system offer your network login to
    that host.
- **Sizes:**
  - A download stops past the size the version declares.
  - Declared sizes are otherwise only shown.
  - A genuinely huge project fills the disk of whoever downloads it.
- **Not covered:**
  - What the files do. A Live Set can load Max for Live devices and plug-ins that run code.
  - A project can hold programs.
  - Files from Register carry no "downloaded from the internet" mark, so macOS and Windows do
    not warn before opening them.
  - Treat a project as you would treat the same files sent by that person any other way.

### Someone on the network

- **They can:**
  - See that you talk to Google's storage, when, and how much. That shows when members publish
    and roughly how large their changes are.
- **Prevents:**
  - Everything goes over HTTPS to the provider's own addresses, so they cannot read or change
    the content or the keys.
- **Not covered:**
  - The provider itself can read everything: files are not encrypted on your computer before
    upload.
  - A network that installs its own root certificate on your computer, as some companies do,
    can read everything too.

## On Amazon Web Services

Storage set up with `setup/amazon/setup.sh` keeps the same files and the same member rights. What
differs:

- **Keys.** Each member is an IAM user whose key can read, list, create and delete every file in
  the bucket. Each of the owner's computers has its own owner key: it does everything a member
  key does, invites and removes members, and can end the owner access of the owner's other
  computers, and its own. No key can make owner access, make a key for an owner computer, add
  anyone to the owners group, change any policy, turn versioning off, change the lifecycle rule,
  delete or read older versions, or delete the bucket: the bucket's own policy refuses all of
  that to every key of the register, whatever else someone later gives it.
- **Deleted and replaced files** stay as older versions for 7 days, as soft delete does on
  Google Cloud; only the account itself can remove them early. Bring them back with the
  commands in [setup/amazon/README.md](../setup/amazon/README.md#deleted-and-replaced-files).
- **No record of who changed files.** The setup turns no audit trail on. After a wrong deletion
  or a misused member key, the files can be brought back, but you cannot see which member's key
  did it. Changes to users, keys, groups and the bucket's settings stay in CloudTrail's event
  history for 90 days.
- **Temporary credentials.** Any key can get temporary credentials from Amazon, and nothing can
  stop that; the bucket refuses them to every key of the register, so they reach nothing.
- **Your computers as owner.** Each has its own owner key. The register's Settings list them
  under Your computers as owner (on the command line `register devices`), and ending one there
  (`register end-device`) takes effect within a minute, from another of your computers or from
  the computer itself. Use it for a computer you no longer use; for a lost or stolen one, replace all
  as below, since its key may already have been copied. Listing them also tidies away owner
  identities left without a key once they are ten minutes old.
- **Removing someone** deletes their keys, then their user. [Amazon propagates changes over
  time](https://docs.aws.amazon.com/IAM/latest/UserGuide/troubleshoot.html). An open connection
  can still read a file for more than a minute, even after a new command fails to list files.
- **The free plan.** Amazon closes an account on its free plan after six months, or sooner once
  its credits are used up, and later deletes everything in it. The setup refuses such an
  account; keep the account on the paid plan.

### Lost or leaked owner access on Amazon

Someone with your owner key can end your other computers' owner access and lock you out of
managing members. They cannot make another owner key.

1. In **Settings** choose **Replace owner access…**, or on a computer without the register
   choose **Open a register you own** and **Amazon Web Services**. End owner access on all
   computers. Run the command in AWS CloudShell in your own account. On the command line,
   get that command with `register replace-owner-access --steps` or, without the register,
   `register open-as-owner --steps --provider amazon`. Leave out `--keep-others`.
2. The command ends all previous owner access and makes a setup code for this computer.
   Paste only the code you made yourself. Open **People** and remove any members you don't
   recognise. Check the [account changes](../setup/amazon/README.md#who-changed-what) and
   [recover deleted files](../setup/amazon/README.md#deleted-and-replaced-files) if needed.
3. Add your other trusted computers again, choosing to keep the access you just made.

## Planned: registers in a synced folder

**This section describes a plan. No version offers it, and nothing can create such a register
yet.** It covers registers kept in a folder that Dropbox, Google Drive or iCloud Drive syncs, as
planned in [the architecture](architecture.md#planned-registers-in-a-synced-folder). Everything else on this
page is about buckets and does not change.

**The recovery and audit part below is weaker than for buckets.** The owner of the project accepted
that for synced folders only.

### What is different

- **There are no keys.** Nothing Register stores or sends gives access to the folder. Access is a
  matter of accounts at the service: whoever the folder is shared with has it, and whoever takes
  over one of their accounts has it too. There is no invite code or setup code to leak.
- **No one is the owner in Register.** Everyone who can write to the folder can do the same things.
  Sharing it, removing someone and leaving happen in the service.
- **Register cannot protect the folder.** Every person can open it in the file manager, and every
  program they run can write to it. A bucket at least takes a key.

### What you give up compared with a bucket

| | Bucket | Synced folder |
| --- | --- | --- |
| Undoing a deletion | At least 7 days, which Register's setup turns on | Whatever the service and your plan offer, often 30 days. Emptying the service's trash can end it at once |
| Undoing a replaced file | The same 7 days | The service's own rules, which can differ from those for deleted files |
| Who did it | On Google Cloud, a log names the key for 30 days. Not on Amazon | Only what the service shows, which may be nothing |
| A second person sharing at once | Refused by the storage | Both versions are kept and have to be compared |
| Knowing that others can get it | Certain once shared | Often unknown |

What Register does not do itself is the other side: in this mode no app erases a project, empties
the trash, or deletes backups. The risk is people, other programs and the service, not Register's
own cleaning up.

### Someone with access to the shared folder

On purpose or by accident, for example by tidying up.

- **They can:**
  - Read every project and its whole history.
  - Delete, move, rename or change any file, or the whole folder. The service passes that on to
    everyone.
  - Add versions under another person's name, as in a bucket, or choose that person when opening the
    register. Names are what each app says they are.
  - Publish hostile files (see [A hostile project](#a-hostile-project)).
  - Put links or thousands of files there.
- **Prevents:**
  - Every record and file is checked as for a bucket, and content is used only once all of it
    matches its hash.
  - Each version names the ones before it with a hash of their records. Changing an old version
    makes it differ from what the later ones name and from what each computer remembers.
  - Links in the shared folder are not followed.
  - A folder that was emptied, replaced or removed is never taken for a new register, and
    nothing in it changes a working folder by itself.
- **Limits:**
  - A computer that notices a known version missing or changed says so and makes no changes to
    that project while it is.
  - A second register, a copy or a stray file in the shared folder brings a warning. It does not
    close the register for people who already have it open; only someone opening it for the first
    time has to wait until the folder is tidied.
  - Files already in people's working folders and backups stay there.
- **Not covered:**
  - Register cannot bring back what was deleted or changed. That takes the service's trash or
    earlier versions, within its time limit.
  - Someone who changes the latest version before any computer has read it, or who rewrites a
    whole history for a computer that has none yet, is not noticed there. There are no signatures.
  - Content that no computer has verified and nobody keeps elsewhere is gone with the folder.
- **Afterwards:** remove them in the service, restore the files there, and wait until Register
  shows the project as complete again. If the files are gone for good, one person
  [continues as a new project](architecture.md#when-something-never-comes-back) from the files on
  their computer. That loses the old history, but nothing in anyone's working folder or backups.

### Someone who leaves or is removed

They keep what their computer already has: their working folder and backups for certain, and
depending on the service a copy of the shared folder. Removing them stops new versions from
reaching them; it does not take anything back. On Google Drive each file may belong to the account
that uploaded it, so what a person who leaves had shared could go with their account. That is not
verified yet, and has to be before Google Drive is offered. If only files are gone, whoever has the
latest version can go on sharing. If records are gone too, the way out is to continue as a new
project, as above.

### The service

- It can read everything: files are not encrypted before they reach it, as with a bucket.
- It decides what is synced, when, and what it does with two files of one name. Every file has one
  writer and a name of its own, so that this can delay versions but not mix them up.
- It can remove the local content of files, keep an upload waiting or stop entirely, for example
  when the account is full. **"Saved on this computer" is not "safe with others".** Register says
  which of the two it knows, and never deletes a local copy because it assumes the other.

### A computer that has the register

- Malware running as the user can do what the user can: here that includes the shared folder, for
  everyone, without having to find a key.
- `.register/` must never be synced itself: it holds this computer's own state and backups of files
  the person did not share. Register refuses a working folder inside, around or linked into any
  synced folder it knows, also of OneDrive. Desktop and Documents can be synced without their path
  showing it; where Register cannot tell, it refuses a working folder there. It cannot recognise
  every sync program there is.
- A working folder copied to another computer, as by a migration or a restored backup, would make
  two computers act as one. Register notices another path or another computer and asks to confirm
  the folders, and a second writer under its own device id. Either way it goes on under a new id.
- The saved settings hold the paths of both folders. A path can contain an account's email address,
  so paths never go into the shared folder.
- Someone who can change the saved settings can point the register at another folder. Register then
  finds another register's record, or none, and refuses it.

### Earlier versions of Register

They refuse such a register as made by a newer version, and find no storage in its settings that
they could reach.

## Decisions on items left open earlier

| Item | Decision |
| --- | --- |
| Keys are plain strings, not wiped from memory | Accepted: whatever reads the app's memory can read the keychain the same way. |
| A storage location error could quote part of a key | Settled: the engine turns it into a fixed message before any application sees it, and Google keys are checked before they reach the storage library. |
| Custom S3 and Azure addresses in invite codes | Accepted: the code carries only its own key, `http` is refused, the host is shown before joining, and it is now the host actually used. A crafted code gains nothing a stranger's own bucket would not. |
| Real keychain prompts in signed and unsigned builds | Not checked; needs a manual run on macOS and Windows. |
| A file saved at the destination between the check and the move is replaced | Fixed on Linux and macOS: the move itself refuses an existing destination. On Windows, and on file systems that cannot refuse (FAT, exFAT, some network drives), the check stays, leaving microseconds. Linking and then removing the source was rejected on Windows: when another program holds the file open, as Live does with samples, the link succeeds but neither name can be removed, leaving a second name for the user's file in a backup where today the move fails cleanly. |
| A folder replaced by a link between the check and the file operation | Accepted: every read, move, write and deletion below a project folder checks the folders on its way just before it runs, which leaves microseconds in which a folder swapped for a link is followed. Files are opened for reading so that a file that is itself a link is refused in the same step. On Windows that holds only for files that are no reparse point at all: a file that is another kind of reparse point, such as a OneDrive placeholder or a deduplicated file, is opened a second time the normal way so that the system serves its content, which leaves the same microseconds for those files. Only a program running as the user can do that, and it can change those files directly. Closing the gap would mean doing every operation relative to an open folder that cannot be swapped (`openat2` on Linux, the `NOFOLLOW_ANY` flags on macOS, handle-relative calls on Windows) instead of by path; that is not done. |
| The command line and the app on one register | Fixed: work on a project holds an exclusive lock on `.register/locks/<project id>`; the other process waits. A background check holds it while it reads changed files, seconds for a large new recording; showing the project list holds each project's lock across a few storage requests; downloads and updates hold it until they finish. Where the file system cannot lock, the processes are not kept apart. |
| Files above 32 MiB are uploaded without the create-only condition | Accepted: smaller files are written with a create that refuses an existing key, larger ones go up in parts and the storage finishes them without it, so a file already stored under that hash could be replaced. Only a member acting in bad faith could exploit that, and a member can delete and replace anything anyway (the owner's decision of 2026-12-09 lets members delete). A replaced file is caught on download: content that does not match its hash is refused. How real storage treats finishing a multipart upload over an existing key was not measured; making the finish conditional per provider is open. |
| Single-instance and focus switching in a real window | Not checked here. |

## Recovery

### Remove a member

1. In the app, open People and choose Remove access next to their name. With the command line,
   in the register folder: `register members`, then `register revoke <member id>`. This takes
   the account out of the member role on the bucket first, then deletes the account and every
   key it had. Existing tokens can keep working for up to an hour. If removal reports an
   error, repeat it until it succeeds. Until the account is deleted, any other role someone
   gave it still works.
2. Check that it is gone. `m-<member id>`, with the id in lower case, must be missing from
   `gcloud iam service-accounts list --project=PROJECT`, and from the `registerMemberFiles`
   entry of `gcloud storage buckets get-iam-policy gs://BUCKET`. Another role may still list it
   as `deleted:serviceAccount:m-…`; Google keeps such entries for deleted accounts, and they
   grant nothing.
3. Their files on their computer stay with them.

### After a leaked invite

1. Remove the member the invite was for, as above. An invite nobody used yet appears in People
   too.
2. Make a new invite with a passphrase (the app's default), and send the passphrase another way.
   The member pastes it in Register under "Join again with a new invite code" for the register
   (with the command line, in the register folder: `register join-again`), keeping their folder.
   It works only for this register and its storage.
3. See what the leaked key did. Use the commands in `setup/google/README.md` under "Who
   changed what", adding `AND protoPayload.authenticationInfo.principalEmail:"m-<member id>"`
   with the id in lower case.
   [Undo](#undo-a-wrong-erase-or-a-deletion) what it deleted.
4. Assume whoever had it read every project.

### Undo a wrong erase or a deletion

This works only within the soft-delete window: 7 days unless you made it longer.
Only your own Google account can restore files; the owner key cannot.

1. **Find the project.** An erased project keeps one file, its erased record. To list erased
   records with the project's id, number and name:

   ```bash
   for record in $(gcloud storage ls 'gs://BUCKET/projects/*/v/*.json'); do
     gcloud storage cat "$record" | grep -q '"erased":true' && echo "$record"
   done
   ```

2. **Restore the project's deleted files.** For an erased project, first have everyone quit
   Register, including you. An open app can erase the restored files again at its next pass.

   ```bash
   gcloud storage restore 'gs://BUCKET/projects/ID/**' 'gs://BUCKET/blobs/ID/**'
   ```

   Wait for restoration to finish successfully for both paths before continuing. If you used
   `--async`, wait for the background operation to complete. Confirm the version records and
   file content are back. Leave the erased record in place if restoration is incomplete.
3. **Delete the erased record** found in step 1:
   `gcloud storage rm gs://BUCKET/projects/ID/v/000000NN.json`.
4. **Put the project back.** Restart Register on your computer, open the trash and put the
   project back at once. Until then it is in the trash past its date, and any member's next
   pass erases it again. If that happens, repeat from step 1. Once you see the project back
   in the list, tell the other members they can start Register again.

For files deleted some other way, step 2 alone brings them back.

### Replace the owner key

Do this if the owner's computer is lost or the key may have leaked. In Cloud Shell, with
`ADMIN=register-admin@PROJECT.iam.gserviceaccount.com`:

1. **Stop the key at once:** `gcloud iam service-accounts disable $ADMIN` stops every key of the
   owner account within minutes, including access a key already got from Google, which deleting
   the key alone does not end at once. Members go on working; your own app reports that the
   storage refused your owner access.
2. **See what was changed.** Every account, key and access change it made:

   ```bash
   gcloud logging read --project=PROJECT --freshness=400d \
     "logName=\"projects/PROJECT/logs/cloudaudit.googleapis.com%2Factivity\" AND protoPayload.authenticationInfo.principalEmail=\"$ADMIN\""
   ```

3. **Undo what it changed.**
   - **Accounts:** `gcloud iam service-accounts list --project=PROJECT` must show only
     `register-admin` and one `m-…` account per member. Delete any other with
     `gcloud iam service-accounts delete`.
   - **Member keys:** each member account should have one key
     (`gcloud iam service-accounts keys list --iam-account=m-…@PROJECT.iam.gserviceaccount.com --managed-by=user`).
     For an account with more, remove that member in the app later and invite them again.
   - **Bucket access:** `gcloud storage buckets get-iam-policy gs://BUCKET --format=json` must
     list only `registerMemberFiles` for the `m-…` accounts, Google's own `projectOwner:`,
     `projectEditor:` and `projectViewer:` entries, and for `register-admin`:
     - on storage set up with a version after 0.2.0, `registerBucket` without a condition and
       `registerMemberAccess` with the condition titled "Only the member role", whose expression
       is `api.getAttribute('iam.googleapis.com/modifiedGrantsByRole', []).hasOnly(['projects/PROJECT/roles/registerMemberFiles'])`.
       The same role without that condition would let the key change anything in the bucket's
       access: remove it and grant it again with the condition from `setup/google/setup.sh`;
     - on storage set up with Register 0.2.0 or earlier, `registerBucket` alone, which there
       includes changing the bucket's access.

     Remove anything else with `gcloud storage buckets remove-iam-policy-binding`.
   - **Bucket settings:**
     `gcloud storage buckets describe gs://BUCKET --format="yaml(soft_delete_policy,public_access_prevention,uniform_bucket_level_access)"`
     must show 7 days or more of soft delete, `enforced` and `true`. Restore what is missing
     with `gcloud storage buckets update`. Your app also lists what is missing once step 4 is
     done.
4. **Give your app a new key.** In Register, open the register's Settings and choose "Replace
   owner access"; when Register cannot open the register, the list of registers offers it
   instead. It opens Cloud Shell and shows one command. The command deletes every key of the
   owner account, turns the account back on if step 1 turned it off, makes one new key and
   prints a setup code; it changes nothing in the storage or the members' accounts. Paste the
   code into Register. It works only for this register's storage, and replaces what your app
   held before only once the new key has opened the register. It refuses a key that Google says
   cannot read the bucket's access, create accounts or list them. It accepts the key but says it
   could not confirm that it can manage members when Google's answer leaves out issuing keys,
   removing accounts or changing the bucket's access (rights the setup grants under a condition,
   which Google may not report), or when Google cannot be asked at all (for a project set up
   before the setup script turned on its Resource Manager API). If the command was run twice,
   only the last code works. With the command line, in the register folder:
   `register replace-owner-access --steps` shows the command, and
   `register replace-owner-access` reads the code from standard input.

   **If the computer that had the register is lost**, do this step on another computer instead:
   choose "Open a register you own" in the list of registers. Register shows a command that
   finds your Register storage in your Google account, asks which register when you have
   several, and changes nothing until you type `yes`. It ends your owner access on every other
   computer. Paste the code it prints, choose your own name from the register's history and a
   new folder. With the command line: `register open-as-owner --steps` shows the command, then
   `register open-as-owner FOLDER --check` reads the code from standard input and shows the register and the names in its history;
   `register open-as-owner FOLDER --as ID` (or `--me NAME` for someone new) reads the code again
   and opens the register in FOLDER, a new folder. Choose your own name, so that the versions
   you shared stay yours. The register opens with every project not yet downloaded. It refuses
   a register this computer already has.

### Turn on the record of who changed files

For a register set up before the setup script did this. In the console, open IAM & Admin →
Audit Logs, choose Google Cloud Storage, tick "Data Write" and save. Or in Cloud Shell:

```bash
gcloud projects get-iam-policy PROJECT --format=json | python3 -c 'import json,sys; p=json.load(sys.stdin); p.setdefault("auditConfigs",[]).append({"service":"storage.googleapis.com","auditLogConfigs":[{"logType":"DATA_WRITE"}]}); print(json.dumps(p))' > policy.json && gcloud projects set-iam-policy PROJECT policy.json
```
