# Architecture

What exists today, and the design of the next phase. The formats are in
[Vault and backup format](format.md), and what is protected in the [threat model](../SECURITY.md).

## Today

Kryv is a Rust workspace with a page in Svelte. Nothing connects to the network.

| Part | Does |
| --- | --- |
| `kryv-crypto` | Keys, Argon2id and authenticated encryption. No input or output. |
| `kryv-vault` | The encrypted SQLite file: records, revisions, history and migrations. |
| `kryv-project` | Recognizes projects, reads git and watches folders. |
| `kryv-inject` | Reads and writes env files, and starts programs with variables. |
| `kryv-platform` | Calls to the operating system. The only crate with `unsafe`. |
| `kryv-core` | Use cases. The only crate that the programs use. |
| `kryv-cli`, `app` and `ui` | The `kryv` command, and the desktop application with its page. |

Values reach a program or the page only when the user asks for them, and the vault is opened for each
operation and closed again.

## Phase 4: accounts and synchronization

**Status: design. None of it exists yet.** It ends when a formatted computer recovers every project after
signing in and entering the master password.

### Principles

1. Synchronization is optional. Without an account everything works as today.
2. Who the user is and what can be decrypted are separate. Signing in gives access to ciphertext; only the
   master password or the recovery key opens it, and neither leaves the computer in any form, not even as a
   hash.
3. The server is not trusted with contents, nor with being honest about them. It can refuse to serve, and
   the clients have to notice if it does anything else.
4. The local vault is the one that counts. The server is a meeting point for devices, not a backup:
   `kryv export` is still the backup.

A new crate, `kryv-sync`, holds the client and is the only one that uses the network. It receives records
already encrypted from `kryv-core` and cannot decrypt them. The server is a Spring Boot service with
PostgreSQL, in its own repository.

### Accounts

**No passwords of our own.** A second password would be a second thing to steal, and people would use the
master password for it.

**First, GitHub.** The browser of the system opens; the application never shows a sign-in page itself.

1. The client makes a verifier and its SHA-256 challenge, listens on a random port of `127.0.0.1`, and
   opens `/v1/auth/github` with the challenge and the port.
2. The server sends the browser to GitHub with a random `state`, tied to the browser by a cookie, and
   PKCE. GitHub returns to the server, which holds the client secret. It is never in the programs.
3. The server exchanges the code, asks GitHub who the user is, and **discards the token at once**.
4. The server shows the name of the device and asks the user to confirm. It then sends the browser to
   the local port with a code that works once and for one minute.
5. The client exchanges that code, the verifier and its device key for a session. Another program that
   sees the code cannot use it without the verifier.

The device flow, where the user copies a code to a page, is left out: it is what attackers use to
have somebody approve a device that is not theirs. A computer without a browser can wait until there
is a real need.

**Scopes: none.** Without any, GitHub allows reading only the public profile, which has all that is
needed. Kryv never asks for email addresses, repositories or organizations.

**The account is the numeric id of GitHub**, never the user name, because a name can be changed and then
taken by another person. The server keeps the pair `(provider, id)`, and the name only to show it.

**Then, passkeys.** A signed-in user adds one or more. They work on the site of the service, in the same
browser flow, so step 2 changes and nothing else does. Once there are two, or one and a recovery code, the
user can disconnect GitHub, so losing that account does not lose this one. The WebAuthn extension that
derives keys (PRF) could replace the master password some day; it is out of this phase.

### Devices

Each device makes an Ed25519 key pair when it signs in. The private key is stored encrypted in the vault,
in a table that backups leave out, and is not exportable from the programs. The server keeps the public
key, a name that the user can change, and the dates of the first and last use.

- A session is a token of 15 minutes tied to the key. **Each request is signed** over its method, path,
  body hash, time and a number used once, so a stolen token is worth nothing. There is no long-lived token:
  to renew the session the device signs a challenge, which needs the vault unlocked.
- **List.** Every device sees all of them, with the last use and which one is itself.
- **Adding one** notifies the others, and shows until somebody dismisses it.
- **Revoking** takes effect on the next request. It needs a recent sign-in, so that an unlocked and
  forgotten computer cannot expel the others.

