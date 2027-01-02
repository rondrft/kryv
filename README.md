# Kryv

Kryv is a local, encrypted vault for the private files of software projects: `.env`, `.env.local`,
`.env.production` and similar. These files are normally kept out of git, so they exist as
unencrypted copies on one disk, with no history and no backup. Kryv keeps them encrypted by project,
writes them back when they are needed, and can pass their variables to a program without writing them
to disk.

It consists of a command-line tool, `kryv`, and a desktop application. Everything works on one computer
without an account. An optional account keeps the vault, encrypted, in a server to use it from several
computers. There is no public server yet.

## Status

- **Beta.** There are no published releases yet. The vault format may still change, and each version opens
  the vaults of the earlier ones.
- **This project has not been externally audited.** Nobody outside of it has reviewed the cryptography or the code. Do
  not
  use Kryv as the only copy of a secret, or for secrets whose exposure you could not tolerate.
- **Synchronization is experimental and not audited either.** It needs a server that you run yourself. The local
  vault does not need it.
- **Windows and Linux.** Both were tested. In macOS the tests pass, and no person has used it.
- **The programs are not signed** with a certificate, so Windows and macOS warn about them.
  [docs/install.md](docs/install.md) says what to expect.
- **It never updates by itself.** A build from this source does not look for new versions.

## Security model

Kryv assumes an attacker who can read, copy or modify the vault file, but who does not control the
session of a user whose vault is unlocked.

It protects against:

- Reading a stolen disk or backup. Records use XChaCha20-Poly1305 under a random vault key, which is
  stored only wrapped: once with the master password, through Argon2id, and once with a recovery key.
- Changing, moving or swapping records without being noticed.
- Cloned or downloaded folders that try to run programs through git, or to pass for another project.
- With an account, a server that tries to read, change, reorder or roll back what the computers send.

It does not protect against:

- Programs running as the same user while the vault is unlocked. They can open it.
- Env files once `pull` has written them, or variables once `run` has passed them to a program.
- A weak master password. Argon2id only makes each guess slower.
- Replacing the vault, or a record, with an older valid copy, or deleting records.
- Old copies of the vault after a password change. They still open with the old password.
- With an account, a computer that you revoke. It receives nothing new, but keeps what it had. `kryv account new-key`
  changes the key, so that it cannot read what
  comes later either.

[SECURITY.md](SECURITY.md) has the complete threat model and its limits.

## Installation

There is nothing to download yet. [docs/install.md](docs/install.md) says how to check and install a release on each
system when there is one.

### Building from source

