# Releasing

`cargo xtask bundle` packages the app with [cargo-packager](https://github.com/crabnebula-dev/cargo-packager), whose settings are `[package.metadata.packager]` in [apps/openspindle/Cargo.toml](../apps/openspindle/Cargo.toml) ([xtask/src/bundle.rs](../xtask/src/bundle.rs)). It needs cargo-packager itself, `cargo install cargo-packager --version 0.11.8 --locked`, the version the workflows install.

Packaging also needs Node.js 22.18 or later and npm. The bundle task stages the Z1 simulator in Cargo's target directory, runs `npm ci --omit=dev --ignore-scripts` there using the simulator lockfile and imports `server.ts` before packaging. Both installers put the result in `tools/z1-simulator` alongside `assets`. Running the simulator requires Node.js on the user's computer.

On macOS it builds the app for Apple silicon and for Intel, joins each binary's two builds with `lipo` into one universal app and packages `target/universal-apple-darwin/release/OpenSpindle.app` and `OpenSpindle_<version>_universal.dmg`, which installs it by dragging it to Applications. Both builds need their Rust targets: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`. The app needs macOS 11 or later. Signed with a Developer ID Application certificate, notarized by Apple and stapled, it opens on any Mac without a Gatekeeper warning ([Releasing from a Mac](#releasing-from-a-mac)); without a certificate the task signs it ad hoc, for this Mac only, and does not notarize it.

On Windows it packages `target/release/openspindle_<version>_x64-setup.exe`, the NSIS installer, for x64, which Windows on Arm runs emulated. It installs OpenSpindle for the user who runs it, in `%LOCALAPPDATA%\OpenSpindle`, without administrator rights, with a Start menu shortcut, and offers to start it. cargo-packager downloads NSIS the first time. The installer is not signed ([Signing on Windows](#signing-on-windows)).

Both carry `openspindle-mcp` (`crates/mcp`), the MCP server the **AI Agents** dialog installs in Claude Desktop and Claude Code ([automation](automation.md#the-mcp-server)), beside the app's executable: in `Contents/MacOS` on macOS, where it is signed and notarized with the app, and in the install folder on Windows. Both carry the `assets` folder (models, tool libraries, images) too: in `Contents/Resources/assets` on macOS and beside `openspindle.exe` on Windows, where the app looks for it, and the Autodesk Fusion add-in, `fusion360/OpenSpindleBridge` beside it, which the Autodesk Fusion dialog installs in Fusion ([Autodesk Fusion](fusion360.md#install-and-connect)). The fonts are compiled in. The app reads `SENTRY_DSN` when it compiles ([Error reports](#error-reports)).

The bundle's Info.plist adds [apps/openspindle/Info.plist](../apps/openspindle/Info.plist) to what cargo-packager writes: the reason macOS shows when the app first reaches the local network, and App Nap turned off, so a job running in the background is never slowed. The app opens no files the system hands it, so the bundles register no file types.

The app's icon is `build/icon.svg`, a flat end mill in its holder, in white on black. The bundles take `build/icon.icns`, `build/icon.png` and `build/icon.ico`, made from it: rendered at 1024 px by macOS Quick Look (`qlmanage -t -s 1024`) over white and over black, its alpha the difference between the two, then `iconutil` for the ICNS and ImageMagick for the ICO's sizes (16 to 256 px). The app sets the same PNG as its window's icon, so a run without the bundle shows it too.

## Versions

Versions follow semantic versioning. [release-please](https://github.com/googleapis/release-please) sets the next one from the titles of the pull requests merged since the last release ([Pull requests](../README.md#pull-requests)): a `fix` or `perf` raises the patch version, a `feat` the minor version, and a breaking change (`feat!:`) the minor version while the version is below 1.0.0 and the major version after. The release pull request writes it into `workspace.package.version` in Cargo.toml, which every crate takes, into the workspace's crates in Cargo.lock, and into `.release-please-manifest.json`, release-please's record of the last release; nobody edits them by hand. release-please's `rust` release type cannot update a workspace whose version is `workspace.package.version`, so [release-please-config.json](../release-please-config.json) uses the `simple` type with those two files as `extra-files`. To release a particular version, such as 1.0.0, end a pull request's description with the line `Release-As: 1.0.0`, and the release pull request takes that version. A release pull request opens only when there is something for the release notes: a `feat`, `fix`, `perf` or `revert` merged since the last release.

The Mac app's build number (`CFBundleVersion`) is the time cargo-packager built it, in UTC, as `YYYYMMDD.HHMMSS`, which grows from one build to the next.

## Releases from GitHub Actions

`main` is the trunk: every change reaches it as a squash-merged pull request that passed CI, and every release is cut from it. [ci.yml](../.github/workflows/ci.yml) runs `cargo xtask ci` on every pull request and every push to `main`, and type-checks the Z1 simulator in `tools/z1-simulator`; [pr-title.yml](../.github/workflows/pr-title.yml) checks that a pull request's title is a Conventional Commit. On release pull requests CI also packages the app on macOS and Windows runners, so a packaging problem shows before the release is tagged, and keeps the builds for testers ([Trying the next release](#trying-the-next-release)).

Every push to `main` runs [release.yml](../.github/workflows/release.yml):

1. release-please keeps a release pull request open, titled `chore(main): release <version>`. It raises the version and adds the release's section to CHANGELOG.md, and every merge to `main` updates it. It changes nothing else, so it can stay open until you want a release.
2. Merging it releases. release-please tags the merge commit `v<version>` and creates a draft GitHub release whose notes are the new CHANGELOG.md section. Two build jobs check out that commit, install the stable Rust toolchain and cargo-packager, and run `cargo xtask bundle`, whose builds use the committed Cargo.lock (`--locked`). On a macOS runner it signs and notarizes the universal app; the job checks that both binaries hold both architectures, that its signature is valid, that it carries its notarization ticket and that Gatekeeper accepts it, and attaches the DMG to the draft as `OpenSpindle-<version>-universal.dmg`. On a Windows runner it builds the installer, which the job attaches as `OpenSpindle-Setup-<version>.exe`, the names README.md gives. Once both have, the publish job publishes the draft as the latest release, "OpenSpindle <version>".

When a build fails, the draft stays unpublished: if the cause lies outside the code (a secret, an Apple outage), fix it and **Re-run failed jobs**; if the code needs a change, delete the draft and its tag (`gh release delete v<version> --cleanup-tag`) and merge the fix, which the next release pull request releases under a new version. Runs of release.yml go one at a time, in push order; while one runs, only the newest waiting push is kept, and a merged release pull request whose run was dropped is released by the next run.

## Trying the next release

Every CI run on the release pull request builds the universal app from the pull request and links the DMG from the run's summary for 14 days: the pull request's **Checks** tab → **CI** → **Summary**. Downloading it needs a GitHub account. It is the code merging would release, so testers can try it before it ships, but it is signed ad hoc and not notarized:

- macOS blocks its first launch: open it once, then choose **Open Anyway** in System Settings → Privacy & Security.
- Quit an installed OpenSpindle first: the build uses the same data folder.

The same run builds the Windows installer and links it beside the DMG. It is not signed ([Signing on Windows](#signing-on-windows)): Windows warns before it runs it, so choose **More info**, then **Run anyway**. It uses the same data folder as an installed OpenSpindle.

**Run workflow** on the CI workflow builds both for any branch.

## Setting up the repository

Once, when the repository is created on GitHub (`OWNER/REPO` below), with the GitHub CLI and admin rights on the repository:

1. Squash merging only, with the pull request's title and description as the commit message, and merged branches deleted:

   ```sh
   gh repo edit OWNER/REPO --enable-squash-merge --enable-merge-commit=false --enable-rebase-merge=false --delete-branch-on-merge
   gh api -X PATCH repos/OWNER/REPO -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=PR_BODY
   ```

2. The ruleset protecting `main`, [.github/rulesets/main.json](../.github/rulesets/main.json): no force pushes or deletion, linear history, and changes only through squash-merged pull requests whose conversations are resolved and whose Checks and PR title checks pass. Repository admins can bypass it when merging a pull request, never by pushing. After a change to the file, `gh api -X PUT repos/OWNER/REPO/rulesets/<id> --input .github/rulesets/main.json` updates it (`gh api repos/OWNER/REPO/rulesets` lists the ids).

   ```sh
   gh api -X POST repos/OWNER/REPO/rulesets --input .github/rulesets/main.json
   ```

3. The release app. release-please opens its pull request with a GitHub App's token, because pull requests opened with a workflow's own token start no workflows, so they would never get the checks `main` requires. Under Settings → Developer settings → GitHub Apps (the organization's, if one owns the repository), create an app with its webhook turned off and two repository permissions, Contents and Pull requests, both Read and write. Install it on this repository only, generate a private key, and store the app's client ID and the key:

   ```sh
   gh variable set RELEASE_APP_CLIENT_ID --repo OWNER/REPO --body <client ID>
   gh secret set RELEASE_APP_PRIVATE_KEY --repo OWNER/REPO < <app name>.private-key.pem
   ```

4. The `release` environment, whose secrets only runs on `main` can read:

   ```sh
   gh api -X PUT repos/OWNER/REPO/environments/release -F "deployment_branch_policy[protected_branches]=false" -F "deployment_branch_policy[custom_branch_policies]=true"
   gh api -X POST repos/OWNER/REPO/environments/release/deployment-branch-policies -f name=main -f type=branch
   ```

5. Immutable releases, so that nobody can change a published release's files or move its tag: `gh api -X PUT repos/OWNER/REPO/immutable-releases`.
6. Under Settings → Actions → General, **Require actions to be pinned to a full-length commit SHA**. The workflows pin every action, and Dependabot ([dependabot.yml](../.github/dependabot.yml)) proposes new pins monthly.
7. Private vulnerability reporting, which [SECURITY.md](../SECURITY.md) points reporters to: `gh api -X PUT repos/OWNER/REPO/private-vulnerability-reporting`.

The `release` environment needs five secrets:

| Secret                     | Value                                                                                            |
| -------------------------- | ------------------------------------------------------------------------------------------------ |
| `MAC_CERTIFICATE_P12`      | The Developer ID Application certificate and its private key, exported as `.p12`, base64-encoded |
| `MAC_CERTIFICATE_PASSWORD` | The password the `.p12` was exported with                                                        |
| `APPLE_API_KEY_P8`         | The App Store Connect API key file (`AuthKey_<key id>.p8`), as text                              |
| `APPLE_API_KEY_ID`         | That key's ID                                                                                    |
| `APPLE_API_ISSUER`         | The issuer ID shown above the list of keys                                                       |

To make them with the GitHub CLI:

1. In Keychain Access → login → My Certificates, right-click **Developer ID Application: …**, choose **Export**, save a `.p12` and give it a password. Then run `base64 -i DeveloperID.p12 | gh secret set MAC_CERTIFICATE_P12 --env release` and `gh secret set MAC_CERTIFICATE_PASSWORD --env release` (it asks for the password), and delete the `.p12`.
2. In App Store Connect → Users and Access → Integrations → App Store Connect API, add a team key with Developer access and download it (Apple offers the file once). Then run `gh secret set APPLE_API_KEY_P8 --env release < AuthKey_<key id>.p8`, `gh secret set APPLE_API_KEY_ID --env release --body <key id>` and `gh secret set APPLE_API_ISSUER --env release --body <issuer id>`.

cargo-packager imports the certificate into a keychain of its own for the build and deletes it afterwards, and the job signs with the only Developer ID Application certificate in it. Until the app and the secrets are set, the release workflow stops with an error naming this page. For private repositories, GitHub bills macOS and Windows runner minutes at higher rates than Linux ones.

## Updates

Installed apps do not update themselves: people install each release over the one they have, from the DMG or the installer. On a Mac, dragging the new app to Applications replaces the old one; on Windows the installer replaces an OpenSpindle it installed before. Releases attach no update feed. **Help › Check for Updates…** opens the releases page.

## Signing on Windows

The Windows installer is not signed, so SmartScreen warns before it runs ("Windows protected your PC") until the user chooses **More info**, then **Run anyway**. [SignPath Foundation](https://signpath.org) signs open-source projects' releases for free with its own certificate, and Windows then names SignPath Foundation as the publisher. It signs only what a project already releases. Its [terms](https://signpath.org/terms) ask for a code signing policy on the project's site, naming who writes, reviews and approves releases ([CODE_SIGNING.md](../CODE_SIGNING.md)), multi-factor sign-in for everyone on the team, and a person's approval of every signing request.

## Releasing from a Mac

This needs the Developer ID Application certificate in the login keychain (only the team's Account Holder can create one: Xcode → Settings → Accounts → Manage Certificates → + → Developer ID Application) and a notarytool keychain profile, made once with `xcrun notarytool store-credentials openspindle-notary --apple-id <Apple ID> --team-id <team id>` and an app-specific password from account.apple.com.

Copy `.env.example` to `.env`, which git ignores, and set `APPLE_SIGNING_IDENTITY` to the certificate's full name, "Developer ID Application: <team name> (<team id>)", and `APPLE_KEYCHAIN_PROFILE` to the profile. Cargo does not read `.env`: load it into the shell, then bundle:

```sh
set -a; . ./.env; set +a
cargo xtask bundle
```

The first signing asks whether `codesign` may use the certificate's key: **Always Allow** saves a prompt per file. `spctl --assess --type execute -vv target/universal-apple-darwin/release/OpenSpindle.app` reports `source=Notarized Developer ID` for a good build. A local build lays the DMG's window out in Finder, which macOS may ask to let the terminal control; on the runners, where `CI` is `true`, cargo-packager skips that.

## Error reports

Apps report errors to Sentry ([architecture.md](architecture.md#errors-and-logs)) when they were built with its DSN, `SENTRY_DSN`, which says where reports go and is not a secret. The app reads it when it compiles (`option_env!`), so it has to be in the environment of the build: `cargo xtask bundle` builds with whatever the shell has, `.env` included once loaded. A build without one only logs errors. Reports name the release `openspindle@<version>`. The release workflow's builds take the DSN from the repository's Actions variables:

```sh
gh variable set SENTRY_DSN --repo OWNER/REPO --body <DSN>
```

## What signing and notarization do

- Signing, on this Mac or the runner, proves the app comes from the certificate's team and has not changed since. cargo-packager signs the executable and then the bundle, with the hardened runtime and a secure timestamp, and then the DMG. The app needs no entitlements: it compiles no code at run time, and outside the App Sandbox it reaches the network and the files the user picks without them.
- Notarization uploads a zip of the signed app to Apple's notary service, which checks it for malware and signing problems and issues a ticket for those exact files; cargo-packager staples the ticket to the app before it builds the DMG, so Gatekeeper accepts the app offline. It is automated, not App Review, and takes a few minutes. A signed app that is not notarized is blocked on other Macs like an unsigned one.
- cargo-packager notarizes with the first credentials it finds: `APPLE_KEYCHAIN_PROFILE`; `APPLE_ID`, `APPLE_PASSWORD` and `APPLE_TEAM_ID`; or an App Store Connect API key, `APPLE_API_KEY` (the key's ID, not the file), `APPLE_API_ISSUER` and `APPLE_API_KEY_PATH`, which the release job uses. Without any it only warns and skips notarization, which the release job's check catches.
- `APPLE_CERTIFICATE` and `APPLE_CERTIFICATE_PASSWORD`, the base64 `.p12` and its password, make cargo-packager sign from a keychain it creates for the build instead of the login keychain; the release job sets them from the secrets above.
