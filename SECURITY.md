# Security

## Reporting a vulnerability

Please do not open a public issue. Use **Report a vulnerability** in the repository's
**Security** tab on GitHub to reach the maintainers privately. Include the affected version or
commit, the impact and the steps to reproduce it. Never include real secrets.

A maintainer answers as soon as possible and tells you what happens next. This is a small project, so there is no
promised time and no reward. Please wait for a fix before publishing the details; if 90 days pass without one,
publish them. The notice of the fix names you if you want.

There is no stable release yet; only the latest beta and the latest commit on `main` receive fixes. **Kryv has not been
externally audited**, and the synchronization is experimental. [docs/audit-package.md](docs/audit-package.md) is for
whoever wants to review it.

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
- **Modified schema.** Kryv refuses a vault with triggers, views or tables that it did not create,
  which could otherwise undo a change of password or drop new values without any error.
- **Hostile repositories.** Git runs without a shell, with fixed read-only arguments, a clean
  environment, and hooks, monitors and network transports disabled, so the configuration of a
  cloned repository cannot run programs. Kryv does not run git in a repository whose settings,
  alternates, `.git` file or links lead to a network path, because opening one makes Windows sign in to
  that server; a repository that is itself on a server may name paths of that server. A folder receives secrets only
  after the user links it;
  a matching remote or history is never enough. A `.git` file that points to another folder's
  repository is followed only when that repository names the folder back, as worktrees and
  submodules do, and when a worktree is inside the repository that it shares. A `.git` or
  `.kryv-id` that is a link is not followed, and a `.kryv-id` that git tracks does not count. So a downloaded folder
  cannot borrow the id of another
  project. `pull` writes nothing inside a repository nested in the project.
- **Hostile example files.** A cloned repository can bring any `.env.example`. Its rules can only cause
  warnings: they change no value and stop nothing. Its patterns run in linear time, and their length
  (1000 bytes) and the size of their compiled form (about 4 MiB) are limited, so they cannot hang Kryv
  or use up the memory. A warning names the variable and never its value.
- **Hostile backups.** `import` decrypts and checks every record before restoring, and discards what
  belongs to a device, such as the folders to watch. Env files are
  written only inside the project, only under env file names, never through links and never under
  names that Windows reserves for devices, such as `COM1.env`, or through short names such as `GIT~1`. Writing
  replaces the file, so a hard
  link to another file loses the link instead of changing that file.
- **Env files on disk.** Files written by `pull` are readable only by the user and the system,
  and are ignored by git before they are written.
- **Vault file.** `vault.db`, whether created or restored, and exported backups are readable only by
  the user and the system, whatever folder they are in. Vaults created by earlier builds keep the
  permissions they have, and the `-wal` and `-shm` files that SQLite makes, which hold nothing in
  clear that the vault does not, take those of the folder. A copy made by other programs takes the
  permissions of its new folder.
- **The application window.** The page loads only its own files, under a policy that blocks any
  other origin, inline code and network access. It can call a fixed list of commands, which
  validate every input, and it never names a path: folders and files are chosen in system dialogs.
  Values reach the page one at a time, when the user reveals them, and are hidden after 15 seconds
  or when the window is hidden. While the user edits a value, the page holds the text in its memory
  until the editor closes, and in the document only while it is shown. The application checks names,
  sizes and the revision that the user saw, and the last change is undone from the encrypted history,
  so no old value is kept in memory for it. Copying a value does not go through the page; the clipboard is
  cleared after 30 seconds and the value stays out of the clipboard history and of other devices.
- **A forgotten window.** The application opens the vault for each operation and erases the keys
  afterwards. The session ends after 15 minutes without use, also while the window is hidden.
- **Closing the application from outside.** `kryv-app --quit`, which the installer uses, sends a
  signal without any data to the running application. Only the same user can send it, from the same
  logon session, and all it does is what Quit does in the menu. It never opens the vault.
- **Changing `PATH`.** The installer adds a folder that only has `kryv` to the `PATH` of the user, so
  that no other program becomes a command, and at the end, so that it cannot replace one that already
  works. `kryv-app` makes the change and touches no other entry. The uninstaller removes the entry only
  if the installer added it, and an update does not add it again if the user removed it.
- **Uninstalling.** "Delete my vault and settings" deletes Kryv's own files by name, and the
  settings folder without entering links or junctions, so nothing outside those folders is removed.
