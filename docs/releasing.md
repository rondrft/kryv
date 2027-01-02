# Releasing

GitHub builds the files of a release, and the maintainer checks, signs and publishes them:

| Who | What |
| --- | --- |
| `.github/workflows/release.yml`, by hand | Builds in Windows, Linux and macOS, searches each package for data of the computer that builds, writes `SHA256SUMS`, attests each file, and leaves a **draft**. It has no key and no secret, and never publishes. |
| The maintainer, in their computer | Checks that GitHub built the draft from the tag, tests it, signs `SHA256SUMS` with the [key of the releases](#the-key-of-the-releases), and publishes. |

So nobody who controls the repository or GitHub can sign a release, and a signature always says that a person looked at
it. `node scripts/release.mjs`, in `ui`, has one command for each step. It never commits, tags, pushes or
publishes: it says what to do next.

## Versions

A version is `1.2.3`, or `1.2.3-alpha.N`, `1.2.3-beta.N` or `1.2.3-rc.N` for a preview. Nothing else is accepted.
**The first one is `0.1.0-beta.1`**, then `0.1.0-beta.2`, and `0.1.0` when it stops being a beta. A version is never
used twice, not even one that was withdrawn.

| Where | What happens with a preview |
| --- | --- |
| Windows | The installer updates `beta.1` to `beta.2` and to `0.1.0`, and refuses to go back. The number that Windows keeps for programs has no place for the preview, so there it is `0.1.0.0`. The text next to it is complete. |
| Debian | The package says `0.1.0~beta.1`, because `apt` takes `0.1.0-beta.1` as later than `0.1.0`. The name of the file does not change. |
| AppImage and macOS | Only a text. They compare nothing. |
| List of versions | A preview offers later previews and the final version. A final version never offers a preview. |
| GitHub | The draft is marked as a pre-release, so it is never "Latest", and `releases/latest` skips it. |

## Before the first release

Once, and in this order:

1. Make the [key of the releases](#the-key-of-the-releases), and commit `release-signers`. **It has to be there before
   the tag**: the workflow does not make a draft without it.
2. Put the line of `release-signers` in another place too, such as the website or a profile.
3. Decide about the [list of versions](#updates). Without its key in `pinned.rs`, whoever installs this version has to
   find the next one alone. It can wait for a later beta.
4. Have `gh` with a session (`gh auth status`) and `ssh-keygen`, which comes with Windows.

## Steps

In PowerShell, from the root of the repository. The example is the first beta:

```powershell
$V = '0.1.0-beta.1'
```

1. **Checks.** `gh workflow run ci.yml --ref main` has to end well in the three systems. Run also the checks of
   [development.md](development.md) that need a server or a virtual machine.
2. **Version.**

   ```powershell
   git switch main; git pull --ff-only
   cd ui; node scripts/release.mjs prepare $V; cd ..
   ```

   It changes `Cargo.toml`, `ui/package.json` and the lock files. In `CHANGELOG.md` it gives the version and the date
   to the section that says "not released yet", or writes one from the commits since the last tag if there is none.
   Read and correct it, because it is the text of the page of the release. Then:

   ```powershell
   git commit -am "chore: release $V"
   git push origin main
   ```

3. **Dry run.** It builds and checks everything, and makes no attestation and no draft:

   ```powershell
   gh workflow run release.yml --ref main -f version=$V
   gh run watch
   ```

   The page of the run has the checksums, the text of the release, and the files as `UNSIGNED-Kryv-VERSION`. Anything
   that is wrong is corrected now, with another commit, and nothing else has to be undone.
4. **Tag**, when the dry run is good. From here on the version is used.

   ```powershell
   git tag -a "v$V" -m "Kryv $V"
   git push origin "v$V"
   ```

5. **Build the release**, from the tag and not from `main`:

   ```powershell
   gh workflow run release.yml --ref "v$V" -f version=$V -f dry-run=false
   gh run watch
   ```

   It builds again, attests each file, and leaves a draft that only who can write in the repository sees.
6. **Download and check the draft**, with the scripts of that tag:

   ```powershell
   git switch --detach "v$V"
   cd ui; node scripts/release.mjs fetch
   ```

   It fails unless every file is there and is the one of `SHA256SUMS`, and unless GitHub attests that this workflow made
   that list from this tag and this commit. It says `UNSIGNED`, and where the files are:
   `target/release/dist/VERSION`. **Do not sign if it fails.**
7. **Test those files**, and not another build, in the virtual machines
   ([development.md](development.md#on-a-clean-windows)).
8. **Sign the checksums.** `ssh-keygen` asks for the password of the key:

   ```powershell
   $env:KRYV_RELEASE_KEY = 'D:\keys\release'
   node scripts/release.mjs sign
   Remove-Item Env:KRYV_RELEASE_KEY
   gh release upload "v$V" "../target/release/dist/$V/SHA256SUMS.sig"
   node scripts/release.mjs fetch
   ```

   The last line downloads everything again, and has to say that `SHA256SUMS.sig` is from a key of `release-signers`,
   and that it is a draft.
9. **Publish.** Read the page first. This is the moment in which everybody sees it:

   ```powershell
   gh release view "v$V" --web
   gh release edit "v$V" --draft=false
   node scripts/release.mjs fetch
   cd ..; git switch main
   ```

   `fetch` now has to say `PUBLISHED`. Follow [install.md](install.md) once as a user would, from another computer.
10. **Offer it to the installed copies**, only if there is a [list of versions](#updates), and when the files are
    already in their place: `node scripts/release.mjs manifest https://ADDRESS/Kryv_VERSION_x64-setup.exe
    D:\keys\update.key` writes `stable.json`. Put it at the address that `pinned.rs` has.

### What is in a release

| File | Contents |
| --- | --- |
| `Kryv_VERSION_x64-setup.exe`, `Kryv_VERSION_amd64.deb`, `Kryv_VERSION_amd64.AppImage`, `Kryv_VERSION_aarch64.dmg` | The packages |
| `kryv-VERSION-SYSTEM.exe` or `.tar.gz` | The command alone |
| `kryv-VERSION-rust-SYSTEM.cdx.json`, `kryv-VERSION-interface-SYSTEM.cdx.json` | What they are made of, in CycloneDX 1.6. The second one also has the tools that build the interface. |
| `THIRD-PARTY-NOTICES-SYSTEM.txt` | The licenses of what is inside. The packages carry it too. |
| `SHA256SUMS`, `SHA256SUMS.sig` | Checksums of all of them, and their signature |

The attestations are not files of the release. GitHub keeps them, and they are also in the public and permanent log of
Sigstore, with the name of the repository, the workflow and the commit.

The programs have no certificate, and the workflow, the draft and its text say `UNSIGNED`. When there is one
([signing.md](signing.md)), change the text in `releaseNotes`, in `ui/scripts/release.mjs`.

## When something is wrong

**Before the tag**: correct it, commit, and repeat the dry run.

**The workflow failed after the tag.** If it was the network or GitHub, `gh run rerun RUN --failed`. If it says that
there is already a draft, look at it, and delete it only if it is from the failed attempt:
`gh release delete "v$V"`, which keeps the tag. If the source has to change, leave the tag as it is and go on with the
next version, such as `0.1.0-beta.2`. Do not move a tag that was pushed.

**The draft does not pass `fetch`, or a test.** Do not sign it. Delete the draft, and go on with the next version. If
`fetch` says that a file is not the one of the list, or that there is no attestation, somebody may have changed the
draft: check who can write in the repository, and its tokens, before anything else.

**It is already published.** It cannot be taken from who downloaded it, so the aim is that nobody else does, and that
those people know:

1. Take it out of sight. `gh release edit "v$V" --draft=true` makes it a draft again and keeps the evidence. Nobody has
   tried this here, and GitHub does not document it for a published release, so look at the page without a session
   afterwards. If it is still there, keep a copy of the files and use `gh release delete "v$V"`.
2. Do not delete the tag or the attestations, do not replace a file under the same name, and do not use the version
   again. A changed file with an old name looks like an attack, and `SHA256SUMS` would not match.
3. Add under the version in `CHANGELOG.md` that it was withdrawn and why, and say what to do in an issue, or in a
   security advisory if it is a security problem.
4. Release the next version with the correction, also if it only goes back to how it was before. The installer of
   Windows refuses an older version, because it might not understand the vault.
5. If `stable.json` offered it, put the one of the new version as soon as it exists. Until then, remove the file from
   its address: Kryv then says that it cannot check, and offers nothing new.

**The key of the releases was stolen or lost.** Make another one, replace the line in `release-signers`, and say it in
the same places where you published the old line. What was signed before still has its attestation.

## Building without GitHub

To try the whole process, or if GitHub cannot build. Those files have no attestation. Work in a clean clone whose path
does not say who you are (see [development.md](development.md#nothing-about-the-computer-that-builds)), with the version
prepared and committed. Run `node scripts/release.mjs build` in each system. Linux builds in the container of
[development.md](development.md#linux). Bring each `target/release/dist/VERSION` to one computer, and
`node scripts/release.mjs join FOLDER...` checks them, puts them together and writes the checksums of everything.
`complete` says if one is missing, `sign` signs them, and `verify` checks everything again.

## The key of the releases

It signs `SHA256SUMS`, and anybody can check it with `ssh-keygen`, as
[install.md](install.md#checking-what-you-download) explains. Each signature is only valid
for `kryv-release`, so one made for another thing does not serve. Make it with a password, out of the repository:

```sh
ssh-keygen -t ed25519 -C '' -f D:\keys\release
cd ui
node scripts/release.mjs signer D:\keys\release.pub     # writes release-signers; commit it
```

Commit `release-signers`, which only has the public key. Never add `D:\keys\release`, the file without an ending, to a
repository, to a cloud folder or to the secrets of GitHub. The script refuses a key that is inside of the repository.
Each release [uses it once](#steps), in step 8.

Put the line of `release-signers` also in the website and somewhere else, because whoever can change the repository
can change that file. Keep the key as the one of the
updates, which comes next, and never use one for the other. To replace it, add the new line, and sign the next release
with the new key. Remove the old line when it stops being
yours, and say so.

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

The file is encrypted with that password (scrypt with 128 MiB, and AES-256-GCM), and the command refuses to write it
inside of the repository. It prints the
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
