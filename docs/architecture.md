# Architecture

The parts of Kryv, and how accounts and synchronization work. The formats are in
[Vault and backup format](format.md), and what is protected in the [threat model](../SECURITY.md).

## Parts

Kryv is a Rust workspace with a page in Svelte. Nothing connects to the network until the user signs in
to an account, or asks for new versions.

| Part | Does |
| --- | --- |
| `kryv-crypto` | Keys, Argon2id and authenticated encryption. No input or output. |
| `kryv-vault` | The encrypted SQLite file: records, revisions, history and migrations. |
| `kryv-project` | Recognizes projects, reads git and watches folders. |
| `kryv-inject` | Reads and writes env files, and starts programs with variables. |
| `kryv-platform` | Calls to the operating system. The only crate with `unsafe`. |
| `kryv-sync` | The client of the server, and the only crate that uses the network. It cannot decrypt anything. |
| `kryv-update` | Checks the signed list of versions, and downloads an installer. It knows nothing about the vault. |
| `kryv-core` | Use cases, for both programs. |
| `kryv-cli`, `app` and `ui` | The `kryv` command, and the desktop application with its page. |

Values reach a program or the page only when the user asks for them, and the vault is opened for each
operation and closed again.

## Accounts and synchronization

**Status: built, not reviewed by anybody else, and there is no public server.** The server is a Spring Boot
service with PostgreSQL in its own repository, which has its API (OpenAPI), its threat model and its
decisions.

### Principles

1. Synchronization is optional. Without an account everything works, and no network code runs.
2. Who the user is and what can be decrypted are separate. Signing in gives access to ciphertext. Only the
   master password with the Secret Key, or the recovery key, opens it, and none of them leaves the computer in
   any form, not even as a hash.
3. The server is not trusted with contents, nor with being honest about them. It can refuse to serve, and
   the clients notice if it does anything else, with the limits that are written below.
4. The local vault is the one that counts, and works without network. The server is a meeting point for
   devices, not a backup: `kryv export` is still the backup.
5. A plan limits only what the server does. See [Plans](plans.md).

### Signing in

There are no passwords of our own. A second password would be a second thing to steal, and people would use
the master password for it. The user signs in with GitHub, with a passkey or, in an emergency, with a recovery
code, always in the browser of the system: Kryv never shows a sign-in page itself.

1. The client makes a verifier, its SHA-256 challenge and a `state`, listens on a random port of
   `127.0.0.1`, and opens `/v1/auth/start` with them, the public key and the name of the device.
2. For GitHub, the server sends the browser there with its own `state`, tied to the browser by a cookie, and
   PKCE. GitHub returns to the server, which holds the client secret. It is never in the programs.
3. The server asks GitHub who the user is and discards the token at once.
4. The server shows the name of the device and the account, and asks the user to confirm. It then sends
   the browser to the local port with a code that works once and for one minute.
5. The client exchanges the code with the verifier and a signature of the device key. Another program that
   sees the code cannot use it.

**The account is the numeric id of GitHub**, never the user name, because a name can be changed and then
taken by another person. Kryv asks for no scope, so it never sees email addresses, repositories or
organizations.

A signed-in user can add passkeys. GitHub can be disconnected when two of them are left, or one and a
recovery code. The device flow, where the user copies a code to a page, is left out: it is what attackers use
to have somebody approve a device that is not theirs.

### Devices

Each device makes an Ed25519 key pair when it signs in. The private key is protected for the user and the computer
(DPAPI in Windows, a key of the settings folder with the id of the machine in Linux, and one of the keychain in macOS) and then encrypted in the vault, in a table that backups leave out. So neither a copied data folder
nor an unlocked backup is a device.

- **Each request is signed** over its method, path, body hash, time, a number used once and the token, so a
  stolen token is worth nothing without the key.
- A session has an access token of 15 minutes and a refresh token that changes each time. Using an old
  one ends the session of the device. The first design had only the short one and a challenge; the second
  one was added so that a copy of a token is noticed.
- Revoking a device takes effect on its next request. It needs a recent sign-in, as do deleting the
  account and changing the ways to sign in, so an unlocked and forgotten computer is not enough.
