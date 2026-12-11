# How Register works

For curious users and for contributors. This page explains; the specification, with every rule
and edge case, is [architecture.md](architecture.md), and the security side is the
[threat model](threat-model.md).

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
- **File content** is stored once per project under its hash. A version that changes one sample
  in a project of a hundred files uploads just that sample; the other 99 are already there.
- **Nothing is overwritten.** Apps only create objects. They delete only when a project is
  erased from the trash, and their own clock objects (below).
- **`activity/`** holds small notes that say who has changes they have not shared yet, and
  **`settings/`** the register's trash setting. `register.json` names the register.
- **The local folder** holds the project folders as ordinary files, plus `.register/`: which
  version each project has, files moved aside (*Backups*) and content an interrupted download
  already fetched. No key is ever written to a file.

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
| Both changed it differently | A clash. By default both are kept: the remote file takes the name, the local one is renamed `name (conflict, Alex, 2026-12-10).ext`. Sam can instead keep theirs or take the other. |

Files such as Live Sets are binary, so there is no merging of their content. A local file that
is replaced or removed and holds work that is not stored anywhere else is moved to
`.register/backups/` first, and only deleted once its content is confirmed to be in storage.

Apps also notice clashes before they happen: when someone starts changing a project, their app
writes a small activity event (and repeats it every four hours until they share), and every app
checks the bucket about once a minute while it is open, less often in the background. If
you start changing a project someone else is changing, Register tells you that whoever shares
second will be asked what to keep.

## A project's states on one computer

```mermaid
stateDiagram-v2
    direction LR
    [*] --> NotDownloaded
    NotDownloaded --> UpToDate: Download
    UpToDate --> LocalChanges: You change files
    UpToDate --> NewerVersion: Someone shares
    LocalChanges --> UpToDate: Share
    NewerVersion --> UpToDate: Get latest
    LocalChanges --> Both: Someone shares
    NewerVersion --> Both: You change files
    Both --> LocalChanges: Get latest
    UpToDate --> NotDownloaded: Free up space
    NotDownloaded: Not downloaded
    UpToDate: Up to date
    LocalChanges: Your changes
    NewerVersion: New version
    Both: New version and your changes
```

Files that cannot be shared as they are (a name some computers do not allow, two names that
differ only in capital letters, a shortcut pointing outside the project, a file still being
saved) count as changes and block sharing until they are sorted out. Register never follows a
shortcut out of a project folder.

## Going back, the trash and erasing

- **Restoring** an old version makes the folder match it and shares the result as a new version
  that records where it came from. History only grows.
- **Moving to the trash** is a version too, marked as deleted, so every member's list drops the
  project at their next check. Anyone can put it back, which shares the last real version again.
- **Erasing** happens when the project's time in the trash runs out (30 days unless the owner
  chose otherwise), done by whichever member's app is open, or at once by the owner. The app
  writes one last record marked as erased, under the next version number, so a put-back and an
  erase cannot both win; then it deletes the project's other versions and its content. The
  erased record stays, so the number cannot be taken again. To judge "has the
  time run out", apps read the storage's clock, not their own: they write a tiny object, read its
  timestamp and delete it again.
- Google keeps deleted files for 7 days, so the owner can still undo a wrong erase; the
  [threat model](threat-model.md#undo-a-wrong-erase-or-a-deletion) has the steps.

## Owner, members and keys

```mermaid
flowchart TB
    setup["Setup script in the owner's Google Cloud Shell"] -->|"creates"| bucket[("Bucket")]
    setup -->|"prints a setup code with"| ownerkey["Owner key"]
    ownerkey -->|"the owner's app creates one per member"| memberkey["Member key"]
    memberkey -->|"packed into"| invite["Invite code<br/>optionally protected by a passphrase"]
    ownerkey -->|"may read, create and delete files,<br/>add and remove members"| bucket
    memberkey -->|"may read, create and delete files"| bucket
```

- The owner runs one setup script in Google Cloud Shell. It makes a Google Cloud project that
  holds only this register, the bucket with soft delete and an audit log, and an admin service
  account, and prints a **setup code** that carries that account's key.
- Inviting someone creates a service account for them with a narrow role on the bucket. The
  **invite code** carries its key, the bucket's name and the register's id, and is encrypted with
  a passphrase the app makes up unless the owner turns that off. Removing someone deletes their
  service account at Google.
- Keys live in the system's password storage (Keychain on macOS, Credential Manager on Windows).
- The exact permissions and why each one is needed are in
  [architecture.md](architecture.md#google-cloud).

## Projects that know their file types

A *profile* knows one kind of project. The engine itself knows nothing about file types. The
Ableton Live profile recognises a folder with a `.als` set or an `Ableton Project Info` folder,
leaves out the files Live makes again by itself (`.asd` analysis files and Live's automatic
backups), warns before sharing about samples that are missing or lie outside the project, and
shows which Live version saved each set, since Live cannot open a set saved by a newer version.
Other folders use the generic profile, which adds nothing.

## Where the code is

| Path | What it is |
| --- | --- |
| `crates/register-core` | The engine: versions, scanning, storage, access, erasing. Its `engine` module is the facade every application uses. |
| `crates/register-cli` | The `register` command line, a thin wrapper over the engine. |
| `apps/desktop` | The desktop app: Tauri 2 with a React and TypeScript window. `src/engine/mock.ts` is the made-up register the browser preview shows. |
| `setup/google` | The Cloud Shell script that creates the owner's storage. |
| `setup/releases` | Scripts for publishing updates. |