Revoking stops a device from receiving anything new. **It does not erase what it already has**, and
whoever has its vault unlocked has the vault key. So revoking a lost device offers to change the vault key:
a device encrypts every record again under a new one and sends them as a single change, and the others
ask for the password the next time. Values that the lost device could read have to be changed where
they are used, and the interface has to say so. Changing the vault key does not exist in the local vault
yet and comes before this.

### What the server stores

| Data | Seen by the server |
| --- | --- |
| Provider, numeric id and user name | In clear |
| Public keys, names and dates of the devices | In clear |
| Vault key wrapped by the password, with its Argon2id cost and salt | Only wrapped |
| Vault key wrapped by the recovery key | Only wrapped |
| Record: random id, id of its project, revision, size, date, whether it was deleted | In clear |
| Record: its type, parent, names, paths, remotes, values and descriptions | Encrypted |
| Blind indexes | Not sent |

A record is encrypted again for sending, under a key of its own purpose derived from the vault key. The
columns that are clear in the local file, such as the type, the parent and the blind indexes, go inside.
The id of the account, that of the record and its revision are the associated data. The contents are
padded to multiples of 256 bytes, so that the size says little about a value.

The id of the project stays in clear because the server has to count projects and fetch a single one. It
is random and is not the `kryv-id` of the folder. What still shows is how many projects and records there
are and when they change.

`project`, `env_file`, `variable` and `variable_version` synchronize. The folders of each computer,
the digests of written files, the watched folders and the audit events stay where they are.

### Changes and conflicts

Concurrency is optimistic and per record. Each device keeps, for each record, the last revision that the
server confirmed, in a new table that backups leave out.

1. A device sends a record with its new revision and the one that it started from.
2. The server accepts it only if that is still the current one, and adds it to the list of changes of
   the account, which gives it a sequence number.
3. Otherwise it answers with the current record, and nothing of the request is applied. A request
   is a transaction, so half a change of a file never arrives.

After a refusal, the device receives the new record and compares:

- Same contents: nothing to do.
- Only one side changed since the common revision: that one stays.
- Both changed the same variable: **nobody wins silently**. The one from the server stays as the current
  value, the local one goes to its history, and the project shows a conflict until the user chooses. The
  chosen value is a new change with a higher revision.
- One deleted and the other changed: the change stays, because deleting again is easy and guessing a
  value is not.

A deletion is a record without contents, kept for at least 180 days. A device that comes back after longer
receives everything again instead of a list of changes.

Clocks decide nothing. They are only shown.

### A server that lies

Encryption stops the server from reading or inventing records, but not from serving old ones, hiding some,
or showing each device a different story. To notice it, changes form a chain: each accepted request
carries the hash of the previous one, the hashes of its records and a code (HMAC-SHA256) under a key derived
from the vault key.

- A device remembers the last link that it saw. If the server offers a chain that does not contain it,
  the device stops synchronizing and says why.
- A new device checks that the chain is complete and that the records match it. **It cannot know whether
  there is a more recent one**, so it shows the date of the last change and the device that made it.
  This limit has no solution without another device.

This also covers, for synchronized vaults, what the threat model lists today as not protected about old
copies and deleted rows, as long as the attacker does not control the device.

### API

JSON over HTTPS with TLS 1.3, under `/v1`. Binary data is base64url. Times are Unix milliseconds. Every
response has `Cache-Control: no-store`.

| Request | Does |
| --- | --- |
| `GET /v1/auth/github?challenge=&port=` | Starts signing in, in the browser |
| `GET /v1/auth/github/callback` | Return from GitHub |
| `POST /v1/auth/devices` | Exchanges the code and verifier, and registers the device key |
| `POST /v1/auth/challenge`, `POST /v1/auth/session` | Renews a session by signing |
| `GET /v1/account` | Account, plan, limits and what is used |
| `DELETE /v1/account` | Deletes everything. Needs a recent sign-in |
| `GET /v1/devices` | Lists devices |
| `PATCH /v1/devices/{id}`, `DELETE /v1/devices/{id}` | Renames or revokes one |
| `GET /v1/keys`, `PUT /v1/keys` | Wrapped keys. Replacing them names the version that is replaced |
| `POST /v1/sync/push` | Sends changes |
| `GET /v1/sync/pull?cursor=&limit=` | Changes after a sequence number |
| `DELETE /v1/projects/{id}` | Stops synchronizing a project and deletes it from the server |

