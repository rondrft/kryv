# Releasing

`node scripts/release.mjs`, in `ui`, has one command for each step. It never commits, tags, pushes or
publishes: it says what to do next. Work in a clean clone whose path does not say who you are (see
[development.md](development.md#nothing-about-the-computer-that-builds)).

## Steps

1. **Checks.** Run the ones of [CONTRIBUTING.md](../CONTRIBUTING.md), and the ones that need a server and a virtual
   machine in [development.md](development.md).
2. **Version.** `node scripts/release.mjs prepare 0.2.0` changes `Cargo.toml`, `ui/package.json` and the lock
   files, and starts the section of `CHANGELOG.md` with the commits since the last tag. Only the types `feat`, `fix` and
   `perf`, and the changes that break something, are in it. Correct the text: the application shows it to the user.
   Commit and tag as the command says.
3. **Build.** Set the certificate if there is one ([signing.md](signing.md)), and run `node scripts/release.mjs build`.
   It builds with `pnpm tauri build`, which also searches the programs for data of this computer and checks the
   signatures, and leaves this in `target/release/dist/VERSION`:

   | File | Contents |
   | --- | --- |
   | `Kryv_VERSION_x64-setup.exe` | The installer |
   | `kryv-VERSION-x64.exe` | The command alone |
   | `kryv-VERSION-rust.cdx.json`, `kryv-VERSION-interface.cdx.json` | What they are made of, in CycloneDX 1.6. The second one also has the tools that build the interface. |
   | `THIRD-PARTY-NOTICES.txt` | The licenses of what is inside. The installer carries it too. |
   | `SHA256SUMS` | Checksums of all of them |

4. **Test** that installer, and not another build, in the virtual machine.
5. **Publish** the files. This is by hand, and there is no command for it.
6. **Offer it to the installed copies**, when the files are already in their place:
   `node scripts/release.mjs manifest https://ADDRESS/Kryv_0.2.0_x64-setup.exe D:\keys\update.key` writes
   `stable.json`. Put it at the address that `pinned.rs` has. `node scripts/release.mjs verify` checks everything again.

The numbers of a build without a certificate say nothing about who made it. Windows warns about it, and the
checksums only help if they come from another place than the files.

## Updates

The application asks for `stable.json` once a day if the user turns it on, or when the user presses a button. It
is a manifest with the version, the notes, and the address, size and SHA-256 of the installer, with an Ed25519
signature over `kryv/v1/update`, a line break and those bytes. Kryv refuses it if:

- no key of `crates/kryv-update/src/pinned.rs` signed it;
- its number is lower than the last one that it accepted, which is how an old one would hide a new version;
- it expired, 180 days after it was signed. **Sign it again before that**, also without a new version;
- its version is not higher than the one that is running, so nobody can offer an older one.

The installer has to have that size and that hash. Kryv keeps the file closed to changes from before
checking it until it starts, and only downloads it after the user accepts that version.

A build has no address and no key until you write them in `pinned.rs`, and then the application does not show
anything about updates. `KRYV_UPDATE_URL` changes the address of a build that has keys, for tests or for a copy of an
organization, and `KRYV_UPDATES=off` turns all of it off.

### The key

Whoever has this key can offer a program to every user, so it is worth more than the certificate. Make it on
a computer that you trust, with the network disconnected if you can:

```powershell
# 16 characters or more. It is not shown.
$typed = Read-Host 'Password of the key' -AsSecureString
$env:KRYV_UPDATE_KEY_PASSWORD = [Net.NetworkCredential]::new('', $typed).Password
node scripts/release.mjs keygen D:\keys\update.key
Remove-Item Env:KRYV_UPDATE_KEY_PASSWORD
```

The file is encrypted with that password (scrypt with 128 MiB, and AES-256-GCM), and the command refuses to write it inside of the repository. It prints the
public key, which goes to `pinned.rs`. Keep the file on two USB drives in different places, and the password
somewhere else. Neither may be in a repository, in a cloud folder or in the secrets of a CI service.

**To replace it**, make another one and put both in `pinned.rs`. From then on sign with both, by giving both files to
`manifest`. Remove the old one when nobody uses the versions that only know it.

**If it is stolen**, release a version without it, signed with both, and say it publicly: until a user installs
that version, the thief can offer them something. **If it is lost** and there is no other, the installed copies
cannot learn about new versions, and users have to download one by themselves.

## Reproducible builds

The same commit and the same tools (`rust-toolchain.toml`, `ui/.node-version`, `packageManager` in `ui/package.json`,
the lock files, and the version of the Microsoft linker) give the same `kryv.exe` and `kryv-app.exe`, byte for byte,
also from another folder: the paths of the computer are replaced, and the linker writes a hash instead of the
date. It was checked with two folders of one computer, and not yet with two computers. The notices and
the lists of materials are the same too, with the date of the commit.

**The installer is not reproducible**: NSIS keeps the dates of the files. To compare one with a build of your own,
compare the programs that it installs. A signature also changes the files, so compare builds without one.
