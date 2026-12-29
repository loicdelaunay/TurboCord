# davey, copied

The end-to-end encryption of calls (Discord's DAVE protocol), used by `crates/client`.

- **Origin**: [Snazzah/davey](https://github.com/Snazzah/davey), folder `davey`, MIT ([LICENSE](LICENSE)).
- **Commit**: `7ef629cb023959777cb904712e12240d45b110e5`, 28 December 2026. `src`, `tests`, `Cargo.toml`
  and `CHANGELOG.md` are exactly those of that commit; only this README is ours.
- **Why a copy**: the last release, 0.2.1, depends on OpenMLS 0.8, which has five known
  vulnerabilities (RUSTSEC-2026-0207, 0208, 0212, 0387 and 0620). This commit moves to OpenMLS 0.10
  and is not released. `deny.toml` refuses dependencies taken from git.
- **How**: `[patch.crates-io]` in the `Cargo.toml` of the workspace. It is not a member of the
  workspace: formatting, clippy and tests leave it alone. Its own tests:
  `cargo test --manifest-path vendor/davey/Cargo.toml --target-dir target/davey`.
- **When to remove it**: as soon as crates.io has a version newer than 0.2.1. Delete this folder,
  the patch in `Cargo.toml` and the line of `.gitignore`, and give the new version in
  `crates/client/Cargo.toml`. Until then, look at its commits before each release of ours: fixes
  do not reach us by themselves.
