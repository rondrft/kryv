# Kryv

Kryv is a local-first vault for the private files of your projects, such as `.env`,
`.env.local` and `.env.production`. It is organized by project and environment, and
everything it stores is encrypted on your machine.

## Status

Early development. The command-line tool works on Windows; there is no application yet. The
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

Planned: a desktop application and optional end-to-end encrypted sync.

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

kryv export backup.kryv     # encrypted; opens with the same password or recovery key
kryv import backup.kryv
```

`kryv --help` lists every command, option and exit code. The vault lives in
`%LOCALAPPDATA%\Kryv`, or in `KRYV_HOME` if it is set.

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
C++ workload. The toolchain version is pinned in `rust-toolchain.toml`.

```sh
cargo test --workspace
cargo build --release       # target/release/kryv
```

The parser and the payload decoder have fuzz targets, which use a pinned nightly toolchain. On
Windows, run them from a Developer PowerShell, which puts the sanitizer library in `PATH`:

```sh
cargo install cargo-fuzz
cd fuzz
cargo fuzz run dotenv       # or payload
```

## Security

See [SECURITY.md](SECURITY.md) for the threat model and how to report a vulnerability.

## License

Licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT),
at your option. Contributions are accepted under the same terms.
