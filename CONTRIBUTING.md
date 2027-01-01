# Contributing

Thank you for helping. Report security problems privately, as [SECURITY.md](SECURITY.md) explains,
not in a public issue.

Everybody follows the [code of conduct](CODE_OF_CONDUCT.md). The [roadmap](ROADMAP.md) says what is missing; for a large
change, open an issue before writing it.

## Before a pull request

Run what CI runs, in Windows or in Linux. It only starts by hand (see [README.md](README.md#building-and-testing) for the tools):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked
cargo deny --locked check
cargo deny --locked --manifest-path crates/kryv-crypto/Cargo.toml --config deny-vault.toml check
cargo deny --locked --manifest-path crates/kryv-vault/Cargo.toml --config deny-vault.toml check
cargo audit --deny warnings
cd ui && pnpm audit && pnpm check && pnpm test
```

If the change touches the synchronization, run also the [tests with a server](docs/development.md#tests-with-a-server).

## Rules

- Commits follow [Conventional Commits](https://www.conventionalcommits.org), one change each.
- Code, comments and documentation are in English. Comments explain why, not what.
- Tests use values that are obviously fake, such as `fake-value-1`. Never commit a real secret or
  one that looks real.
- Changing the vault format needs a migration that keeps every earlier vault openable, a fixture of
  the previous format and a test that opens it. [docs/format.md](docs/format.md) describes the format.
- `unsafe` lives only in `kryv-platform`, each block with a comment that says why it is sound. Every
  other crate has `#![forbid(unsafe_code)]`.
- The application commands are thin wrappers over `kryv-core`: no cryptography or vault logic in the
  application or the interface, and every input is validated on the Rust side.
- New dependencies need a reason. `kryv-crypto` and `kryv-vault` have their own, stricter
  `deny-vault.toml`, where each exception names one crate and why.
- Interface text is plain and short. The welcome tour keeps its text in `ui/src/lib/tour.ts`.

Contributions are accepted under the licenses in [README.md](README.md#license).
