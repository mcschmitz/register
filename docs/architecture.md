# Architecture

Register versions folders of files that belong together (an Ableton project, a video edit, a
design package) and shares them through a cloud bucket the owner controls. Users are not
technical: they never see Git, hashes or bucket concepts.

## Terms

| Term | Meaning |
| --- | --- |
| Register | A local folder linked to one bucket (plus optional key prefix). Holds projects. |
| Project | One folder inside the register that is versioned as a unit. |
| Version | Immutable snapshot of a project: a numbered list of files. `v1, v2, …` per project. |
| Owner | Created the register; holds the admin credential for the bucket. |
| Member | Joined with an invite code; holds a limited credential. |
| Profile | Knowledge about one kind of project (Ableton: what to ignore, what to check). The engine itself knows nothing about file types. |

User-facing text never uses Git words (commit, push, pull, merge, branch, checkout).

## Why no Git, DVC or server

The two ideas we need — content-addressed file storage and an ordered history — are small, and
implementing them directly lets members run the app with nothing else installed and no account
anywhere. Coordination uses one primitive every provider has: *create this object only if it
does not exist*.

## Remote layout

All keys live under the register's prefix. Invariant 1 requires create-only writes and limits
deletion to erased projects and the app's own clock objects. Version records use conditional
creation. There is a known gap for file content over 32 MiB. The app checks for an existing
object before starting a multipart upload and verifies the hash before finishing, but the
finish cannot exclude another write in between. See [the threat model](threat-model.md).

```
register.json                         written once by the owner: {format, id, name}
blobs/<project id>/<first 2 hex>/<hash>
                                      a project's file content, named by its BLAKE3 hash
projects/<project id>/v/<number>.json one Version record; number is zero-padded to 8 digits
activity/<ulid>.json                  "member has (no longer) unpublished changes" events, naming the
                                      member's device
settings/<number>.json                the register's settings; the latest readable one applies
clock/<ulid>.json                     written and deleted again to read the storage's time
```

- A project's history is the listing of `projects/<id>/v/`; the highest number is the latest.
- Publishing version `n+1` is a create-if-absent of that key. If it already exists, somebody else
  published first: that is the only conflict signal, and it needs no locks or server. A create
  reported as existing still succeeded when the stored record is identical to the one sent (a
  retried request whose first attempt went through). A create reported as existing while nothing
  is stored under the key is tried once more: Amazon S3 answers so (409) when a delete of the
  same key ran at the same moment.
- Every record is written with the size limit that reading applies (32 MiB), so no app writes
  what apps refuse to read. A version record grows with its file list (about 150 bytes a file,
  so around 200,000 files); a folder beyond that cannot be shared as one version, and the
  person is told to split it into several projects or remove files. Records are not paged or
  split.
- Apps check every version record they read, since another member wrote it: it must match its
  key, use a supported `format`, name a single valid folder, list sorted unique paths, list
  no files when `deleted`, and be `deleted` when `erased`. A record that fails is shown as
  unreadable in the history and the project list; it does not hide the other versions or
  projects.
- Identical files are stored once across the versions of a project; projects share nothing, so
  erasing one cannot affect another. A new version uploads only files whose hash is not in the
  project's `blobs/<project id>/` yet. Content lives outside `projects/`, so that listing every
  version record stays one request per 1,000 versions.
- A version lists each file with its path, size and content hash, and nothing else. Empty
  folders, the executable flag and other permission or attribute flags, extended attributes
  (Finder tags, resource forks) and creation and modification dates are not recorded.
  The scan uses a file's modification time to reuse hashes and to tell when it
  changed, but a version does not carry it.
- Every time in a record, in local state and in what the window receives has one text form,
  from `crates/register-core/src/timestamp.rs`: RFC 3339 in UTC with a `Z`, whole seconds and,
  only when there is a fraction, 3, 6 or 9 digits. Records already stored use it, so it does not
  change. Reading accepts any RFC 3339 offset. The storage library's own times are converted
  there once, where an object's timestamp is read.
- Wire types are in `crates/register-core/src/model.rs`.

## Local layout

```
<register root>/
  .register/
    config.json             register id and name, remote location, member id and name, owner or member — no secrets
    pending.json            a config not confirmed yet: a register being created or a member joining again
    device                  this folder's device id, which activity events name
    projects/<id>.json      checked-out version, version being published, scan cache, whether
                            the folder was found missing
    adding/<id>.json        a folder being shared for the first time and the note for its version 1
    backups/<timestamp>/<project folder>/…
                            files the app replaced or removed while they held unpublished content
    staging/<project id>/…  verified content waiting to be moved into a project folder; removed
                            when the operation finishes, by Free up space, or on request
    locks/<project id>      locked while an operation uses the project
  <project folder>/…
```

Credentials live in the OS keychain, keyed by register id.

An operation on a project holds an exclusive lock on `.register/locks/<project id>`, so another
process on the same register folder (the command line next to the app) waits for it. Where the
file system cannot lock files, processes are not kept apart.

A project is in one of these local states: not downloaded, up to date, local changes, newer
version available, or both of the last two. Scan problems count as local changes. Three more
say that the folder cannot be used: *folder unavailable* (a link, see below), *folder missing*
and *folder returned*.

A project's folder is missing when its local record names a folder of which nothing is left in
the register folder under that name (renamed, moved or deleted), while the register's own
`.register` folder is there; without `.register` (a drive not connected) the register itself is
gone and nothing is decided. A missing folder is never read as an empty one: the project list
shows the project as *folder missing*, with no local changes, and lists the others as usual;
sharing, updating and restoring are refused with the folder's name before anything is uploaded
or changed; the activity monitor counts the project as having no unpublished changes, so it
starts no activity and closes one it had open, and keeps watching the old name so the folder is
noticed when it comes back; nothing is deleted. Downloading the project again (see Download)
starts it afresh, in a folder named after the project. Names are compared as the file system
does: on macOS and Windows a folder renamed only in letter case (`Song` to `song`) is still
there; on Linux it is missing, and since project names are compared ignoring case it is not
offered as a new folder either.

A project whose folder is missing can take another folder directly in the register folder as its
folder on this computer: the folder under its new name. Offered are folders that no other
project's record and no add claims and that are not named like another project, ignoring case
(the project's own name in another case is offered, as it can only be a different folder where
names are compared exactly); one holding the project's files comes first, tested against that
project before any other whose folder is missing. Under the project's lock the chosen folder is
compared with the checked-out version like a folder that came back (see Use an existing
folder), reading every file: the saved hashes are for the record's folder and cannot vouch
for another one, even one with the same files, sizes and times. When that shows it as it was,
the record points at it at once, unless an answer given would change it (files to bring back,
conflicts to settle), which using it applies; otherwise the person settles the comparison.
Using a settled comparison applies it, conflicts without a choice keeping both files, and only
to the files it showed (see Use an existing folder). Hashes are kept from the last comparison
only (one for the whole register), for that folder only, and only while it is the same folder:
the comparison holds the folder open and compares its identity, so a folder put in its place
under that name is read afresh. They are kept only by a comparison that returns a result still
to be decided; one that ends in an error, a stop or by taking the folder keeps nothing open.
Every answer is checked and a stop is honoured before the record changes. The record then points at the new name only while
the register's claim lock is held (`.register/locks/claims`, which adds take as well, in this
app and other processes on the register folder). Under it the claim checks again that no
other project's record or add claims the folder, that it is still the folder the comparison
held open, and that it still holds what the comparison read (read again with the comparison's
hashes, so a folder put in its place meanwhile is refused, even with files of the same sizes and
times), and that it was not stopped before or while that read ran. After that read it checks
again that the name still holds the folder held open and that the project's folder is still
missing (one back meanwhile keeps the project at it). The record changes only once that is
saved, and a record
that cannot be written leaves the project missing. Using a compared folder claims it that way
before anything in it changes, marked as come back, so an interruption leaves it to be compared
again, also when the same folder is named again. The command line checks an answer against a
preview that never takes a folder, so a stale answer changes nothing. Nothing in it
is uploaded or deleted. Only the
record's folder changes: versions keep the project's name, so the name others see stays, and the
project list and page show the folder's name where it differs. Everything that works on the
project afterwards uses the record's folder: scans, operations, backups (named after it) and the
activity monitor, which watches it once the record changes. Downloading again, should it go
missing too, makes a folder named after the project. Its old name is free; a folder there is
not the project's, and since it is named like the project it is not offered for adding. A folder
that a record claims is never offered as a new folder, never offered for comparison as another
project's folder of that name, and a download into it is refused.

The first time any operation, the project list, the activity monitor or the listing of folders
to add finds the folder missing (every one of them takes the project's working copy, which
checks), the local record notes it (`gone`), so it holds across restarts. The note is written under the project's lock, which the
command line and the app on the same register share, and atomically; where it cannot be written
(a read-only drive) nothing is noted and the folder is treated as before. A folder that appears
under the name again is the project's folder only when it is as it was: it holds the
checked-out version's files, or exactly the files, with the same content, that the last scan
without problems found before the folder went missing. That scan's files are recorded as a
digest of every path, size and hash (`seen`); the scan cache alone cannot say, since it leaves
out files modified in the seconds before a scan. Operations that change the folder clear the
digest until the next scan. Where the record cannot be written, a scan still succeeds when all it
had to record was a first digest; one that would replace a digest the record holds fails the
scan, and is tried again by the next one, since the old digest would vouch for files the folder
no longer has. Until a scan can record it, the record keeps that older digest: a folder that
goes missing in that time and comes back holding exactly those older files is taken as it was. Whenever the folder is about to be scanned this is decided from file
metadata against the saved hashes alone, without reading any file, since the project list and the activity monitor do it and a project can be gigabytes: when
every file's size and time match a saved hash and the files are as it was, the note is cleared
and the project is back, unshared changes included. Otherwise the folder is *folder returned*:
every scan of it is refused (`FolderReturned`), so sharing, updating, restoring and freeing up
space are refused before anything changes, the project list shows no local changes, and the
activity monitor counts it as having none and reports the change. Nothing it holds is written
to the record, so checking it again cannot make it "as it was". The person compares it with the
checked-out version (see Use an existing folder), which reads every file; when that finds it as
it was (as for a file modified too recently before the folder left to have a saved hash), the
note is cleared and nothing is asked, unless the comparison already carries an answer that would
change the folder, such as bringing back files it lacks: using it then applies the answer. Using it otherwise clears the note in the same save that
records the result. Downloading again and freeing up space also clear it, with the record;
nothing else does, so a stopped comparison or an interrupted use leaves the folder to be compared
again. A folder that is renamed away and replaced while no copy of Register looks is not noticed:
it is the project's folder with local changes, as when files are changed or removed while
Register is closed, and the share preview lists every file it would remove. Register 0.1.0 does
not know the note and takes such a folder as the project's.

A version being published is recorded locally before it is created. The next operation on the
project reads that key back: if the identical record is there it becomes the checked-out
version, otherwise the record is dropped.

## Operations

`B` = the checked-out version's manifest, `L` = the scanned folder, `R` = the latest remote
version.

Scanning a project folder skips operating-system junk, temporary files, `.register/`, partial
downloads and the profile's ignore patterns (globs, case-insensitive; no `/` matches a name at
any depth, a `/` anchors to the project folder, a trailing `/` matches folders only). Tracked
paths are listed whatever the profile's patterns say, and so are the folders on their way, so a
file that is already shared never reads as removed when the folder's profile changes, for
example once a Live Set is added to a project that had none; only the built-in patterns always
apply. Tracked are the checked-out version's paths, the local files the app kept next to a
version's file under a conflict name or in place of a file that version removed (recorded with
the project's local state before anything moves, so an interruption cannot lose them, and
dropped once a version recorded on this computer lists that path), and,
while an operation plans, the paths of the version it brings: an update or restore, a download
claiming a folder, and comparing, sizing or offering an existing folder. A folder for a project
not on this computer is judged with the profile it gets once it holds that version, the same
for offering a comparison and for a download's claim. They match ignoring case, as
the update plan compares paths, so a local name that differs only by case from a tracked one
is listed and reported as a clash instead of being hidden. Links
(symbolic links, and junctions on Windows) are not followed and are reported even where an
ignore rule matches their name. Invalid names, links, unreadable files and files that change
while being read are reported and left out of `L`; names that clash by case are reported and
kept. Hashes are reused
while a file's size and modification time are unchanged, except for files modified in the few
seconds before the scan. Download, update and restore set the modification time of each file
they write to ten seconds before it was written, just before moving it into the project folder,
and keep its hash: the folder is known to match the version without reading the files again, the
app's own writes do not count as changes, and any later change still gives the file a new time.
Deleting a file from a backup never relies on these hashes (invariant 2).

