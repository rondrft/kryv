# Kryv

Kryv is a local-first vault for the private files of your projects, such as `.env`,
`.env.local` and `.env.production`. It is organized by project and environment, and
everything it stores is encrypted on your machine.

## Status

Early development. The desktop application and the command-line tool work on Windows. The
cryptography has not been externally reviewed and the vault format may still change, so do not use
it for real secrets.

| Crate | Purpose |
| --- | --- |
| [`kryv-crypto`](crates/kryv-crypto) | Key hierarchy and authenticated encryption |
| [`kryv-vault`](crates/kryv-vault) | Encrypted SQLite storage, history and audit log |
| [`kryv-platform`](crates/kryv-platform) | Windows calls, and the only `unsafe` code |
| [`kryv-project`](crates/kryv-project) | Project identification and folder scanning |
| [`kryv-inject`](crates/kryv-inject) | Env file parsing and writing, and running programs |
| [`kryv-core`](crates/kryv-core) | Use cases shared by every interface |
| [`kryv-cli`](crates/kryv-cli) | The `kryv` command |
| [`kryv-app`](app) | The desktop application, over [its interface](ui) |

Planned: optional end-to-end encrypted sync.

## Usage

```sh
kryv init                   # create the vault and show the recovery key once
kryv unlock                 # until it goes unused for 15 minutes; `kryv lock` ends it now

cd my-project
kryv project add
kryv push                   # .env files -> vault
kryv pull                   # vault -> .env files
kryv status                 # what differs, by name and never by value
kryv run -- npm start       # pass the variables in memory, without writing them to disk

kryv password change        # asks for the current password or the recovery key
kryv export backup.kryv     # encrypted; opens with the same password or recovery key
kryv import backup.kryv
```

`kryv --help` lists every command, option and exit code. The vault lives in
`%LOCALAPPDATA%\Kryv`, or in `KRYV_HOME` if it is set.

### Desktop application

The application and the `kryv` command share the vault and the session, so unlocking or locking one
does the same to the other. Closing the window leaves Kryv in the notification area, where it keeps
watching the folders you chose and still locks itself after 15 minutes without use.

When a project from the vault is cloned into a watched folder, Kryv offers to write its files. It
never writes them without asking, and it cannot recognize a project while the vault is locked.

On Windows 11 the window is translucent. The Security screen has an Appearance section to choose the
material, Acrylic or Mica Alt, or solid colors. Kryv also uses solid colors on Windows 10 and while
"Transparency effects" is off in the Windows settings. These choices and the theme are kept in
`%LOCALAPPDATA%\dev.kryv.desktop\appearance.json`, outside the vault.

The installer works without administrator rights and puts the program in
`%LOCALAPPDATA%\Programs\Kryv`, apart from the vault. Updating keeps the vault and the settings,
closes Kryv if it is open, and refuses to replace a newer version. The uninstaller keeps them too,
unless you choose to delete them and confirm it. Both accept `/S` to run without any window, which
never deletes the vault. They only use the network to download WebView2 from Microsoft if Windows
lacks it.

### How projects are recognized

`kryv project add` writes a random id to `.git/kryv-id`, or to `.kryv-id` outside a repository,
so renaming or moving the folder changes nothing. Do not commit or share `.kryv-id`. A new
clone has no id: Kryv suggests a project with the same remote or first commit, but you link it
yourself with `kryv project link`, because anybody can copy a remote.

`kryv project scan FOLDER --depth N` remembers a root folder and lists the projects in it. Later
runs of `kryv project scan` search it again.

### Env files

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
- **Git.** `pull` adds the files to `.gitignore` and refuses to write one that git tracks.
- **Running programs.** `run` uses `.env` and then `.env.local`, or the files given with `--file`.
  They override inherited variables. Values come from the vault, not from the files on disk.

## Building

