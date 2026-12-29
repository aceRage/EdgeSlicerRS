# Signing the nightlies

Off until it is set up. It uses the same Apple and Azure accounts as EdgeSlicer's own builds, and
secrets of the same names. Secrets cannot be read back from another repository: they are entered
again here.

## 1. The environment

Settings, Environments, New environment: `nightly-signing`. Under "Deployment branches and tags"
choose "Selected branches and tags" and add `main` alone, so that no other branch and no pull request
can reach what is in it. Everything of steps 2 and 3 goes into this environment, not into the
repository's own secrets.

## 2. macOS

| Environment secret | What it is |
|---|---|
| `BUILD_CERTIFICATE_BASE64` | the "Developer ID Application" certificate with its key, exported as .p12, in base64 |
| `P12_PASSWORD` | the password of that .p12 |
| `APP_STORE_CONNECT_KEY_P8` | the App Store Connect API key, in base64 or as its text |
| `APP_STORE_CONNECT_KEY_ID` | that key's ID |
| `APP_STORE_CONNECT_ISSUER_ID` | the issuer ID shown above the keys |

## 3. Windows

In Azure (Microsoft Entra), on the app registration that signs EdgeSlicer: Certificates & secrets,
Federated credentials, Add credential, "GitHub Actions deploying Azure resources", with the
organization `aceRage`, the repository `EdgeSlicerRS`, the entity "Environment" and the name
`nightly-signing`. It is one more beside EdgeSlicer's, which stays.

| Environment secret | What it is |
|---|---|
| `AZURE_CLIENT_ID` | the app registration's application (client) ID |
| `AZURE_TENANT_ID` | the directory (tenant) ID |
| `WINDOWS_SIGNER_SUBJECT` | a part of the certificate's subject, as in EdgeSlicer: what the signature is checked against |

| Environment variable | What it is |
|---|---|
| `ARTIFACT_SIGNING_ENDPOINT` | the signing account's regional address |
| `ARTIFACT_SIGNING_ACCOUNT` | the signing account's name |
| `ARTIFACT_SIGNING_PROFILE` | the certificate profile's name |

## 4. Switch it on

Settings, Secrets and variables, Actions, Variables, New repository variable: `EDGE_SIGN`, with the
value `mac`, `windows` or `mac windows`. One can go first.

Then Actions, Nightly, Run workflow, on `main`, with "force" ticked and "publish" not: it builds,
signs and checks everything and publishes nothing. The packages are the run's artifacts `signed-mac`
and `signed-windows`.

With signing on, a package that cannot be signed stops the publishing: the last nightly stays. Delete
`EDGE_SIGN` to go back to unsigned ones.

The signature names the certificate's owner, as EdgeSlicer's does: anyone can read it in the app.
