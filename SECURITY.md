# Security

## Reporting a vulnerability

Please do not open a public issue. Use **Report a vulnerability** in the repository's
**Security** tab on GitHub to reach the maintainers privately. Include the affected version or
commit, the impact and the steps to reproduce it. Never include real secrets.

There is no stable release yet; only the latest commit on `main` receives fixes.

## Threat model

Kryv assumes an attacker who can read, copy or modify the vault file, but who does not
control the session of a user whose vault is unlocked.

### Protected

- **Stolen disk or backup.** Records are encrypted with XChaCha20-Poly1305 under keys derived
  from a random 256-bit vault key. That key is stored only wrapped, once under the master
  password and once under a random 256-bit recovery key.
- **Password guessing.** The password goes through Argon2id, calibrated to about 500 ms per
  machine and never below 64 MiB, 3 passes and 1 thread. A weak password can still be guessed.
- **Modified records.** Each record is bound to its table, id and revision and to every
  column stored in clear, so editing, moving, swapping or undeleting it is detected on read.
- **Modified password parameters.** They are authenticated with the wrapped key and checked
  against fixed limits before use.

### Not protected

- **Malware running as the user** while the vault is unlocked, or that captures the password.
- **Rollback.** Replacing the vault, or a single row, with an older valid copy is not detected.
- **Removal.** Deleting rows, including audit events, is not detected. Altering a blind index
  hides the project from lookups by that index, although reading the project then fails.
- **Old copies after a password change.** The vault key does not change, so a copy made
  earlier still opens with the old password.
- **Metadata.** Ids, revisions, timestamps, deletion flags, record counts and sizes, and
  whether two projects share a remote or first commit are visible in the file.
- **Memory forensics.** Keys and values are erased from memory when released, on a best-effort
  basis. Copies in registers, swap, hibernation files or crash dumps are out of reach.

Deleting a variable keeps its last value, encrypted, in the history so it can be restored.
