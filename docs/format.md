# Vault and backup format

A vault is one SQLite file, `vault.db`, in the Kryv folder (`%LOCALAPPDATA%\Kryv`, or `KRYV_HOME`).
A backup made with `kryv export` or the application is the same format with the device-specific
tables emptied. This document describes format version 1, schema version 4.

## File

- SQLite 3 database, `application_id` = `0x4b525956` ("KRYV"), `user_version` = schema version.
- Opened with `journal_mode=WAL`, `synchronous=FULL`, `secure_delete=ON`, `foreign_keys=ON`,
  `trusted_schema=OFF`. While it is open, `vault.db-wal` and `vault.db-shm` sit next to it.
- Before SQLite sees a file, Kryv reads its first 100 bytes and refuses it unless the SQLite magic and
  the application id are there, or it is a vault of an early build whose application id is still only
  in the write-ahead log. A higher `user_version` than the build knows is refused without writing,
  and so is a schema with any object that the migrations did not create.
- Schema changes are migrations in `crates/kryv-vault/src/migrations`, applied in order. Released
  migrations never change. Every format change comes with a fixture of the previous format and a test
  that opens it (`crates/kryv-vault/tests/fixtures`).
- Opening a vault applies the pending migrations, before it is unlocked, in one transaction: a failure or a
  crash leaves either the old format or the new one, with every record. Before that, Kryv
  writes a complete copy of the vault next to it, `before-format-VERSION-TIME-RANDOM.db`, and changes nothing if
  it cannot. An older build refuses the new format but opens that copy. It opens with the password of
  that day, so delete it when you no longer need it; `kryv doctor` mentions it.

## Keys

| Key | Source | Use |
| --- | --- | --- |
| Vault key | 32 random bytes, created once | Root of every other key; never stored in clear |
| Password key | Argon2id(password, salt, cost from `kdf_params`) | Wraps the vault key |
| Recovery key | 32 random bytes, shown once | HKDF-SHA256 with `kryv/v1/recovery-kek` wraps the vault key |
| Record key | HKDF-SHA256(vault key, `kryv/v1/records`) | Encrypts every record |
| Index key | HKDF-SHA256(vault key, `kryv/v1/blind-index`) | HMAC-SHA256 blind indexes |
| Secret Key | 16 random bytes, only with an account | Mixed into the key of the copy on the server |
| Server key | HKDF-SHA256(Argon2id(password), salt = Secret Key, `kryv/v1/sync-kek`) | Wraps the copy of the vault key on the server |
| Sent record key | HKDF-SHA256(vault key, `kryv/v1/sync-records`) | Encrypts what is sent |
| Chain key | HKDF-SHA256(vault key, `kryv/v1/sync-chain`) | HMAC-SHA256 of each link |
| Id key | HKDF-SHA256(vault key, `kryv/v1/sync-ids`) | HMAC-SHA256 of the ids that the server sees |

`kdf_params` is 30 bytes: version `1`, a reserved `0`, then memory in KiB, passes and lanes as
little-endian `u32`, then a 16-byte salt. Accepted costs are 64 MiB to 1 GiB, 3 to 64 passes and 1
to 4 lanes; anything else is refused before any derivation.

## Encryption

Every encrypted value is `nonce (24) || ciphertext || tag (16)`, XChaCha20-Poly1305 with a random
nonce.

- `vault_header.wrapped_vk`: the vault key under the password key, with associated data
  `kryv/v1/wrap/password || kdf_params`, so changing the cost or salt makes it unreadable.
- `vault_header.recovery_wrapped_vk`: the vault key under the recovery key, associated data
  `kryv/v1/wrap/recovery`. A version byte (`1`) comes before each wrapped key.
- Records: the associated data starts with `kryv/v1/record`, then the table name, the record id and
  its revision, then every column stored in clear (parent id, timestamps, deletion flag, blind
  indexes). Each part is length-prefixed. Moving a payload to another row, another revision or
  another parent makes it fail to open.

The plaintext of a record is a version byte (`1`) followed by `tag (1) | length (u32 LE) | bytes`
fields in increasing tag order. Unknown tags are an error, so a newer field needs a migration.

## Tables

| Table | In a backup | Holds |
| --- | --- | --- |
| `vault_header` | Yes | Format version, `kdf_params`, both wrapped keys, creation time |
| `project` | Yes | Name, remote, first commit, delivery mode; `remote_idx` and `root_commit_idx` are blind indexes |
| `env_file` | Yes | Path of the file inside the project |
| `variable` | Yes | Key, value, description, whether it is secret |
| `variable_version` | Yes | Earlier values of a variable |
| `project_location` | No | Folder of a project on one device |
| `env_file_state` | No | Digest of a file as Kryv last wrote it on one device |
| `scan_root` | No | Folders that the application watches |
| `audit_event` | No | What happened, without values |
| `sync_account` | No | The account, its session, the Secret Key and the last link, all encrypted |
| `sync_state` | No | Revision of each record that the server has |
| `sync_conflict` | No | The value of this device for a variable that another one changed too |
| `sync_sending` | No | The group that was being sent: the hash of its link and the revision of each record |

Ids are random 16-byte values, and timestamps are Unix milliseconds. A backup is written with
`VACUUM INTO`, emptied of the device tables and switched to `journal_mode=DELETE`, so that it is one
self-contained file. Importing decrypts and checks every record, the database integrity and the schema
before it replaces anything, and empties the device tables again, in case the file was not made by an
export.

## Session

`session` holds the vault key encrypted with a random session key, together with the start and end
of the session, under associated data `kryv/v1/session || wrapped_vk`. The session key is kept in
Windows Credential Manager as `Kryv/session/<device id>`, for the logon session only. Locking deletes
both. The device id is in the `device` file.

## What is sent to a server

Only with an account. Integers are little-endian, and hashes are SHA-256.

**Wrapped keys**, 178 bytes: version `1`, a byte that says whether a Secret Key is needed, `kdf_params` with
its own salt, the vault key under the server key, and the copy under the recovery key. The associated data of
the first one is `kryv/v1/wrap/server`, that byte, `kdf_params`, the other copy and the id of the account. So a
server cannot change the cost, that byte or mix copies: it only makes them fail. It can wrap a vault of its own
under a password that it guessed, which is why the user has to confirm that no Secret Key is needed. A cost
below the minimum of Kryv, or above 256 MiB, 64 passes or 4 lanes, is refused.

**Record.** The plaintext has the fields of any other record: type, id, project, parent, date, contents, and
zeros up to a multiple of 256 bytes. The contents are those of the local record. The associated data is
`sync_record`, the id that the server sees, the revision in the server, the account, the project that the
server sees and the flags. That id is the first 16 bytes of HMAC-SHA256(id key, type || id).

**Link.** `KL`, version `1`, account (16), number (8), hash of the previous link (32), device (16), date (8) and
count (4), and for each record its id (16), project (16), revision (8), flags (1) and the hash of its encrypted
contents (32). The flags are deleted `1`, previous value `2` and removed from the server `4`. The code of a link
is its HMAC-SHA256 under the chain key, and its hash is that of the link followed by its code. The first one
follows 32 zeros.