Each file that download, update and restore write is a new file with the system's default
permissions, so it has no executable flag and no extended attributes, and the modification time
is the one above; no empty folders come from the version. Files they do not write keep their properties; one an update removes is moved aside like a
replaced one, and a local copy kept under a conflict name is only renamed. A file an update
replaces loses its own flags and extended attributes in the project folder: the old copy is
moved aside, and removed again once the update finishes only if its content is confirmed stored
in the register, otherwise it stays in Backups. A folder left empty
because an update removed its last file is removed; a person's other empty folders stay, and the
folder of the person who shares is never changed. A change to only a file's flags or dates is not a change: the project
stays up to date and there is nothing to share.

Every read, move, write and deletion below a project folder first checks that neither the
project folder nor a folder between it and the path is a link, and is refused otherwise, naming
the link. Files are read through an opener that also refuses a file that is itself a link, at
the moment it opens it (`O_NOFOLLOW` on Linux and macOS; on Windows the reparse point itself,
and a file that is another kind of reparse point, such as a cloud placeholder, is opened again
the normal way to be read):
scanning hashes, Live Set reads, copies into staging and uploads. Update, download and restore
check every path they will touch once their content is staged and before anything moves, so a
link that is already there leaves the folder as it was; each move checks again right before it
happens, and undoing earlier moves after a refusal leaves a file in the backup or conflict copy
rather than moving it back through a link. Removing a backed-up file keeps it instead when a
folder on its way is a link, and tidying up emptied folders skips them. A project folder that is
itself a link is refused: adding or downloading into one always was, and a link put in a project
folder's place later stops every operation on the project, freeing up space included, until the
folder is back. The project list shows such a project as unavailable, naming the link, and lists
the others as usual. Apart from opening files, the check and the operation are two steps, so a
folder swapped for a link in the microseconds between them is still followed
(`docs/threat-model.md`).

- **Add project**: pick a folder in the register, assign an id, publish v1. Refused when the
  folder is already a project or a project in the register has the same name, ignoring case.
  It takes two steps. The first assigns the id and records the folder and the note in
  `.register/adding/<id>.json`; nothing is stored yet. The record only claims the folder, which
  is then not offered or added again and no download goes into it. It is not a project, for
  anyone: the project list, the activity monitor and every operation on projects read
  `projects/` and the storage, so they do not see it, and the app lists it apart as being added.
  The second step scans the folder, checks the name again, uploads the content and creates v1
  like a publish (recorded as being published first), then removes the record. Adding the
  folder again while its record exists continues that add. Adds take turns, one at a time per
  register in a process: one upload already moves several files at once and fills a home
  connection, so a second would only make the first finish later.

  An add that stops part way (the app closed, the connection lost, a failed request) keeps its
  record, and the app shows it as not finished. Continuing it uploads only content that is not
  stored under `blobs/<id>/` yet, because every upload checks that first; a create whose outcome
  never arrived is settled as for any publish. Until its upload is done, an add can be
  cancelled: the upload stops where it is, the record is removed, and the folder is not
  touched. Once the upload is done it finishes. Content an add uploaded before it was cancelled
  (or abandoned) stays under `blobs/<id>/`: no record refers to it, no app deletes it
  (invariant 1), and adding the folder again gets a new id and uploads everything again. A large
  file cut off in the middle leaves an unfinished multipart upload, which the Google Cloud
  bucket's lifecycle rule aborts after 7 days.

  A cancel waits for the project's lock, which the add holds from its scan until version 1 is
  recorded, so it answers only once the add has stopped or finished; an add already creating
  its version finishes, and the cancel reports the project as shared.

  Folders offered for adding are those directly in the register folder that are not a project's
  folder on this computer, being added, or named like a project, ignoring case. One that holds
  every file a project whose folder is missing last had, by path (content is not read, and a path
  through a link does not count), is marked with that project's name: it is most likely that
  folder renamed or moved, and adding it would share the same files as a second project, so the
  project is offered to use it instead. An add whose folder went missing fails with the folder's name and keeps its
  record, so it can be continued once the folder is back or cancelled.

  Register 0.1.0 does not know `adding/`. Opened on the same computer after a newer copy left an
  add unfinished, it offers the folder as new, and adding it there makes a project under another
  id; the newer copy then refuses to finish its own add because the name is taken, and the
  person cancels it. A download from 0.1.0 into that folder name goes ahead only where the folder
  is empty or holds just that version's files, as for any folder. Nothing on this computer is
  lost either way: 0.1.0 never deletes or replaces files because of `adding/`, and the content
  the unfinished add uploaded stays unreferenced in the storage, like a cancelled one's. Other
  computers never see `adding/`.
- **Download**: fetch the latest version of a project that is not on disk yet, into a folder
  named after it that is missing, empty, or holds only files of that version (as an interrupted
  download leaves it). A project whose folder is missing downloads again the same way: once the
  latest version is read and the folder claimed, its local record is forgotten (so a download
  that stops part way leaves an interrupted download, not the old version with files removed),
  and the new folder is filled. Nothing else changes; a renamed copy stays as it is. A version
  without files moves nothing in, so download, update and restore make its folder; for any other
  version a folder that is gone once the files are in place was renamed or moved meanwhile, and
  stays missing.
