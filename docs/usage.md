# Usage

`kryv --help` lists every command, and `kryv COMMAND --help` its options.

## Vault

| Command | Effect |
| --- | --- |
| `kryv init` | Creates the vault and shows the recovery key once. The vault stays locked. |
| `kryv unlock` | Unlocks the vault until 15 minutes pass without use. |
| `kryv lock` | Locks it now. |
| `kryv password change` | Replaces the master password. The recovery key stays the same. |

`unlock`, `password change` and `import` accept `--recovery` to use the recovery key instead of the
password. Passwords are read from the console, so they cannot be piped in or given as an argument.

## Checking the installation

`kryv doctor` looks at the command and `PATH`, git, the permissions of the vault, every record in it if it
is unlocked, the session, and the folders of the projects. Like every command, it first updates the format
of a vault of an earlier version. It changes nothing else, says what to do about each
thing, and returns 8 if something needs attention. Notes, such as a locked vault, do not count.

`kryv doctor --report` prints instead a report for a bug report, and so does "Show the report" in the Security screen
of the application. It has versions, sizes, counts and the result of each check, and never values, names, folders or
accounts. Kryv does not send it: read it, and copy it where you want.

### Where to keep the vault

Keep it on a disk of this computer. In a folder of OneDrive, Dropbox or a similar service, or on another
computer of the network, the files of the vault can be copied while Kryv is changing them, or opened from two
computers at once, and the vault can be damaged. `kryv doctor` warns about OneDrive and network folders, but cannot
know every service. To have the vault on several computers use an [account](#account), and to keep a copy use
`kryv export`, whose file is safe anywhere.

If the program or the computer stops in the middle of a change, the vault keeps either all of that change or
nothing. The same happens if the disk is full or does not allow writing: Kryv says so and what was saved before is
still there. If the clock of the computer goes back, or jumps ahead, the vault locks itself.

## Projects

| Command | Effect |
| --- | --- |
| `kryv project add` | Adds the current folder. `--name` chooses its name; `--new` adds it even if it looks like a project in the vault. |
| `kryv project list` | Lists the projects and their folders. `--deleted` lists the deleted ones. |
| `kryv project link NAME` | Links the current folder to a project in the vault. |
| `kryv project remove NAME` | Deletes a project from the vault, but not its folder. |
| `kryv project restore NAME` | Restores a deleted project with its variables. |
| `kryv project scan FOLDER` | Watches a folder and lists the projects in it, up to `--depth` levels below (3 by default). Without a folder, searches the watched ones again. |

`NAME` can also be the start of the id of the project. `-C FOLDER` runs any command in another folder.

## Env files

| Command | Effect |
| --- | --- |
| `kryv status` | Lists what differs between the files, the vault and `.env.example`, by name and never by value. |
| `kryv history NAME` | Lists when a variable changed. `--values` shows the previous values and `--restore NUMBER` brings one back. |
| `kryv export --format FORMAT FILE` | Writes the variables, not encrypted, for programs that cannot be started with `kryv run`. |
| `kryv leaks` | Looks for the values of the project in its git repository. |
| `kryv diff LEFT RIGHT` | Compares two environments. `--values` shows the values too. |
| `kryv push` | Stores the files in the vault. Asks before removing variables, unless `--yes` is given. |
| `kryv pull` | Writes the files from the vault. |
| `kryv run -- COMMAND` | Runs a program with the variables of the project. |

`push`, `pull` and `run` work on the files given with `--file`, which can be repeated.

- **Files.** `.env`, `.env.*` and `*.env`, up to three folders deep. Examples and templates,
  such as `.env.example`, are left out, but their comments become the descriptions of the
  variables.
- **Duplicate keys.** The last assignment wins, and `push` warns with the key and its lines.
  `push --strict` fails instead.
- **Formatting.** Comments, order and quotes survive a push and a pull. Assignments that a later
  duplicate overrides do not.
- **References.** `${OTHER}` is kept as text and never expanded.
- **Edited files.** `pull` stops if a file was edited since Kryv last saw it, and `push` stops if
  the vault has values that the file never received. `--force` overrides either.
- **Git.** Before writing a file, `pull` adds it to `.gitignore` if git does not ignore it yet. It
  refuses to write one that git tracks, or one inside another repository nested in the project.
- **Running programs.** `run` uses `.env` and then `.env.local`, or the files given with `--file`.
  They override inherited variables. Values come from the vault, not from the files on disk.

### Comparing environments

Each side of `kryv diff` is an env file of this project, the name of a project, or `PROJECT:FILE`:

```sh
kryv diff .env .env.production
kryv diff shop shop-api:.env.local
```

A project alone means what `kryv run` would use there: `.env` and then `.env.local`. Everything is read from
the vault. `-` marks what only the first one has, `+` what only the second one has, and `~` what is
different.

### The example file

`status` compares the vault with the `.env.example` of each folder (or `.env.sample`, or `.env.template`): the
variables that it has and the project lacks, those that it does not mention, and those without a comment.

A comment can start with rules for the value. They are shared with the repository, other tools ignore them,
and they are not part of the description:

```sh
# Where payments go
# @required @type=url
PAYMENTS_URL=
# @type=enum(debug, info, error) How much to log
LOG_LEVEL=info
# @pattern=^sk_test_
STRIPE_KEY=
```

| Rule | Meaning |
| --- | --- |
| `@required` | It has to be there and have a value. |
| `@optional` | It is not reported as missing. |
| `@type=` | `integer`, `number`, `boolean`, `url`, `email`, `port` or `enum(a, b)`. |
| `@pattern=` | A regular expression, up to the end of the line. It can match any part of the value unless it has `^` and `$`. |

`status`, `push` and `pull` warn about the values that break a rule, without showing them. They never stop
because of it. An empty value only breaks `@required`.

A pattern can have up to 1000 bytes, and its compiled form about 4 MiB, because the example file may come
from someone else. Over either limit it is reported as not valid. Only long repetitions of a class
with many characters get there: `\w`, which has the letters of every language, fits 64 times and not 256.
`[A-Za-z0-9_]` takes much less.

### Previous values

`kryv history` finds the variable in `.env.local` and then in `.env`, or in the file given with `--file`.
`--restore` changes only the vault, keeps the current value in the history, and also brings back a variable
that was deleted. `kryv pull` then writes the file.

### Files for other programs

`kryv run` is the safest way to give the variables to a program, because it writes nothing. For those that need
a file, `kryv export --format` writes one in the format `docker` (for `--env-file`), `json`, `shell` (`export`
lines) or `powershell`. It takes the same files as `kryv run`.

The file is not encrypted. Only your user can open it, it never replaces another one, and inside a
repository it has to be in `.gitignore` already. A value that the format cannot hold exactly is an error:
`docker` has no way to write several lines. Instead of a file, `-` sends the variables to another program, but
never to the screen:

```sh
kryv export --format json - | jq keys
```

### Values in the repository

`kryv leaks` looks for the values of the project in the files that git tracks and in the whole history of every
branch, including what is staged. It says which variable is in which file and since which commit, never the
value, and returns 8 if it finds any. The search only keeps keyed hashes of the values, and nothing leaves the
computer.

If it finds something, change that value where it is used and then in the vault. Deleting it from the file
is not enough: it stays in the history, and in every copy of the repository.

It does not look for values shorter than 8 characters, common words and numbers, addresses without a
password, or values that are the same in `.env.example`, and it lists the variables that it left out. It
cannot find a value that was changed before writing it, for example in base64, nor in versions of files
over 5 MiB or in commits that no branch or tag has. It downloads nothing, so it says when a shallow or partial
clone lacks part of the history.

## Backups

`kryv export FILE` writes an encrypted copy of the vault, without what belongs to this computer, such as
the folders of the projects. It opens with the password and the recovery key that the vault had when it
was made.

`kryv import FILE` decrypts and checks every record before restoring anything. If there is already a
vault, it stops unless `--replace` is given, which keeps the current one next to it under another name.
The restored vault is locked, and each project has to be linked again to its folder unless the folder
still has its id.

## Account

An account is optional, and the vault uses no network without one. It keeps the vault, encrypted, in a server
that cannot read it, to use the same projects from several computers.

```sh
kryv login --server https://sync.example
kryv sync
```

- **First computer.** `login` opens the browser to sign in with GitHub, asks for the master password and shows
  the Secret Key. Keep it with the recovery key: `--kit FILE` saves it to a file, which is not encrypted.
  `--no-secret-key` does without one, and then the password has to be very strong. Another computer needs the
  same option, and if you do have a Secret Key and Kryv says that the account has none, stop: it is not your vault.
- **Another computer, or the same one after formatting it.** `login` asks for the master password and the
  Secret Key, and the projects appear. `--recovery-key` uses the recovery key instead of both and asks for a
  new password. If there was another vault, `--replace-vault` puts it aside as `replaced-TIME.db`. Then link
  each clone with `kryv project link`; the application suggests them.
- **Synchronizing.** The application does it by itself a few seconds after a change and every five minutes,
  while the vault is unlocked. The command line only with `kryv sync`. Without network everything else works.
- **Conflicts.** If two computers changed the same variable, the value of the server is used and yours is kept.
  `kryv account conflicts` lists them, and `kryv account resolve ID --keep mine` chooses. Names and settings of a
  project are not
  asked: the ones of the server stay, and Kryv says how many it replaced.
- **Choosing projects.** `kryv account exclude PROJECT` removes a project from the server and leaves it in the
  computers that have it; `include` sends it again. The plan limits how many the server keeps, never how many
  are in the vault.
- **Computers.** `kryv devices` lists them and `kryv devices remove NAME` revokes one. It loses access at
  once but keeps what it had, so change the values that it could read. Then run `kryv account new-key`.
- **Changing the key.** `kryv account new-key` encrypts everything again with another key, so a computer that was
  removed cannot read anything new, not even with a copy of the server. It shows a new Secret Key and a new
  recovery key, and changes nothing until you say that you saved both; `--cancel` forgets them. If it is cut, the
  same command or `kryv sync` continues. Each of the other computers runs it once, with the master password and
  the new Secret Key, or with `--recovery-key` and the new recovery key if you lost it. The backups that you already
  had open with the previous recovery key.
- **Password.** Changing it on one computer also changes the one that a new computer needs. The other
  computers keep theirs.
- **Ways to sign in.** `kryv account sign-in` lists them, and adds passkeys and recovery codes. These codes
  open the account and not the vault; the recovery key opens the vault and not the account.
- **Leaving.** `kryv logout` disconnects the computer. `kryv account delete` deletes everything from the
  server. Neither touches the projects of the computer.

Important changes, such as removing a computer, ask to sign in again if some minutes have passed. `--with`
chooses how: `github`, `passkey` or `recovery-code`. `KRYV_SERVER` saves writing the address.

## Output for other programs

In a terminal, long lines break between words at its width. Values, keys, addresses and paths without
spaces stay whole, so that they can be copied. Another program gets every line whole, as UTF-8. Windows PowerShell 5.1
reads it with the code
page of the console; run `[Console]::OutputEncoding = [Text.Encoding]::UTF8` before if a name has other
letters than English ones. The output has no colors, so `NO_COLOR` changes nothing.

`status`, `diff`, `history`, `leaks`, `project list` and `doctor` accept `--json`. Names in it are escaped, not
changed. It has no values, except with `--values`.

## Completing commands

`kryv completions powershell` prints a script that completes the commands when you press Tab. To have it in
every session of PowerShell, add this line to the file that `$PROFILE` names:

```powershell
kryv completions powershell | Out-String | Invoke-Expression
```

There are scripts for `bash`, `zsh`, `fish` and `elvish` too.

## Exit codes

| Code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | Unexpected failure |
| 2 | Wrong usage |
| 3 | Vault locked, or wrong password |
| 4 | Vault, project or file not found |
| 5 | Ambiguous project |
| 6 | Conflicting changes |
| 7 | Git tracks a private file |
| 8 | A check found something that needs attention, or the server returned something that cannot be true |
| 9 | The server cannot be reached or did not accept the request |
| 125 | `kryv run` failed before starting the program; otherwise it returns the program's code |

## Desktop application

What follows was written for Windows. [install.md](install.md#linux) says what is different in Linux and in macOS.

Closing the window leaves Kryv in the notification area, where it keeps watching the chosen folders and
still locks itself after 15 minutes without use. In Linux closing it ends Kryv.

When a project from the vault is cloned into a watched folder, Kryv offers to write its files. It
never writes them without asking, and it cannot recognize a project while the vault is locked.

The page of a project can add, edit and delete variables and their descriptions. These changes only touch
the vault: the page then offers to write the files, and `kryv pull` does the same. Until then, `kryv push`
stops instead of overwriting them.

- Values are written as they are, without quotes or escapes, and can have several lines, up to 64 KiB.
  Kryv adds the quotes that the file needs. A file cannot have two variables with the same name.
- A value stays hidden until you reveal it, and "Replace without revealing" never shows the old one. It
  is hidden again after 15 seconds without typing, which does not lose what you wrote.
- Every change is a new revision, and the previous value stays in the encrypted history. "Undo", or
  Ctrl+Z, takes back the last change until you make another one, save the files to the vault or lock it.
- If something else changed the variable in the meantime, such as `kryv push`, the change is refused.

Descriptions are stored with the variable. They become a comment only when Kryv adds a variable to a file
that did not have it. A variable cannot be renamed; add another one and delete the first.

The screen of a project also shows what does not agree with `.env.example`, compares a file with another
of the same project or of any other, and searches the repository for leaked values. The previous values
of a variable are in its Edit dialog. Those of a deleted one only in `kryv history`.

While a value or a key can be read, the window disappears from screenshots, recordings and shared screens. If
you use Kryv through a remote desktop and cannot see the window then, turn it off in "Screenshots", in the
Security screen. The choice is in `shield.json`, next to `window.json`.

On Windows 11 the window is translucent. The Security screen has an Appearance section to choose the
material, Acrylic or Mica Alt, or solid colors. Kryv also uses solid colors on Windows 10 and while
"Transparency effects" is off in the Windows settings. These choices and the theme are kept in
`%LOCALAPPDATA%\dev.kryv.desktop\appearance.json`, outside the vault. The theme follows Windows until you choose
another one.

The window opens where you left it, with its size. `window.json`, in the same folder, keeps that. If the
screen is smaller now, or is no longer there, the window moves to where it can be seen. It works down to
640x420, where the side bar only shows icons. Ctrl and + or - change the zoom, and Ctrl+0 undoes it. The
text size of Windows works too.

A build with a key for updates has an Updates section in the Security screen. "Check now" asks for the list of
versions, and "Check once a day", which is off at first, does it by itself. If there is a new one, Kryv shows what
changes, and downloads and opens the installer only when you accept. Without network it says so and nothing else
happens. The choice is in `updates.json`, next to `window.json`. `KRYV_UPDATES=off` turns everything off.

The installer works without administrator rights and puts the program in
`%LOCALAPPDATA%\Programs\Kryv`, apart from the vault. Updating keeps the vault and the settings,
closes Kryv if it is open, and refuses to replace a newer version. The uninstaller keeps them too,
unless you choose to delete them and confirm it. Both accept `/S` to run without any window, which
never deletes the vault. The installer only uses the network if Windows lacks WebView2, which shows the
window of Kryv. It then runs the small installer of Microsoft that it carries, which downloads WebView2 and
installs it for your user. Without a connection it says so and installs nothing, and `/S` ends with code 3.
[Microsoft](https://developer.microsoft.com/microsoft-edge/webview2/) also has an installer that works offline.

The installer also puts the `kryv` command in `bin`, inside that folder. "Add kryv to PATH", ticked by
default, adds `bin` at the end of the `PATH` of your user. Nothing else is in `bin`, so no other program
of Kryv becomes a command. The uninstaller removes only the entry that the installer added: if `bin` was
already in `PATH`, it stays. If your `PATH` cannot be changed safely, because it would pass the limit of
Windows, it is left as it is and you have to add `bin` yourself.

Your choice is kept in `HKEY_CURRENT_USER\Software\Kryv` until you uninstall Kryv, and updates follow it.
If you leave the option out, or remove the entry by hand, an update does not add it again. To change it,
run the installer again and tick or untick the option. With `/S`, `/PATH=1` adds the entry, and `/NOPATH`
or `/PATH=0` leaves it out or removes it; without them, the choice stays as it was.

The first installers with the command put it next to the application. An update moves it to `bin` and
replaces the entry that they added. If you added the old folder to `PATH` yourself, replace it with `bin`.

A `kryv` command that is running, such as `kryv run` with a server, keeps running during an update or an
uninstall. The old program is renamed to `kryv-old-NUMBER.exe`, which the next update deletes.

## Where data is kept

| Path | Contents |
| --- | --- |
| `%LOCALAPPDATA%\Kryv`, or `KRYV_HOME` | The vault, the session, and the copies made before an upgrade or a replacement |
| `%LOCALAPPDATA%\dev.kryv.desktop` | Appearance, place of the window, choices about updates and screenshots, downloaded updates, and browser engine data of the application |
| `%LOCALAPPDATA%\Programs\Kryv` | The application and the `kryv` command |
| `.git/kryv-id` or `.kryv-id` in each project | The id of the project |

In Linux and macOS:

| Linux | macOS | Contents |
| --- | --- | --- |
| `$XDG_DATA_HOME/kryv`, or `~/.local/share/kryv` | `~/Library/Application Support/Kryv` | The vault and the copies |
| `$XDG_CONFIG_HOME/kryv`, or `~/.config/kryv` | The keychain | The key that ties an account to this computer. It only exists with an account. Do not copy it or keep it in a repository of settings. |
| `~/.config/dev.kryv.desktop` | `~/Library/Application Support/dev.kryv.desktop` | Appearance and place of the window |
| `~/.local/share/dev.kryv.desktop` | `~/Library/WebKit` | Data of the browser engine |

`KRYV_HOME` changes the first one in every system.
