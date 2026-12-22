# Signing accounts for Windows and macOS packages

This guide lists the developer accounts, certificates and GitHub settings that
the stable release workflow needs before it can sign Automexia for Windows and
macOS. The person who owns the repository creates the accounts. Everything
after that, such as the workflow, the checks and the documentation, ships
through the repository.

Status:

- **Stable releases:** `Available, waiting for credentials`. `.github/workflows/release.yml`
  already signs, timestamps and verifies Windows packages, and signs, notarizes
  and staples the macOS disk image. Its `signing-readiness` job stops the
  release until every value below is set. Nothing is skipped silently.
- **Weekly alphas:** `Not implemented`. `first-alpha.yml` builds unsigned
  Windows packages and an ad-hoc-signed macOS app on purpose, behind the typed
  `unsigned-first-alpha` acknowledgement (see [Release trust](RELEASE-TRUST.md)).
  Signing alphas is planned work for after the accounts exist.

Store every value in GitHub under **Settings → Secrets and variables →
Actions**. Never paste a certificate, password or key into an issue, a pull
request, a chat or a commit. GitHub never shows a secret's value again after
it is saved, so keep your own copy in a password manager.

## macOS: Apple Developer Program

Apple's program accepts individuals and organizations in most countries. An
organization needs a D-U-N-S number. Allow from a day to a few weeks for
enrollment and identity checks.

