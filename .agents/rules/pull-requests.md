# Pull requests

- Description: a few lines on what changed and what was not verified.
- Open feature pull requests into `development`. Opening or reopening any pull request and
  pushing commits to it runs the Rust core and UI unit tests on Ubuntu.
- Open a pull request from `development` into `main` to promote a release batch. Every pull
  request targeting `main` also runs full checks on all three platforms and the emulators.