- With no room for another device, signing in shows the ones that there are and offers to replace one.

Revoking stops a device from receiving anything new. **It does not erase what it has**, so values that a lost
device could read have to be changed where they are used, and Kryv says so. It also had the vault key, which
opens a stolen copy of the server. That is why Kryv then offers to change it.

### Changing the vault key

```text
computer                                server
  new vault key, Secret Key, recovery key
  the user saves them
  receives what is new        <------   chain N
  everything, encrypted again ------>   chain N+1, apart; nobody else sees it
  "replace N"                 ------>   checks that N has not grown, and swaps chain and keys at once
  encrypts its own vault again
```

- **It is a decision of the user** and not automatic, because it makes new secrets that have to be saved. The
  reminder stays until this computer makes a change of its own. A change that comes from another computer does
  not end it, because the removed one may have received that change too.
- **Nothing changes until both secrets are saved.** The password is the same.
- **The server swaps everything in one transaction**, and only if nobody sent anything in the meantime;
  otherwise the computer receives that and starts again. Requests name the number of the key that they use, and
  the ones of the previous key are refused. The previous contents are deleted.
- **A cut at any point leaves a vault that opens and a way to go on.** Before the swap, the server forgets what
  was sent after a day, and the user continues the change or forgets it. After it, the computer finds that the
  server already has its key, and finishes. If it finds another key, its own change is over and it asks for the
  secrets of the other one. See [format.md](format.md).
- **The other computers cannot learn the new key by themselves**, because anything that they could do, the
  removed one could do too. They ask for the password of the account and the new Secret Key, once. What they
  had not sent is kept and sent under the new key.
- With two computers changing it at once, one wins. The other drops its own change, whose secrets are then
  worth nothing, and asks for the ones that the first one showed.
- The new contents are wrapped with the password of the computer that makes the change. If another computer had
  changed the password or the Secret Key of the account, Kryv says so and stops once, before replacing them.
- A user who has the new recovery key and not the new Secret Key chooses a password, and the account gets another
  Secret Key.
- Everything is sent again, so the server counts again from zero the days that it keeps previous values.

What it does not do:

- It does not protect what the removed device already had, or received with an earlier copy of the server.
- A server that helps the removed device can hide the change from the other computers. They go on with the
  previous key and tell nobody, so look at `kryv account` in each one after changing it.
- A computer that accepts the new key is like a new one: it cannot know whether the server gave it the last
  state under that key. What it had itself is not lost.
- Backups and copies made before open with the previous secrets.
- A removed device that can still sign in to the account can put a key of its own there, as anyone who can sign
  in. The other computers refuse the Secret Key that they already had, which it knows, so the user has to notice
  that nobody showed a new one. A Secret Key from before that one is not recognized. Close its ways to sign in too.
- If the server goes back to a backup from before the change, the computers that changed refuse it, as any other
  server that goes back. Deleting the account and turning it on again from one of them is the way out.

### The Secret Key

The server has the vault key wrapped by the password. Whoever steals its database could try passwords on
their own hardware without limit. Argon2id makes each attempt expensive but does not save a weak password. So
the key that wraps it also needs 128 random bits, created on the first device:

```text
KEK for the server = HKDF-SHA256(Argon2id(password), salt = Secret Key, info = "kryv/v1/sync-kek")
```

**It is optional and on by default.** It is stored before it is sent, so an interruption never leaves the
account with a key that the vault does not know. Until the user says that it is saved, the account warns about
it, because another one can always be created. It is shown once, with a kit to save or print, and the user has to
say that it is kept. A new computer asks for it. Losing it is not losing the vault: the recovery key opens it
alone. Turning it off needs a password that passes a stricter test, because it is then the only barrier, and
so does any later password.

A server could say that the account has no Secret Key and hand over a vault of its own, wrapped by a password
that it guessed. It would read whatever is added to that vault. So a new computer does not take its word: the
user has to say that there is none.

The key is stored in the local vault before the server receives anything. If the answer is lost, Kryv asks what
the server has, and otherwise sends it again later, so the key on the screen is always the right one.

