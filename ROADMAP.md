# Roadmap

What is missing, in the order in which it matters. There are no dates, and this can change.

## The first beta

Ready in the code, and waiting for decisions of the maintainer: the key of the releases, and publishing it ([docs/releasing.md](docs/releasing.md)). It is not
signed
with a certificate, and it says so.

## Before calling it stable

- An external review of the cryptography and of the synchronization. [docs/audit-package.md](docs/audit-package.md) is
  ready for it.
- A certificate to sign the programs, and the key for the list of versions
  ([docs/signing-plan.md](docs/signing-plan.md)).
- macOS in a real Mac. Its tests pass in GitHub, and no person has used it.
- Trying it on more computers, with real projects and for longer.

## Before a public server

- Somebody who operates it: backups that are tried, alerts and a way to answer people.
- A notice when a new device enters the account.
- Terms and a privacy policy.

## Later

- Looking for new versions in Linux, and a repository for `apt`.
- Other sources of the installer, such as winget.

## Not planned

- Limits on what works without an account ([docs/plans.md](docs/plans.md)).
- Recovering a vault without the password and the recovery key. That it is impossible is the point.
- Telemetry.
