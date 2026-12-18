# How Register works

For curious users and for contributors. This page explains; the specification, with every rule
and edge case, is [architecture.md](architecture.md), and the security side is the
[threat model](threat-model.md). Folder comparison and recovery after a rename are available
from Register 0.2.0 onwards.

Register is a version store built from two small ideas: files named by their content, and an
ordered list of versions per project. Both live in one storage bucket the owner controls. Every
member's app reads and writes that bucket directly; there is no server, and the only
coordination is one operation every storage provider offers: *create this object only if it does
not exist yet*.

## What is stored where

```mermaid
flowchart LR
    computer["<b>A member's computer</b><br/><br/>project folders<br/>.register/ settings and backups<br/>key in the password storage"]
    bucket[("<b>The owner's bucket</b><br/><br/>register.json<br/>projects/ID/v/N.json<br/>blobs/ID/HASH<br/>activity/<br/>settings/")]
    computer <-- "HTTPS, with the member's own key" --> bucket
```

- **A version** is a small JSON record: its number, the project folder's name, who shared it,
  when, the note, and the list of files with each file's size and [BLAKE3](https://github.com/BLAKE3-team/BLAKE3) hash.
  Nothing else about a file is kept: not empty folders, the executable flag, extended attributes
  or dates, so files arrive as new files with default permissions.
- **File content** is stored once per project under its hash. A version that changes one sample
  in a project of a hundred files uploads just that sample; the other 99 are already there.