It only affects the copy on the server. The local vault and the backups keep opening with the password alone.

### What the server stores

| Data | Seen by the server |
| --- | --- |
| Provider, numeric id and user name | In clear |
| Public keys, names and dates of the devices | In clear |
| Passkeys: public key, name, counter | In clear |
| Vault key wrapped twice, with its Argon2id cost and salt, and whether it needs a Secret Key | Only wrapped |
| Record: a keyed hash of its id and of the id of its project, revision, size, whether it was deleted or is a previous value | In clear |
| Record: its type, parent, names, paths, remotes, values, descriptions and date | Encrypted |

The ids are hashed because the one of a project is also in its folder, where other people can see it. The
contents are padded to multiples of 256 bytes, so that the size says little about a value. What still shows is
how many projects and records there are, how large they are and when they change.

Projects, env files, variables and their previous values synchronize. The folders of each computer, the
digests of written files, the watched folders and the audit events stay where they are.

### Changes and conflicts

Each device keeps, for each record, the last revision that the server confirmed. A device sends a group of
changes, which the server accepts whole or not at all, and only on top of the last one. Otherwise the device
receives first and tries again. For each record that arrives:

- Same contents, or only one side changed: nothing to decide.
- Both changed the same variable: **nobody wins silently**. The one from the server is the current value, the
  local one goes to its history, and the conflict is shown until the user chooses.
- One deleted and the other changed: the change stays, because deleting again is easy and guessing a value is
  not.
- Both changed the same project or file: the notes are joined, a project that keeps its values out of files goes
  on doing so, and for its name, remote and path the ones of the server stay. How many were replaced is shown.
- Two devices added the same file or the same variable: they become one, with a conflict if the values differ.

Clocks decide nothing between devices. They are only shown.

The value that a device had always goes to its history when another one replaces it, whether or not the server
still has it. A deleted project whose last values the server had forgotten is restored with what there is, and
the variables that may be out of date are named. When a change brings back a project or a file that was deleted,
the variables whose last value is not known for sure stay deleted, and are named too.

New wrapped keys that got no answer are kept, with their Secret Key, and sent again until the server has them or
shows newer ones of another device. In that case the vault remembers that the password and the Secret Key of
here are not the ones of the account, and says so until the user creates another Secret Key.

A group is written down before it is sent. If the answer is lost, the device recognizes its own changes when they
come back, instead of taking them for the ones of another. There is one exception: if another computer changed the
vault key before that, and the record was modified here once more, it can show a conflict that is not one, or bring
back something that was deleted here. Nothing is lost.

### A server that lies

Encryption stops the server from reading or inventing records, but not from serving old ones, hiding some, or
showing each device a different story. To notice it, changes form a chain: each group has a link with its
number, the hash of the previous link, and the id, revision, flags and hash of each record, under a code
(HMAC-SHA256) whose key comes from the vault key.

- A device remembers the last link that it saw. It refuses a chain that does not continue it, or that
  skips, repeats, reorders or changes something. It stops synchronizing, says why, and the vault stays as it
  was.
- Every record has to match its last link, and be there. The only ones that can be missing are previous
  values, because the plan decides how long they are kept. **A server can hide those without being noticed.**
- A new device checks that the chain is complete. **It cannot know whether there is a more recent one**, so
  it shows the date of the last change. This has no solution without another device.
- Two devices that are shown different stories notice it only when the server tries to join them.

### A new computer

1. The user signs in and names the device.
2. Kryv receives the wrapped keys and asks for the master password and the Secret Key, or for the recovery key
   alone.
3. It creates a local vault under that password, receives the records and checks the chain.
4. The projects appear. A folder with the same remote or first commit is suggested, as when a backup is
   restored, and nothing is written until the user accepts.

If the computer already has the vault of another account or another key, it is put aside under another name,
after asking. Two different vaults are never mixed.

### Open questions

- **Notices of new devices.** The list shows them, but nothing calls attention to one.
- **The key of the updates and the certificate**, which do not exist yet. The code that needs them does.
- **An external review** of the protocol, before opening it to other people.