```http
POST /v1/sync/push
Authorization: Bearer <session>
Signature: <Ed25519 over the request>
Idempotency-Key: <random>

{
  "previous": "<hash of the last link>",
  "link": "<code of this one>",
  "records": [
    { "id": "…", "project": "…", "base": 4, "rev": 5, "deleted": false, "payload": "…" }
  ]
}
```

```http
200 { "cursor": 812 }
409 { "error": "conflict", "records": [ { "id": "…", "rev": 5, "payload": "…" } ] }
```

| Status | `error` | Meaning |
| --- | --- | --- |
| 401 | `session`, `revoked` | Renew it, or sign in again |
| 402 | `limit` | The plan does not allow more. Says which limit, and reading still works |
| 409 | `conflict`, `chain` | Receive first |
| 413 | `too_large` | Over 64 KiB for a record, or 1 MiB or 500 records for a request |
| 429 | `slow_down` | With `Retry-After` |

An `Idempotency-Key` repeated within a day returns the first answer, so a device can repeat a request whose
answer it did not receive. Errors never repeat what was sent, and logs have ids and sizes only.

### A new computer

1. The user signs in and names the device.
2. The client receives the wrapped keys and asks for the master password, and the Secret Key if there is
   one. With the recovery key it needs neither.
3. It receives the records, checks the chain and creates a local vault.
4. The projects appear. The folders are matched as when a backup is restored, and nothing is written until
   the user accepts.

### Additions to the threat model

| Threat | Answer | What remains |
| --- | --- | --- |
| The database of the server is stolen | Only ciphertext and wrapped keys | Guessing the master password without limit. See the open question |
| The server is malicious | Chain of changes, no trust in its answers | Refusing service, metadata, old data for a new device |
| The GitHub account is stolen | It gives ciphertext and no key. The other devices are told | Deleting the account or revoking devices: both need a recent sign-in, and the local vaults stay |
| A session is stolen | It is tied to the device key and lasts 15 minutes | Nothing without the key |
| A device is stolen | Revoking it, and changing the vault key | What it already had, if it was unlocked or its password is guessed |
| Somebody is tricked into approving a device | No device flow, confirmation with the name, notice in the others | They still need the master password |
| Another user of the server | Every query is limited to the account of the session, checked by tests | Errors in the server |
| A malicious update of the client | Signed releases, which come before this phase | Whoever controls the signing key |

Not protected: when and how much somebody works, which can be seen from the dates, and the IP address,
which the server sees and keeps for 7 days at most to stop abuse.

### Open question: the Secret Key

> **To decide before writing any code of this phase**, because it changes what is stored on the first day.

The server will have the vault key wrapped by the password. Whoever steals its database can try passwords
on their own hardware without limit. Argon2id makes each attempt expensive, but does not save a weak
password. A Secret Key is 128 random bits that are created on the first device and mixed with the password:

```text
KEK for the server = HKDF-SHA256(Argon2id(password), salt = Secret Key, info = "kryv/v1/sync-kek")
```

Without it the wrapped key cannot be attacked, however weak the password is.

| Option | For | Against |
| --- | --- | --- |
| None | Only the password on a new computer | The security of the server is that of the weakest password |
| Mandatory | The strongest, and the same for everybody | Somebody who formats their only computer and did not keep it loses access |
| **Optional, recommended and on by default** | Protects whoever does not decide, and lets the others choose | Two paths to test and explain |

**Recommendation: optional, recommended and on by default.**

- It is created when synchronization is turned on, and shown together with the recovery key as one page to
  save or print. Any unlocked device shows it again.
- Losing it is not losing the vault: the recovery key opens it without the Secret Key. This is what makes it
  reasonable to have it on by default.
- Turning it off needs the master password, and a password that passes a stricter test than the local one,
  because then it is the only barrier. The interface says so in one sentence.
- It affects only the copy on the server. The local vault and the backups keep opening with the password
  alone, so the format does not change for those who do not synchronize.

What would change this recommendation: seeing in tests with real users that many lose both keys.

### Order of work

1. Changing the vault key in the local vault, with its migration and tests.
2. Signed releases and updates, because from here on there is something remote to attack.
3. `kryv-sync` against a server in memory: records, chain and conflicts, with property tests that mix the
   changes of several devices and a server that lies.
4. The server, with GitHub, devices and limits.
5. Passkeys.
6. An external review of the protocol, before opening it to other people.
