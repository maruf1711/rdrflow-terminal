---
name: indicator-change
description: The required order of work for adding or changing a Premium indicator (premindi) in the rdrflow terminal - evidence first, then code, then tests. Use before touching app/src/premindi.rs or app/src/indicators.rs, or when new information about how an original indicator looks or behaves arrives.
---

# Changing a Premium indicator

The owner rejects indicator changes made from pictures or guesses. Every change needs evidence
from the original first. Work in this order and do not skip ahead.

## 1. Find out which kind of fact it is

- **How it is drawn** (colours, line widths, shapes, labels, styles): this is in the original's
  jar and can be decompiled.
- **How it is calculated** (values, thresholds, levels): the original computes nothing locally; its
  server sends the values. These rules can only be fitted from the output the original saved on
  this computer.

## 2. Get the evidence

**Drawing code: decompiled evidence.** What was already read from the jar (painters, style
presets, entry points) is recorded in `app/MECHANICS.md`; check there first. The `craft-anything`
decompiling tools used for that are no longer attached to sessions (retired 2026-11-18), so a
drawing detail that the sheet does not cover cannot be decompiled from here: treat it as an
estimate under the rule below.

**Calculated values: fit from saved data.** The saved example charts and the chart cache are
described in `app/PREMINDI_RULES_FROM_DATA.md`. Fit the rule against them and state how well it
fits. Never open the original's credential files and never call its server.

If neither source can answer the question, say so and mark the value as an estimate in the code
and in the sheet. Do not present an estimate as recovered.

## 3. Record it before coding

Put every value into `app/MECHANICS.md` and `app/mechanics.json` with where it came from: the
class / method for decompiled facts, or the data set and fit quality for fitted rules. Fitted rules
also go into `app/PREMINDI_RULES_FROM_DATA.md`.

## 4. Change the code

`app/src/premindi.rs` holds the rules, `app/src/indicators.rs` and `app/src/chart.rs` the drawing.
In the app's own code and interface the original's name is never written: use `premindi` or
"Premium indicators".

## 5. Prove it

- Add or update a unit test next to the change.
- Run `dev.ps1 test` from the `build-and-shot` skill.
- For fitted rules also run the saved-chart comparison:
  `dev.ps1 test -- --ignored premindi_rules_match`
- For drawing changes take a screenshot with `dev.ps1 shot` and look at it.

## 6. Report

Say what the evidence was (class / method, or data set and fit), what changed, and what is still
an estimate.
