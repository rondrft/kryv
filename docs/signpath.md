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
| Built from the source in a way that can be verified | Yes, with `.github/workflows/release.yml`: every job runs in computers of GitHub, without a cache, from a tag. It is [the one to connect](#connecting-the-workflow). |
| A person approves each signature | The maintainer. |
| Two steps in GitHub and in SignPath, for everybody | For the maintainer to check. |
| Nothing made to find or use weaknesses in other systems | `kryv leaks` looks for the user's own values in the user's own repository. It is a defensive function, and better said in the application. |
| Nothing leaves the computer without the user asking | True: no telemetry, and no network without an account or a check of versions that is off at first. The website needs a privacy policy, because of the account. |
| It can be uninstalled | Yes, and it is tested. |
| Name and version in every signed file | `kryv-app.exe`, `kryv.exe` and the installer have `Kryv` and the same version, and the tests check the first two. The uninstaller has to be looked at. |
| A page with their text, the people and their roles | **Missing**, and only after they accept. [The text](#code-signing-policy) is ready. |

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
- `release.yml` attests each file, and [install.md](install.md#from-which-source-it-was-built) says how to check it.

## Connecting the workflow

As [their documentation](https://docs.signpath.io/trusted-build-systems/github) says on 2027-01-01. Nothing of this is in
the workflow, because it needs values that they give after accepting:

1. In SignPath: the project with the address of this repository, GitHub.com as the trusted build system, and a signing
   policy with a person who approves. In GitHub: their application, and the token as the secret `SIGNPATH_API_TOKEN`.
2. In the job of Windows, upload the unsigned programs with `actions/upload-artifact`, and pass its `artifact-id` to
   `signpath/github-action-submit-signing-request`, fixed by commit, with `organization-id`, `project-slug`,
   `signing-policy-slug` and `output-artifact-directory`. Only that step gets the token. In a public repository it
   needs no other permission.
3. Every job before the request has to run in computers of GitHub. All of them do.

What is not solved, and is better asked in the application:

- **The installer needs more than one request.** SignPath signs what is inside of an MSI, a ZIP and other formats, and
  its documentation does not name NSIS. So `kryv-app.exe` and `kryv.exe` have to be signed first, then the installer
  built with them, and then the installer signed. `ui/scripts/tauri.mjs` builds and packages in one step, and would
  have to be split in two.
- **The uninstaller** is made by NSIS while it builds the installer. To sign it, it has to come out of a first build and
  go into the second one.
- **The time.** Their action waits 10 minutes for the approval if nothing else is said, and the job has 60 in total.
- **Tags.** Their policies limit the names of branches, and the documentation does not say what happens with a build
  from a tag, as ours.
- The checksums and the attestations have to be made after the signature. They already are in later jobs.

## What is missing, in order

1. The first release, unsigned, as [releasing.md](releasing.md) says.
2. Some reputation: people who use it, and somebody from outside who says so.
3. Two steps in GitHub for the maintainer, and then in SignPath.
4. A page of the project with the download, the documentation and the policy of privacy.
5. Filling in the form.
6. If they accept: the signing policy in the page and in the README, and the changes of the workflow.
