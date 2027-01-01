# Plan to sign the releases

Which options a single person in Uruguay has to sign Kryv, what each one costs and needs, and in what order to go. It
was checked on
2027-01-01 in the pages that it links. Prices are without taxes, and change. Nothing was bought, asked for or
registered.
[Signing](signing.md) says how to use a certificate once there is one.

## What a signature changes

- **No certificate removes the warning of SmartScreen on the first day**, not even an EV one,
  [since 2024](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation).
  The reputation takes weeks and hundreds of installations. With a certificate it belongs to who signs, and passes
  from one version to the next. Without one, each version
  starts from zero.
- It shows a name instead of "Unknown publisher".
- It lets Kryv run where Smart App Control is on. Without it, there is no way.
- The checksums with the key of the project are another thing: free, they work in the three systems, and only help
  people who check them.

## Options for Windows

| Option | For a person in Uruguay | Cost | Name that people see |
| --- | --- | --- | --- |
| [SignPath Foundation](https://signpath.org/terms.html) | Yes, for open source that is public, released and known | Free | SignPath Foundation |
| [Certum Open Source, in the cloud](https://shop.certum.eu/open-source-code-signing-on-simplysign.html) | Sells to individuals. It does not name Uruguay: **ask before paying** | 49 EUR a year | Your name, with "Open Source Developer" |
| [SSL.com, individual](https://www.ssl.com/?p=49147) | Sells to individuals. It does not name Uruguay: **ask before paying** | 129 USD a year, and [from 180 USD](https://ssl.com/guide/esigner-pricing-for-code-signing/) for the key in the cloud | Your name |
| [Certum, standard, in the cloud](https://shop.certum.eu/standard-code-signing-in-the-cloud.html) | The same | From 209 EUR | Your name |
| [Sectigo](https://www.sectigo.com/knowledge-base/detail/OV-Code-Signing-Validation-for-Organizations-and-Individuals), from resellers | Also for individuals. Sending the token to Uruguay was not confirmed | About 220 to 280 USD a year, and the token | Your name |
| [Microsoft Store](https://learn.microsoft.com/en-us/windows/apps/publish/partner-center/open-a-developer-account), with an MSIX package | Probably. The page does not name Uruguay | Free | The one of the Store |
| [Azure Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/quickstart), of Microsoft | **No.** Individuals only in the United States and Canada, and organizations neither in Uruguay | 9.99 USD a month | |

- Since March of 2026
  [no certificate lasts more than 460 days](https://cabforum.org/working-groups/code-signing/requirements/), and since
  2023 the key has to be in a token or in the
  cloud. Paying for several years means asking for it again each year.
- The one of Certum for open source is revoked if it signs something that is sold. A paid plan of a server is a reason
  to ask them before.
- The Store would need another package, MSIX, which does not exist. It is the only way without the warning from the
  first day. An installer as the one of
  now also has to be signed before the Store takes it.

## In this order

1. **Now, without a certificate.** Make the key of the project and sign the checksums with it
   ([releasing.md](releasing.md#the-key-of-the-releases)). Publish the first beta
   saying that it is not signed.
2. **When the repository is public and has a release**, apply to [SignPath Foundation](signpath.md). It is free and
   serves for this case. The risk is that they want a project that is
   already known, and may say no.
3. **If they say no, or while they think**, write to Certum and ask three things: whether they validate somebody who
   lives in Uruguay, with which documents, and whether a project whose
   server may one day charge fits in the one for open source. With a yes, buy the one in the cloud.
4. **If Certum says no**, ask SSL.com the first two.
5. Set the certificate as [signing.md](signing.md) says, make a build, and check it in the virtual machine before
   publishing it.

What they ask for: an identity document, a proof of address in your name such as a bill of a service, the address of
the public repository with a relation between you and the project that can be seen, a
phone for the two steps, and a means of payment. Your legal name will be in every signed program, except with SignPath.

## macOS

Without Apple nobody can avoid the steps of [install.md](install.md#macos). It needs the
[Apple Developer Program](https://developer.apple.com/help/account/membership/program-enrollment/):

1. An account of Apple with two steps, your legal name and 99 USD a year. Uruguay is not named in the page; the
   program says that it covers more than 220 countries.
2. A certificate of the type *Developer ID Application*, made with a key that is born in your computer.
3. A key for `notarytool`, which sends each build to Apple.
4. A Mac, or one in CI, to sign, notarize and try it. Tauri takes them from `APPLE_CERTIFICATE`,
   `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_API_KEY`,
   `APPLE_API_ISSUER` and `APPLE_API_KEY_PATH`, and needs `hardenedRuntime`, which is on by default.

The build of now uses an ad hoc signature (`"signingIdentity": "-"`), the least that a Mac with an Apple processor
accepts. **It is not worth paying before somebody has tried Kryv in a Mac.**

## Linux

The packages have no signature of their own. The signed checksums are what there is. A repository for `apt`, which
would have one, is for later.
