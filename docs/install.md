# Installing

**Kryv is a beta, and nobody outside the project has audited it.** Keep another copy of every secret. Synchronization
is experimental.

There are no published packages yet. When there are, they will be in the
[releases of the repository](https://github.com/rondrft/kryv/releases), and this page says what to do with them. Until
then, [build them](../README.md#building-from-source). The examples are for the version `0.1.0-beta.1`.

| System | File | Tried |
| --- | --- | --- |
| Windows 10 and 11, 64 bits | `Kryv_VERSION_x64-setup.exe` | Yes, in a clean Windows 11 |
| Debian 13, Ubuntu 22.04 and later | `Kryv_VERSION_amd64.deb` | In a clean Debian 13 |
| Other Linux with glibc 2.35 or later | `Kryv_VERSION_amd64.AppImage` | In a clean Debian 13 |
| macOS 13.3 and later | `Kryv_VERSION_aarch64.dmg` | **Never by a person.** Its tests pass in a Mac of GitHub. |
| Only the command | `kryv-VERSION-windows-x64.exe`, `kryv-VERSION-linux-x64.tar.gz` | Yes |

## Checking what you download

`SHA256SUMS` has the checksum of every file, and `SHA256SUMS.sig` a signature made with the key of the project. The
checksum alone only says that the download is complete: whoever could change the files could change it too. The
signature
says who made them, if you got the key from somewhere else. A release without that file is not signed, and says so.

Put `SHA256SUMS`, `SHA256SUMS.sig` and [`release-signers`](../release-signers) in the folder of the download. That
last file appears with the
first release that has a key. `ssh-keygen` comes with Windows, macOS and most Linux systems.

Linux:

```sh
ssh-keygen -Y verify -f release-signers -I kryv-release -n kryv-release -s SHA256SUMS.sig < SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS
```

macOS has `shasum -a 256 --check --ignore-missing SHA256SUMS` for the second one. Windows, in PowerShell:

```powershell
cmd /c "ssh-keygen -Y verify -f release-signers -I kryv-release -n kryv-release -s SHA256SUMS.sig < SHA256SUMS"
$name = 'Kryv_0.1.0-beta.1_x64-setup.exe'
(Get-FileHash $name).Hash -eq (Select-String -Path SHA256SUMS -SimpleMatch $name).Line.Split(' ')[0]
```

The first one has to say `Good "kryv-release" signature`, and the last one `True`.

### From which source it was built

GitHub builds the files, and attests from which commit and with which workflow it built each one. It is another check,
and it does not need the key of the project. With [`gh`](https://cli.github.com), which asks for an account of GitHub:

```sh
gh attestation verify Kryv_0.1.0-beta.1_x64-setup.exe --repo rondrft/kryv --signer-workflow rondrft/kryv/.github/workflows/release.yml --source-ref refs/tags/v0.1.0-beta.1
```

It has to say `Verification succeeded`. The two checks say different things, and a good release passes both:

| Check | What it says | What it does not say |
| --- | --- | --- |
| `SHA256SUMS.sig` | The maintainer approved exactly these files | From which source they are |
| Attestation | GitHub built this file from that tag of the public source | That a person approved it, or that the source is good |

Neither is a certificate: Windows and macOS still warn.

## Windows

The installer needs no administrator rights. It has no certificate yet, so Windows cannot say who made it:

- The browser may say that the file is not downloaded often. Choose to keep it.
- SmartScreen shows "Windows protected your PC". **Check the file first.** Then choose "More info" and "Run anyway".
  It happens again
  with each version.
- **Smart App Control**, which some new installations of Windows 11 have on, blocks programs without a signature, and
  has no exception
  for one program. Do not turn it off only for Kryv.

## Linux

```sh
sudo apt install ./Kryv_0.1.0-beta.1_amd64.deb     # the application and the command
```

```sh
chmod +x Kryv_0.1.0-beta.1_amd64.AppImage && ./Kryv_0.1.0-beta.1_amd64.AppImage
```

The AppImage has only the application. For the command, unpack the `.tar.gz` and copy `kryv` to a folder in `PATH`,
such as
`~/.local/bin`. To remove the deb, `sudo apt remove kryv`. Your vault stays in `~/.local/share/kryv` until you delete
it.

What is different from Windows:

- The window has solid colors, and it cannot be kept out of screenshots and shared screens.
- Closing the window ends Kryv, because many desktops have no notification area. The ones that have it can show the
  icon.
- It does not look for new versions.
- The session, while the vault is unlocked, is in the keyring of the kernel, and no program such as GNOME Keyring is
  needed. Restarting the computer
  locks the vault.
- If the window takes 25 seconds to appear, the desktop did not tell its own session where the screen is, and every
  program with GTK waits the same. It happens with some minimal window
  managers. This line, when the desktop starts, solves it:
  `dbus-update-activation-environment --systemd DISPLAY WAYLAND_DISPLAY XDG_CURRENT_DESKTOP`.

## macOS

**No person has used Kryv in macOS.** It builds and its tests pass in a Mac of GitHub, but until somebody tries the
application, use it only with a vault that does not matter.

The application has no signature of Apple and was not sent to Apple, so macOS does not open it the first time:

1. Open the dmg, and drag Kryv to Applications.
2. Open it. macOS says that it cannot check it. Choose Done, **not** Move to Trash.
3. Open System Settings, Privacy & Security, and go down to Security. Next to the name of Kryv, choose Open Anyway. It
   is there for about an
   hour after the attempt.
4. Choose Open Anyway again, and give your password.

Opening it with Control and a click, which older guides mention, has not worked since macOS 15.
[Apple](https://support.apple.com/en-us/102445) has
the current steps. They are once for each version. Do not turn Gatekeeper off for the whole computer, as some guides
say.

The command is inside the application. To have it in the terminal:

```sh
sudo ln -s /Applications/Kryv.app/Contents/MacOS/kryv /usr/local/bin/kryv
```

The vault is in `~/Library/Application Support/Kryv`, and the session in the keychain of the user. macOS may ask for
permission to use it after each
new version, because without a signature each one is another program.
