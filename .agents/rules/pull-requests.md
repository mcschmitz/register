# Pull requests

- Description: a few lines on what changed and what was not verified.
- Open feature pull requests into `development`. CI selects checks from the full pull request diff.
  Docs alone need only the scope and required CI jobs. Workflow changes run actionlint and
  routing tests. Moon workspace changes validate the project graph. App changes run the
  affected projects on Linux, including consumers of the core library. Storage code, shared
  model, emulator tests and Rust dependency or toolchain changes also run the emulator suite.
  Unrecognized paths run all Linux checks and the emulators.
- Add the `all-platforms` label to a feature pull request when changing any of the following:
  - code compiled only on some systems (`cfg(windows)`, `cfg(unix)`);
  - file operations: renaming, moving or deleting files, file times, permissions, folder
    watching, path or name handling;
  - the desktop crate's (`apps/desktop/src-tauri`) Rust dependencies, `build.rs` or
    capabilities.

  The keychain tests use fakes on every platform. Adding the label starts a full run, including
  macOS and Windows. Removing it restores file-based selection.
- When a release batch is ready, open a pull request from this repository's `development`
  branch into `main`. Each update to that pull request runs all three platforms and the emulators.