It needs the tools listed in [Building and testing](#building-and-testing).

**Both programs**

```sh
cd ui
pnpm install --frozen-lockfile
pnpm tauri build
```

In Linux this creates a deb and an AppImage, and in macOS an application and a dmg, in `target/release/bundle`.

In Windows it creates the installer in `target/release/bundle/nsis`. It is only signed if you
[give it a certificate](docs/signing.md). It needs no administrator rights, and gets WebView2 from
Microsoft if Windows lacks it. It installs the desktop application and the `kryv` command, and adds the
folder of the command to the `PATH` of the user unless "Add kryv to PATH" is unticked. Open a new terminal
afterwards.

**Command-line tool only**

```sh
cargo build --release -p kryv-cli
```

This creates `target/release/kryv`, or `kryv.exe` in Windows. Copy it to a folder in `PATH`.

## Quick start

Create the vault. `init` asks for a master password of at least 12 characters and shows the recovery
key, which is not shown again. Without the password or the recovery key, the data cannot be recovered.

```sh
kryv init
kryv unlock
```

The vault stays unlocked until 15 minutes pass without use, or until `kryv lock`.

Take a project in the folder `shop` with this `.env`:

```sh
DATABASE_URL=postgres://shop:fake-password@localhost/shop
API_TOKEN=fake-token-1
```

Add the project and store its files:

```sh
cd shop
kryv project add
kryv push
```

```text
Added shop [ID]. Next: `kryv push`.
.env (new)
  + DATABASE_URL
  + API_TOKEN
Stored in the vault.
```

Compare the files with the vault, write them from the vault, or run a program with the variables and
no file:

```sh
kryv status
kryv pull
kryv run -- npm start
```

Kryv prints the names of variables, never their values. Before `pull` writes a file it makes sure that
git ignores it, adding it to `.gitignore` if needed. It does not write a file that git tracks, and stops
if a file has changes that the vault lacks.

Make a backup, which is encrypted and opens with the same password or recovery key:

```sh
kryv export ../backup.kryv
```

On another computer, restore it and link a clone of the project:

```sh
kryv import ../backup.kryv
kryv unlock
kryv project link shop
kryv pull
```

`kryv status` also says what is missing or wrong according to `.env.example`. `kryv diff` compares two files or
projects, `kryv history` brings back a previous value, `kryv leaks` looks for the values of the project in its git
history, `kryv export --format` writes them for other programs, and `kryv doctor` checks the installation and the
vault.

`kryv --help` lists every command and exit code. [docs/usage.md](docs/usage.md) describes them in
detail.

## Synchronization

Experimental, and not audited.

```sh
kryv login --server https://sync.example
kryv sync
```

`login` opens the browser, connects the computer and shows a Secret Key, which another computer needs
together with the master password. The server receives only encrypted records. `kryv devices` lists and
removes computers, `kryv account` shows the plan and the conflicts, and `kryv logout` leaves the vault as it
is. The application has the same in its Account screen. [docs/usage.md](docs/usage.md#account) has the details.

## Projects

`kryv project add` writes a random id to `.git/kryv-id`, or to `.kryv-id` if the folder is not a
repository. The id identifies the project, so the folder can be renamed or moved. `.git/kryv-id` is
never committed; `.kryv-id` must not be committed or shared.

A new clone has no id. If its remote or its first commit matches a project in the vault, Kryv suggests
that project, but gives the folder nothing until the user links it, because anyone can copy a remote or
a history. A repository inside the folder of a project is a separate project.

## Desktop application and command line

Both use the same vault and the same session: unlocking or locking one does the same to the other. The
application shows the projects and their variables, saves and writes env files, makes and restores
backups, and changes the password. It can also watch folders and offer to write the files of a project
that was just cloned there. It never writes them without asking.

The vault is in `%LOCALAPPDATA%\Kryv` in Windows, `~/.local/share/kryv` in Linux and
`~/Library/Application Support/Kryv` in macOS. To use another folder, set `KRYV_HOME` to an absolute path. For
example, to try Kryv in PowerShell without touching the default vault:

```powershell
$env:KRYV_HOME = "$env:TEMP\kryv-trial"
kryv init
```

## Repository layout

| Path | Contents |
| --- | --- |
| [`crates/kryv-crypto`](crates/kryv-crypto) | Key hierarchy and authenticated encryption |
| [`crates/kryv-vault`](crates/kryv-vault) | Encrypted SQLite storage, history and audit log |
| [`crates/kryv-platform`](crates/kryv-platform) | Calls to each system, and the only `unsafe` code |
| [`crates/kryv-project`](crates/kryv-project) | Project identification and folder scanning |
| [`crates/kryv-inject`](crates/kryv-inject) | Env file parsing and writing, and running programs |
| [`crates/kryv-sync`](crates/kryv-sync) | The client of the server, and the only network code |
| [`crates/kryv-update`](crates/kryv-update) | The signed list of versions |
| [`crates/kryv-core`](crates/kryv-core) | Use cases shared by both programs |
| [`crates/kryv-cli`](crates/kryv-cli) | The `kryv` command |
| [`app`](app) | The desktop application (Tauri) and its installer |
| [`ui`](ui) | The interface of the application (Svelte) |
| [`fuzz`](fuzz) | Fuzz targets |
| [`docs`](docs/README.md) | Usage, vault format and development |

## Building and testing

Requirements:

- git
- [rustup](https://rustup.rs), which installs the toolchain pinned in `rust-toolchain.toml`
- In Windows, Visual Studio Build Tools with the C++ workload. In Linux, a C compiler and the libraries of
  [docs/development.md](docs/development.md#linux). In macOS, the command line tools of Xcode
- For the application, [Node.js](https://nodejs.org) and [pnpm](https://pnpm.io), in the versions that
  `ui/package.json` pins

Test the Rust code, from the root of the repository:

```sh
cargo test --workspace
```

Check and test the interface:

```sh
cd ui
pnpm install --frozen-lockfile
pnpm check
pnpm test
```

The tests use temporary folders and never open the default vault.
[docs/development.md](docs/development.md) covers the installer, the slow tests and fuzzing. For a review of the
cryptography, start with [docs/audit-package.md](docs/audit-package.md).

## Contributing

[ROADMAP.md](ROADMAP.md) says what is missing. [CONTRIBUTING.md](CONTRIBUTING.md) lists the checks to run and the
rules of the code. Report security
problems privately, as [SECURITY.md](SECURITY.md#reporting-a-vulnerability) explains, not in a public
issue.

## License

Licensed under either the [MIT license](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at
your option (`MIT OR Apache-2.0`). Contributions are accepted under the same terms.
