# Changelog

All notable changes to Register are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Register
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html);
[docs/releasing.md](docs/releasing.md) says what counts as a breaking change for an app.

## [Unreleased]

### Fixed

- If someone removed your access, or you replaced owner access from another computer, the list
  of projects now says that the online storage refused your access and offers the way back.
  Before, it only said that the storage didn't finish the request.
- Right after you join or replace owner access, Register now says that your access isn't active
  yet and keeps trying by itself. The online storage can take some minutes to let you in.
- If the online storage doesn't accept a new invite code yet, joining now says to wait a minute
  and try again. Before, it suggested that the owner had removed your access.

## [0.3.2] - 2026-12-18

### Fixed

- When you open a register you own or replace owner access, Register checks your permissions
  in fewer requests. If Amazon asks Register to slow down, it waits and retries that request.
- If you go back while Register is creating a register or replacing owner access, finishing
  that step no longer takes you away from the next screen or clears its setup code or folder.
- **Join** and **Join again** now use the invitation you checked. If you go back and check
  another code, a failed attempt can no longer make you join as the wrong person.

## [0.3.1] - 2026-12-17

### Fixed

- **Open a register you own** now opens only the register shown before you choose a folder.
  If you go back and start again, a check that finishes late can no longer switch registers.
- If Register stopped after saving owner access, you can now finish opening the register after
  restarting the app. Use the same setup code and choose the original folder.
- When you open a register you own, the setup command now lets you choose a register even if
  you also have storage with no register in it. Closing the prompt without choosing one
  leaves your access unchanged. This works with Google Cloud and Amazon Web Services.
- Checking a register you own uses less memory when its projects have a long history of large
  file lists.
- Switching providers in **Create a register** clears the previous setup and asks you to
  check a code from the provider you chose.
- On Amazon Web Services, opening **Your computers as owner** or running `register devices`
  no longer deletes access keys. Previously, a computer could lose access if Amazon showed
  its key only on a second check.
- When replacing all owner access on Amazon, setup now stops and tells you if it cannot
  find or end every computer's access.
- When you open a register you own or replace owner access, Register now detects missing
  Amazon permissions to save or read people's names or find their keys.
- Closing the Amazon setup window during creation could leave empty storage or an unfinished
  computer behind. Setup now tries to remove only what it made before the window closed.
- The command line now asks you to shorten an Amazon computer name over 100 bytes instead
  of cutting it off. A blank name leaves the computer unnamed, just as in the app.
- The guides now give separate recovery steps for Google Cloud and Amazon Web Services
  and compare costs for the same usage. Settings and command-line help explain when
  other computers keep owner access.

## [0.3.0] - 2026-12-17

### Added

- The owner can open a register they own on a computer that does not have it, such as after
  the one that had it was lost, from a new setup code alone. They choose their own name from the
  register's history, so the versions they shared stay theirs. In the app choose **Open a
  register you own**; on the command line, `register open-as-owner`.
- Using a register on two computers, Register tells you when you start changing a project that
  you are already changing on your other computer, instead of mistaking it for this one's.
  Copies of Register from before this still work alongside, but may not see it.
- The list of registers and each register's screen now show where its files are kept, such as
  "Google Cloud · studio-files". A trial register says its files stay on this computer.
- Registers can keep their files with Amazon Web Services. Choose it in **Create a register**;
  the app shows a command to run in AWS CloudShell (on the command line,
  `register setup-storage amazon`). Deleted and replaced files stay recoverable for 7 days.
  Amazon storage keeps no record of who changed which file. Each of the owner's computers can
  have its own owner access: **Open a register you own** can add this computer and keep the
  others, or end their access after a computer was lost. Amazon setup codes use format 2,
  which earlier releases report as newer. Invite codes still use format 1. Register 0.2.0
  and 0.2.1 already recognise invitations for Amazon S3.
- With Amazon Web Services, a register's Settings list your computers as owner, with their
  names and when they were added. You can end another computer's owner access, or stop using
  this computer as owner, after a confirmation that says what follows. Replace owner access asks
  whether your other computers keep theirs, and the setup steps name this computer.
- With Amazon Web Services, `register devices` lists the owner's computers, with their names
  and when they were added, and `register end-device` ends one, from another computer or from
  itself. `register replace-owner-access --steps --keep-others` gives a computer its owner
  access back without ending the others'. The commands that show what to run in CloudShell take
  `--computer NAME`, the name the other computers show for this one.

### Changed

- Every screen, and `register info`, now names storage in the same plain words, such as
  "Amazon Web Services" instead of "amazon".

### Security

- A setup code is now enough to open a register as its owner on any computer. Keep it like a
  password, and paste only a code you made yourself in your own account.

## [0.2.1] - 2026-12-13

### Security

- New Google Cloud setups give Register's owner access fewer permissions. It can still
  work with all project files and manage members. It can no longer grant broader access,
  change storage settings, delete the storage itself or create another key for itself.
- **Existing storage keeps its original permissions.** Updating the app or replacing owner
  access does not change them. The narrower permissions apply to storage set up with
  Register 0.2.1 or later.

## [0.2.0] - 2026-12-13

