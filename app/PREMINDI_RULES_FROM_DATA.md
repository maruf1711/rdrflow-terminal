# Premium indicators (premindi): rules inferred from saved data

Everything below was fitted statistically on saved server output. Nothing here comes from the program's code.

**Data used**

- 174 hourly chart snapshots (90 guidebook, 84 trading-case; one extra snapshot is a 1-minute chart) for 6A, 6B, 6C, 6E, 6J, 6N, 6S. After de-duplication: about 36,400 candles, 34,800 indicator hours, 47,900 minute marks, 378 qubes, 4,539 distinct levels.
- The `chart_page_cache` table of the desktop SQLite DB: 5 pages of live EURUSD, 2,125 contiguous hourly candles (2026-07-15 to 2026-11-16) with the same indicators and, in addition, each level's raw `price`. All other chart tables in the DB are empty.
- Scripts: `C:\Users\user\AppData\Local\Temp\claude\15bfc63e58c55dcb\9397d93c-1698-447f-a5f1-2cbe723088e0\scratchpad\uu\analysis\` (`q1*.py` ATR, `q2*.py` spread, `q3*.py` volume, `q4*.py` pins, `q5*.py` global extremes, `q6*.py` levels, `q7.py` minute marks, `q8*.py` qubes).

**How to read the fit numbers**

- "Jaccard" = hits / (hits + false alarms + misses), counted on marked items only. It is much stricter than plain accuracy because most bars are unmarked.
- Candles are the CFD; the server computes on CME futures. Wicks, highs and lows differ by a few points, so a rule that is exactly right still misses cases near a threshold.

## 0. Facts that differ from the brief

| Topic | What the data shows |
|---|---|
| Field names | Level types are `LEVEL_100_SUP`, `LEVEL_100_RES`, `VOL_LEVEL`, `PROLONGATION`, `DAY_EXTREM_RES`, `DAY_EXTREM_SUP`. There is no `GLOBAL_EXTREMUM` level and no `percentage` value anywhere. |
| `spread` | Not a number. It is a colour class: `LIGHT_GREY`, `DARK_GREY`, `BLACK`, `BLUE`, or absent. |
| `globalExtremeTop/Bottom` | Small integers 0..23 (a bar counter), not prices. |
| `atr` | An hourly ATR (about one hour's range), not the daily one. The daily range is only implicit in the band fields. |
| Trading day | Starts 18:00 New York, last bar starts 16:00 New York, follows US daylight saving (22:00 / 23:00 UTC). The 17:00 NY candle (CME break) exists in the candle files but never in `hours[]`. `dayInfos.from/to` use the same boundaries. |
| Inverted pairs | For USDCAD, USDJPY, USDCHF everything is computed on the futures (1/price) and then inverted. Consequences: bands are symmetric only in 1/price; pin UP/DOWN are swapped relative to the spot candle; RES/SUP and `isResistance` are swapped. |
| `period` | 9 = hourly chart (almost all data). 12 and 1 appear in a few snapshots and were not analysed. |

## 1. ATR

### 1a. Hourly `atr`

**Rule:** `atr = SMA over the last 69 hourly bars of (high − low)`, current bar included, 17:00 NY candle excluded, rounded to the futures tick (0.00005 for 6E).

69 bars = 3 trading days × 23 bars = 72 clock hours.

| Check (DB EURUSD, 1,966 hours) | Result |
|---|---|
| Mean absolute error | 0.000017 (0.3 tick) |
| Exact match after rounding to 0.00005 | 77% |
| Next best windows | 68 and 70 bars (error 0.000018) |

- Other symbols, median relative error: 6E 1.3%, 6J 2.1%, 6A 2.3%, 6B 2.8%, 6C 3.2%, 6S 3.3%, 6N 4.0%.
- Rejected: true range (same or slightly worse), body, EMA and Wilder at any period 3..200, including the 17:00 candle (best window becomes 72, error 0.000019).
- Unknown: the exact rounding mode; how the value is converted for inverted pairs (their `atr` is not on a tick grid).

### 1b. Daily range D and the bands

D is not sent, but `atrRUpOuter − atrRUpInner = D` exactly.

**Rule:** `D = mean of (session high − session low) of the previous 5 trading days`, current day excluded. D is constant during a day.

| Symbol | Median relative error of D | Days |
|---|---|---|
| DB EURUSD | 0.9% | 84 |
| 6B, 6E, 6A | 0.6% | 388 / 141 / 274 |
| 6N | 0.9% | 210 |
| 6S, 6C | 1.3–1.4% | 137 / 234 |
| 6J | 2.9% | 156 |

- Rejected: N = 3, 4, 6, 7, 10, 14 (median error 4.5–18%); true range (1.35%); EMA and Wilder (5.5% or worse); median.
- 17 outlier days are off by more than 15%. Several follow a holiday-shortened session (for example after 2025-04-18), which the server seems to skip. The exact holiday rule is unknown.

**Bands** (direct pairs; `runLow`/`runHigh` = lowest low / highest high since 18:00 NY, current bar included):

```
atrRUpInner = runLow  + 0.5·D      atrRDnInner = runHigh − 0.5·D
atrRUp      = runLow  + 1.0·D      atrRDn      = runHigh − 1.0·D
atrRUpOuter = runLow  + 1.5·D      atrRDnOuter = runHigh − 1.5·D
```

- The identities hold on 100% of 35,114 direct-pair hours (rounding only). The earlier guess (running low + ATR, outer = 1.5×) is right; the ATR is SMA-5 of high−low, not ATR-14.
- The implied running low/high matches the CFD running low/high with a median error of 0.5–1.5% of D.
- 6C and 6S: the same identities hold 100% in 1/price. 6J was not verified this way (my tolerance was mis-scaled for 3-decimal prices); assumed the same.

## 2. spread

`spread` is a colour for the candle body compared with the hourly `atr`. There is no numeric value and no separate flag.

**Rule:** with `b = |close − open| / atr`:

| Class | Condition | Count |
|---|---|---|
| none | b < ~1.0 | 29,856 |
| LIGHT_GREY | ~1.0 ≤ b < ~1.4 | 2,951 |
| DARK_GREY | ~1.4 ≤ b < ~2.85 | 1,607 |
| BLACK | b ≥ ~2.85 | 214 |

- Fit: 97.4% of 34,701 hours; Jaccard 0.825. Fitted cut points: 0.97, 1.42, 2.87 (possibly 1, √2, 2√2).
- "Extremely high spread" in the help text = BLACK.
- Rejected: high−low over atr (88%), body over D (94%), body over the mean body of 69 bars (95%), previous bar's atr (97.2%).

**BLUE (73 cases) is a separate class:** small body, very large range. Median body 0.6×atr, median range 3.3×atr. It always comes with a `*_LONG` pin.

- Best simple rule: `(high − low) ≥ 3×atr and body < 1×atr`. Jaccard only 0.57 (50 hits, 15 false, 23 missed). Treat as approximate.

## 3. volume and volMark

`volume` is the hourly futures volume. Hourly `volMark` exists on 2.5% of hours.

| Class | Count | Class | Count |
|---|---|---|---|
| RED_2 | 418 | BLACK_2 | 105 |
| PINK_DARK_3 | 294 | BLUE | 63 |
| PINK_LIGHT | 188 | PINK_DARK_1 | 33 |
| RED_1 | 120 | RED_3 | 32 |
| BLACK_1 | 110 | BLACK | 15 |

Minute marks use the same names plus `PINK_DARK_2`. Both lists use far more classes than the four colours in the help text.

### 3a. Which hours get a mark

**Best rule:** `volume ≥ 0.95 × max(volume of the previous 56 hourly bars)`.

- Jaccard 0.916 (678 hits, 10 false, 52 missed). Without the 0.95 factor: 0.79.
- The window counts bars, not clock hours: clock-hour windows (24..96 h) give at most 0.67 because of weekends. Windows of 52..60 bars are nearly as good.
- Rejected single thresholds: ratio to the mean of 23..690 bars (at most 0.52), z-score (at most 0.70), ratio to the same hour on previous days (AUC 0.89 only), max of the previous 2 sessions plus today (0.87).
- Misses: a second high bar shortly after a bigger one.
- False alarms: huge isolated 6B bars at 00:00 UTC that the server ignores. Those are also where the rare `BLACK` (no suffix) appears. They look like non-regular volume.

### 3b. Colour of a marked hour

Let `r = volume / mean(volume of the last 115 bars, current included)`; 115 bars = 5 trading days.

| Finding | Evidence |
|---|---|
| PINK_LIGHT if r < 3, PINK_DARK_3 if r ≥ 3 | 99.2% correct; the 115-bar window is sharply the best (92 bars 93%, 138 bars 92%) |
| PINK_DARK vs RED (both r ≥ 3) | PINK_DARK: a higher volume exists within the last ~92–115 bars. RED: new high of that window. |
| RED vs BLACK/BLUE | Roughly r ≥ 5.5–6 (83% with the 115-bar mean; 90% with a z-score over 460 bars at about 5) |
| BLUE | Almost always the highest volume of the whole snapshot (median r ≈ 10) |

- Combined 5-colour rule (suffix ignored): 70% of marked hours. Treat the colour rule as partial.
- **Suffix meaning that is solid:** every hour marked `RED_1`, `BLACK_1`, `BLACK_2` (310 of 310) and 93% of `BLUE` creates a `VOL_LEVEL` at that hour's close. `RED_2`, `RED_3`, all `PINK_*` and bare `BLACK` never do (0 of 924).
- Unknown: what separates RED_1 from RED_2/RED_3, BLACK_1 from BLACK_2 (BLACK_1 tends to be a longer-term record), and the exact BLACK/BLUE thresholds.

### 3c. minuteMarks thresholds

Minute volume is not in the data (the `minute_indicator` table is empty), so thresholds cannot be fitted. See section 7 for what can be said.

## 4. pinBar

Values and counts:

| Value | Count | Value | Count |
|---|---|---|---|
| PIN_DOWN | 3,628 | PIN_DOUBLE_LONG | 225 |
| PIN_UP | 3,341 | CANDLE_PIN_DOWN_LONG | 162 |
| PIN_DOWN_LONG | 931 | CANDLE_PIN_UP_LONG | 131 |
| PIN_UP_LONG | 788 | CANDLE_PIN_DOUBLE_LONG | 96 |
| PIN_DOUBLE | 427 | | |

`PIN_DOWN` = long upper wick; `PIN_UP` = long lower wick (98% on direct pairs; swapped on inverted pairs).

**Rule** (U, L = upper / lower wick, B = body, all divided by hourly `atr`, futures orientation):

```
level(w) = 2  if w ≥ 0.95
           1  if w ≥ 0.45 and w ≥ 2·B
           0  otherwise