- **Version records cannot overwrite one another.** File uploads over 32 MiB have a
  [separate limitation](threat-model.md#decisions-on-items-left-open-earlier). Apps delete only erased projects'
  data and their own clock objects (below).
- **`activity/`** holds small notes that say who has changes they have not shared yet, and
  **`settings/`** the register's trash setting. `register.json` names the register.
- **The local folder** holds the project folders as ordinary files, plus `.register/`: which
  version each project has, files moved aside (*Backups*) and content an interrupted download
  already fetched. Register stores keys in the system's password storage. A saved invite
  file contains a member key, so keep it out of this folder.

## Sharing a version

```mermaid
sequenceDiagram
    participant App as Register on Sam's computer
    participant S as Storage
    App->>App: Scan the project folder and hash changed files
    App->>App: Compare with version 6, the one on this computer
    App->>S: Upload content whose hash is not stored yet
    App->>S: Create projects/ID/v/7.json, only if it does not exist
    S-->>App: Created
    Note over App: Version 7 is now the version on this computer
```

Sharing is allowed only on top of the latest version: an app that is behind gets the newer
version first. The create-only-if-absent step is the whole locking scheme. Whoever creates
`v/7.json` first has shared version 7; anyone else trying the same number is told it exists.

## Two people sharing at the same time

```mermaid
sequenceDiagram
    participant A as Alex
    participant S as Storage
    participant B as Sam
    Note over A,B: Both have version 6 and both change the project
    A->>S: Create v/7.json
    S-->>A: Created
    B->>S: Create v/7.json
    S-->>B: Already exists
    B->>S: Get version 7
    Note over B: Files only Alex changed are taken<br/>Files only Sam changed stay<br/>A file both changed is a clash
    B->>B: Sam chooses what to keep for each clash
    B->>S: Create v/8.json
    S-->>B: Created
```

For each file, Register compares three states: the version the computer had (*base*), the
folder now (*local*) and the newest shared version (*remote*).

| Situation | Result |
| --- | --- |
| Only the remote side changed the file | The remote file is taken. |
| Only the local side changed it | The local file stays, as a change to share. |
| Both sides ended up the same | Nothing to do. |
| Both changed it differently | A clash. By default both are kept: the remote file takes the name, Sam's local copy becomes `name (conflict, Sam, 2026-12-10).ext`. If one side removed the file, the remaining file keeps its name. Sam can also choose either person's change. |

Files such as Live Sets are binary, so there is no merging of their content. A local file that
is replaced or removed and holds work that is not stored anywhere else is moved to
`.register/backups/` first, and only deleted once its content is confirmed to be in storage.

Apps also notice clashes before they happen: when someone starts changing a project, their app
writes a small activity event (and repeats it every four hours until they share), and every app
checks the bucket about once a minute while it is open, less often in the background. If
you start changing a project someone else is changing, Register tells you that whoever shares
second will be asked what to keep.

## A project's states on one computer

| State | What it means | What changes it |
| --- | --- | --- |
| Not downloaded | The project is in the register but not on this computer. | *Download* makes it up to date. When a folder of its name with other files is already there, *Compare with the shared version* makes it the shared version plus your changes, once you confirm. |
| Up to date | The folder matches the latest version. | Changing a file gives *your changes*; someone sharing gives *new version*. |
| Your changes | Files changed here since the version this computer has. | *Share* makes it up to date again. |
| New version | Someone shared a newer version. | *Get latest* makes it up to date. |
| New version and your changes | Both at once. | *Get latest* first; your changes stay, and then you can share them. |
| Folder missing | The project's folder is no longer in the register folder under its name: it was renamed, moved or deleted. Nothing is shared or changed for the project meanwhile. | Giving the folder its old name back picks the project up again. *Use another folder* lets it keep a new name: checked against the version this computer had first, it becomes the project's folder here while everyone else still sees the project's name. *Download again* puts the latest version into a new folder and leaves everything else alone. |
| Folder is back | After the folder was missing, a folder is under its name again, but it isn't what this computer had. Nothing in it is shared or changed. | *Compare with version …* compares it with the version this computer had; you choose what to keep (or keep yours for all of them), and whether files it lacks come back. A folder back just as it was simply picks the project up again. |
| Folder unavailable | The project's folder, or a folder on the way to it, is a shortcut to somewhere else. Register changes nothing behind it. | Putting the real folder in its place. |

*Free up space* takes a project back to *not downloaded* on this computer only.

Files that cannot be shared as they are (a name some computers do not allow, two names that
differ only in capital letters, a shortcut pointing outside the project, a file still being
saved) count as changes and block sharing until they are sorted out. Register never follows a
shortcut out of a project folder.

## Going back, the trash and erasing

- **Restoring** an old version makes the folder match it. If the content differs from the
  latest version, Register shares a new version that records where it came from.
- **Moving to the trash** is a version too, marked as deleted, so every member's list drops the
  project at their next check. Anyone can put it back, which shares the last real version again.
- **Erasing** happens when the project's time in the trash runs out (30 days unless the owner
  chose otherwise), done by whichever member's app is open, or at once by the owner. The app
  writes one last record marked as erased, under the next version number, so a put-back and an
  erase cannot both win; then it deletes the project's other versions and its content. The
  erased record stays, so the number cannot be taken again. To judge "has the
  time run out", apps read the storage's clock, not their own: they write a tiny object, read its
  timestamp and delete it again.
