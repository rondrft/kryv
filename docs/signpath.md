# Application to SignPath Foundation

Materials to apply for the free certificate of [SignPath Foundation](https://signpath.org), and how Kryv compares with
[its terms](https://signpath.org/terms.html), as they were on 2027-01-01. **Nobody has applied.** The form is in
<https://signpath.org/apply.html>, and it is for the maintainer to fill in.

## Their terms, one by one

| They ask for | Kryv |
| --- | --- |
| A license approved by OSI, "without commercial dual-licensing" | `MIT OR Apache-2.0`. OSI approves both, and the user chooses. Neither is commercial, so it should fit. |
| Nothing proprietary inside, except system libraries | **To ask.** The installer carries the small installer of WebView2, signed by Microsoft. If they say no, `webviewInstallMode` can be `downloadBootstrapper`, which carries nothing and downloads it if it is missing. |
| Every dependency with such a license | Yes. `cargo deny` refuses any other, and `THIRD-PARTY-NOTICES` has the texts. |
| Already released in the form that will be signed | **Missing.** It needs the first release. |
| A reputation that can be verified | **Missing, and the main risk.** The project is new. |
| Built from the source in a way that can be verified | **Missing.** A release is now built in the computer of the maintainer. The workflow `CI` builds the packages in GitHub, from a commit, and is the one to connect. |
| A person approves each signature | The maintainer. |
| Two steps in GitHub and in SignPath, for everybody | For the maintainer to check. |
| Nothing made to find or use weaknesses in other systems | `kryv leaks` looks for the user's own values in the user's own repository. It is a defensive function, and better said in the application. |
| Nothing leaves the computer without the user asking | True: no telemetry, and no network without an account or a check of versions that is off at first. The website needs a privacy policy, because of the account. |
| It can be uninstalled | Yes, and it is tested. |
| Name and version in every signed file | `kryv-app.exe`, `kryv.exe` and the installer. |

## Description

> Kryv is a local, encrypted vault for the private files of software projects, such as `.env`. It keeps them by
project, writes them back when they are needed, and can give their variables to a program without
> writing them to the disk. It is a command and a desktop application for Windows and Linux, written in Rust and
Svelte. Everything works in one computer without an account. An optional and experimental
> account keeps the vault, encrypted, in a server that the user can run.
>
> License: MIT OR Apache-2.0. What would be signed: `kryv-app.exe`, `kryv.exe`, the uninstaller and the installer, for
Windows x64.

## Code signing policy

To publish in the home page, in the download page and in the README, only **once they accept**:

> **Code signing policy**
>
> Free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org).
>
> Committers, reviewers and approvers: the maintainers of the repository, listed in its page.
>
> Every release is built from a tagged commit of the public repository by its CI workflow. A maintainer reads the
changes since the last release and approves each signature by hand. Code that comes from
> other people is reviewed before it is merged.
>
> Privacy: this program will not transfer any information to other networked systems unless specifically requested by
the user or the person installing or operating it. [Privacy](https://EXAMPLE/privacy) explains what an account sends.

## How a build can be traced

- Every tool has a fixed version: `rust-toolchain.toml`, `ui/.node-version`, `packageManager` in `ui/package.json`,
  and the lock files. The actions of the workflow are fixed by commit.
- The same commit gives the same `kryv.exe` and `kryv-app.exe`, byte for byte, with the same tools
  ([releasing.md](releasing.md#reproducible-builds)). The installer does not, because NSIS writes dates.
- A build fails if it contains a folder of the computer that made it.
- `kryv-VERSION-rust-windows-x64.cdx.json` and `kryv-VERSION-interface-windows-x64.cdx.json` list what is inside.
- Missing for SignPath: a workflow that runs with a tag, uploads what it built and sends it to them. It needs the
  identifiers that they give, so it comes after.