no pin        if both levels are 0
side = DOUBLE if both levels > 0, or one is 2 and the other wick ≥ 0.6
       DOWN   if the upper wick is the stronger one, UP if the lower
max level 1 → PIN_<side>
max level 2 → <side>_LONG, with prefix CANDLE_PIN_ if B ≥ 1 and longest wick < B, otherwise PIN_
```

- Fit: 94.3% of 34,701 hours; pin present or absent 95.4%; Jaccard over the 10 classes 0.71.
- The real constants are probably 0.5, 1.0 and "wick ≥ 2×body"; the CFD fit prefers 0.45, 0.95 and 1.75–2.
- Largest errors: 798 short pins predicted as none, 576 none predicted as short pin (near thresholds). Side and LONG are right in about 95% of detected pins.
- Rejected for the short-pin condition: wick share of range (Jaccard 0.66), body ≤ 0.3×range (0.70), body ≤ 0.35×atr (0.69), versus wick ≥ 1.75×body (0.73).
- Not tested: comparison with neighbouring candles.

## 5. globalExtremeTop / globalExtremeBottom

These are counters, not prices.

- 0 = nothing. On a bar that makes a new global high (Top) or low (Bottom) the value is 1.
- It then increases by 1 per bar (5,622 of 5,627 continuations) up to 23, then returns to 0. A new extreme during the count resets it to 1 (1,026 times).
- So non-zero means "a global extreme was set within the last 23 hourly bars, this many bars ago". The extreme price is the high/low of the bar where the counter is 1.
- Non-zero on 14% of hours (Top 5,553, Bottom 2,828 in the raw files).

**Since when:** not a fixed lookback.

- 92% of counter-1 bars are the extreme of the entire snapshot.
- Bars that were clear new extremes over 60–90 days sometimes got 0, so the window can exceed a quarter of CFD history.
- Counter-1 bars with a more extreme bar only days earlier cluster at 2025-03-14..18 and 2025-06-12..16, the weeks of the March and June contract expiries.
- This fits "extreme of the current futures contract cycle, restarted at the roll, measured on futures prices". The exact start date cannot be derived from CFD candles.

## 6. levels

All non-day levels carry one `dayInfos` entry per trading day they were alive inside the snapshot.

**Common fields**

| Field | Meaning | Evidence |
|---|---|---|
| `levelPrice` | The level's price for that day. It drifts daily by a futures-to-spot shift common to all levels (DB: spread across levels 0.00002; median daily change 0.7 pip; one jump of −40 pips). On the creation day it equals the raw `price`. | DB pages |
| `state` | absent = price did not reach the level that day (97% of level-days untouched in CFD); `static` = reached and held; `broken` = traded through | 61,000 level-days |
| `isResistance` | Present on `static` days. 1 = price came from below, 0 = from above (direct pairs; swapped on inverted) | 1,112 of 1,130 on direct pairs |
| `touches` | Running count of days on which the level was touched and held. Increases by exactly 1 per such day, never more. | 604 of 607 |
| `totalTouches` | Final value of that counter | — |
| `isMax` | The `VOL_LEVEL`(s) with the highest running touch count among those alive that day; ties share it | 135 of 135 days where every count was known; no counter-example on 15,500 partly known level-days |

Unknown: the exact touch tolerance. Counting candles whose range contains the price reproduces the daily yes/no only about 80% (CFD vs futures).

**Second pass, 2026-11-17** (scripts `r1.py`..`r10.py`, table `lvdays.pkl` of 61,265 level-days):

- Reached: a bar within 0.2 hourly ATR of the level, from the side of the session's open. Marked days missed / unmarked near-misses: 0.15 gives 68 / 12, 0.20 gives 32 / 23, 0.25 gives 17 / 52.
- `static` vs `broken`: at most one hourly close on the far side of the session's open is `static`, two or more is `broken`: 95.2% of 2,715 reached `VOL_LEVEL` days (none allowed 86.9%, two allowed 91.4%, excursion thresholds at most 85.5%, session close 74.6%). `LEVEL_100` behaves the same (one close: 70 static, 5 broken).
- After a `broken` day the level carries no state on later crossing days (860 cases) until a day holds it again (`static`, counter +1); `broken` never follows `broken` directly.
- The creation day has a state too, judged on the hours after the marked one with the side taken from the session's open: 96.0% of 199.
- Which hours make a `VOL_LEVEL`: a marked hour with at most one volume as high among the previous 460 hourly bars (20 sessions). 188 marked hours with 700 bars of history: 39 right, 2 false, 6 missed. BLACK_1 is the record of that window (18 of 23), BLACK_2 the second (19 of 25), RED_1 mostly the second, RED_2 the third or lower.
- Live EURUSD pages of the DB, 26 volume levels: server 61 held days, this rule 65, the earlier rule (range holds the price, no close beyond) 36.

**Per type**

| Type | Per chart (median, max) | Lifetime | Price and origin |
|---|---|---|---|
| LEVEL_100_RES / _SUP | 14 / 10, max 46 / 30 | Until 14 days after the day it is broken (257 of 442 broken levels exactly 14 days, the rest 0–17). Unbroken ones live for years. | High (RES) or low (SUP) of the hourly candle at `fromTs`; median error 0.04×atr. A swing extreme with no more extreme bar for about 100 bars on each side: 85% of measurable cases have ≥ 100 bars; 61% are also the session extreme. |
| VOL_LEVEL | 18, max 37 | 6 calendar months (183–188 days in 92%); not removed when broken | **Close** of the hourly candle at `fromTs` (median error 0.036×atr; nearest of O/H/L/C is the close in 185 of 202). Created by an hour marked RED_1, BLACK_1, BLACK_2 or BLUE (201 of 202). `fromTs` is on the hour, mostly 08:00, 10:00, 14:00 NY. |
| PROLONGATION | 1, max 6 | 30–35 days | A `VOL_LEVEL` that was `isMax` on the last day of its 6 months is re-issued under a new id with the touch count reset to 0 (46 of 46 `isMax` expiries; 55 of 272 expiries overall; prolonged ones had 3..21 touches). Same price, far from the candle at its own `fromTs`. |
| DAY_EXTREM_RES / _SUP | 12 each, max 160 | One session (18:00 → 16:00 NY) | Previous session's high (RES) / low (SUP). Median error 0.9% of the previous day's range on direct pairs (n = 1,828), 1.6% on inverted (n = 1,062, RES = spot low). |

- `VOL_LEVEL` price is not the price of a minute mark in that hour (only 13 of 202 coincide).
- `DAY_EXTREM` state (171 snapshots that carry state): absent = not reached (1,383 of 1,426); `broken` = an hourly close beyond it (978 of 982), median overshoot 0.51 of the previous day's range; `static` with `touches = 1` = reached with a small overshoot (median 0.085). 148 of 350 `static` cases also had an hourly close beyond, so the exact static/broken boundary is unknown.
- Unknown for LEVEL_100: how soon after the swing the level appears; why 15% have fewer than 100 clear bars (CFD differences or another rule).

## 7. minuteMarks

- **Values:** RED_2 32%, PINK_DARK_3 23%, PINK_LIGHT 12%, BLACK_2 10%, BLACK_1 9%, RED_3 6%, RED_1 4%, BLUE 3%, PINK_DARK_1 0.8%, PINK_DARK_2 0.1%.
- **Timestamp:** a 1-minute bar start.
- **Price:** the close of that 1-minute candle. Exact on 7 of 7 marks in the only 1-minute snapshot. All 47,852 marks lie inside the high–low of their hour, spread evenly across it (median position 0.50), so there is no link to the hourly open/high/low/close.
- **How many:** median 32 per trading day (5th–95th percentile 20–42, max 54), about 1.4 per hour. Per day on average: 10 RED_2, 7.3 PINK_DARK_3, 3.7 PINK_LIGHT, 3.1 BLACK_2, 2.8 BLACK_1, 1.8 RED_3, 1.2 RED_1, 0.9 BLUE. The stable daily count suggests ranking against a rolling baseline, not a fixed threshold.
- **Where:** minute 00 is three times over-represented, then :59 and :30; hours 08:00, 10:00 and 14:00 NY. The number of marks in an hour rises with hourly volume (median volume 1,371 with no mark, 9,649 with 8 or more).
- **DB format:** marks are nested under their hour; some have no `price`.
- **Lifetime:** the saved data has no end time, touch or state for minute marks. The constants 24, 48, 60, 3600 can be neither confirmed nor refuted. The only supporting hint is that hourly marks use windows that are whole trading days (56 bars ≈ 2.4 days, 115 bars = 5 days).

## 8. qubes

- **Values:** `QUBE_S` (471 raw, 81%) and `QUBE_MAX` (113, 19%). At most one per trading day.
- **Timestamp:** always 16:00 NY (20:00 / 21:00 UTC), the last bar of the session. Spread evenly over weekdays.
- **Frequency:** 25% of trading days (363 of 1,458 complete days).
- It is the "accumulation day" mark: the day's hourly closes stay in a narrow band compared with how much the bars moved.

**Rule** (the 23 hourly bars of the session, 18:00..16:00 NY):

```
X = Σ |close − open|  /  (max close − min close)