Requires git, [rustup](https://rustup.rs) and, on Windows, the Visual Studio Build Tools with the
C++ workload. The toolchain version is pinned in `rust-toolchain.toml`. On Windows both programs link
the C runtime statically (`.cargo/config.toml`), so users need no Visual C++ redistributable. Setting
`RUSTFLAGS` replaces that setting, so add `-C target-feature=+crt-static` to it when you set it.

```sh
cargo test --workspace
cargo build --release -p kryv-cli       # target/release/kryv
```

The application also needs [Node.js](https://nodejs.org) and [pnpm](https://pnpm.io), in the
versions that `ui/package.json` pins:

```sh
cd ui
pnpm install --frozen-lockfile
pnpm check && pnpm test
pnpm tauri dev              # run it
pnpm tauri build            # target/release/kryv-app.exe and its installer
```

The installer is in `app/installer`. Its images come from the logo of the application; after changing
it, run `powershell -ExecutionPolicy Bypass -File app\installer\images.ps1`.

#### Files that an update may change

The installer never opens the vault. In its folder, `%LOCALAPPDATA%\Kryv`, an update may only change
these files:

| File | Change | Why |
| --- | --- | --- |
| `kryv-app.exe`, `uninstall.exe` | Removed | The first installers put the program next to the vault, and it moves to its own folder. |
| `session` | Rewritten or removed, only if Kryv is open | Kryv renews it while you use it, and removes it when it expires. |
| `vault.db-wal`, `vault.db-shm` | Added, changed or removed, only if Kryv is open | SQLite keeps them while the vault is open. An empty one may stay if Kryv closes at that moment, and the next start removes it. |

`vault.db`, `device` and any other file stay identical, byte for byte. After the update, opening Kryv
may change `vault.db`: it finishes the changes that a crash left in `vault.db-wal`, and a new version
may upgrade the format.

`app\installer\tests\upgrade.ps1` checks this. It updates an older version 10 times with Kryv closed
and 10 times with it open, compares the size and SHA-256 of every file before and after, and stops at
the first change that is not in the table, leaving everything in place. It needs two installers of
"Kryv Test", a product apart from the real Kryv. Build the older one from an earlier commit, with a
lower `version` in the configuration:

```powershell
cd ui
pnpm tauri build --config ../app/installer/tests/config.json   # target\release\bundle\nsis
cd ..
powershell -ExecutionPolicy Bypass -File app\installer\tests\upgrade.ps1 -Old OLD.exe -New NEW.exe -Output FOLDER
```

The folder receives the records and the differences of each update. To compare any other two moments,
use `manifest.ps1`, next to it.

`app\installer\tests\tree.ps1 -Makensis PATH` checks that deleting the settings folder on uninstall
does not follow junctions out of it.

#### Slow tests and fuzzing

A weekly workflow, `.github/workflows/slow.yml`, runs the encryption and payload properties with a
million cases each and every fuzz target for 30 minutes. To run the properties locally:

```sh
PROPTEST_CASES=1000000 cargo test --release -p kryv-crypto --lib --test records
PROPTEST_CASES=1000000 cargo test --release -p kryv-vault --lib
```

The fuzz targets cover the env file parser (`dotenv`), the record payload decoder (`payload`), opening a
backup up to the password (`backup`), the files that identify a project (`signals`) and remote URLs
(`remote`). They use a pinned nightly toolchain. On Windows, run them from a Developer PowerShell,
which puts the sanitizer library in `PATH`:

```sh
cargo install cargo-fuzz --version 0.13.2 --locked
cd fuzz
cargo fuzz run -O dotenv       # or payload, backup, signals, remote
```

`cargo run --release -p kryv-core --example scale_vault -- HOME FOLDERS 200 5000` fills a new vault with
fake projects and prints how long the usual operations take. It leaves the vault unlocked; run
`kryv lock` with `KRYV_HOME` set to HOME, or delete HOME, when you are done.

## Security

See [SECURITY.md](SECURITY.md) for the threat model and how to report a vulnerability, and
[docs/format.md](docs/format.md) for the vault and backup format.

## License

Licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT),
at your option. Contributions are accepted under the same terms.
