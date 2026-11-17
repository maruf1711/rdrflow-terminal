---
name: build-and-shot
description: Compile-check, test, build or screenshot the rdrflow terminal (app/) with its vendored Rust toolchain. Use whenever Rust code in app/ needs to be checked, tested, built or shown, instead of calling cargo directly.
---

# Build, test and screenshot rdrflow-terminal

A bare `cargo` does not work here: the toolchain lives in `app/.toolchain`. Always go through the
script next to this file, from PowerShell:

```powershell
& ".claude\skills\build-and-shot\dev.ps1" <action> [args]
```

| Action | What it does |
|---|---|
| `check` | `cargo check`. Fast, and safe while the app is open. Run after every set of edits. |
| `test [args]` | Unit tests (`cargo test --release --bin rdrflow-terminal`). Extra args go to cargo, e.g. a test name filter. Uses `target\preview` on its own when the app is open. |
| `build` | The real release build. Exits with code 3 if the app is open: ask the owner to close it, don't kill the process. |
| `shot [png] [switches]` | Builds a preview copy in `target\preview` and saves a screenshot (default `app\shots\now.png`). |

Screenshot switches (passed through to the app; `--fresh` is always added):
`--demo`, `--tradedemo`, `--symbol <s>`, `--tf <tf>`, `--dock <panel>`, `--chart <kind>`,
`--layers a,b`, `--light`, `--about`.

Example: `dev.ps1 shot shots\gex.png --demo --dock options --light`

After `shot`, Read the png to look at the result before reporting on it.

Before saying a change is done: `check` must pass, and `test` must pass if logic changed. Report
real output if either fails.
