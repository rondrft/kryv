# Package for an audit

For whoever reviews the cryptography of Kryv from outside. **Nobody has done it yet.** This says what to look at, in
which order, how to run it, and what we would most like to know. It is about the client and the protocol; the server
has its own repository, [kryv-server](https://github.com/rondrft/kryv-server), with its
[threat model](https://github.com/rondrft/kryv-server/blob/main/docs/threat-model.md).

## Scope

| In this order | Lines of code, about | What is there |
| --- | --- | --- |
| `crates/kryv-crypto` | 1,700 | Every key and every encryption. No input or output. |
| `crates/kryv-vault`: `vault.rs`, `seal.rs`, `codec.rs`, `link.rs`, `rotation.rs`, `backup.rs`, `sync.rs` | 3,900 | What is encrypted with what, the associated data, the chain and the change of key |
| `crates/kryv-core`: `sign_in.rs`, `sync.rs` | 1,200 | The order of the steps with a server that lies |
| `crates/kryv-sync` | 1,900 | The signed requests, the tokens and the sign-in with the browser |
| `crates/kryv-platform` | 1,800 | Where the keys of a session stay, and all the `unsafe` |
| `crates/kryv-update` | 500 | The signed list of versions |
| In the server: signatures of the requests, sessions, `push` and the change of key | | |

Out of scope, unless something above depends on it: the interface, the installer, the rules of env files and git, the
plans, and the primitives themselves, which come from RustCrypto and dalek.

**If there is only time for one thing:** the change of the vault key with an account (`rotation.rs`, and "Changing the
vault key" in
[format.md](format.md#changing-the-vault-key)). It is the newest part, the one with most states, and the one where a
mistake
loses data or leaves a removed computer with access.

## Read first

1. [Threat model](../SECURITY.md#threat-model): what it promises and what it does not.
2. [Keys and formats](format.md): every key, label, associated data and byte.
3. [Accounts and synchronization](architecture.md#accounts-and-synchronization): the protocol and why it is so.
4. This page, from here on.

## Threat model, in short

The attackers:

1. Somebody with a copy of the vault file, of a backup or of the disk, for as long as they want. They must not read
   anything
   without the password or the recovery key, nor change a record without being noticed.
2. A server that is stolen, curious or hostile. It must not read anything, and what it forges, reorders, hides or
   brings back has to be
   noticed by a computer that already knew the newer state.
3. Whoever controls the GitHub account of the user. They get ciphertext, and can delete it or remove computers.
4. A computer that was removed from the account. It must not get anything new, and after the change of key it must not
   be
   able to read anything new, even together with the server.
5. A cloned repository, an example file or a backup made by somebody hostile.

Not an attacker, on purpose: a program that runs as the user while the vault is open.

What we accept, and a review should say if it is wrong: the local vault does not notice an older copy of itself, and
deleted rows
are not noticed either; a new computer cannot know that it was given an old state; the server sees sizes, times and
how many there are; a
weak password is only as strong as Argon2id makes it, when there is no Secret Key.

## Keys

```text
password --Argon2id(salt, cost)--> password key --wraps--+
recovery key (256 bits) --HKDF "recovery-kek"--> --wraps--+--> vault key (256 random bits)
                                                          |
  on the server: Argon2id(password), HKDF with the        |
  Secret Key (128 bits) as salt, "sync-kek" --wraps-------+
                                                          |
         HKDF-SHA256 of the vault key, with one label each:
           records       encrypts each row of the local vault
           blind-index   HMAC of remotes and first commits
           sync-records  encrypts each record that is sent
           sync-chain    HMAC of each link of the chain
           sync-ids      HMAC of the ids that the server sees
           sync-name     16 bytes that tell one vault key from another
           next-kek      wraps the vault key that replaces this one
```

Every label starts with `kryv/v1/`. Everything is encrypted with XChaCha20-Poly1305 and a random nonce of 192 bits.
Each device signs its requests with
an Ed25519 key, which has no relation with the vault key.

## Vectors

The expected values came from other programs, not from Kryv. A change in any of them would leave existing vaults or
accounts
without opening.

| What | Where | Source |
| --- | --- | --- |
| XChaCha20-Poly1305 | `aead.rs`, `xchacha20_poly1305_known_answer` | draft-irtf-cfrg-xchacha-03, A.3.1 |
| Argon2id, at the lowest cost | `kdf.rs`, `argon2id_known_answer_at_floor` | OpenSSL 4.1 |
| `records`, `blind-index`, and a blind index | `keys.rs`, `*_known_answer` | OpenSSL 4.1 |
| `sync-records`, `sync-chain`, `sync-ids`, `sync-name`, a public id and the code of a link | `sync.rs`, `sync_keys_known_answer` | OpenSSL 3.5 |
| The key of the copy on the server, from a password, a Secret Key and a cost | `sync.rs`, `server_key_known_answer` | OpenSSL 3.5 |
| Ed25519 | `sync.rs`, `signatures_follow_the_standard` | RFC 8032 |

For example, with a vault key of 32 bytes `42`:

```sh
openssl kdf -keylen 32 -kdfopt digest:SHA256 -kdfopt hexkey:$(printf '42%.0s' $(seq 32)) -kdfopt info:kryv/v1/sync-chain HKDF
# 00:FB:C4:F8:EA:B9:84:CC:84:33:A6:F8:FA:6E:34:C3:B0:50:0F:12:69:7E:AE:95:6A:C7:5F:34:34:F2:E2:81
```

`crates/kryv-vault/tests/fixtures` has a complete vault of each earlier format. They were made by the builds of then
with invented data, and
`lifecycle.rs` opens them; the password is there. The wrapped keys, a whole record and a link have no published vector
with a fixed
nonce, and it would be a good thing to ask for.

## Running it

[Building](../README.md#building-and-testing) lists the tools. In Linux there is a container with all of them
([development.md](development.md#linux)).

```sh
cargo test -p kryv-crypto -p kryv-vault                 # less than a minute
cargo test --workspace --all-features                   # everything that needs no server
cargo test -p kryv-vault --test tampering --test rotation
PROPTEST_CASES=1000000 cargo test --release -p kryv-crypto --lib --test records
```

With a server that runs in the same computer and a simulated GitHub, see
[tests with a server](development.md#tests-with-a-server):
`crates/kryv-core/tests/server.rs` and `crates/kryv-vault/tests/sync.rs` have the servers that lie. The
fuzzers are in [`fuzz`](../fuzz): `payload`, `backup`, `link`, `keys`, `answer`, `callback` and `update` are the ones
that read what an attacker writes.

To look at a vault, `KRYV_HOME` to an empty folder, `kryv init` and any SQLite program: the file is an ordinary
database, and only the
contents are encrypted.

## What we would most like to know

1. **The change of the vault key.** Is there any cut, repeated answer or lie of the server that loses a value, leaves
   two computers with different
   keys without noticing, or gives the new key to the removed one? `next-kek` comes from the current key: whoever has
   the current key and the local file while the change
   is not finished gets the next one. Is that acceptable?
2. **The Secret Key as the salt of HKDF.** The key of the copy on the server is
   `HKDF(salt = Secret Key, ikm = Argon2id(password))`. Does it
   hold what we say, that without the Secret Key no password can be tried, and that with it the cost is the one of
   Argon2id? Would it be better in the input?
3. **An account without a Secret Key.** The server can wrap a vault of its own under a password that it guesses. Is
   the question to the user
   enough?
4. **The chain.** Each link has an HMAC with a key that every device of the account knows, so a device can forge what
   another one wrote. We accept it for one person. Is there
   something that a removed device can do with it, together with the server, before the change of key?
5. **Associated data.** Does it cover everything that is in clear and matters, in the local rows, in what is sent and
   in the
   wrapped keys? Is there a pair of contexts that gives the same bytes?
6. **No commitment.** XChaCha20-Poly1305 does not commit to its key. Is there a place where a ciphertext that opens
   with two keys serves for something,
   for example the two copies of the wrapped vault key?
7. **Random nonces** under one key for the whole life of a vault. We count on 192 bits. Is there a case where the
   generator could repeat, such as a virtual machine that is copied?
8. **The cost of Argon2id.** About half a second, and never below 64 MiB with 3 passes. Is the floor right for a file
   that can be attacked without limit of time?
9. **Removing.** Is what the page says about a removed computer complete? Is there something else that it keeps?
10. **The local session.** In Linux its key is in the keyring of the user in the kernel. Is there something better
    without depending on a desktop?
11. **What is not noticed.** Older copies of the local vault and deleted rows. Is it worth a counter somewhere, and
    where?
12. **The metadata** that the server sees. Is there something in the sizes or the times that tells more than what we
    say?

## Known weak points

- Only the people who wrote it have reviewed it. There were several internal reviews, and each one found something.
- JavaScript cannot erase a text, so a password that was written in the application can stay in the memory of its page.
- The local protocol has version bytes, but no second version was ever needed, so that way was never tried with a real
  change of primitives.
- macOS compiles and nobody has run it. There, the key of a session that was not locked stays in the keychain, on the
  disk.
