# Releasing

How a version of Mirno gets its number, its tag and its page.

## What it takes

- **A certificate.** Without one, macOS refuses a downloaded Mirno until its owner allows it in the settings of the system. It takes a membership in the [Apple Developer Program](https://developer.apple.com/programs/) and a certificate called "Developer ID Application". Only the holder of the account can make it.
- **No certificate for Windows.** Mirno is released there without one, see the [decision](decisions.md#product-and-process). Windows warns that it does not know who made Mirno, and a person has to choose **More info** and **Run anyway**. Say so wherever the download is offered.
- **Terms.** The app comes with the MIT licence of its source, for everyone. Other terms for later official builds wait for the owner and a lawyer, see the [first decision](decisions.md#product-and-process).
- **Systems.** macOS on Apple silicon and Windows are released. The one for Windows is built and tested on a machine of GitHub. Linux needs a build and a try of its own.

The app looks for newer versions on the page of the newest release. Such a release must not be marked as a pre-release, because GitHub leaves those out.

## Build the download

```sh
pnpm build:release
```

It makes a disk image in `target/release/bundle/dmg`. Then it checks that the signature fits, that no program names the home folder of the person who built it, and whether macOS would accept a downloaded copy.

For a build that others download, set these first. Tauri reads them, signs the app and sends it to Apple for the check. The script then does the same with the disk image. The first time, Apple took half an hour. Answer the question of macOS about the certificate at once, because a signature that waits for minutes is refused:

| Variable                            | What it holds                                                                      |
| ----------------------------------- | ---------------------------------------------------------------------------------- |
| `APPLE_SIGNING_IDENTITY`            | The name of the certificate. `security find-identity -v -p codesigning` lists them |
| `APPLE_API_ISSUER`, `APPLE_API_KEY` | The issuer and the ID of a key from App Store Connect                              |
| `APPLE_API_KEY_PATH`                | Where the file of that key is. It stays out of the repository                      |

The setup program for Windows is made on Windows. Without such a computer, a machine of GitHub does it. The run also installs Mirno, opens it, takes a picture and removes it again. The setup program and the picture stay on the page of the run for a week:

```sh
gh workflow run CI --ref main -f system=windows-2025 -f windows-only=true
```

An installed Mirno has its own data folder and its own credentials, apart from a build for development. macOS knows an app by its signature. With a certificate a new version is the same app to the Keychain. Without one, every version is a new app, and the Keychain asks again.

## Each time

1. Choose the number. A fault that is fixed raises the last part. Something new raises the middle one.
2. Write it into `Cargo.toml` at the root, into `apps/desktop/src-tauri/tauri.conf.json` and into every `package.json` that has a version. Run `cargo check`, so that `Cargo.lock` follows. Run `pnpm --filter @mirno/mcp-view build`, because the view holds the number too. `pnpm test:release` fails when one was missed.
3. In [`CHANGELOG.md`](../CHANGELOG.md), describe what changed for the people who use Mirno, and give it the day.
4. Run every check, also the ones that need Docker and the installed agents:

   ```sh
   pnpm verify web licenses rust tools servers installed
   ```

5. Merge it into `main` through a pull request.
6. Build both downloads from that commit. Install the one for Macs from the disk image, and open it once. The run on GitHub does the same with the one for Windows. Fetch what it made, into the folder where the disk image is:

   ```sh
   gh run download <number of the run> -n mirno-windows -D target/release/bundle/dmg
   ```

7. Tag that commit. The name is `v` and the number, because the app reads it from there:

   ```sh
   git tag -a v0.3.0 -m "Mirno 0.3.0"
   ```

   ```sh
   git push origin v0.3.0
   ```

8. Make the page of the release from the part of the changelog, with both files. Add the SHA-256 of each, so that people can check what they got:

   ```sh
   gh release create v0.3.0 --verify-tag --title "Mirno 0.3.0" --notes-file notes.md target/release/bundle/dmg/*.dmg target/release/bundle/dmg/*.exe
   ```

9. Write the number into `released` in `config/site.json`, so that the website offers the downloads. Say the same in the note at the top of `README.md` and in [what works](capabilities.md#the-app). Then publish the website.

A tag that is public is not moved. A mistake gets a new number.

## The website

It is published on its own, whenever its text or its pictures change. How is in [its README](../apps/site/README.md#publish-it).
