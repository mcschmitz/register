# Pull requests

- Description: a few lines on what changed and what was not verified.
- Add the `all-platforms` label when you open the pull request if the change adds or changes:
  - code compiled only on some systems (`cfg(windows)`, `cfg(unix)`);
  - file operations: renaming, moving or deleting files, file times, permissions, folder
    watching, path or name handling;
  - the desktop crate's (`apps/desktop/src-tauri`) Rust dependencies, `build.rs` or
    capabilities.

  Not for interface-only TypeScript, docs, CI configuration or cloud-storage logic, nor for
  keychain code: tests use fakes, so no system checks it. The label starts the macOS and Windows
  checks; adding it after opening runs every check again.
