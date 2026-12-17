# Security

Register handles other people's files and the keys to the owner's storage, so reports of
security problems are very welcome.

## Reporting a vulnerability

Please report it privately, through GitHub: on this repository's **Security** tab, choose
**Report a vulnerability**
([direct link](https://github.com/mcschmitz/register/security/advisories/new)). Only the
maintainers see the report. Please do not open a public issue, pull request or discussion for it.

Include what an attacker needs (an invite code, a member's key, write access to the storage, a
crafted project, access to a member's computer), what they gain, and how to reproduce it.
Register is maintained by one person, so an answer can take a few days. Reporters can be credited
in the published advisory, or stay unnamed if they prefer.

## Supported versions

Fixes go into the next release. Older versions are not patched.

## In scope

- The desktop app and the `register` command line, on macOS, Windows and Linux.
- The engine's handling of anything it reads from storage or from another member: version
  records, file content, invite and setup codes, Ableton Live sets.
- Keys: anything that writes a key or a code to a file, a log, an error message or a shared
  version, or sends it anywhere but its own storage.
- The scripts in `setup/google/` and `setup/amazon/` and the permissions they grant.
- The release and update workflow in `.github/workflows/` and `setup/releases/`.

[docs/threat-model.md](docs/threat-model.md) lists who Register protects against and what it
knowingly leaves open, for example that a member can delete files, that files are not encrypted
before upload, and that whoever holds the owner key can give anyone a member's access. A way
around one of the protections it describes is in scope. A limit it already names is not a
vulnerability, though ideas to narrow one are welcome as an ordinary issue.

## Out of scope

- Google Cloud and Amazon Web Services themselves, and the security of the owner's account
  with either provider.
- What the files in a project do once opened: a Live Set can load plug-ins that run code.
- A computer that is already under someone else's control.