- **Planted DLLs.** The application and `kryv` load the DLLs they name from System32 only, never
  from their own folder, the current folder or `PATH`. This holds for the imports that Windows
  resolves before the program starts, set when it is linked, and for those loaded later.
- **False updates.** Looking for a new version is off until the user turns it on. The list of versions needs a
  signature of a key that the build has, cannot be older than the last one seen or offer an older version, and
  names the exact installer. The request says nothing about the user or the vault, and nothing is installed
  until the user accepts it. A build without a key, as the ones from this source are, never looks.
- **Vaults from a newer version.** Kryv refuses to open them, and does not write to the file.
- **Files that are not vaults.** Kryv reads the first 100 bytes before giving a file to SQLite. If
  they do not identify a vault, it refuses the file and creates nothing next to it.

### With an account

An account is optional, and the vault uses no network without one. With one, the server is an attacker too: it may read
everything that it stores, and answer anything.

- **A stolen or curious server.** It has encrypted records and the vault key wrapped by the password and the
  Secret Key, 128 random bits that never leave the computers of the user, so passwords cannot be tried on it.
  Without a Secret Key, which the user has to choose, only the password protects it. Names, paths, remotes and
  values are never sent in clear.
- **A server that lies.** Forged, changed, swapped, repeated, reordered or missing changes, and an older state
  than the one already seen, stop the synchronization without touching the vault. A changed
  password cost does not open. Its answers have a limit of size and time, and it
  cannot send the program to another address.
- **A server that offers a vault of its own.** It can only do it with a password that it guessed and without a
  Secret Key, which it cannot guess. A new computer accepts an account without one only if the user says so.