If you use Register 0.1.0, download and install 0.2.0 manually. Version 0.1.0 cannot
check for updates.

### Added

- Add several projects at once: tick the folders (or all of them), write one note, and share
  them. Folders whose files need attention first are marked and left out.
- A user guide with screenshots, an explanation of how Register works, and pages on contributing
  and on reporting security problems privately.
- Join with the copy you already have: when a folder with a shared project's name is already in
  the register, compare it with the shared version and keep what differs. The shared files you
  lack are added, files that are only yours stay as your changes, and for files that differ you
  choose what to keep. Nothing changes until you confirm. On the command line: `register compare`.
- Keep a renamed project folder under its new name: a project whose folder is missing offers
  *Use another folder*, and *Add projects* offers a folder holding such a project's files to
  that project. The folder is checked against the version you had first, and nothing in it is
  sent; only this computer's folder is called differently, everyone else still sees the
  project's name. On the command line: `register compare PROJECT --folder NAME`.

### Changed

- A file that is already part of a shared version stays part of the project when the project
  becomes a kind whose extra files Register normally leaves out, for example once a Live Set is
  added to a folder that holds Live's analysis files. Before, such files showed as removed and
  the next version left them out.
- The macOS installer now says it needs macOS 12 or later, the oldest version whose web view
  Register's window is built for. Before, it offered to install on macOS 10.13.
- Adding projects, sharing changes, getting the latest version and restoring no longer keep a
  window open. Each project shows its progress in the list and on its page, with what is left
  and, once known, about how long it takes. New projects are sent one after another, each can be
  cancelled without touching its folder, and one that stopped part way (Register closed, the
  connection lost) can be continued without sending its files again. When something fails, the
  project's page says so and offers to try again.
- Register is free software now, published under the GNU General Public License, version 3.

### Fixed

- When one person removes a file and another changes it, the choices now explain which
  file stays, what keeps its name and when a backup is made.
- Renaming, moving or deleting a downloaded project's folder no longer stops the whole project
  list from loading. That project now shows *Folder missing*, explains what happened and offers
  to download it again; giving the folder its old name back picks it up again. *Add projects*
  says when a folder holds the files of such a project. Nothing is shared, changed or announced
  to others because a folder went missing.
- A folder that turns up again under a missing project's name with other files is no longer
  taken as the project's folder with your changes, which could have removed shared files for
  everyone. The project shows *Folder is back*, and nothing is shared from it until you compare
  the folder with the version you had and choose whether the files it lacks come back or stay
  removed. A folder back just as it was picks the project up again by itself, as before. On the
  command line, `register compare PROJECT` shows the comparison with a code for the missing
  files, and `register compare PROJECT --use --absent bring-back --missing CODE` (or
  `--absent keep-removed`) carries it out for exactly those files.

## [0.1.0] - 2026-12-10

First version, for trying out with people you trust and projects you have another copy of.

### Added

- Registers: a shared place for project folders, kept in online storage the owner controls
  (Google Cloud). The owner sets it up with one command at Google and a setup code; everyone else
  joins with an invite code and needs no account anywhere.
- Projects: make a folder a project, share its changes as a new version with a note, see every
  version and who shared it, get the latest version, go back to an earlier one, download a
  project that is not on this computer, and free up its space again.
- Changes on both sides: when someone shared a new version while you were working, Register
  shows which files clash and keeps both copies unless you choose otherwise.
- Backups: Register never deletes a file whose content is not stored in the register; it moves
  it aside first and lists it under Backups.
- Who is working on what: the project list shows when someone else has unshared changes, tells
  you when you are both changing the same project, and announces new versions, also through the
  system's notifications.
- Trash: move a project to the trash for everyone, put it back, or erase it for good. The owner
  sets after how many days the trash is emptied (30 unless changed, or never).
- People: the owner invites members, removes their access, and can replace the owner access
  after it leaked or was lost. Invite codes are protected with a passphrase unless the owner
  turns that off. A member whose access was removed can join again with a new invite.
- Ableton Live projects: analysis and backup files are left out, and Register warns about
  samples that are missing or lie outside the project folder.
- Installers for macOS (Apple silicon and Intel) and Windows, and a check for newer versions in
  copies built with an update address.
- A trial without online storage, to try Register with a folder on one computer.
- A command-line tool with the same operations.

### Known limits

- Google Cloud is the only online storage so far.
- The installers are not signed: macOS and Windows ask for a confirmation before the first start.
- Empty folders, the executable flag and extended attributes of files are not kept in a version.

[unreleased]: https://github.com/mcschmitz/register/compare/v0.3.2...HEAD
[0.3.2]: https://github.com/mcschmitz/register/compare/v0.3.1...v0.3.2
[0.3.1]: https://github.com/mcschmitz/register/compare/v0.3.0...v0.3.1
[0.3.0]: https://github.com/mcschmitz/register/compare/v0.2.1...v0.3.0
[0.2.1]: https://github.com/mcschmitz/register/compare/v0.2.0...v0.2.1
[0.2.0]: https://github.com/mcschmitz/register/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/mcschmitz/register/releases/tag/v0.1.0