- **Use an existing folder**: for a project that is not on this computer, a folder named after
  it that holds other files (someone joining with the copy they already had) is read as the
  shared version plus that person's own changes. Nothing happens to it by itself: the project
  stays *not downloaded*, and its summary says that such a folder is there (`existing_folder`,
  never for a folder another project's record claims; from folder listings only, stopping at the first entry a scan would list or report, links and
  names that cannot be shared included; an empty folder still downloads as before). Comparing it is an Update from a version with no files: `B` is
  empty, `L` the scanned folder and `R` the latest version (or the one a comparison showed).
  Under the update rules below, a path only in `R` is taken (added, never read as removed by the person),
  a path only in `L` stays as an unshared change, the same content on both sides needs nothing,
  and a path both have with different content is a conflict, settled per path with the same
  choices and conflict names. The comparison reads every file once, reports each file's size
  as it goes, can be stopped, and changes nothing; it lists the files that are the same, only
  shared, only here and different, what content is downloaded, and whether any file in the
  folder holds content of that version at all. The folder must not be a link, checked before
  anything in it is listed or counted. It is scanned with the ignore rules of the profile the
  folder gets once it holds the version (detected from the folder and from the version's
  paths); the version's own paths stay listed, as for any scan. A choice for a path that is not
  one of the differing ones is refused, so choices made for another comparison cannot apply.
  Any scan problem blocks it, as it blocks publishing, and its
  problems are shown; so do names that differ only by case from the version's (the plan's
  clash check), on every system. The comparison returns `shown`, a digest of every path, size
  and hash it read. Using the folder runs the comparison again (reusing the hashes it read,
  kept in memory for that same folder) and is refused (`ChangedSinceCompared`), changing
  nothing, unless it finds exactly what `shown` names, whatever ran in between, so the person's
  answers only ever apply to what they saw; the window then asks to compare again. The command
  line's `--use` compares (with the version `--to` names, if any) and uses in one go, binding
  the use to that comparison. Then it
  carries out its plan like an update: content is staged
  first, copied from any local file with the same hash, so nothing the folder holds under any
  name is downloaded; files that make way go to a backup unless their content is stored; and
  the version is recorded as checked out only after every file is in place, with the scan's
  hashes. An interruption before that records no checked-out version: the project stays *not
  downloaded*, with at most the names of the files it was keeping saved in its local record,
  which claims no folder name; comparing again finds the files placed so far as the same,
  keeps those saved names listed, and finishes. Afterwards the person's own files are local changes, shared
  with the normal publish on top of that version.

  A project's own folder that came back differing after it was missing (*folder returned*, see
  Local layout) is compared the same way, but with the version checked out on this computer, not
  the latest, and from the record's folder: nothing about the folder is assumed to descend from
  that version, which a comparison against it as a base would do (every path would read as kept
  local). Paths only in that version are the files the folder lacks. Using the folder then needs
  one answer for all of them, refused without it: they come back from the version (written, as
  above), or they were removed on purpose and stay out (not written; afterwards they read as the
  person's removals). The answer names the files it was given for, the ones the comparison
  showed; if the folder lacks others by the time it is used, nothing changes and it is compared
  again. The command line prints a short code for those files with the comparison and takes it
  back with the answer (`--missing`), and refuses the answer for a folder that did not come back.
  Files kept removed are planned as if they came back and only their writes are left out, so
  names that differ only by case from them block, and conflict copies never take their names. A file at one of the version's paths counts as something in common
  with it, whatever its content: the folder held this project. The project stays at the
  checked-out version; a newer one then shows as
  available as usual. Nothing is uploaded or deleted; files that make way go to a backup unless
  their content is stored.
- **Publish**: only when `B` is the latest version. Build version `n+1` from `L` and check
  that its encoded record stays within the size apps read (32 MiB); if not, stop with "too many
  files for one version" before anything is uploaded. Then upload missing blobs and create the
  record. If someone else shared first, offer Update and let the user publish again. Add project checks
  the same way; restore builds its record and checks it before it changes the folder. The limit
  covers the whole record, so a long note counts too: when the record would fit with a
  one-byte note (the shortest the app accepts), the message asks for a shorter note instead of
  blaming the file count.
- **Update**: bring the folder to `R`, per path:
  - `L == B` → take `R`'s file (or remove it).
  - `R == B` → keep the local file; it stays an unpublished change.
  - `L == R` → nothing to do.
  - all three differ → conflict. Default resolution keeps both: `R`'s file takes the path, the
    local file is renamed `name (conflict, <local member>, <date>).ext`, numbered if that name is
    taken. When only one side still has a file, keeping both keeps that file. The user may instead
    pick one. Project files such as `.als` are opaque binaries; there is no content merge.

  A preview reports these changes from the same plan the update then carries out. The update is
  refused, before anything changes, when it would change a path named in a scan problem or when
  the resulting folder would hold names that differ only by case or a file where a folder is
  needed. Updating to a version in the trash or to the checked-out version changes nothing, and
  updating to an older version is refused (that is a restore). All content is fetched into
  `.register/staging/` first (copied from local files where they have it), then local files are
  moved aside, then the new files are moved into place, and the checked-out version is recorded
  last. If a file cannot be moved aside, for example because another program holds it open, the
  moves before it are undone. An interrupted update is finished by running it again. Files are
  moved with a rename that refuses to replace what is at the destination (Linux, macOS). On
  Windows and on file systems that cannot refuse (FAT, exFAT, some network drives) the
  destination is checked just before the rename, which leaves microseconds in which a file
  another program saves there is replaced.
- **Restore**: make the folder match an old version, then publish that as a new version with
  `restored_from` set. History is never rewritten. Local changes are replaced, so restore is
  refused while the scan reports problems. It works on top of a latest version that cannot be
  read and on a project that is not on this computer. When the latest version already has that
  content, nothing is published. A preview reports what it would replace and whether it would
  publish, from the same plan.
- **Open a copy**: write an old version into a separate folder that is not a project. The
  `versions` module implements it (`open_copy`); neither the `engine` facade, the app nor the
  command line offers it yet.
- **Free up space**: remove a project's local files. Allowed without warning only when there are
  no unpublished changes. The folder is moved into a backup and the files whose content is
  confirmed as stored are deleted from it; unpublished changes and ignored files stay there.
  When the folder is missing there is nothing to move: the project's staged content and local
  record are removed, and it is not downloaded on this computer any more. The app does not offer
  it for a missing folder; the command line does.
- **Delete project**: any member publishes a version with `deleted: true`. The project leaves
  everyone's list and sits in the trash, from where any member can bring it back: that
  publishes the last version before the trash again, with `restored_from` set, once its blobs
  are confirmed to still exist. Local copies are not touched: each member's files stay until
  that member frees up the space.
- **Erase**: a project in the trash is erased for good when its time there has run out, by
  every member's app by itself (soon after opening a register, then every six hours), or at
  once on the owner's request. Erasing is a publish: the app creates the version after the trash
  marker as a record marked `erased` (also `deleted`, no files), create-if-absent. Bringing the
  project back targets the same number, so the existing conflict decides; when the put-back wins
  the erase stops. Once the erased record exists, nothing may follow it (every app reads it as
  "the project does not exist", and every way of publishing reads the latest version first or
  needs it checked out), the project leaves every list, and any app deletes everything else
  under `projects/<id>/` and `blobs/<id>/`, in any order and as often as needed. The erased record
  stays for good: it holds the number, so an app that slept in the middle of bringing the
  project back cannot recreate it. Only the owner deletes it, to undo an erase; apps remember an
  erased record with its storage time and read the number again once that changes, so a project
  put back under that number is not swept. A pass deletes what such an app still uploads or
  publishes below it. A project whose latest version this app cannot read, or that a newer app
  wrote, is left alone. Each member's app forgets an erased project it had on the computer: its
  folder and files stay, and the folder can be shared again as a new project.

  How long a project stays in the trash is a register setting: a number of days from 1 to 365,
  or until erased by hand; 30 days when never set. The owner's app adds a record to `settings/`
  at the next number, create-if-absent, and retries at the next number when another device took
  it, so the later change applies. Apps read the latest record they can read, bring its value
  into range, and skip damaged or newer ones. Moving a project to the trash writes the setting
  then in effect into the trash marker (`trash_retention`; absent means 30 days), and the project
  is erased that long after the storage's timestamp of the marker. A later change of the setting
  therefore never shortens what a project in the trash was given, and every app shows the same
  date. A pass writes an object under `clock/`, takes its storage timestamp as the time and
  deletes it again, so no member's clock decides what has expired.

  A preview reports what erasing a project removes and the space it frees. Usage lists what each
  project stores (its versions and content) and the register's total.
- **Activity**: the app watches the register folder; when a project gains local changes it creates
  an activity event so others see "Alex is working on this since 19:00", and a closing event when
  the changes are published or reverted. While they stay unpublished it repeats the event every
  4 hours. Each register folder has a device id of its own, made up the first time the folder
  opens and kept in `.register/device`, apart from the config, so a person on several computers
  (an owner opening their register on another one) is told apart: events name it, and the latest
  event of each member's device in a project decides. An event without a device, written by an
  app from before devices were told apart, counts only while it is newer than every event of
  that member in that project that names one, so an app that was updated no longer stands behind
  its own older event; apps from before ignore the field and decide by member, so to them one of
  a person's computers can hide the other's activity until they are updated. A device takes as
  its own only events naming it or naming none; events of the same member from another device
  are shown as that person's other computer ("Your other computer is also changing …"). Where
  the file cannot be written, the id is made up again on each start, and the computer's earlier
  events count as another computer's until they expire. Events the storage received more than
  12 hours ago are ignored, so a crashed app stops marking a project as busy. An event states
  how long its author has been working instead of since when, and "since" is computed from the
  storage's timestamp, so members' clocks need not be right. Events name only the project, the
  member and the device. A project whose folder is missing, or came back differing, counts as having no
  unpublished changes; the folder going missing, coming back and being compared are reported to
  the app, so its window shows them. Checking
  a project after a change reads file metadata only; files whose metadata
  changed are hashed once nobody has modified them for 30 seconds, so files being recorded are
  never read, and until then the project counts as changed. Apps poll the bucket every minute,
  less often when the app asks: one poll lists all version keys (one request per 1,000 versions
  in the register) and the activity events whose names (ULIDs) are at most a day and a half old
  (one request), plus one read per activity event it has not seen before. There are no push
  notifications.

## Profiles

The app detects a project's profile from its folder every time it scans: the first profile that
recognises the folder, else the generic profile, which adds nothing. The choice is not stored, so
every member's app makes the same one from the same files. A profile supplies ignore patterns, a
check that runs before publishing and returns warnings (they never block publishing), and a
summary of a version for display.

Ableton Live recognises a folder with an `Ableton Project Info` folder or a `.als` set directly
inside it. It ignores only what Live recreates: analysis files (`*.asd`) and Live's automatic
backups (`Backup/<name> [<timestamp>].als` at any depth). Its check reads every set and warns
about samples others will not get: ones outside the project (with the Live Pack they came from,
if any) and ones that are missing; relative paths are resolved against the nearest folder with
`Ableton Project Info`. Its summary lists each set with the Live version that saved it, because
Live cannot open a set saved by a newer version. Set files come from other machines: reading one
is bounded in size and nesting depth, a reference that makes no sense is skipped, and a sample on
a network share (`\\host\share\…`) is reported as outside the project without being looked for,
since looking would make Windows offer the user's network login to that host.

## Safety invariants

`docs/threat-model.md` says whom these protect against, what they leave open, and how the owner
recovers.

1. Apps never overwrite remote objects, and delete only what belongs to an erased project (see
   Erase) and their own clock objects. Member credentials can delete, and so can also replace
   objects; the credential no longer stops a leaked or misused member key, nor a member's app
   from writing settings only the owner's app offers. Deleted or replaced objects must be
   recoverable for at least 7 days, through soft delete on Google Cloud and older versions on
   Amazon S3. The audit log must show which key created or deleted each object. Google
   Cloud setup enables data-write audit logs, which Google keeps for 30 days.
   The [Amazon setup](#amazon-s3) meets the recovery requirement but currently falls short
   of this audit requirement. It does not record which key wrote or deleted an object.
   An owner undoes a wrong erase within that window by restoring the deleted objects under
   `projects/<id>/` and `blobs/<id>/`, deleting the erased record and putting the project back
   from the trash at once, before any member's next erase pass.
2. The app never destroys local content that is not stored remotely: before replacing or
   removing such a file it moves it to `.register/backups/`. Every file to be replaced or removed
   is moved there first; it is deleted only when its content, read from that same file after the
   move (not taken from the scan cache or from a file whose name differs only by case or accent
   encoding), belongs to a version the operation involves, its blob exists, and it has not
   changed since it was read.
3. Every download is verified against its hash, written to a temporary file and renamed into
   place. It stops once more bytes arrive than the version lists for the file. Content an
   interrupted run left in `.register/staging/` is read and hashed again before it is used, and
   fetched again when it does not match.
4. Paths from manifests are `RelPath`s: relative, no `..`, valid on macOS, Windows and Linux.
   Every problem a scan reports blocks publishing: a name that cannot be a `RelPath`, two paths
   that differ only by case, a link, an unreadable file, a file that changed while being read.
   Update leaves the paths named in those problems untouched and is refused if the newer version
   changes one of them. Nothing below a project folder is read, moved, written or deleted while
   the project folder or a folder on the way is a link. A project folder is a single such name that no file system may take for
   `.register`: in any letter case, with characters HFS+ ignores, or as a Windows short name
   (`REGIST~1`). A folder about to be claimed, and the folder a local project record names, must
   not resolve to `.register` or inside it, whatever name reached it.
5. Credentials never appear in logs, config files, error messages or version records.
   Debug output hides the entire credential, including the Amazon access key ID.

## Access

There is no backend. The owner's app holds an admin credential and creates one limited
credential per member:

| Provider | Member credential | Allows |
| --- | --- | --- |
| Google Cloud Storage | service account key | role `registerMemberFiles` on the bucket: read, list, create, delete |
| Amazon S3 | IAM user access key | the members group's policy on the bucket, also the user's permissions boundary: read, list, create, delete |
| Azure Blob Storage (planned) | SAS token | permissions read, list, create, delete (not write) |

The app sets up Google Cloud and Amazon S3, and the engine invites, lists and removes their
members (see Amazon S3 below). The engine reads and writes S3 and Azure locations in invite codes, and the emulator
suite tests them; nothing creates Azure containers or member credentials yet.

Members need delete because any member's app erases expired trash. With it a key can also
replace an object by deleting and creating it, which apps never do (invariant 1). Only the
owner's app offers the trash setting; a member's key could write one too.

An invite code is the register's location plus that member's credential, encoded as one string
and optionally protected by a passphrase. Whoever holds it has that member's access until the
owner revokes it; revoking deletes the credential at the provider. The app says so wherever it
shows invite codes: the join screen, the invite dialog and the People screen. The invite dialog
starts with the passphrase on, tells the owner to send it a different way than the code, and
warns when it is turned off. The command line writes the code to a file it creates and never
prints it (see below).

The code is `register1-` followed by base32 of the register's id and name, its location, the
member's id and name and the credential, with a checksum against copy mistakes; letter case and
line breaks are ignored. A code that names a kind of storage this version does not know says it
was made by a newer version of Register rather than that it is damaged; the same holds for setup
codes. A passphrase encrypts the content with `age` (scrypt). A code without a
passphrase is not authenticated: anyone can craft one that points at their own bucket, so the app
shows the register's name and where it is stored before joining. A Google key in a code is
accepted only with the fields Google issues and Google's token endpoint, so it cannot redirect
requests or switch authentication off. Custom S3 and Azure endpoints stay allowed for
S3-compatible services; the join screen shows their host. The S3 region and the Azure account,
which otherwise become part of the host name, must be plain names, so the host shown is the host
used. Joining checks that the bucket's `register.json` has the invited register id and refuses a
register this computer has already joined (a `register.json` whose name the app would not accept
as a name, such as one with control characters, is not read as a register at all, by joining or
by any other path, since the name reaches the config, the window and the terminal), then stores the credential in the keychain and writes
`.register/config.json`.

A member whose saved access is gone or refused (the owner removed it, or the keychain lost it)
joins again from the register's folder with a new invite code (`Engine::join_again`), without the
old access. The code must name the config's register id and its location exactly; a crafted code
that reuses a known register id with other storage is refused, so it cannot send the folder's
projects somewhere else. The `register.json` there, read with the new credential, must carry that
id. Only then does the config change, to the new code's member id and name (the role stays
member; an owner's folder is refused and uses a setup code instead). The new config is written
to `pending.json` and `config.json` removed before the keychain entry is replaced, and
`pending.json` becomes `config.json` last, so no app, older ones included, can open the folder
with the new member and the old credential or the other way round. When the keychain refuses,
the old config is put back; when a check fails nothing changes. While `pending.json` is there the
folder does not open (`JoinAgainUnfinished`), and joining again with a code for it finishes.
From then on this computer acts as the new member: versions it shares, and its activity, carry
the new id and name, which match the member the owner's People screen lists. Versions shared
before keep the old name in the history, and the old id's activity events expire as any do.

Author names in versions are self-declared. The provider's audit log is the ground truth for who
wrote or deleted an object, where its data-write log is on.

Owner setup must not require cloud knowledge: the app opens a pre-filled provider page or script
that creates the bucket and admin credential, and the owner pastes one resulting code back.

The setup code is `register-setup1-` followed by base32 of zlib-compressed JSON naming the bucket
and the admin credential; zlib's checksum catches copy mistakes, and case and line breaks are
ignored. Codes for Amazon start with `register-setup2-` (format 1 refuses them), so releases that
read only format 1 say such a code comes from a newer version instead of calling it damaged;
Google's codes stay at format 1. It is a secret like an invite code and gets the same validation. Creating the register
first checks the bucket's settings with the admin credential, then saves the admin credential in
the keychain (the owner's app uses it for everything), writes the config to
`.register/pending.json`, creates `register.json` (create-if-absent) and only then renames
`pending.json` to `config.json`, so apps that do not know `pending.json` find no register until
the storage confirmed it. When the storage holds another register, or answers clearly that it
did not create the record (access refused, invalid location) on a first attempt, the keychain
entry and the pending config are removed again. When the answer is unclear (no answer, a failed
request), the request may have reached the storage, so both stay, and the folder does not open
(`Unfinished`). Creating a register again in that folder with the same storage finishes it: the
same record is created if absent, and a record with the same id counts as created; one with
another id means the storage is in use, and the pending setup is removed. A refused retry keeps
the pending setup too, since an earlier attempt may have created the record where the retry
cannot see it. The register keeps the names of the first attempt. Inviting creates a member credential through the provider-neutral
`provision::Provisioner`; revoking deletes it at the provider.

After the admin credential leaked or was lost, the owner replaces it with a new setup code for
the same register (`Engine::replace_owner_access`, for a register folder whose config names the
owner). Before anything is saved, the code must name the config's location exactly, the
`register.json` there, read with the new credential, must carry the register's id, the new
credential must be able to read the bucket's settings, which a member's cannot, and it must be
able to invite, list and remove members (`Provisioner::check_member_management`). On Google
Cloud the app asks Google which rights the key holds (`testIamPermissions`), which changes
nothing: on the bucket, reading and changing its access policy; on a member account, or on the
project when there is none yet, deleting accounts and creating their keys (the setup leaves the
owner account itself out of these, so asking on it would say no; when the accounts cannot be
listed, these are left unasked); on the project, through its
Resource Manager API, which the setup turns on, creating and listing accounts. An answer without
reading the access policy, creating or listing accounts refuses the code. An answer without one
of the rights the setup grants under a condition (changing the access policy, deleting accounts,
creating keys) does not, since Google's answer may leave such a right out, and neither does a
question that gets no answer (the API is off, the request fails): the old credential may be gone,
so refusing would leave the owner without access. The key is then accepted and the app says that
member management could not be confirmed. On Amazon the app asks IAM's policy simulator, which
changes nothing, whether the key's own user may create a member with the member boundary,
set and read its name tag, issue, list and delete its keys, delete the user, and put it into,
take it out of and list the members group. Register groups the ten actions by resource and
context. Only `CreateUser` carries the permissions boundary. The other member actions share
one request and the group actions share another. Each answer must be complete and allow
every requested action. On throttling, Register retries only that simulation after waits
of 1, 2, 4, 8 and 16 seconds. A refusal by the simulator refuses the code. A key that may
not ask the simulator at all is accepted with member management unconfirmed. Only then is
the keychain entry replaced, in one write; until then, and whenever a check fails, the old entry
stays. Settings the bucket lacks are reported rather than refused, since the old credential may
have changed them. Nothing on the way uses the old credential: opening a register folder never
contacts the storage, and an owner's folder without a usable keychain entry fails to open with
its own error (`OwnerAccessMissing`), so the app can offer the replacement there. The app shows
it in the owner's Settings, from a register in the list that lost the owner's access, and where
the storage refuses an owner's access.

The owner can also open a register they own on a computer that does not have it, as after the
one that had it was lost, from a setup code alone (`Engine::open_as_owner`): the code names the
storage, and the storage holds the register's id and name. Nothing from the other computer is
needed, and nothing is written to the storage. The code is checked as for replacing owner access
(`register.json` must be there, readable with the code's credential and not of a newer format;
the credential must read the bucket's settings and be able to manage members, with the same
answers refused or accepted with the warning), and refused when this computer's keychain already
holds access to a register with that id. That last check stops a crafted code whose storage
copies the id and name of a register this computer has from taking that register's place: the
existing folder, its config and its keychain entry stay as they were. The folder must hold no
register, except a pending owner config for the same storage and register, which an attempt that
stopped part-way left and which doing it again finishes. Finishing it, and finishing a pending
creation, saves the credential only when the keychain holds nothing for that register or exactly
this credential, which the stopped attempt saved; anything else belongs to a folder that took
the register meanwhile, as by joining it, and is refused like a register this computer has. Before anything is written,
`Engine::owned_register` shows the register's name and storage and who the owner can be on this
computer: everyone whose versions the storage holds, with how many and when they last shared,
leaving out the members the provider lists (`Provisioner::members`; a kind of storage that
cannot list them leaves no one out), names the app would not accept as a person's name, and
records that erased a project, which any member's app writes. The scan lists version keys and
times, reads up to eight records at once and updates each author's count, latest name and
sharing time as records arrive. It releases each file list after validation.
The owner chooses one of them, so that versions shared before stay theirs, or someone
new, who gets a new member id. Authors are self-declared, so this choice cannot be proven; it
decides names and activity, never access. On opening, the choice is checked against the same
list read again. The config (role owner, the register's id and name from the storage, the
code's location, the chosen identity) is written as pending, the credential saved in the
keychain, and the pending config confirmed, as when creating a register; while it is pending the
folder does not open (`Unfinished`), and creating or opening the register again in that folder
with the same storage finishes it.

Each kind of storage says how the owner gets fresh owner access (`engine::owner_access_modes`,
`engine::owner_access_steps`): by replacing every earlier owner credential
(`OwnerAccessMode::ReplaceAll`), or by adding one for one more computer
(`OwnerAccessMode::AddOne`). Google Cloud offers replacing only, so opening a register on
another computer ends the owner's access on every other one; the command says so before it
runs. Amazon S3 offers both: each computer gets owner access of its own, and replacing ends it on
every computer. Azure offers neither yet. Nothing in opening as owner assumes one computer
per owner, a credential in the keychain or a location that reads the same on every computer: a
register is recognised by its id.

The owner's computers with owner access come from the provider (`Provisioner::owner_devices`):
each has an id that means something only to its kind of storage, a name and the date it was
added where the storage keeps them, and a mark for this computer. The list is only ever made
from what the provider says; a name is a hint shown next to it, and a kind of storage whose
names a member could write ignores one that belongs to no computer. With the list comes how soon
ending takes effect, so nothing promises more than the storage does. `Provisioner::end_owner_device`
ends one, another computer or this one; ending this one also deletes the access saved here, so
the register then asks for owner access again (`Ended::ThisComputer`). Neither can make owner
access: adding a computer and replacing all stay in the provider's terminal. Naming this
computer after it was added (`Provisioner::name_this_device`) is for kinds that do not take the
name when adding. A kind that cannot do this answers `OwnerDevicesUnsupported`, as Google Cloud
and Azure do for now; one that can once its storage is updated answers `NeedsStorageUpdate`.
Nothing assumes a number of computers. A computer that was ended gets owner access back the
way any computer does; for a register already on it, `Engine::owner_access_setup` takes the
mode too, so where the storage offers `AddOne` the way back leaves the other computers theirs.
The command line has `register devices` and `register end-device ID`; `replace-owner-access
--steps` and `open-as-owner --steps` take `--keep-others` for `AddOne` (replacing all stays the
default and the printed text says which it is), and the three commands that show a terminal
command take `--computer NAME`, which goes to storage that keeps names when adding.

### Google Cloud

The app shows one command and opens the owner's Cloud Shell terminal
(`shell.cloud.google.com`), where they are already signed in. The command carries
`setup/google/setup.sh` base64-encoded, so nothing is downloaded and the script always matches
the app. The script asks for a region, creates a project that holds only Register (with the
Storage, IAM and Resource Manager APIs on), links the
owner's billing account, creates the bucket and the admin service account, and prints the setup
code. With `--replace-owner-key <bucket>` it instead deletes every user-managed key of that
register's admin service account, enables the account if it was disabled, creates one key and
prints a setup code with it; it changes neither the bucket nor the member accounts, and running
it again only replaces the key it made. The app builds that command from the bucket in the
register's config and refuses a name the setup could not have made, so the config file cannot
put shell text into it. Without a bucket, as on a computer that does not have the register, the
script looks for the signed-in account's projects named `register-…` that hold
`register-admin`, shows each with the register's name from its `register.json` (control
characters removed, since a member can write that file), and asks which one when there are
several. Storage whose `register.json` is missing from its listing is named as holding no
register yet and not offered, since a code for it would only be refused; one whose
`register.json` is there but cannot be read is offered with its name shown as unreadable. A
storage that cannot be read never ends the script, and no answer to the question changes
nothing. Since the script chose the storage there, it then shows the register's name and storage,
says that going on ends the owner's access on every other computer, and deletes nothing until
the person types `yes`. The owner does by hand: sign in, accept Google Cloud's terms if they never used it, add a
payment method if the account has none, and paste the command and the code. Storage costs about
$0.02 per GB and month, downloads about $0.12 per GB; `us-central1` is within Google's free
allowance for small registers. The app walks the owner through this one step at a time, with
Google's prices, and asks for the register's name, folder and trash retention last.

Rejected:

- *Open in Cloud Shell with this repository*: Cloud Shell opens repositories Google does not
  list as trusted in a temporary session without the owner's credentials, unless the owner ticks
  "Trust repo". It also needs a public repository.
- *In-app Google sign-in*: storage and project scopes need Google's app verification (unverified
  apps show a warning and are capped at 100 users), and the token can reach everything in the
  owner's Google account.
- *Infrastructure Manager*: needs an existing project with billing and its own service account
  before it can create anything.
- *Pre-filled console pages*: the console has no link that creates service accounts, roles and
  keys; the owner would follow a dozen screens.

Least privilege needs a dedicated project because service accounts can only be created at
project level. In that project the admin service account holds:

- custom role `registerAccounts` on the project: `iam.serviceAccounts.create`, `.list`;
- custom role `registerMemberKeys` on the project, under a condition that leaves out the admin
  account itself: `iam.serviceAccountKeys.create`, `iam.serviceAccounts.delete`;
- custom role `registerBucket` on the bucket only: `storage.buckets.get`, `.getIamPolicy`,
  `storage.objects.create`, `.delete`, `.get`, `.list`, `storage.multipartUploads.create`,
  `.abort`, `.listParts`, `.list`;
- custom role `registerMemberAccess` on the bucket, under a condition that allows a change only
  to who holds `registerMemberFiles`: `storage.buckets.setIamPolicy`.

The first condition names the admin account by its number and by its address, both at the end
of the resource name and inside a longer one (see `setup/google/setup.sh`): Google names the
account by its number there, and the condition allows everything it does not name, so it must
name every form. The script reads the number once the account exists. The second is
`api.getAttribute('iam.googleapis.com/modifiedGrantsByRole', []).hasOnly([member role])`, which
also covers taking a role away.

So the admin key can create accounts, issue keys for them and for the member accounts, delete
them, and give or take the member role on the bucket, to any principal. It cannot make keys for
itself or delete itself, grant any other role or more of its own right, take another role away,
delete the bucket or change its settings. It reaches nothing outside the project.

Both conditions were tested against Google in a throwaway project before the setup script took
them up.

Storage set up with the script of Register 0.2.0 or earlier keeps the broader roles:
`registerMembers` on the project (account creation, deletion, listing and key creation without a
condition) and `setIamPolicy` inside `registerBucket`. Nothing switches it over; setting the
storage up again gives the narrower roles.

Each member is a service account `m-<member id>` with the setup script's custom role
`registerMemberFiles` on the bucket: `storage.objects.get`, `.list`, `.create`, `.delete` and
`storage.multipartUploads.create`, `.abort`, `.listParts`, which the XML API that `object_store`
writes through needs for multipart uploads. The bucket has uniform
bucket-level access, public access prevention, 7 days of soft delete and a lifecycle rule that
aborts multipart uploads left unfinished for 7 days. The project's audit log records data writes
to Cloud Storage, so it names the account behind every file created or deleted.

Soft delete is the net against a wrong erase or a misused member key. 7 days is the least Google
allows. A longer window costs only for deleted bytes, at the storage price: an erased project's
files are billed for the window after erasing, about $0.005 per GB erased at 7 days; 30 days
would make that about $0.02 per GB and give the owner a month to notice. New service accounts and grants take up to a few
minutes to apply; the app retries policy writes and key creation while a new account is not
visible yet.

### Amazon S3

Everything a register has at Amazon is named after its bucket, `register-<suffix>`, so several
registers fit in one account. Under the IAM path `/<bucket>/`:

- each member is a user `m-<member id>` in `/<bucket>/members/`, in the group `<bucket>-members`,
  with the member's name in its tag `register-name` (base64url, at most 100 bytes of the name,
  since tag values allow few characters);
- the managed policy `<bucket>-member-files` is that group's policy and every member's
  permissions boundary: `s3:GetObject`, `PutObject`, `DeleteObject`, `AbortMultipartUpload` and
  `ListMultipartUploadParts` on the bucket's objects, `s3:ListBucket` on the bucket;
- each of the owner's devices is a user in `/<bucket>/owners/` with one access key, in the group
  `<bucket>-owners`, whose policy `<bucket>-owner` allows the member rights, reading the bucket's
  settings, `iam:CreateUser` and `iam:PutUserPermissionsBoundary` in the members path only with
  the member policy as boundary (condition `iam:PermissionsBoundary`), tagging, listing, issuing
  and deleting keys of and deleting the users there, adding to, removing from and listing the
  members group, ending other owner devices (listing and deleting their keys, taking them out of
  the owners group, deleting them), and asking the policy simulator about its own user. No owner
  key can create an owner identity, make a key for one or add anyone to the owners group.
- The bucket's policy refuses, to every user under `/<bucket>/`, any request with temporary
  credentials (`aws:TokenIssueTime` present), and every bucket action except working with files
  and reading the settings, so no register key can turn versioning off, change the lifecycle
  rule or the policy, delete or read older versions or delete the bucket. It also refuses
  requests without TLS.

The bucket blocks public access, enforces bucket ownership (no access rules file by file), keeps
versions, and has a lifecycle rule that removes an older version 7 days after it stopped being
current, removes delete markers left without versions and aborts multipart uploads left
unfinished for 7 days. A setup code for Amazon names the bucket, its region and one owner device's
key, and may name that device; it carries no endpoint, the region must be a plain name and the bucket a name without dots,
and the key must be a long-term one (`AKIA…`).

Inviting creates the user with its boundary and name, adds it to the members group (retrying
while IAM does not see a user created moments ago yet) and issues its key; when that fails, the
user is removed again. Listing reads the members group, so it never sees other users in the
account. Removal deletes the member's keys first, then takes the user out of the group and
deletes it. A retry can finish an interrupted removal. S3 can continue serving reads on an
open connection for more than a minute while the change propagates. The app reaches IAM,
STS and the bucket's settings with requests signed by `object_store`'s
own signer, and keeps only the error code of Amazon's answers, whose messages name the account.

The owner pastes one command into AWS CloudShell (`console.aws.amazon.com/cloudshell`), signed in
to their account. It carries `setup/amazon/setup.sh` base64-encoded, like Google's. The script
stops on an account on Amazon's free plan, which Amazon closes after six months or once its
credits are used up and later deletes; it goes ahead on the paid plan and on an older account
without a plan record, and warns and goes ahead when the plan cannot be read. It asks for a
region, makes the bucket, its settings, the two policies, the two groups, the bucket policy and
one owner computer with its key, and prints a setup code. A run that stops before its code is
printed, including when CloudShell's window closes (it ignores SIGPIPE and turns HUP, INT and
TERM into an exit), tries to remove what it made. While creating a bucket, policy, group or
owner user, the script defers that exit until it has recorded a successful creation. Cleanup
uses only those records, never every identity under the same path. A failed or unanswered
creation is left alone. In Northern Virginia, where S3 can report success for a bucket the
account already owns, the script checks the account's bucket names first and skips any match.
That check and creation are separate requests. It makes the key in
a plain command rather than inside `$(...)`, since the shell holds a trap until a plain command
ends but may run it while reading a command substitution, and the clean-up would then miss a
key made after it looked.
`--add-device [BUCKET]` makes owner access for one more computer; `--replace-owner-access
[BUCKET]` deletes every user in the owners path, with its keys, and makes one new. Without a bucket, both list the account's registers (buckets
`register-…` with an owners group) and ask, and replacing asks to confirm; storage without a
register is named but not offered, as on Google Cloud. Every mode takes
`--name NAME`, the computer's name for the owner's other computers. The app and command line
trim surrounding whitespace and omit a blank name. They reject control characters and names
longer than 100 UTF-8 bytes before encoding the name as base64url. The script accepts only
that exact encoding and stores it unchanged as the user's `register-name` tag, so nothing of
the name reaches the shell. The app builds these commands from the bucket in the register's
config and refuses a name the setup could not have made.