- **Stolen tokens.** Each request is signed with a key that is encrypted for this user and computer, so a token alone is
  worth nothing. Copying the data folder to another computer does not copy the device. In Linux that also needs the
  settings folder to stay behind: see [Each system](#each-system).
- **Signing in.** It happens in the browser of the system, returns only to `127.0.0.1`, and what returns is
  worth nothing to another program. The server asks to confirm which computer is connected. In Linux and macOS, another
  user of the same computer can see the address while it opens, and could answer it first with an account of their
  own. Kryv says the
  name of the account before it uses it: stop if it is not yours.
- **Losing GitHub.** Whoever takes that account gets ciphertext, and may delete it or remove devices. They
  cannot read anything, and the local vaults stay.
- **Two computers that change the same variable.** Both values are kept, and the user chooses.

What remains:

- **Revoked devices keep what they had.** In detail:
  - the vault with every project, variable, previous value and unresolved conflict until the last
    synchronization, the copies next to it, exported backups and written files;
  - the vault key, wrapped by the password and the recovery key of that computer. It also opens what the other
    computers write later, for whoever also gets that from the server, until the user changes the vault key
    with `kryv account new-key` or in the application. Kryv reminds it. Creating another Secret Key does not
    change it;
  - the Secret Key of that moment, the user name and id of the account, and the list of what was synchronized;
  - its tokens and its key, which the server refuses at once, until it tries to connect and erases them.
  Values that it could read have to be changed where they are used. A passkey or recovery codes that somebody
  created with that computer, right after signing in, also stay valid: remove the passkeys that are not yours and
  create new codes.
- **A change of the vault key can be hidden** from the other computers by a server that is on the side of the
  removed one. They would go on with the previous key, so check each one after the change.
- **An older password can still open an older copy of the wrapped keys**, if the server keeps it and whoever
  asks has the Secret Key of then.
- **A new computer cannot know that it was given an old state.** It shows the date of the last change.
- **Previous values can be hidden by the server**, because it forgets them after the time of the plan. No value
  that a computer already had is lost, and restoring says which ones may be out of date.
- **Metadata.** The server sees the user name and id of GitHub, the names of the computers, how many projects
  and records there are, their sizes, when they change and the address of each connection.
- **The recovery kit and the Secret Key** are readable by whoever opens the file or sees the screen. The
  Secret Key is also in the vault, encrypted, to wrap the vault key again when the password changes. Kryv does
  not show it again.

### Not protected

- **Programs running as the user.** While the vault is unlocked, the vault key is on disk,
  encrypted with a random key that Windows Credential Manager keeps for the logon session. Any
  process running as the same user can read both parts and open the vault. The session expires
  after 15 minutes without use, a limit authenticated inside the encrypted part, and `kryv lock`
  erases both parts. Malware can also capture the password itself.
- **Races in project folders.** Kryv checks every part of a path for links before writing, but a
  program running as the user could swap a folder for a junction between that check and the write.
  Such a program can already change the files itself.
- **Files and variables once delivered.** Env files written by `pull` are plain text, and the
  programs started by `run` can read, log or pass on their variables. If Kryv stops in the middle
  of writing a file, a `.env.kryv-…` copy, readable only by the user, can stay next to it.
- **Rollback.** Replacing the local vault, or a single row, with an older valid copy is not detected.
  Neither is changing the order of the earlier values of a variable, so restoring a deleted project
  could bring back an older value.
- **Removal.** Deleting rows, including audit events, is not detected. Altering a blind index
  hides the project from lookups by that index, although reading the project then fails.
- **Old copies after a password change.** The password does not change the vault key, so a copy made
  earlier still opens with the old password. If another program is reading the vault during the
  change, the old wrapped key can also stay in `vault.db-wal` until the last program closes the
  vault, and Kryv says so.
- **Metadata.** Ids, revisions, timestamps, deletion flags, record counts and sizes, and
  whether two projects share a remote or first commit are visible in the file.
- **Memory forensics.** Keys and values are erased from memory when released, on a best-effort
  basis. Copies in registers, swap or hibernation files are out of reach. The application opens the
  vault for each operation, so a dump of it while it is unlocked and idle holds no key. The browser
  engine, however, keeps what passes between the page and the application in buffers that Kryv
  cannot erase, so the password, the recovery key and revealed values can stay in the memory of the
  application, and JavaScript cannot erase text, so they can also stay in the memory of its page.
  Windows Error Reporting is told to leave the heap out of the dump of a crash, where these copies
  live, but a full dump taken on purpose, for example from Task Manager, contains them. The page
  runs in processes of the browser engine, whose crash reports Kryv does not control. If Kryv itself
  fails unexpectedly, it prints the place in its code and never the message, which could quote data.
- **Screenshots.** While a value or a key is on the screen, the window of the application is not in screenshots,
  recordings or shared screens, unless the user turns that off. It is a protection against accidents: a program
  that runs as the user can ask for the same value in other ways, and a camera sees it. Terminals have nothing
  like it, so the same does not hold for what `kryv` prints.
- **Clipboard and screen readers.** Other programs can read a value while it is in the clipboard or
  on the screen. Quitting clears a value that Kryv copied, but if the application is killed or the
  computer loses power within the 30 seconds, nobody clears it. The recovery key, if you select and copy it yourself,
  is not cleared.

### Each system

What is above was written for Windows. This is what changes in the others. In macOS, somebody with the disk and the
password of
the user, and not the one of Kryv, can open a vault that was not locked before turning the computer off: the key stays
in the keychain, on
the disk, and the 15 minutes are a rule that only Kryv follows.

| | Windows | Linux | macOS |
| --- | --- | --- | --- |
| Key of an open session | Credential Manager, for the logon session | Keyring of the kernel, for the user. It ends after 20 minutes without use, or with a restart. It is never on the disk. | Keychain of the user, until Kryv locks. What it opens is valid for 15 minutes, as in the others. |
| Key of the device in an account | Encrypted by Windows for the user (DPAPI) | Encrypted with a key that is a file in `~/.config/kryv`, and tied to the id of the machine. Whoever copies both folders and that id has the device. | Encrypted with a key of the keychain |
| Files of the vault | Only for the user and the system | `0600`, in a folder `0700` | As in Linux |
| Memory | The heap is out of crash reports | Other programs of the user cannot read it or attach to it, and a crash leaves no copy. An administrator can. | No core files |
| Screenshots | The window hides while it shows a secret | Nothing hides it | Nothing hides it |
| Clipboard history and other devices | Kept out | Asks the history to leave it out. Each desktop decides. | Asks the history to leave it out. Each program decides. |
| Planted libraries | Only the ones of System32 | The ones of the system. The AppImage carries its own | The ones of the system |
| Tested | Yes | Yes, in Debian 13 and Ubuntu 22.04 | **No. It only compiles.** |

`PATH`, the updates and the uninstaller of Kryv are only for Windows. In Linux a session of another day can stay open if
you close the desktop and come back within 20 minutes, so run `kryv lock` in a shared computer.

`kryv export --format` and `kryv history --values` or `kryv diff --values` take values out of the vault because
you ask for it. The first writes a file that is not encrypted, which only your user can open and git has
to ignore; it refuses to write to the screen. `kryv leaks` keeps only hashes of the values, with a random
key, while it reads the repository.

Deleting a variable keeps its last value, encrypted, in the history so it can be restored.