X ≥ ~3.45        → QUBE_S     (average potential)
X ≥ ~4.7         → QUBE_MAX   (increased potential)
otherwise        → no mark
```

- Fit: 3-class accuracy 94% on 1,458 days. Presence Jaccard 0.85 (340 hits, 36 false, 23 missed); AUC 0.992. MAX vs S 92.6%.
- 54 of the 60 presence misses lie within 0.3 of the threshold, which is CFD noise.
- Clean constants may be 3.5 and 4.75 (accuracy 94.0%); the fit cannot tell 3.4 from 3.5.

| Rejected alternative | Presence Jaccard |
|---|---|
| Σ\|close-to-close change\| / close range | 0.84 |
| Body range including opens / Σ\|body\| | 0.80 |
| Day range / Σ hourly ranges | 0.63 |
| Standard deviation of closes / mean hourly range | 0.66 |
| Day range / hourly atr | 0.54 |
| Day range / D | 0.46 |
| Volume against 5-day mean | AUC 0.63 |
| Inside day | AUC 0.61 |

Qubes are not level-reaction markers: they have no price and occur only at session end.

## 9. Still unknown

1. Hourly volMark: the exact presence rule (the 0.95 × 56-bar-max rule is empirical) and the full colour and suffix logic beyond the PINK_LIGHT / PINK_DARK cut and the level-creating classes.
2. minuteMarks: every threshold and the lifetime.
3. spread BLUE: exact rule.
4. Global extremes: exact start of the cycle.
5. D: holiday handling; rounding of `atr` on inverted pairs.
6. Levels: touch tolerance, static vs broken boundary, when a LEVEL_100 is first published.
7. All thresholds are fitted on CFD candles; values such as 0.45/0.95 (pins) and 0.97/1.42/2.87 (spread) are probably round numbers on futures data.