- The owner has 7 days to restore an erased project. Have everyone quit Register and follow
  the instructions for [Google Cloud](threat-model.md#undo-a-wrong-erase-or-a-deletion)
  or [Amazon Web Services](../setup/amazon/README.md#deleted-and-replaced-files).

## Owner, members and keys

```mermaid
flowchart TB
    setup["Storage setup<br/>run once by the owner"] -->|"creates"| storage[("The owner's storage")]
    setup -->|"hands over, in a setup code"| ownerkey["Owner key"]
    ownerkey -->|"the owner's app makes one per member,<br/>handed over in an invite code"| memberkey["Member key"]
    ownerkey -->|"read, create and delete files,<br/>add and remove members"| storage
    memberkey -->|"read, create and delete files"| storage
```

- Setting up storage happens once, outside Register, at the storage provider. It creates the
  storage and an owner key, and hands the key to the app in a **setup code**. When creating a
  register, the app only accepts a code from the provider you chose. Switching providers
  discards the code in the app and leaves the storage and key at the provider intact.
- When you create a register or replace owner access, Register gives the checked code a number.
  Only that setup can use the code. A folder you choose for creating, joining or opening a
  register belongs to that step, so an earlier step finishing can't clear your choice.
- Inviting someone makes a key for them that can only work with files. The **invite code**
  carries that key, where the storage is and the register's id, and is encrypted with a
  passphrase the app makes up unless the owner turns that off. Removing someone deletes their key
  at the provider.
- When you join or join again, Register gives each invitation check its own number. The window
  sends that number back with the folder you confirm. Going back discards that check, so a
  previous attempt that fails later can't change who you join as.
- Keys live in the system's password storage (Keychain on macOS, Credential Manager on Windows).
- The owner gets a new owner key the same way they set the storage up, at the provider. Pasting
  its setup code replaces the key on the owner's computer, or opens the register on a computer
  that does not have it: the storage holds the register's id and name, so the code is all that
  is needed. Replacing all owner access ends every earlier key. Amazon also lets the owner
  add a computer while keeping the others' access. After a loss or leak, follow the steps for
  [Google Cloud](threat-model.md#replace-the-owner-key) or
  [Amazon Web Services](threat-model.md#lost-or-leaked-owner-access-on-amazon).
- When opening a register on another computer, the app gives each check its own number. The
  window sends that number back with the chosen name and folder. If you start over, an earlier
  check can no longer change which register opens, even if it finishes last.
- When opening a register, the app records the folder settings, saves access on the computer,
  then confirms the folder. If it stops before confirmation, the same setup code can finish
  opening that folder after a restart. Saved access for another register or person stays intact.

### On Google Cloud

- The owner runs one setup script in Google Cloud Shell. It makes a Google Cloud project that
  holds only this register, a bucket with soft delete and an audit log, and an admin service
  account whose key goes into the setup code. That key works with the files and adds and removes
  members: it cannot change the bucket's settings, give anyone wider access, or make keys for
  itself.
- Each member is a service account with a narrow role on the bucket.
- The exact permissions and why each one is needed are in
  [architecture.md](architecture.md#google-cloud).

### On Amazon Web Services

The owner runs one setup command in AWS CloudShell, signed in to their own Amazon account; the
app shows it, as it does for Google Cloud.

- The command makes a bucket that keeps deleted and replaced files for 7 days, a group for the
  members and one for the owner's computers, and an owner key for this computer, which goes into
  the setup code. It stops before making anything on an account on Amazon's free plan, which
  Amazon closes after six months.
- If the terminal closes before setup prints its code, the script tries to remove the storage
  and owner access it just made. It keeps track of each successful step so it can leave
  existing storage and computers alone.
- Each of the owner's computers can have its own owner key. An owner key works with the files,
  adds and removes members, lists the owner's computers and can end any of them, itself
  included; it cannot make owner keys, change the bucket's settings or give anyone wider access.
  The name shown on the other computers is optional. If it takes more than 100 bytes,
  Register asks for a shorter name so the full name appears in the list.
- Listing the owner's computers never deletes keys. If Amazon reports twice that another
  computer has no keys, Register can clean up its unfinished setup or removal once the
  computer has been on the account for more than ten minutes.
- Each member is a user in the members group, whose key can only work with files.
- When opening a register as owner or replacing owner access, Register asks Amazon whether
  the new key can invite, list and remove people. That includes saving and reading their names
  and finding their keys to end access. Register asks three questions, one about creating
  a member, one about managing that member and one about the group. If Amazon asks it to
  slow down, Register waits and repeats just that question. The checks change nothing.
- Nothing records which member changed a file; deleted files can still be brought back. Owner
  steps, costs and how to bring files back are in
  [setup/amazon/README.md](../setup/amazon/README.md); the exact permissions are in
  [architecture.md](architecture.md#amazon-s3).

## Projects that know their file types

A *profile* knows one kind of project. The engine itself knows nothing about file types. The
Ableton Live profile recognises a folder with a `.als` set or an `Ableton Project Info` folder,
leaves out the files Live makes again by itself (`.asd` analysis files and Live's automatic
backups), warns before sharing about samples that are missing or lie outside the project, and
shows which Live version saved each set, since Live cannot open a set saved by a newer version.
Other folders use the generic profile, which adds nothing.
