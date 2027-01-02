# Development

The [README](../README.md#building-and-testing) lists the tools and the basic commands, and
[CONTRIBUTING.md](../CONTRIBUTING.md) the checks to run before a pull request. Commands run from the root
of the repository unless they change folder.

## Building

On Windows both programs link the C runtime statically (`.cargo/config.toml`), so users need no Visual
C++ redistributable. Setting `RUSTFLAGS` replaces that setting, so add `-C target-feature=+crt-static` to
it when you set it.

| Command | Result |
| --- | --- |
| `cargo build --release -p kryv-cli` | `target/release/kryv.exe` |
| `pnpm tauri dev`, in `ui` | Runs the application and reloads it on changes. It opens the default vault unless `KRYV_HOME` is set. |
| `pnpm tauri build`, in `ui` | The two programs in `target/release`, and their packages in `target/release/bundle`: `nsis`, `deb` and `appimage`, or `macos` and `dmg` |

### Linux

The application needs the libraries of GTK and WebKit. In Debian and Ubuntu:

```sh
sudo apt install build-essential pkg-config libssl-dev libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf xdg-utils
```

A program does not start with an older C library than the one that it was built with, so releases are built in Ubuntu 22.04,
the
oldest system with that WebKit. `tools/linux/Dockerfile` has it with every tool, for any computer with Docker:

```sh
docker build -t kryv-linux - < tools/linux/Dockerfile
docker run --rm -v "$PWD:/src" -w /src -e CI=true -e APPIMAGE_EXTRACT_AND_RUN=1 kryv-linux sh -c 'cd ui && pnpm install --frozen-lockfile && pnpm tauri build'
```

The user of the image has the number 1000, and has to be able to write in the folder. Tauri downloads the tools that
make the AppImage
the first time. To run the tests there, add `--security-opt seccomp=unconfined`, because Docker hides the keyring of
the kernel, and set
`XDG_RUNTIME_DIR` to a folder that only the user can open.

`tools/linux/guest.py FOLDER` uses an installed Kryv from the start to the end with invented data: the command in a
terminal, and the
application in a virtual screen, with pictures. Its first lines say what it needs. Run it in a virtual machine.

### macOS

Only the workflow builds and tests it, and nobody has used it in a Mac. `pnpm tauri build` leaves an application and a
dmg with an ad hoc signature.
[signing-plan.md](signing-plan.md#macos) says what Apple needs for a real one.

### CI

`.github/workflows/ci.yml` only starts by hand. It builds, tests and packages in Windows, Linux and macOS, or in the
ones that you choose:

```sh
gh workflow run ci.yml
gh workflow run ci.yml -f systems=macos
gh workflow run ci.yml -f systems=macos -f package=kryv-platform -f test=secrets_
```

The last one only runs the tests of a package whose name has that text, which takes a few minutes. Either of the two
can be left out. It fails if there is no such test, and it checks nothing else.

The computers are slower than yours and their number of processors changes, so a test cannot expect that something
happens in a fixed time. In a private repository each minute of macOS counts as ten.

`.github/workflows/release.yml`, also by hand, builds the files of a version. [releasing.md](releasing.md) has the steps.
To check a change of a workflow without GitHub, use [actionlint](https://github.com/rhysd/actionlint), which also runs
`shellcheck` on its scripts:

```sh
docker run --rm --network none -v "$PWD:/repo:ro" -w /repo rhysd/actionlint:latest
```

### Nothing about the computer that builds

Rust writes the path of each source file into the program, for the messages of a panic. `pnpm tauri build`
replaces the folders of the repository, of cargo and of the toolchain with `/kryv`, `/cargo` and `/rust`,
and then searches both programs and everything inside the installer. The build fails if it finds one of
those folders, any home folder, or a word that you add to the settings of your clone:

```sh
git config --add kryv.forbiddenWord WORD
```

With such a word, it also refuses to build in a folder whose path has it. `node scripts/tauri.mjs --scan
FOLDER`, in `ui`, searches a `target/release` that is already built. `cargo build --release` alone does
none of this, so do not publish its result.

## Installer

The installer is in `app/installer`. Its images come from the logo of the application; after changing
it, run `powershell -ExecutionPolicy Bypass -File app\installer\images.ps1`.

### Files that an update may change

The installer never opens the vault. In its folder, `%LOCALAPPDATA%\Kryv`, an update may only change
these files:

| File | Change | Why |
| --- | --- | --- |
| `kryv-app.exe`, `uninstall.exe` | Removed | The first installers put the program next to the vault, and it moves to its own folder. |
| `session` | Rewritten or removed, only if Kryv is open | Kryv renews it while you use it, and removes it when it expires. |
| `vault.db-wal`, `vault.db-shm` | Added, changed or removed, only if Kryv is open | SQLite keeps them while the vault is open. An empty one may stay if Kryv closes at that moment, and the next start removes it. |

`vault.db`, `device` and any other file stay identical, byte for byte. After the update, opening Kryv
may change `vault.db`: it finishes the changes that a crash left in `vault.db-wal`, and a new version
may upgrade the format.

`app\installer\tests\upgrade.ps1` checks this. It updates an older version 10 times with Kryv closed
and 10 times with it open, compares the size and SHA-256 of every file before and after, and stops at
the first change that is not in the table, leaving everything in place. It needs two installers of
"Kryv Test", a product apart from the real Kryv. Build the older one from an earlier commit, with a
lower `version` in the configuration:

```powershell
cd ui
pnpm tauri build --config ../app/installer/tests/config.json   # target\release\bundle\nsis
cd ..
powershell -ExecutionPolicy Bypass -File app\installer\tests\upgrade.ps1 -Old OLD.exe -New NEW.exe -Output FOLDER
```

The folder receives the records and the differences of each update. To compare any other two moments,
use `manifest.ps1`, next to it.

`app\installer\tests\tree.ps1 -Makensis PATH` checks that deleting the settings folder on uninstall
does not follow junctions out of it. `vault.ps1 -Makensis PATH`, next to it, checks that deleting the vault
leaves no copy of it.

`webview.ps1 -Makensis PATH` checks what happens if WebView2 is missing, with a stand-in for the
installer of Microsoft. Tauri downloads the real one when it builds ours, and the build fails unless
Microsoft signed what ended inside.

`app\installer\tests\command.ps1` checks how the installer handles the `kryv` command and `PATH`, with a
temporary registry key instead of the real variables. The application changes `PATH` for the installer, so
it needs a stand-in that uses that key. `makensis.exe` is in `%LOCALAPPDATA%\tauri` after the first build:

```powershell
cargo build -p kryv-app --example path_entry
powershell -ExecutionPolicy Bypass -File app\installer\tests\command.ps1 -Makensis PATH -Program target\debug\examples\path_entry.exe
```

### On a clean Windows

`tools/clean-install/run.ps1` tests an installer in Windows Sandbox, a Windows that starts empty and
disappears when it closes. It has no network, and only sees the installers and the scripts, read-only, and a
folder for the results. It covers the silent and the normal installation, `PATH`, a new terminal, a
throwaway vault, the application, an update, a folder with spaces, and what uninstalling leaves:

```powershell
powershell -ExecutionPolicy Bypass -File tools\clean-install\run.ps1 -Setup NEW.exe -Old OLD.exe
```

It prints one line per step and the folder with the screenshots. Do not use the mouse or the keyboard in the
sandbox while it runs. Windows Sandbox needs a Pro, Enterprise or Education edition, and is enabled once, as
administrator, followed by a restart:

```powershell
Enable-WindowsOptionalFeature -Online -FeatureName Containers-DisposableClientVM -All
```

Where Windows Sandbox does not work, use a machine of Hyper-V, as administrator. The first command makes it,
once, from the ISO of the Windows 11 Enterprise evaluation, which Microsoft offers in its Evaluation Center.
It has no network, its user is not an administrator, and it takes about 25 GB with the ISO. The second one
goes back to the checkpoint from just after the installation of Windows, and runs the same test:

```powershell
powershell -ExecutionPolicy Bypass -File tools\clean-install\vm-create.ps1 -Iso WINDOWS.iso
powershell -ExecutionPolicy Bypass -File tools\clean-install\vm-run.ps1 -Setup NEW.exe -Old OLD.exe
```

### Screens and scales

`vm-screens.ps1` uses the same machine to open every main screen of the application and every page of the
installer in seven sizes and scales, from 1024x768 to 3840x2160 at 200 %, and saves the pictures. It fails if
the window leaves the free part of the screen or if something is outside of the window. It also reopens the
window in its place, changes the screen under it, docks a bar on each edge, and tries the text size of
Windows and the zoom. The pictures still have to be looked at:

```powershell
powershell -ExecutionPolicy Bypass -File tools\clean-install\vm-screens.ps1 -Setup NEW.exe -Output FOLDER
```

### Without WebView2

`webview.ps1` checks that the installer adds WebView2, or explains why it cannot, on a Windows without it.
`-WithoutWebView` takes it out of the machine, and `-Network` connects it for this run:

```powershell
powershell -ExecutionPolicy Bypass -File tools\clean-install\vm-run.ps1 -Setup NEW.exe -Script webview.ps1 -WithoutWebView
powershell -ExecutionPolicy Bypass -File tools\clean-install\vm-run.ps1 -Setup NEW.exe -Script webview.ps1 -WithoutWebView -Network -Arguments -Online
```

### Other machines

In any other virtual machine, run `guest.ps1` on its desktop with `-Setup`, `-Old` and `-Output FOLDER`.

To try changes of `guest.ps1` itself without a virtual machine, build an installer with
`pnpm tauri build --config ../tools/clean-install/rehearsal.json` and add `-Rehearsal`. It installs
"Kryv Rehearsal", apart from the real Kryv, and never changes `PATH`, so the steps about it are skipped.

## Tests of the interface

`pnpm test`, in `ui`, opens every screen and dialog in Microsoft Edge, with a backend that answers with fake data. In
Linux it also takes Chrome or Chromium.
It checks eight window sizes, from 320x300 to 3440x1392: nothing may leave the window or its dialog. It also checks
the contrast
and the roles with axe, the focus, the keyboard, the notices and the reduced motion. `KRYV_BROWSER` names another
Chromium browser, and `KRYV_PICTURES=FOLDER` saves a picture of each screen.

`crates\kryv-cli\tests\console.ps1 -Program target\debug\kryv.exe` runs the command in classic consoles of
40 to 120 columns and reads their screens.

## Tests with a server

The tests of synchronization that need a real server are ignored by default. They run against a copy of the
server on this computer, with a simulated GitHub and a database that disappears. In the repository of the
server, start it:

```sh
./mvnw test-compile exec:java     # prints its address after READY
```

Then, here:

```sh
export KRYV_TEST_SERVER=http://localhost:PORT
cargo test -p kryv-core --test server -- --ignored
cargo test -p kryv-cli --test commands -- --ignored
cargo test -p kryv-app --test account -- --ignored
```

They create their own accounts and use temporary folders.

## Slow tests and fuzzing

A workflow that is started by hand, `.github/workflows/slow.yml`, runs the encryption and payload
properties with a million cases each and every fuzz target for 30 minutes. To run the properties locally:

```sh
PROPTEST_CASES=1000000 cargo test --release -p kryv-crypto --lib --test records
PROPTEST_CASES=1000000 cargo test --release -p kryv-vault --lib
```

The fuzz targets cover the env file parser (`dotenv`), changing the values of a file (`edit`), the record
payload decoder (`payload`), opening a backup up to the password (`backup`), the files that identify a
project (`signals`), remote URLs (`remote`), the settings of a repository (`settings`), the rules of an
example file (`example`), writing a value in other formats and finding it in a repository (`values`),
the text of `PATH` that the installer changes (`path`), and the place of the window (`window`). Five more read what
comes from a server or from
the browser: the answers (`answer`), the links and records (`link`), the wrapped keys (`keys`), the return
of a sign-in (`callback`) and the list of versions (`update`). They use a pinned nightly toolchain. On Windows, run
them from a Developer PowerShell,
which puts the sanitizer library in `PATH`:

```sh
cargo install cargo-fuzz --version 0.13.2 --locked
cd fuzz
cargo fuzz run -O dotenv       # or any other name of the list above
```

Almost no random file passes the first check of a vault, so give `backup` valid ones to start from. From
`fuzz`, before running it:

```sh
cargo run --locked --manifest-path ../Cargo.toml -p kryv-vault --example fuzz_seeds -- corpus/backup
```

## Other systems

Every test runs in Windows, in Linux, and in macOS for Apple silicon, where only the workflow runs them. macOS is not
supported until they pass there and somebody has used Kryv in a Mac.

`crates/kryv-platform` has what each system does in another way, and says in each function what it does where
something is missing. What the application only does in Windows is in `app/src/system/windows.rs`.

## Speed and crashes

`cargo bench -p kryv-core` prints how long unlocking, saving, listing and exporting take with thousands of
variables, in less than a minute. The test `a_large_vault_synchronizes_in_seconds` does it for an account, with
`--nocapture` and a [server](#tests-with-a-server). On a computer with 12 cores, in December of 2026:

| Operation | Time |
| --- | --- |
| Unlock with the password | 0.5 s, on purpose |
| Save 5000 variables, all of them new | 0.27 s |
| Show a project of 5000 variables | 0.12 s |
| List 301 projects, and look at their folders | 0.15 s |
| Send 5000 variables to a local server, and receive them | 1 s and 0.2 s |
| Window of the application, and a page that can be read | 0.05 s and 0.4 s, in the virtual machine |
| Memory of the application | 5 MB, and 108 MB in WebView2 |

`vm-run.ps1 -Setup NEW.exe -Script measure.ps1` takes the last two, and checks that a visible secret hides the
window from screenshots.

`crates/kryv-core/tests/crash.rs` ends a process at many moments while it saves, and
`ending_the_process_while_it_synchronizes_loses_and_repeats_nothing` while it synchronizes. The test of a full disk
needs `KRYV_SMALL_DISK`, a folder in an empty disk of about 64 MB, such as a VHD made for it. The behavior on a real
network share has not been tested.

`cargo run --release -p kryv-core --example scale_vault -- HOME FOLDERS 200 5000` fills a new vault with
fake projects and prints how long the usual operations take. It leaves the vault unlocked; run
`kryv lock` with `KRYV_HOME` set to HOME, or delete HOME, when you are done.
