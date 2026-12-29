# Releasing

[Français](fr/RELEASING.md)

A release is made by `.github/workflows/release.yml` when a tag `vX.Y.Z` is pushed.
Installed copies of the app find it on their own, if it is signed.

## Once: create the signing key

Until this is done, `crates/update/keys/app.pub` is empty. The app then says that
updates are disabled, makes no request for them, and releases contain neither
`turbocord.json` nor the first plugins.

1. On your own computer, not on a server or in CI:

   ```sh
   cargo run -p turbocord-update --example sign -- keygen \
     --public crates/update/keys/app.pub --secret ~/turbocord.key
   ```

   Without Rust, [minisign](https://jedisct1.github.io/minisign/) makes the same pair:
   `minisign -G -W -p app.pub -s turbocord.key`.

2. Back up `~/turbocord.key` offline, for instance in a password manager and on a USB
   stick. Whoever has it can send code to every user; whoever loses it can no longer
   update anyone. It is not protected by a password.

3. On GitHub, open **Settings › Environments**, create the environment `release`,
   and add the secret `TURBOCORD_SIGNING_KEY` with the *whole content* of the file,
   both lines. With the command line:

   ```sh
   gh api -X PUT repos/loicdelaunay/TurboCord/environments/release
   gh secret set TURBOCORD_SIGNING_KEY --env release < ~/turbocord.key
   ```

   In the same page, restrict the environment to tags `v*`, and require your
   approval if you want a last look before each publication.

4. Commit `crates/update/keys/app.pub`, the public half. Only copies built with it
   can update themselves: people who installed an earlier one have to download the
   next release by hand.

5. In **Settings › General › Releases**, enable immutable releases. The workflow
   uploads to a draft and then publishes it, which is what they need.

The first plugins (`typing-everywhere`, `deleted-messages`) are signed with the same
key. Add it to their entries in `registry/index.json` as `"key": "<second line of
app.pub>"`, so that a first install does not have to trust the release alone.

Never commit the `.key` file, and never paste it in an issue or a chat.

## Each release

1. Set `version` in `[workspace.package]` of `Cargo.toml`, run `cargo check` to update
   `Cargo.lock`, and commit. Say what changes in `docs/CHANGELOG.md` and its translations:
   the section of the version, in English, becomes the release notes, which the app also
   shows. Raise `version` in `extensions/*/plugin.toml` for the
   plugins that changed.
2. Look at the last rehearsal (below), then tag and push.

   ```sh
   git tag v0.2.0 && git push origin v0.2.0
   ```

3. Approve the `release` environment if you asked for it, and check the page of the
   release.

A version with a suffix, like `0.3.0-rc.1`, becomes a pre-release: it is not offered
to installed copies, and the Docker tag `latest` does not move.

The workflow refuses a tag that differs from `Cargo.toml` or that the changelog does not
know, a program that does not open a window on its system, and a secret key that does
not match `app.pub`.

### Rehearsals

A change of the packaging, pushed to `main` or `claude/**`, runs the same workflow without
publishing anything: every file is built, the application is started on each system, and all is
signed with a key made for the occasion. The page of the run keeps the files and a picture of
each window for seven days. **Actions › Release › Run workflow** does it at any time, once the
workflow is on `main`.

### What it publishes

| File | For |
|---|---|
| `TurboCord-*-linux-x86_64.AppImage`, `.tar.gz` | people, and updates |
| `TurboCord-*-windows-x86_64.zip`, `TurboCord-*-macos-*.zip` | people |
| `update-*-windows-x86_64.tar.gz`, `update-*-macos-*.tar.gz` | updates of the app |
| `turbocord-server-*-linux-*.tar.gz` | the server, one static file |
| `turbocord.json`, `turbocord.json.minisig` | what the app checks |
| `<plugin>.wasm`, `<plugin>.turbocord.json`, `.minisig`, `.pub` | the first plugins |
| `SHA256SUMS` | manual verification |

and `ghcr.io/<owner>/turbocord-server`. The first time, make that package public in
its settings on GitHub.

### If a release is bad

Publish a higher version. Copies never go back to a lower one, and a published file
must not be replaced. Meanwhile, deleting the release (or marking it as a
pre-release) makes the previous one the latest again, so nobody new gets the bad one.

A version that does not start removes itself: after two failed starts the previous
one is put back, and that version is not installed again.

## Changing the key

Two keys may be trusted at once, which allows a change without losing anybody:

1. Create the new pair elsewhere and append its public line to `app.pub`, which then
   holds two keys. Release, signed with the **old** key.
2. Once most people have that version, replace the secret with the new key, and `key` in
   `registry/index.json` for the plugins signed with it. Later,
   remove the old line from `app.pub`.

People who skipped the release of step 1 cannot update by themselves any more: keep
some months between the two steps. If the old key was stolen, do not wait, and tell
everyone to reinstall. Creating the second pair right away and keeping it offline
avoids that situation: list it in `app.pub` from the first release.

## Trying it locally

With a key made for the occasion, never the real one:

```sh
cargo run -p turbocord-update --example sign -- keygen --public test.pub --secret test.key
cargo build --release -p turbocord
packaging/linux/package.sh target/release/turbocord 0.2.0 dist
TURBOCORD_SIGNING_KEY="$(cat test.key)" cargo run -p turbocord-update --example sign -- app \
  --version 0.2.0 --repo loicdelaunay/TurboCord --out dist \
  --asset linux-x86_64=dist/TurboCord-0.2.0-linux-x86_64.tar.gz
cargo run -p turbocord-update --example sign -- verify --trusted test.pub dist/turbocord.json
```

`target/`, `dist/` are ignored by git.

## Signatures of the systems

They are separate from the key above, and not paid for at the moment:

- **macOS**: the app is signed *ad hoc*. The first launch is refused; people allow it
  in **System Settings › Privacy & Security › Open Anyway**. Avoiding that takes an
  Apple Developer ID and notarization, to add in `packaging/macos/package.sh`. Without
  it, macOS probably asks for the microphone again after each update.
- **Windows**: SmartScreen warns about an unknown publisher; **More info › Run
  anyway**. Avoiding that takes a code signing certificate, for the `.exe`, before
  `packaging/windows/package.ps1` packs it.

## Dependencies

`packaging/THIRD-PARTY.txt` goes along with the application, in each package and under
**Settings › About**: change it with the versions it names, a test compares them with `Cargo.lock`.
It does not list every library yet.
`ci.yml` runs `cargo deny` on each change and every day, because the plugin engine
compiles untrusted code: a failure of the daily run is a security notice to act upon.
Actions are pinned by commit; the comment next to each gives the version.
