# Signing a release

How to use a certificate for Windows. [signing-plan.md](signing-plan.md) says how to get one, and what macOS needs.

`pnpm tauri build`, in `ui`, signs `kryv-app.exe`, `kryv.exe`, the uninstaller, the libraries of the
installer and the installer itself, if you give it a certificate. It uses `signtool` of the Windows SDK,
with SHA-256 and a timestamp (RFC 3161), so the signatures stay valid after the certificate expires.
Without a certificate the build works in the same way and ends with a list of files marked `UNSIGNED`.

The certificate comes from these variables, never from a file of the repository:

| Variable | Value |
| --- | --- |
| `KRYV_SIGN_THUMBPRINT` | SHA-1 thumbprint of a certificate in the Windows store, of the user or of the computer |
| `KRYV_SIGN_PFX` | Path of a `.pfx` file outside of the repository, instead of the thumbprint |
| `KRYV_SIGN_PFX_PASSWORD` | Password of that file |
| `KRYV_SIGN_TIMESTAMP_URL` | Timestamp server; `http://timestamp.digicert.com` by default |
| `KRYV_SIGNTOOL` | Path of `signtool.exe`, if it is not the newest one of the Windows SDK |

Setting only a part of them, or both kinds of certificate, is an error.

## Certificate in the Windows store

This is the way for a hardware token, and for a cloud service whose program adds its certificate to the
Windows store. The private key never leaves the token or the service. Install that program, connect the
token, and find the thumbprint:

```powershell
Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Format-List Subject, Thumbprint, NotAfter
$env:KRYV_SIGN_THUMBPRINT = 'THUMBPRINT'
cd ui
pnpm tauri build
```

A token may ask for its PIN for each file, about a dozen times, unless its program can remember it.

A service that gives `signtool` a library instead of a certificate in the store, such as Azure Artifact
Signing (before, Trusted Signing), also needs the options `/dlib` and `/dmdf`. `signArguments`, in
`ui/scripts/sign.mjs`, is the place to add them.

## Certificate in a file

```powershell
$env:KRYV_SIGN_PFX = 'D:\outside\of\the\repository\certificate.pfx'
$env:KRYV_SIGN_PFX_PASSWORD = [Net.NetworkCredential]::new('', (Read-Host 'Password' -AsSecureString)).Password
cd ui
pnpm tauri build
Remove-Item Env:KRYV_SIGN_PFX, Env:KRYV_SIGN_PFX_PASSWORD
```

The build never prints the password, but `signtool` only takes it in its arguments, and every program that
the build runs can read the variables. Prefer the store when there is a choice.

## Checking

A build with a certificate ends by checking every program, also the ones inside the installer. It fails if
one is not signed, was signed with another certificate, has no timestamp, or if Windows does not trust the
certificate. The installer of WebView2 keeps the signature of Microsoft, and every build checks it. To check a
finished build again, with the same variables:

```sh
cd ui
node scripts/tauri.mjs --verify ../target/release
```

To try all this without a real certificate, make one that nobody trusts and remove it afterwards.
`KRYV_SIGN_ALLOW_UNTRUSTED=1` makes the check accept it. Do not publish that build: for other people it is
like one without a signature.

```powershell
$test = New-SelfSignedCertificate -Type CodeSigningCert -Subject 'CN=Kryv signing test' -CertStoreLocation Cert:\CurrentUser\My
$env:KRYV_SIGN_THUMBPRINT = $test.Thumbprint
$env:KRYV_SIGN_ALLOW_UNTRUSTED = '1'
# pnpm tauri build
Remove-Item "Cert:\CurrentUser\My\$($test.Thumbprint)" -DeleteKey
Remove-Item "Cert:\CurrentUser\CA\$($test.Thumbprint)"   # Windows leaves a copy here
```