The owner's computers are listed from the owners group, filtered to the owners path, with their
name from the tag and the date the user was made; the one whose user the key in use belongs to
(from `sts:GetCallerIdentity`) is this computer. An owner key ends another computer as removing a
member does: its keys, its place in the owners group, then its user. A computer ending itself
deletes only its own keys, the one in use last, since nothing works after that; the engine then
deletes the access saved on that computer. A user in the owners group without a key is never
listed: it is a computer whose ending or adding stopped part way, or one the terminal is adding
right now. Listing never deletes keys or cleans up the caller. For another user more than
10 minutes old, listing checks again before removing it from the group and deleting it. Both
reads must succeed and show no keys. A missing user does not count as an empty key list.
The check and group removal are separate requests, so a key made after the last check would
prevent user deletion but could still lose group access. Ending takes effect within a minute.
None of this can make owner access. There is no audit trail of file writes: what was deleted can be brought back from the
older versions, but not who deleted it; changes to users, keys and the bucket's settings are in
CloudTrail's event history for 90 days.

All of this was tried against a real account before it was taken up: the owner policy's limits,
including keys and deletion for an owner identity named by user name only, the boundary
condition, every refusal of the bucket policy, temporary credentials, create-if-absent with and
without versions, and how long a new or deleted key takes (seconds).

