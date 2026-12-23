# Vault and backup format

A vault is one SQLite file, `vault.db`, in the Kryv folder (`%LOCALAPPDATA%\Kryv`, or `KRYV_HOME`).
A backup made with `kryv export` or the application is the same format with the device-specific
tables emptied. This document describes format version 1, schema version 3.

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
  crash leaves either the old format or the new one, with every record. There is no way back and no copy
  of the old format is made, so an older build refuses the vault from then on. To keep that option, copy
  `vault.db` with Kryv closed before updating.

## Keys

| Key | Source | Use |
| --- | --- | --- |
| Vault key | 32 random bytes, created once | Root of every other key; never stored in clear |
| Password key | Argon2id(password, salt, cost from `kdf_params`) | Wraps the vault key |
| Recovery key | 32 random bytes, shown once | HKDF-SHA256 with `kryv/v1/recovery-kek` wraps the vault key |
| Record key | HKDF-SHA256(vault key, `kryv/v1/records`) | Encrypts every record |
| Index key | HKDF-SHA256(vault key, `kryv/v1/blind-index`) | HMAC-SHA256 blind indexes |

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
