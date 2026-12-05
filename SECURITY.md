# Security Policy

## Supported versions

RetroGameSync is in an early proof-of-concept phase (0.x). Only the latest state of the default
branch is supported.

## Reporting a vulnerability

Please **do not** open a public issue for security problems.

Use the repository's private vulnerability reporting ("Security" tab → "Report a vulnerability")
once the public repository exists. A dedicated security contact address will be published here
before the first release.

Please include:

- what an attacker can do (e.g. read or overwrite another user's saves, corrupt stored backups,
  escape the data folder through crafted file names),
- steps to reproduce, and the version or commit you tested.

We aim to acknowledge reports within 7 days.

## Scope

Of particular interest:

- anything that could corrupt, delete or overwrite a save without a restorable backup,
- path traversal or unsafe file handling in restore/export/staging,
- (from Phase 2) unauthorized access to other users' saves on a server.

BIOS files and game images must never be sent with a report.
