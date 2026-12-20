# Kryv

Kryv is a local-first vault for the private files of your projects, such as `.env`,
`.env.local` and `.env.production`. It is organized by project and environment, and
everything it stores is encrypted on your machine.

## Status

Early development. Only the core libraries exist; there is no application or command-line
tool yet. The cryptography has not been externally reviewed and the vault format may still
change, so do not use it for real secrets.

| Crate | Purpose |
| --- | --- |
| [`kryv-crypto`](crates/kryv-crypto) | Key hierarchy and authenticated encryption |
| [`kryv-vault`](crates/kryv-vault) | Encrypted SQLite storage, history and audit log |

Planned: project detection, a CLI with `kryv run -- <command>`, a desktop application and
optional end-to-end encrypted sync. Windows comes first.

## Building

Requires [rustup](https://rustup.rs) and, on Windows, the Visual Studio Build Tools with the
C++ workload. The toolchain version is pinned in `rust-toolchain.toml`.

```sh
cargo test --workspace
```

## Security

See [SECURITY.md](SECURITY.md) for the threat model and how to report a vulnerability.

## License

Licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT),
at your option. Contributions are accepted under the same terms.