## Desktop app

The app keeps its own list of register folders in its data folder (only folders, never
credentials) and opens each at start. A folder that has moved or lost its access stays in the list
as unavailable, so it can be found again or removed. A member's register without saved access in
the list, and one whose storage refuses the member's access, offers "Join again with a new invite
code", which joins again into the same folder. Only one copy of the app runs at a time.

An owner register's Settings list the owner's computers where the storage can (otherwise one
sentence says it cannot yet) and end them after a confirmation that says how soon it takes
effect and that a lost or stolen computer calls for replacing all. After this computer ends its
own owner access, its register stays in the list as without the owner's access, which offers
replacing it or removing the register from the list. Where the storage offers both owner access
modes, Replace owner access asks which before it shows the command. The app offers the name the
system gives this computer (its host name, without `.local`) as the name the setup command
gives the storage; the owner can change or clear it.

The window reaches the engine only through the Tauri commands in
`apps/desktop/src-tauri/src/commands/`, each one call of `engine`, and its capability allows
those commands and nothing else. Paths from the window are checked in Rust before use: a new
register's folder must have been picked in the native folder dialog, and the file manager is only
asked to show folders the app hands out: an open register's folder, a project folder directly in
it, and its backup and leftover-download folders. It selects the folder in its parent instead of
opening it, so nothing is ever started and a project folder named like an application is only
shown. A setup code or an invite code to join with passes
through the window once: the app keeps the checked code until the register is created or joined
(also when joining again), so the window can drop it.

Before checking an invitation the app assigns a check id and keeps the code and passphrase in
Rust. The window uses that id to request the preview, join in the folder shown or discard the
check. Join again also binds the check to its listed folder, even when only a pending member
config remains. Back, using another code and a new check discard the previous check. A stale
confirmation asks the person to check again before anything is written. Joins take turns so
their writes cannot overlap. Leaving the screen does not cancel a join already underway, but
its reply cannot navigate the window or change a later preview. Success discards only its own
check. A failure leaves the invitation available for retry only while that check is current.

For creation and replacement the app checks the code in Rust and gives the window an
attempt id. Creation checks the provider against the one chosen before keeping the code.
Replacement binds the code to a listed folder and register id and checks both again before
use. A trial gets an id the same way, without a code. A new check supersedes only the
previous check of that kind. Leaving the form, using another code and success discard only
the matching attempt. Switching providers also drops the command and checked destination.
Late replies cannot restore them, even after switching back. A failed operation can retry
with the same code while its attempt is current.

The native picker keeps only the last folder chosen for each creation, join or owner opening,
with that attempt. Locating a moved register uses a separate choice. Creating, joining,
opening as owner and replacing access take turns writing to folders and saving access.
Leaving a form does not cancel a write already underway. A register added after leaving
appears in the list without taking the window away from the next screen.

When opening a register the owner has elsewhere, the app keeps the setup code together with
what checking it found (the register and who the owner can be). This saves reading the history
a second time. Opening checks everything else again. The app assigns a check id before
the lookup starts. The window uses it to request the preview (name, storage, identities and
warnings), to open only the register shown even for someone new, or to discard it. Back, using
another code, starting a new check and a successful open discard that check's code and result. A late
lookup cannot reinstate it, and discarding or finishing an earlier attempt cannot clear a
newer one. A failed open keeps the result for retry only while that check is still current.
Opening with a stale id asks the owner to check again before anything is written.
Before the owner picks a folder, the desktop can show a preview when the keychain already
holds exactly the access in the code. That preview can only finish an interrupted opening.
After a restart the owner checks the same code and picks the original folder. It must still
have a pending owner config for this location and register id, no confirmed config, and the
same saved access. The engine checks the folder and saved access again after the storage
checks, before writing. A different saved credential still blocks the preview.
The app also refuses such a code for a register in its list,
naming that folder, also one it cannot open for lack of access, which the engine alone cannot
see since that folder's keychain entry is gone. An invite code the owner makes never reaches
the window: the app keeps the
latest one until its dialog closes, puts it on the clipboard or saves it through the native save
dialog (readable only by the user where the system allows: on Linux and macOS the file's mode is
set to owner-only even when the person chose an existing file; on Windows the file keeps the
access rules of its folder, or its own if it existed, and the dialog says to choose a folder only
the person can read and that replacing a file leaves its earlier readers with access). A passphrase is made up by the app,
16 characters from 31 letters and digits that cannot be mistaken for one another (about 79 bits),
and shown once. The clipboard is written from Rust; the window has no clipboard or dialog
permissions of its own. The command line's `invite NAME --file FILE` creates FILE (owner-only
on Unix, and it must not exist yet) before making the member, writes the code there and prints
only the file's path, also with `--json`. A file name that is not UTF-8 is refused first; if the
code cannot be written, the new member is revoked again and the error says so, or names the
member to revoke when that fails too. Only the owner sees the People screen, where members
are invited and their access removed. The trash retention chosen when creating a register is written as its first
setting right after the register exists; if that fails, the default stays and the owner sees it in
the register's settings, where they can change it later.

Comparing an existing folder runs in the background too, with its progress and a stop button on
the project's panel; its result opens a dialog that shows the four groups and asks for the
choices before anything changes. A comparison that finishes while another dialog is open waits
until that one closes, and each starts with no choices made. Files that block a comparison or a
share are listed on the project's panel with its failure. Adding projects, sharing changes, getting the latest version,
restoring, downloading and using a compared folder run in the background: their dialog closes when they start, and the project's row and panel show the
progress, how much is left and, once a transfer has run for 20 seconds, a coarse time left from
the speed of the last minute, leaving out its first 10 seconds, in which content that was already
stored counts as sent at once. Several folders can be added at once with one note; those
whose files need attention are left out. Folders being added are listed apart, from their
records, as sharing, waiting their turn, not finished or failed, with Continue or Try again and
Cancel on their panel. A failure stays on the project's panel with Try again until it is
retried or dismissed; when someone shared first, the panel offers the latest version instead.

Each open register runs one activity monitor; its updates and the progress of transfers reach the
window through Tauri channels. Polling slows to every five minutes while the window is in the
background and runs at once when it returns. Engine errors become a kind and a plain message that
says what to do next.

The app decides from the monitor's reports, in Rust, when to tell the person about others' work:

- When a project just gained local changes (not at its first check after start) while other
  members are working on it, it says who, since when, and that whoever shares second will be
  asked what to keep. It does not say it again while the same members keep working since the
  same time.
- When a poll finds a new latest version of a project on this computer (its number changed since
  the previous poll; the first poll after start only sets the baseline), it reads that version
  record, one request per new version, and tells who shared it and their note. Versions the
  person shared and moves to the trash are left out.

The window shows each notice until it is dismissed, followed or no longer true. While the window
is in the background the system's notifications show it too, through the notification plugin
called from Rust (the window has no notification permission). New versions that arrive within
three seconds, from any register, share one notification. Clicking one brings the window to its
project where the system reports clicks. The person can turn system notifications off; the choice
is kept in `preferences.json` in the app's data folder (the keychain folder in a trial), so it
holds for this computer only. When the system refuses notifications the window still shows
everything.

Release builds that were given an update address and the update key's public half (see
`docs/releasing.md`) look for a newer version when the app starts and every 12 hours, through
Tauri's updater, which Rust calls; the window has no updater permissions of its own. A newer
version is announced in the window and installed only when the person agrees, after its signature
has been checked against that key and found to name the announced version; the app then
restarts. Other builds never look and say so in the settings. The version number lives only in
the workspace `Cargo.toml`.

`--local-storage` and `--local-keychain` start a trial: a folder stands in for the bucket, real
setup and invite codes are refused, the window says so, and the list of registers is kept in the
keychain folder, so each simulated computer has its own. Creating a register or replacing the owner's access
needs no setup code, and removing a member's access only takes them off the list. Deleting the
register's file from the keychain folder simulates a lost owner key.

## Code layout

```
crates/register-core   engine: model, remote store, scanning, versions, working copy, access,
                       erasing and settings (`maintenance`), the config of registers in a
                       synced folder (`synced`); its `engine` module is the
                       facade every application uses
crates/register-cli    `register` command line, a thin wrapper over the facade
apps/desktop           Tauri 2 + React + TypeScript app for macOS and Windows
setup/google           Cloud Shell script that creates the owner's bucket and admin credential
setup/amazon           CloudShell script that creates the owner's bucket and owner computers' keys
```

