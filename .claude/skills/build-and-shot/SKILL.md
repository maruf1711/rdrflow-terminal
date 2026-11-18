---
name: build-and-shot
description: Compile-check, test, build or screenshot the rdrflow terminal (app/) with its vendored Rust toolchain. Use whenever Rust code in app/ needs to be checked, tested, built or shown, instead of calling cargo directly.
---

# Build, test and screenshot rdrflow-terminal

Don't call `cargo` directly: the app is built with the toolchain in `app/.toolchain`, and a bare
`cargo` picks up a different, machine-wide install. Always go through the script next to this
file, from PowerShell:

```powershell
& ".claude\skills\build-and-shot\dev.ps1" <action> [args]
```

| Action | What it does |
|---|---|
| `check` | `cargo check`. Fast, and safe while the app is open. Run after every set of edits. |
| `test [args]` | Unit tests (`cargo test --release --bin rdrflow-terminal`). Extra args go to cargo, e.g. a test name filter. Uses `target\preview` on its own when the app is open. |
| `build` | The real release build. Exits with code 3 if the app is open: ask the owner to close it, don't kill the process. |
| `shot [png] [switches]` | Builds a preview copy in `target\preview` and saves a screenshot (default `app\shots\now.png`). |
| `lint [args]` | `cargo clippy` warnings. Extra args go to clippy. |
| `fmt` / `fmt apply` | `fmt` lists the files rustfmt would change (exit code 1 if any); `fmt apply` rewrites them. Don't run `apply` across the whole codebase unasked: it buries real changes in formatting noise. |

A Stop hook (`.claude/hooks/stop-check.sh`) runs `check` whenever Claude finishes a turn and sends
the compiler errors back if it fails.

Screenshot switches (passed through to the app; `--fresh` is always added):
`--demo`, `--tradedemo`, `--symbol <s>`, `--tf <tf>`, `--dock <panel>`, `--chart <kind>`,
`--layers a,b`, `--light`, `--about`.

Also `--barw <px>` (bar width; 3-4 zooms out to about two weeks of 1-hour bars) and `--premium`.

Example: `dev.ps1 shot shots\gex.png --demo --dock options --light`

Put a comma list in quotes (`--layers "vollevels,reaction"`): PowerShell otherwise splits it and
the layers silently do not load. `shot` waits for the app to exit and fails (exit 5) if no file
was written.

After `shot`, Read the png to look at the result before reporting on it.

Before saying a change is done: `check` must pass, and `test` must pass if logic changed. Report
real output if either fails.
