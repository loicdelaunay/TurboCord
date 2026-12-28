# TurboCord

Read `docs/ARCHITECTURE.md` first: decisions, rules and crate contracts.

- Build and test: `cargo test -p <crate>`, `cargo clippy -p <crate> --all-targets`, `cargo fmt`.
- The GUI needs the packages listed in `docs/DEVELOPMENT.md`; it runs under Xvfb with lavapipe.
- `extensions/*` are separate crates built for `wasm32-unknown-unknown`, see `docs/PLUGINS.md`.
- Documentation is in English in `docs/`, translated in `docs/<language>/` (`docs/fr/`). Change both together.
- Never route a request with a bare snowflake: use `Key`. Never log a token.
- `gpui-kit` and `gpui-kit-material` versions are pinned together; do not bump one alone.
