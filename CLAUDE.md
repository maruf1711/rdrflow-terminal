# rdrflow terminal

`app/` is the product: a standalone Rust / egui trading terminal. Everything else in this folder
is the investigation of the original program whose indicators it rebuilds.

## Rules that always apply

- **Decompile first.** Never change an indicator from pictures or guesses. Decompile the
  original's code for it first (the logic is in its Kotlin jar, not the launcher exe), then record
  every value with its class / method in `app/MECHANICS.md` and `app/mechanics.json`.
- **Never write the original program's name** in rdrflow code, file names, interface text or
  notes. Use `premindi` (short) or "Premium indicators" (full). Exceptions: the project folder
  name and class / jar / exe names quoted as evidence in `MECHANICS.md`.
- **Standalone app.** No link to MetaTrader or any other broker terminal, not even as an optional
  data source. Broker connectivity goes through native APIs only.
- **Never place, change or close an order yourself**, and never run against a real account. Live
  trading is tested by the owner in the app.
- **Secrets never go in chat or plain files.** Tokens and passwords are typed into the app's
  Connections panel or passed as environment variables; saved logins are DPAPI-encrypted by
  `src/secrets.rs`. Never put them in `workspace.json`.
- **Brand colours:** direction is sky `#22C3E6` / amber `#F2994A`, never green / red; gold only
  for risk / Pro; numbers in JetBrains Mono (`src/theme.rs`).

## Building and checking

Use the `build-and-shot` skill, not a bare `cargo`: the app is built with the toolchain vendored
in `app/.toolchain` (a bare `cargo` picks up a different, machine-wide install), and the release
exe is locked while the owner has the app open.

Before changing an indicator, follow the `indicator-change` skill. After changing order or login
code, run the `trade-path-reviewer` agent. For provider or crate documentation, use the
`docs-researcher` agent.

## Gotchas

- The Dukascopy feed blocks the IP for minutes after a few quick requests: never probe it in
  parallel.
- All current data providers are temporary test sources; don't polish them.
- `app/.cargo/config.toml` hardcodes this folder's path; update both lines if the folder moves.