Applications open, create and join register folders through `engine::Engine` and work with
projects through `engine::Register`, which also starts the activity monitor (it also runs the
erase passes); they never choose
ignore rules, take locks or combine the other modules. The keychain and the storage provider are passed in as trait objects, so tests and
the `--local-storage` mode of the command line and the app, which stands a local folder in for
the bucket (`engine::local`), swap them out. The `two_members` test runs two members through the facade against a local folder.

The command line reads setup and invite codes from standard input and prompts only at a
terminal. Only `invite`, `join` and `join-again` read `REGISTER_PASSPHRASE`. Commands keep
engine errors typed until the command line renders them as text or JSON. The two-person
CLI test supplies input separately for each command in the same process and checks for
exactly one JSON result on success. A result of `null` counts. This check is local to the test
so `watch` can stream updates and `members` can print nothing in text mode when the list is empty.

The engine talks to buckets through the `object_store` crate, so tests run against its in-memory
and local-filesystem backends without network access.
The `emulators` integration test runs the same store against fake-gcs-server, MinIO and Azurite.
CI starts them on Linux for pull requests targeting `main` and, while the repository is public,
for pushes to `development` and `main`. Every pull request and every push to those branches runs
the core and UI unit tests and offline CLI tests on Ubuntu. A plain `cargo test` skips the
emulator suite.
On pushes to the default branch, the unit test workflow measures core and UI line coverage
separately, including the offline owner access and two-member tests. Only the job that publishes
the two [coverage summaries](../CONTRIBUTING.md#line-coverage) to the `coverage` branch has
write access in that workflow.
The full checks on Linux, macOS and Windows count passing offline setup tests for Amazon,
Google and releases and fail if any group has none. The scripts run in temporary folders
against stand-ins. Windows uses Git Bash and omits only the Amazon terminal hangup tests,
which send SIGHUP during bucket, user and key creation.
The [Cloud storage workflow](cloud-tests.md) runs the shared storage contract and member
provisioning on dedicated Google Cloud and Amazon buckets. It runs on pushes to `main` and
by hand. The workflow skips unconfigured providers. A release checks the latest run for the
tagged commit on `main` without starting another run. It requires a successful run and a
successful test step for each configured provider, skipping the check if neither is configured.
Each provider calls the same test workflow with only its own setup secret. Only the prebuilt
CLI test gets the setup code in its environment. Once selected, the test fails if the
code is missing or invalid for that provider. It runs two people through the command parser
and commands, each with a separate temporary folder and in-memory keychain. The provider
handles the real requests. The test matches errors by kind when checking a stale share
and waiting for access and membership changes. Each wait has a deadline and reports only
the operation and a safe result category on failure. Local checks run once.
Tests use one member per run and keep their files under `register-ci/`, including the member ID
recorded before provisioning. Runs for a provider take turns and clean up before and after each
run. A plain `cargo test` runs the CLI scenario against local storage and skips the live tests.

## Planned: registers in a synced folder

**This section describes a plan. No version offers it, and nothing can create such a register
yet.** It covers registers whose storage is a folder that Dropbox, Google Drive or iCloud Drive
keeps in step between computers. Everything above describes buckets and stays as it is.

Built so far: the engine recognises the `config.json` of such a register before it asks the
keychain, connects a storage or sets up erasing, and refuses every operation on it. It does not
read the shared folder yet.

The plan weakens safety invariant 1 for this kind of register only (see
[Safety invariants for synced folders](#safety-invariants-for-synced-folders)). The owner accepted
that on 2026-12-22. Points marked *proposal* are open to change in review; the rest is decided.

### Two kinds of register

| | Bucket | Synced folder |
| --- | --- | --- |
| Storage | A bucket at Google Cloud or Amazon | A folder the service shares between people |
| Who has access | Whoever holds a key the owner made | Whoever the folder is shared with, in the service |
| Account | Only the owner needs one | Everyone needs one at the service |
| Uploads | Register | The service |
| Two people sharing at once | Refused by the storage for the second | Both are kept and compared afterwards |
| Deleted files | Recoverable for at least 7 days | Whatever the service offers |

Nothing in this mode uses a credential, an invite code, a setup code or the keychain. There is no
owner or member role: everyone who can write to the folder can do the same things. A bucket
register is not converted into a synced one or the other way round; a project folder can be added
to another register by hand, where it starts at version 1. Bucket registers, the trial mode and
their formats do not change.

Two folders on each computer belong to such a register:

- the **shared folder**, inside the service's folder, which holds the versions;
- the **working folder**, outside every synced folder, which holds `.register/` and the projects
  as ordinary files, as for a bucket.

One design serves all three services. What differs between them is behind one interface (see
[What a service provides](#what-a-service-provides)); history and safety decisions stay in the
engine.

### What replaces create-if-absent

A sync service cannot refuse a second file of the same name: it keeps both under changed names,
or lets one win. So no two computers ever write to the same name. Three rules follow, and every
later addition to the shared folder has to keep them:

1. **Every file has one writer.** Its path holds an id that the writing computer made up for it.
2. **Every folder has one maker, and is made with its first file** (*proposal*). A computer never
   makes a folder that another one might be making too: Google Drive allows two folders of one name
   side by side, and the files of one of them would then be somewhere nobody looks. The register's
   folder is made by whoever creates the register, a project's by the computer that adds the
   project, and a publication's and a device's by the computer they are named after. No empty
   folder has a meaning, so nothing depends on a service syncing one. A folder that is gone is not
   made again.
3. **Nothing is changed after it is written.** Register never overwrites, moves or deletes a file
   in the shared folder. The single exception is a create or a write that fails: the same call
   removes again what it had just made.

### Shared folder

*Proposal*, all names and fields; the rules they follow are decided.

```
<shared folder>/
  register-<register id>/               everything that belongs to the register, and nothing else
    register.json                       the register record, written once, by whoever creates it
    <project id>/<publication id>/
      <hash>                            content this publication adds, named by its BLAKE3 hash
      version.json                      the publication's record, written last
    device-<device id>/
      <project id>-<sequence>-<event id>.json
                                        an activity event
    ~<random id>.tmp                    a file being written, always next to its final name
```

- **The register's folder carries its id**, because two people can create a register in the same
  shared folder before it has synced. Both then keep a complete register of their own: neither
  replaces the other, and no file of one is ever inside the other. The person keeps one by removing
  the other's folder in the file manager; nothing in the kept one refers to it. Whoever had already
  used the removed one still has the files in their working folder and adds them to the kept one.
- Ids are ULIDs in upper case, hashes 64 lower-case hex digits, a sequence 8 digits. No name needs
  a character, a letter case or an ending that a service or system treats specially, and no two
  names differ only by case.
- **Only the exact spelling counts.** An entry that is not spelled exactly so is not read as part
  of the register. Some are reported as possible copies, with name and place, and neither moved nor
  deleted. Ignoring case, these are names that continue differently after `register-<id>` in the
  shared folder, after `register` in the register's folder, after an id or `device-<id>` there and
  in a project's folder, and after `version` or a hash in a publication's folder. Examples are
  `register-… (1)`, `register (conflicted copy).json` and `version (1).json`. Anything else people
  put there is ignored. A service's own placeholder for an exact name is that file, not here yet.
- Nothing below the shared folder is followed or read through a link, on every component of the
  path, as for a project folder.
- A temporary file is renamed to its final name once it is complete and flushed. The rename
  refuses to replace, as for project files; since the final name belongs to this computer alone,
  the systems that can only check beforehand lose nothing by it. A temporary file that a crash
  left is ignored by every app and stays.
- Records are at most 32 MiB, checked before writing and while reading, as for buckets.

**The register record** holds nothing else:

```json
{"format": 2, "kind": "synced_folder", "id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN", "name": "Studio"}
```

It is valid when it parses, has this format and kind, a name the app accepts, and the id its folder
is named after. The record does not name the service, so that moving the folder to another service
later does not contradict it.

**Format numbers** are shared by both kinds and never reused: 1 is buckets, 2 is synced folders,
and the next change to either takes the next free number. Each app lists the numbers it reads for
each kind. A new field that an older app may ignore safely needs no new number; one that changes
the meaning of the others does.

**A publication record**, `version.json`, is what the publishing and comparing work writes:

```json
{
  "format": 2,
  "kind": "synced_folder",
  "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
  "project": "01JEMQ6A0M3V9C5R8E2K7H4XTD",
  "id": "01JEMQ7F2Q6B1N8W3Z5S9A0YCG",
  "parents": [{"id": "01JEMQ6B…", "digest": "<64 hex digits>"}],
  "number": 6,
  "name": "My Song Project",
  "author": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
  "created_at": "2026-12-09T19:05:00Z",
  "message": "new bass line",
  "files": [
    {"path": "My Song.als", "size": 3, "hash": "<64 hex digits>"},
    {"path": "Samples/kick.wav", "size": 9, "hash": "<64 hex digits>", "source": "01JEMQ6B…"}
  ]
}
```

- `id` is the publication's identity, made up for each attempt and never used for another one.
  Everything that means one particular version (the local base, previews, notices, restoring)
  carries the id and the digest. `number` is for showing only: one more than the highest number
  among the parents, 1 without parents. Two versions can both be 5.
- The **digest** of a publication is the BLAKE3 hash of its record's bytes exactly as stored. A
  parent is named with its digest, so changing a record breaks the link from every version after
  it.
- `parents` has no entry for a project's first version, one for an ordinary version and two,
  different and ordered by id, for one that settles two competing versions. More than two is
  refused; three competing versions are settled in pairs. A project with two versions without
  parents is damaged.
- `files` is the complete list, sorted by path, with the path rules of bucket versions. `source`
  names the publication that holds the content; absent means this one. A source must be an ancestor
  that added that content itself, so no reference leads on to a further one. Content is only reused
  from an ancestor whose copy was read and verified on this computer; otherwise it is added again.
  Two people adding the same file at once write it to two places.
- `deleted: true` with no files moves the project to the trash; `restored_from: {id, digest}` marks
  a version that brings back an earlier one, from the trash or by restoring. Both are ordinary
  publications with parents, so moving to the trash competes with a live version like any other
  change. There is no `trash_retention` and no `erased`.
- A record is checked against its place (register, project and id must match its folders) and by
  the rules above before anything is shown or used.

**Activity events** hold `format`, `kind`, `register`, `project`, `device`, `sequence`, `member`
and the `state` fields of bucket events. The sequence counts up on each device and never repeats;
the event id keeps names unique even if a counter was lost. A device that lost its counter takes a
new device id. The newest event of each device in a project is found from the names alone.

### Local files

`.register/` keeps its place and layout. `device`, `backups/`, `staging/` and `locks/` are as for
buckets. *Proposal* for what differs:

```json
{
  "format": 2,
  "kind": "synced_folder",
  "register": "01JEMQ5Z1V8QK3D2W6X9Y4T7BN",
  "name": "Studio",
  "service": "dropbox",
  "shared_folder": "/Users/alex/Dropbox/Studio",
  "working_folder": "/Users/alex/Music/Studio",
  "member": {"id": "01JEMQ5Z1V8QK3D2W6X9Y4T7BP", "name": "Alex"},
  "computer": "<64 hex digits>",
  "location": {"provider": "gcs", "bucket": ""}
}
```

- This is `config.json`, and `pending.json` while a create is not confirmed. `service` is
  `dropbox`, `google_drive` or `icloud_drive`. Both paths are absolute and exactly as the system
  resolves them, with links and other spellings gone (on Windows with the `\\?\` prefix the system
  answers with). A path that is not valid Unicode is refused when choosing it.
- `location` is there for released versions only and never read by this one. They parse the whole
  file before they look at `format`. Without it they call the settings damaged and advise joining
  again with an invite code; with it they say that the register needs a newer version of Register.
  It names no storage that can exist.
- `member` is who the person is in this register: someone already in its history, or someone new
  with a new id (see [Creating and opening](#creating-and-opening)). Names are self-declared, as
  everywhere.
- `computer` is a digest of the register's id and the id the system gives this computer, so that
  the latter is not written down. It is left out where the system has none to give.
- `projects/<id>.json` and `adding/<id>.json` keep their names. In a synced register,
  `checked_out` and `publishing` hold a publication record with its digest instead of a bucket
  version.
- `known/<project id>.json` holds `{format, publications: {<id>: <digest>}}`: every publication
  this computer has read. It is how a version that later goes missing or changes is noticed.
- `activity.json` holds `{format, next, last, seen}`: this device's next sequence, the id of the
  last event it wrote, and for each other device and project the last sequence seen with the time
  this computer first saw it.

Paths on this computer, which can contain an account's email address, never go into the shared
folder, and no other computer needs them.

**Released versions fail closed.** Register 0.1.0 and 0.3.2, given this `config.json` or
`pending.json`, refuse to open the folder as made by a newer version (tried with both). The
register record, too, parses there and is refused for its format wherever it is read as one. An
older version does not look inside `register-<id>/`, though: started as a trial with the shared
folder as its `--local-storage`, it would find no register and could put one of its own next to
that folder. That changes nothing in this one. Register reports it like a second register.

### Creating and opening

Both take a service, a shared folder, a working folder and who the person is; creating also takes
the register's name. Both folders must exist already. Every check runs before the first write, and
a failure leaves both folders exactly as they were.

**The two folders:**

- A chosen folder that is itself a link (a symbolic link, or a junction on Windows) or is not a
  folder (such as a Finder alias or a `.lnk` shortcut) is refused. The refusal names the folder a
  link leads to, so that the person can choose that. This matters on Google Drive, which shows a
  folder someone shared as a link. Links further up, such as `~/Dropbox` on a Mac, are resolved,
  and the resolved path is what is shown, checked and saved.
- They must not be the same folder, nor one inside the other. That is decided from the resolved
  paths and from the identity of the folders and each folder above them, so that another name for
  the same place does not get past it.
- The shared folder must lie inside a folder the chosen service syncs, and not be that folder
  itself (*proposal*): the service cannot share its top folder.
- The working folder must not lie inside, or contain, a folder that any known service syncs,
  whichever service the register uses. Otherwise private state would be sent to other computers.
  See [Places that are synced unnoticed](#places-that-are-synced-unnoticed).
- Neither may lie inside another register's shared or working folder (*proposal*).
- The shared folder's path must fit the [path budget](#path-budget).
- The working folder must hold no register. It may hold project folders, which are then compared as
  for a bucket.

**Creating** needs an empty shared folder: nothing in it but files the system or service puts there
by itself (`.DS_Store`, `.localized`, `Icon\r`, `desktop.ini`, `Thumbs.db`, `.dropbox`,
`.dropbox.attr`; *proposal*). It writes `pending.json`, makes the register's folder, writes the
register record in it, lists the shared folder once more to see that this register is the only one,
and renames `pending.json` to `config.json`. When a step fails, what this call made is removed again
in reverse: the record only while it holds what was written, the folder only while it is empty. When
that is not possible, as when the drive went away, or when the app stops half way, `pending.json`
stays and the folder does not open. Creating again with the same two folders finishes it, and
accepts in the shared folder only what that creation makes.

**Opening for the first time** needs exactly one register in the shared folder, with a valid record
and no possible copy of its folder or record. It never writes to the shared folder, and on this
computer only `config.json`. The answers it tells apart:

| Found | Answer |
| --- | --- |
| Nothing | No register here, or it has not arrived yet |
| A register's folder whose record is missing, empty, cut off or not downloaded | It has not arrived yet; try again later |
| Folders of two registers, or one next to a `register.json` of an older version | Two registers in one folder; the person decides which to keep |
| A possible copy of the folder or the record | Named; the person removes the copy |
| A record of a higher format | Made by a newer version |

**Who the person is** (*proposal*). Before opening, the app shows the register's name and the people
in the part of its history that has arrived, each with how many versions they shared and the name
and time of the latest, as when an owner opens their register on another computer. The person
chooses themselves, so that earlier versions stay theirs and activity says "your other computer", or
someone new. The list says that more may still arrive, and can be read again. The choice must be in
the list when it is read again on opening. It decides names and activity only: authors are
self-declared, and choosing one gives nobody any right. Until versions can be published there is
no history, so everyone is new.

**Opening it again**, each time the app starts, repeats the checks of the two folders against the
saved paths and reads the record in the folder of the saved id. It never creates anything in either
folder:

- The shared folder is missing: the register is unavailable, as when the service is not running.
- The shared folder is there, but the register's folder or its record is missing, not valid or of
  another id: refused. A folder that vanished or was replaced is never taken for a new, empty
  register.
- Everything is as saved, and there is also another register, or a possible copy of the folder or
  the record: the register opens and works, with a warning that names them. Once this computer
  knows which register is its own, a stray file or somebody else's mistake cannot lock anyone out.
- The working folder is not where the config says, or the computer is not the one it names: refused
  until the person confirms both folders.

**Confirming the folders** (*proposal*) is for a working folder that was moved, or that a restored
backup or a new computer's migration copied. It repeats the checks of first opening except that
the working folder holds this register's config, and requires the saved register id. It then saves
the paths and the computer, **makes a new device id**, and gives up what was under way: a
publication whose record is not complete in the shared folder is dropped from the local state, and
an unfinished add starts over as a new project. Files in the working folder and Backups stay. So
of two computers that hold the same copy, the one that was asked to confirm goes on under an
identity of its own. That dialog comes with the window.

A copy that brings the computer's own id along, as a system image on different hardware can on
Windows, is not noticed by that. A second sign catches it: a device's folder has one writer, so an
event there with a sequence this computer has not written yet, or its last sequence under another
event id, means that somebody else uses the same device id. This computer then takes a new one and
gives up what was under way in the same way, without asking. Until that is noticed, both can at
worst finish the same publication. They have the same complete record from the local state and take
content only if it matches it, so both write identical files under the same names. A service may
keep one of them, or of their folders, as a possible copy, which brings the warning above.

### Places that are synced unnoticed

A path does not always show that a folder is synced. The working folder is therefore checked against
everything the known services sync, not only their main folder:

| Place | Where | Status |
| --- | --- | --- |
| iCloud Drive's Desktop & Documents setting | It moves both folders into iCloud Drive; they are still reached as `~/Desktop` and `~/Documents` | Extract for the move, [Desktop and Documents](https://support.apple.com/en-us/109344); how a program can tell is unverified |
| OneDrive's folder backup | Desktop, Documents and Pictures are redirected into the OneDrive folder | Unverified, forum answers |
| Other folders added to Google Drive | Kept in place and mirrored | Read, [streaming and mirroring](https://support.google.com/drive/answer/13401938); how a program can tell is unverified |
| Dropbox Backup | Kept in place and copied to Dropbox, not to other computers | Extract, [Dropbox Backup](https://help.dropbox.com/organize/dropbox-backup-faq) |

OneDrive is a known service for this check only: no register can be kept there. Copying to a service
without passing it on to other computers, as Dropbox Backup does, is a backup and is allowed.

When it cannot be determined whether a system or service syncs Desktop, Documents or Pictures, the
working folder must not lie in one of them, nor contain one (*proposal*). The person is told that
Register cannot tell whether this folder is synced to other computers, that its private files must
not be, and to choose a folder elsewhere, such as in their Music folder or directly in their home
folder. A sync program Register does not know cannot be noticed; the screen that shows both folders
says so.

### Publishing

A version can be saved when the one on this computer is the project's only known tip (see
[Competing versions](#competing-versions)) and no damage or gap in its history could hide another.
Otherwise the person gets the newer version or compares the competing ones first, as for a bucket.
Under the project's lock:

1. Write the complete publication record, with its id, as `publishing` in the project's local state.
2. Make the publication's folder; it must not exist.
3. Write the content that is not reused, each file through a temporary file, hashing it on the way.
4. Write `version.json` the same way, last.
5. Record the version as checked out.

After an interruption the local state says which publication was under way. If its `version.json`
is there with the recorded digest, it counts as saved, once. If not, it continues under the same id:
content already there under its final name is read and hashed; anything else is written.
If the content there is wrong, or a file changed in the working folder meanwhile, that publication
is given up and the next one gets a new id.
Files of a publication that was given up stay, unused: without a record they are nothing to other
computers.

This says that the version is **saved on this computer**. Whether it reached the service, and
whether another computer has it, are separate facts that Register states only when the service
gives evidence for them. Until then it says that the service is still to send it, also after a
restart.

### Arriving

Files arrive in any order. For every publication the app keeps apart:

| State | Meaning | Shown as |
| --- | --- | --- |
| Arriving | Its folder is there, its record is not there or not complete | Not announced |
| Gap in history | The record is valid, a parent is not here | Waiting for an earlier version |
| Waiting for files | The record and all its ancestors are valid; content is missing, too short or only online | Waiting, with how much is missing |
| Verified | Every file it lists was read completely from its own source and matches size and hash | Ready |
| Damaged | A record breaks a rule or its known digest; content of the full size has another hash | Damaged, naming what |

A record that does not parse cannot be told from one that is still arriving, so it counts as
arriving, and is named as possibly damaged once nothing has changed for an hour (*proposal*).
Listing a project never opens content files. Content is fetched when the person asks, with the
size known beforehand, and can be cancelled and tried again.

Content counts as received only for the publication that supplies it: the same bytes in the
working folder, in staging or in another publication do not make a missing source available. They
may still be used to fill the working folder.

Updating then follows the rules for buckets: everything is staged and verified first, then files
are moved. Displaced files always stay in Backups.

### When something never comes back

Files can be gone for good, for example when a person leaves and their account goes with them.

- **Only content is gone; every record is there.** The history is complete, so nothing is hidden and
  the project is not blocked. Whoever has the latest version on their computer can go on saving:
  content whose source cannot be verified is added again. Older versions stay listed as lacking
  files.
- **A record is gone or changed, or nobody can get the latest version any more.** Saving in that
  project is blocked, since a competing version could be hidden. The way out is to **continue as a
  new project** (*proposal*): the project's local record is removed, and the same folder is added
  with a new id, starting at version 1 with the files as they are now. Nothing in the working folder
  or in Backups is moved, changed or deleted by it. The dialog says that the old history does not
  carry over, and that one person should do it.
- Everybody else compares their folder with the new project, as someone who joins with a copy they
  already had, and chooses for each file that differs.
- The old project stays in the list, marked as incomplete. Its versions that are verified can still
  be opened as a copy. If the missing files do come back, it works again; the new project remains a
  project of its own.

### Competing versions

A **tip** is a version that no other known version names as a parent. One tip is the ordinary case.
Several are competing versions; neither the clock, the number nor the order of arrival chooses
between them, and every computer with the same records finds the same tips.

People compare two tips at a time with the rules and choices of Update. The base is the last
version both descend from; where histories crossed and there is more than one, every path that
differs needs an explicit choice. The answers belong to the two tips and to all the tips that were
shown, and are refused if another has arrived. The result is a publication with both tips as
parents. It changes no local file: bringing it into the working folder is a separate update.

A tip in the trash competes with a live one like any other, and the person chooses which holds.
Two projects of the same name are two projects.

### Trash, time and activity

- **Trash:** projects stay there until someone puts them back. Register writes no retention
  setting, probes no clock, expires nothing, erases nothing and sweeps nothing. This is
  independent of the service's own trash.
- **Time:** there is no storage clock. Times shown are the author's, and decide nothing.
- **Refreshing:** the shared folder is watched separately from the working folder, and read in full
  when the register opens, after sleep, when the watcher lost events, and every minute in the
  foreground or five in the background.
- **Activity:** an app writes an event when work starts, every 4 hours while it goes on, and when it
  ends. It states how long the work has lasted, measured by the sender. The receiver shows it for
  12 hours after first seeing it, and remembers its sequence after that, so that it does not come
  back. Events found on the first opening are not shown. Activity is a hint and never stops anyone.
  People should expect delays of minutes, or longer while a computer sleeps.
- **People:** the app shows authors and who was active. It does not show who has access; that is in
  the service, as are sharing, removing someone and leaving.

### Disk space

A project takes its space twice on a computer, in the working folder and in the shared folder, and
displaced files stay in Backups on top. The service's online-only setting for the shared folder is
the way to reduce that. **Free up space** is not available, nor is removing backups from within the
app (*proposal*): neither a readable file in the shared folder nor a quiet folder proves that the
service has the content, so either could remove the only copy.

### Which operations exist

The kind of a register is one Rust type, read from `config.json` before the keychain is asked, a
storage is connected or the background erase pass is set up. Each operation says which kinds it
supports, and the engine refuses the others itself, so that a call from the window's bridge or the
command line gets the same answer. The window asks for the list of available operations.

| Operation | Bucket | Synced folder |
| --- | --- | --- |
| Create, open | with a setup code | with two folders |
| Join, join again, invite, list and remove members | yes | never |
| Owner access and the owner's computers | yes | never |
| Projects, history, adding, sharing, update, restore, download, compare a folder | yes | with the publishing and comparing work |
| Trash and put back | yes | with the comparing work |
| Activity | yes | with the activity work |
| Storage used | yes | with the publishing work |
| Trash retention, erase, automatic expiry | yes | not in the first release |
| Free up space | yes | not in the first release |
| Remove a backup | yes | not in the first release (*proposal*) |

Until all of it works on the services, no window, help text or guide offers this kind of register.

### What a service provides

Each service implements one interface; tests use a stand-in that works on temporary folders.

| Operation | Answers |
| --- | --- |
| Find roots | Every folder this service syncs on this computer, including system folders and folders added to it, or that it cannot tell |
| Look at a file | Here, only online, or unknown, without downloading it |
| Get content | The file's content, downloading it if needed; can be cancelled; fails cleanly offline |
| Recognise trouble | Possible copies, view-only access, a stopped or full service, as far as it shows on disk |
| Limits | The longest path, and how it is counted |
| Delivery (*proposal*) | Reached the service, not yet, or unknown; unknown unless the service states it |

An interface that cannot tell answers *unknown*, and the engine treats that as the worse case. A
service on a system where its root cannot be found reliably is not offered there. Linux has no
client from Google or Apple; there the engine is tested with the stand-in only, and no service is
offered (*proposal*).

### Path budget

Every name below the shared folder has a fixed longest length, so each computer can decide alone
whether everything will fit:

```
register-<26>/<26>/<26>/<64>                    154 characters, the longest
register-<26>/device-<26>/<26>-<8>-<26>.json    137
```

Together with the separator before it, 155 characters. Keeping each register in a folder of its own
costs 36 of them; leaving out a level above the projects won 9 back. A later kind of file must not
be longer without a new format number. Lengths are counted in UTF-16 units, since Windows counts so
and Dropbox counts some characters double, and without the `\\?\` prefix. The macOS limit is in
bytes and applies to Dropbox there as well.

| | Longest whole path | Longest shared folder path |
| --- | --- | --- |
| Dropbox | 259 | 104 |
| Google Drive, Windows | 259 | 104 |
| iCloud Drive, Windows | 250 | 95 |
| Google Drive and iCloud Drive, macOS | 1023 bytes | 868 bytes |

For comparison, `C:\Users\alexandra.schmidt\iCloudDrive\Music\Register\Studio` has 60 characters.

A shared folder that is exactly at the limit is accepted, one character more is refused before
anything is written, with the number of characters to save. People's paths differ, so a folder that
fits on one computer can be too long on another; there it is refused on opening.

### What is known about the services

**Read**: the vendor's page was opened for this design. **Extract**: seen only in a search engine's
extract of the vendor's page, which could not be opened; to be read before that service is built.
**Unverified**: general knowledge or forum posts, or no source found. None of it was tried with a
real account.

| Service | Fact | Status |
| --- | --- | --- |
| Dropbox | Whole paths must stay under 260 characters; some characters count as two | Extract, [file names](https://help.dropbox.com/organize/file-names) |
| Dropbox | Its folder is recorded in `info.json` (`%APPDATA%\Dropbox` or `%LOCALAPPDATA%\Dropbox`, `~/.dropbox`) | Extract, [locating the folder](https://help.dropbox.com/installs/locate-dropbox-folder) |
| Dropbox | On newer macOS versions the folder is under `~/Library/CloudStorage` | Extract, [macOS changes](https://help.dropbox.com/installs/macos-support-for-expected-changes) |
| Dropbox | Simultaneous changes to one file leave a second file with the person's name, "conflicted copy" and the date | Extract, [conflicted copies](https://help.dropbox.com/organize/conflicted-copy) |
| Dropbox | Changes by someone with view-only access end up in a "(view only conflicts)" folder | Extract, [view-only conflicts](https://help.dropbox.com/share/view-only-conflict) |
| Dropbox | Links are synced as links and not followed | Extract, [links](https://help.dropbox.com/sync/symlinks) |
| Dropbox | `desktop.ini`, `Thumbs.db`, `.DS_Store`, `Icon\r`, `.dropbox`, `.dropbox.attr` and names starting `~$` or `.~` are not synced | Extract, [files not syncing](https://help.dropbox.com/sync/files-not-syncing) |
| Dropbox | Deleted files and earlier versions: 30 days on Basic, Plus and Family, 180 on Professional | Extract, [version history](https://help.dropbox.com/delete-restore/version-history-overview) |
| Dropbox | The app can slow down above about 300,000 files, online-only ones included | Extract, [number of files](https://help.dropbox.com/storage-space/file-storage-limit) |
| Dropbox | What an online-only file looks like on disk, and how it fails offline | Unverified |
| Google Drive | My Drive is streamed or mirrored; shared drives are only streamed | Read, [streaming and mirroring](https://support.google.com/drive/answer/13401938) |
| Google Drive | Streamed files are under `~/Library/CloudStorage` from macOS 12.1 | Read, [macOS](https://support.google.com/drive/answer/12178485) |
| Google Drive | On Windows the streaming drive is `G:` unless changed | Read, [problems](https://support.google.com/drive/answer/2565956) |
| Google Drive | A folder behind a shortcut is on disk under `shortcuts-target-by-id`; in its place are a `.lnk` on Windows and an alias or symbolic link on macOS | Read for folders Google replaced by shortcuts, [shortcuts](https://support.google.com/drive/answer/10864219); unverified for shortcuts people add |
| Google Drive | At most 500,000 items in a folder and 100 folder levels in My Drive | Read, [folder limits](https://developers.google.com/workspace/drive/api/guides/folder) |
| Google Drive | The trash is emptied after 30 days; only a file's owner can delete it for everyone | Read, [deleting](https://support.google.com/drive/answer/2375102) |
| Google Drive | Earlier versions of a file may go after 30 days or 100 newer versions | Read, [versions](https://support.google.com/drive/answer/2409045) |
| Google Drive | The web page shows who changed files in a folder | Read, [activity](https://support.google.com/drive/answer/2409045) |
| Google Drive | A change that cannot be uploaded can be moved to a "lost and found" folder outside the shared one | Read, [problems](https://support.google.com/drive/answer/2565956) |
| Google Drive | Names need not be unique within a folder | Read, [files](https://developers.google.com/workspace/drive/api/reference/rest/v3/files) |
| Google Drive | Two entries of one name in a folder appear on disk with ` (1)` added to one | Unverified, forum posts |
| Google Drive | Each file belongs to the account that uploaded it, also in someone else's folder | Unverified |
| Google Drive | Any limit on path length of its own | Unverified, no source found; the system's limit is used |
| iCloud Drive | On Windows a path over 250 characters does not sync (the same page also says to stay under 256) | Extract, [path too long](https://support.apple.com/en-us/101649) |
| iCloud Drive | Deleted files can be recovered for 30 days | Extract, [recovering files](https://support.apple.com/guide/icloud/recover-deleted-files-mmae56ea1ca5/icloud) |
| iCloud Drive | When two computers save one file, one version becomes the current one and the others are marked as conflicts, not as separate files | Read, [NSFileVersion](https://developer.apple.com/documentation/foundation/nsfileversion) |
| iCloud Drive | Whether an item is in the cloud can be asked for each item | Read, [ubiquitousItemIsUploaded](https://developer.apple.com/documentation/foundation/urlresourcevalues/ubiquitousitemisuploaded) |
| iCloud Drive | People can be given view-only or editing access; copies they made stay with them | Extract, [sharing](https://support.apple.com/guide/mac-help/share-and-collaborate-on-files-and-folders-mchl91854a7a/mac) |
| iCloud Drive | Where its folder is on macOS and Windows; which temporary names it leaves out | Unverified |
| All three | A file renamed right after it was written arrives under its final name only | Unverified; the leftover would be ignored |
| macOS | A file without local content has the flag `SF_DATALESS`; opening it downloads it, and even asking about a file downloads the folders above it. A thread can switch that off and gets an error instead | Read, [TN3150](https://developer.apple.com/documentation/technotes/tn3150-getting-ready-for-data-less-files) |
| macOS | A path holds at most 1,023 bytes | Unverified, from the system's headers |
| Windows | 260 characters with the terminating null, unless a program opts out | Extract, [path length](https://learn.microsoft.com/en-us/windows/win32/fileio/maximum-file-path-limitation) |

iCloud Drive's way of settling conflicts is why every file needs a single writer: a second writer's
file would disappear from view without a second name to notice.

### Safety invariants for synced folders

The [invariants](#safety-invariants) keep their wording for buckets. For synced folders:

**Invariant 1 is weaker, which the owner accepted for synced folders.**

> *Buckets, unchanged:* Apps never overwrite remote objects, and delete only what belongs to an
> erased project (see Erase) and their own clock objects. Member credentials can delete, and so can
> also replace objects; the credential no longer stops a leaked or misused member key, nor a
> member's app from writing settings only the owner's app offers. Deleted or replaced objects must
> be recoverable for at least 7 days, through soft delete on Google Cloud and older versions on
> Amazon S3. The audit log must show which key created or deleted each object. Google Cloud setup
> enables data-write audit logs, which Google keeps for 30 days. The Amazon setup meets the
> recovery requirement but currently falls short of this audit requirement. It does not record
> which key wrote or deleted an object. An owner undoes a wrong erase within that window by
> restoring the deleted objects under `projects/<id>/` and `blobs/<id>/`, deleting the erased
> record and putting the project back from the trash at once, before any member's next erase pass.

> *Synced folders, new:* Register gives every file it writes in the shared folder a name that no
> other computer uses, and never overwrites, moves or deletes a file there; a create or write that
> fails removes again only what it had just made. It expires and erases nothing. Everyone with
> access to the shared folder can change, replace or delete anything in it with other programs,
> which Register cannot prevent. The service alone decides whether deleted or replaced files can be
> recovered, by whom and for how long: Register promises no recovery period. There may be no record
> of who changed a file. Register notices when a version it knows is missing or changed, says so and
> makes no further changes to that project while it is; it cannot bring the version back.

What is given up is the promise of at least 7 days to undo a deletion, and the requirement of a
record of who did it. What becomes stricter is that apps delete none of the register's content.

**Invariant 2 is stricter.** Its first sentence holds unchanged. The rest becomes:

> *Buckets, unchanged:* Every file to be replaced or removed is moved there first; it is deleted
> only when its content, read from that same file after the move (not taken from the scan cache or
> from a file whose name differs only by case or accent encoding), belongs to a version the
> operation involves, its blob exists, and it has not changed since it was read.

> *Synced folders, new:* Every file to be replaced or removed is moved there first and stays there.
> A file in the shared folder does not prove that the service has it, so the app deletes no backup.

**Invariant 3 holds unchanged**, where a download is reading a file from the shared folder. An
empty or shortened placeholder fails the size and hash check like any damaged file.

**Invariant 4 holds unchanged**, and covers the shared folder too: names there are fixed, records
name only `RelPath`s, and no link is followed. New next to it: the working folder never lies in a
synced folder, and neither folder lies in the other.

**Invariant 5 holds unchanged.** There are no credentials in this mode. New next to it: paths on a
person's computer never go into the shared folder.

### Questions the design had to answer

| Question | Answer | |
| --- | --- | --- |
| How do two writers avoid the same file? | Every path holds an id its writer made up; folders have one maker | Names decided, folder rule proposal |
| How is a fork noticed and shown? | Several tips; compared in pairs with the existing choices | Decided |
| Settings and the erased record? | Neither exists in this mode | Decided |
| When has a version arrived? | When every file was read from its own source and verified | Decided |
| What does sharing wait for? | For the local files to be complete; delivery is a separate statement | Decided |
| Online-only files? | Never read by a refresh; fetched on request; hash decides | Decided |
| What protects the folder from people? | Nothing in Register; it notices and stops | Accepted by the owner |
| Names and lengths? | Fixed ASCII names of at most 154 characters | Proposal |
| Which clock? | None. Trash never expires; activity is measured by sender and receiver | Decided |
| Poll or watch? | Both | Decided |
| Content on disk twice? | Yes, with the service's online-only setting as the remedy | Decided |
| Members? | Authors and activity only | Decided |
| One person on two computers? | They choose themselves from the history | Proposal |
| Files that never come back? | Continue as a new project | Proposal |
| One design for three services? | Yes, with a small interface for each | Decided |
| Existing bucket registers? | Not converted | Decided |

## Not in the first release

Client-side encryption, block-level deduplication of large files, per-file locking, comments.