1. Enroll in the [Apple Developer Program](https://developer.apple.com/programs/enroll/)
   with the Apple Account that will own the certificates, and turn on two-factor
   authentication for that account. Membership is paid yearly.
2. Create a **Developer ID Application** certificate. Only the Account Holder
   can create one. Use Xcode (**Settings → Accounts → Manage Certificates**) or
   upload a certificate signing request at
   [Certificates, Identifiers & Profiles](https://developer.apple.com/account/resources/certificates/list).
   This is the certificate for apps distributed outside the Mac App Store; an
   "Apple Development" or "Mac App Distribution" certificate does not work.
3. In Keychain Access on a Mac, export the certificate **with its private key**
   as a `.p12` file protected by a strong password.
4. Create an app-specific password for notarization at
   [account.apple.com](https://account.apple.com) under **Sign-In and Security →
   App-Specific Passwords**.
5. Note your Team ID from the [membership details](https://developer.apple.com/account#MembershipDetailsCard).

Then add these repository **secrets**:

| Secret | Value |
|---|---|
| `APPLE_CERTIFICATE` | The `.p12` file encoded as base64 on one line, for example `base64 -i DeveloperID.p12 \| tr -d '\n'` |
| `APPLE_CERTIFICATE_PASSWORD` | The password chosen in step 3 |
| `APPLE_ID` | The Apple Account email used for notarization |
| `APPLE_PASSWORD` | The app-specific password from step 4, not the account password |
| `APPLE_TEAM_ID` | The ten-character Team ID |
| `APPLE_SIGNING_IDENTITY` | The certificate's full name, `Developer ID Application: NAME (TEAMID)`, as `security find-identity -v -p codesigning` prints it |

The workflow notarizes with the Apple ID and app-specific password. It does not
accept an App Store Connect API key yet. That would be a workflow change, and it
avoids app-specific passwords, which some people find unreliable on build
servers.

## Windows: choose one route

Since 1 June 2023, certificate authorities keep the private key of every new
publicly trusted code-signing certificate in hardware: a token, a hardware
security module or a cloud signing service. A new certificate therefore can no
longer be exported as a `.pfx` file. Choose the first route that applies to you:

| Route | Who can use it | Supported by the workflow |
|---|---|---|
| A. Microsoft Artifact Signing (formerly Trusted Signing) | Individuals in the United States or Canada, and organizations in the countries on Microsoft's [prerequisites page](https://learn.microsoft.com/azure/artifact-signing/quickstart) | Yes, `azure-artifact-signing` |
| B. An existing exportable `.pfx` certificate | Only someone who already holds one issued before June 2023 and still valid | Yes, `pfx` |
| C. SignPath Foundation, free for open-source projects | Public projects under an OSI-approved license (Automexia is MIT), with builds in GitHub Actions. The publisher shown to users is "SignPath Foundation", not you | Not yet: needs a new backend |
| D. A certificate authority's cloud signing service, such as DigiCert KeyLocker or SSL.com eSigner | Individuals or organizations in most countries; paid yearly | Not yet: needs a new backend |

Check eligibility on the provider's own pages before you pay: Microsoft's
country list changes, and SignPath reviews each project.

### Route A: Microsoft Artifact Signing

1. Create an Azure subscription and, in it, an
   [Artifact Signing account](https://learn.microsoft.com/azure/artifact-signing/quickstart).
   Note its region endpoint, for example `https://eus.codesigning.azure.net`.
2. Complete **Public Trust** identity validation for yourself or your
   organization. Microsoft checks documents and can take several days.
3. Create a **Public Trust** certificate profile. Its subject, for example
   `CN=Your Name, O=Your Name, L=City, S=State, C=US`, is the publisher name
   Windows shows.
4. In Microsoft Entra ID, register an application. On the signing account give
   it the **Artifact Signing Certificate Profile Signer** role, and nothing more.
5. On that application, add a **federated credential** for GitHub Actions on
   repository `AmjedAllaya/automexia`. Today the release workflow runs when a
   release pull request is merged and uses no GitHub environment, so the
   credential's subject would be `repo:AmjedAllaya/automexia:pull_request`.
   That subject matches every pull-request workflow in the repository, not only
   the release. Prefer to wait for the planned `release-signing` environment and
   use the subject `repo:AmjedAllaya/automexia:environment:release-signing`,
   so that only the protected signing job can obtain a token.

Then add these repository **variables**:

| Variable | Value |
|---|---|
| `AUTOMEXIA_WINDOWS_SIGNING_BACKEND` | `azure-artifact-signing` |
| `AUTOMEXIA_WINDOWS_PUBLISHER_SUBJECT` | The certificate profile's exact subject from step 3 |
| `AZURE_ARTIFACT_SIGNING_ENDPOINT` | The endpoint from step 1 |
| `AZURE_ARTIFACT_SIGNING_ACCOUNT` | The signing account's name |
| `AZURE_ARTIFACT_SIGNING_PROFILE` | The certificate profile's name |

And these **secrets**. They identify the Entra application; no password or key
is stored, because GitHub signs in with a short-lived token:

| Secret | Value |
|---|---|
| `AZURE_CLIENT_ID` | The application (client) ID |
| `AZURE_TENANT_ID` | The directory (tenant) ID |
| `AZURE_SUBSCRIPTION_ID` | The subscription ID |

### Route B: an existing `.pfx` certificate

Set the variable `AUTOMEXIA_WINDOWS_SIGNING_BACKEND` to `pfx` and
`AUTOMEXIA_WINDOWS_PUBLISHER_SUBJECT` to the certificate's exact subject. Add the
secrets `AUTOMEXIA_WINDOWS_CERTIFICATE` (the `.pfx` file as one line of
base64) and `AUTOMEXIA_WINDOWS_CERTIFICATE_PASSWORD`.

### Routes C and D

Apply to the provider first and tell the maintainers which one accepted you.
The workflow gains that backend in a separate change. Until then, keep the
Route A and B values unset.

## Release checksum signature

The minisign key that signs `SHA256SUMS` already exists. The secret is
`AUTOMEXIA_RELEASE_MINISIGN_SECRET_KEY` and the variable is
`AUTOMEXIA_RELEASE_MINISIGN_PUBLIC_KEY`; see
[Public release distribution](PUBLIC-RELEASE-DISTRIBUTION.md).

## Check the result

The next stable release run's `signing-readiness` job prints
`Production signing configuration is present.` when every value is set, or
names the first missing one. The signing jobs then verify the Windows publisher
subject and timestamp with `signtool verify`, and on macOS they require
notarization to be `Accepted` before they staple, validate and assess the disk
image with `spctl`.

To stop signing, delete the values. The next release then stops at
`signing-readiness` instead of shipping unsigned packages. Revoke a leaked
certificate with Apple or your certificate provider at once, and replace the
secret.
