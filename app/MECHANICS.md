# How the original works (rule sheet)

The target `UniqUnits.exe` is only a Java launcher (jpackage, MSVC). The real program is
`app/uniqunits-app.jar`: a Kotlin Compose Desktop app (Skiko), obfuscated (`com.uniqlab.*`).
Addresses below are JVM classes/methods in that jar, except the launcher table.

## The launcher (native, read with Ghidra)

| Function | What it does |
|---|---|
| `FUN_14000c184` @ 0x14000c184 | Matches config keys (app.version, app.mainjar, app.mainmodule, app.mainclass, app.classpath, app.modulepath, app.runtime, app.splash, app.memory, arguments, java-options). |
| `FUN_140015ebc` @ 0x140015ebc | `Jvm::initFromConfigFile` (jdk.jpackage JvmLauncher.cpp): builds the Java command line: `--module-path`, `-classpath`, `-splash:`, each java-options line, `-Djpackage.app-path=`, main module or class, `-jar`, then `arguments`. |
| `entry` @ 0x140021c00 | CRT start (`__security_init_cookie`, `__scrt_common_main_seh`). A search of the program's strings for atr/indicator/chart/volume finds only DLL-loader text and the product name. |
| `FUN_14000c48c` @ 0x14000c48c | Matches the config sections Application, JavaOptions, AppCDSJavaOptions, AppCDSGenerateCacheJavaOptions, ArgOptions. The program holds no zoom/candle/bar/scale text. |
| `FUN_140005874` @ 0x140005874 | `findJvmLib` (AppLauncher.cpp): finds the Java runtime from `app.runtime` ("Using Java runtime from ..."), fails with "Failed to find JVM in ...". |

A search of the program's strings for logo/watermark/icon/title finds nothing: the window, its icon
(`app_logo.svg`, used by `com.uniqlab.desktop.MainKt`) and title live in the jar.

UniqUnits.cfg gives `app.classpath=$APPDIR\uniqunits-app.jar` and `app.mainclass=com.uniqlab.desktop.MainKt`, so the
native program holds no chart or indicator logic; everything below comes from the jar.

## Where the indicators come from

* The original does **not** compute its indicators on the computer. It downloads them from its
  own server (`chartHttpService`, repositories `HourIndicatorsRepositoryImpl`,
  `DayIndicatorsRepositoryImpl`, `MinuteIndicatorsRepositoryImpl`, live websocket
  `com.uniqlab.desktop.chart.ws.WsHourLive`, `WsQube`, `WsLastQube`).
* Per hour bar the server sends (`HistoricalHourIndicatorsDto$Payload$HoursResponse`):
  `ts, atr, atrRUp, atrRUpInner, atrRUpOuter, atrRDn, atrRDnInner, atrRDnOuter, spread, volume,
  volMark, pinbar, globalExtremTop, globalExtremBottom, minuteMarks`.
* Levels (`LevelsResponse`): `id, type, price, from, to, totalTouches, daysInfo`; day info
  (`DayInfoResponse`): `levelPrice, isResistance, isMax, touches, percentage, state, from, to`.
* Day extremes (`DayExtremeResponse`): `id, type, price, from, to, touches, state, _cmePrice`
  (note `_cmePrice`: the original also maps its CFD levels to the CME futures price).
* Indicator types (enum `com.uniqlab.chart.api.model.IndicatorType` strings): CANDLE_REVERSAL,
  CHART_SPREADS, CHART_VOLUME, CHART_VOLUME_MARKS, DAY_EXTREMUM, DYNAMIC_LEVEL_REACTION,
  ELEVATED_VOLATILITY_1_0_ATR, EXTREME_VOLATILITY_1_5_ATR, VOLATILITY_1_ATR, VOLATILITY_1_5_ATR,
  FALSE_BREAKOUT_PREV_DAY, GLOBAL_EXTREMUM, LEVELS_PROLONGATION, LEVELS_RESISTANCE,
  LEVELS_SUPPORT, LEVELS_VOLUME, LEVEL_REACTION, MINUTE_MARKS, PINBARS, PIN_BAR,
  TREND_BY_MAX_VOLUME, TREND_BY_TOP_RATED_VOLUME.
* Level kinds (class `com.uniqlab.chart.b.b.f`, LevelMappers): LEVEL_100_RES, LEVEL_100_SUP,
  DAY_EXTREM_RES, DAY_EXTREM_SUP, VOL_LEVEL, PROLONGATION. Pin kinds (`com.uniqlab.chart.b.b.j`):
  PIN_UP, PIN_DOWN, PIN_DOUBLE.

Because those numbers are made on the original's server, the rebuild computes its own versions
locally from prices and futures volume, by rules fitted on the server output saved on this
computer (see "Rebuild formulas").

## Values read from the code

| Rule | Value | Source |
|---|---|---|
| Up candle colour (premindi style) | 0xFFBBBBBB (light grey) | `com.uniqlab.chart.b.b.l.a(E)I`: `close >= open ? -4473925 : -16777216` |
| Down candle colour (premindi style) | 0xFF000000 (black) | same |
| Volume bar colour | same as its candle | `com.uniqlab.chart.b.b.s.a/b` call `l.a(bar)` |
| Pin-bar marker offset | 0.15 × (high − low) beyond the extreme | `com.uniqlab.chart.b.b.j.a(List,Map,String)` |
| Pin-bar kinds | PIN_UP → mark below low, PIN_DOWN → above high, PIN_DOUBLE → both | `com.uniqlab.chart.b.b.j.a(String,String)` |
| ATR bands per hour | server sends 6 (atrRUp, atrRDn, atrRUpInner, atrRDnInner, atrRUpOuter, atrRDnOuter) plus atr; only 4 are drawn: atrRUp, atrRDn, atrRUpOuter, atrRDnOuter (the Inner pair is parsed and never read) | `HourIndicator$$serializer.<clinit>` field names; `com.uniqlab.chart.b.b.a.a(List)` builds `api.model.a$a(ts, atrRUp, atrRDn, upInner, dnInner, upOuter, dnOuter)`; its getters b/c/d/e return atrRUp/atrRDn/atrRUpOuter/atrRDnOuter |
| Volatility thresholds | 1.0 ATR and 1.5 ATR | IndicatorType names `*_1_0_ATR`, `*_1_5_ATR` |
| Constructor defaults (corrected) | thicknessLevelVolumeMax 2.5; colorTouchNow 0x9CF691FF; thicknessIvlExtreme 0.7 and thicknessIvlHigh 0.7. None of these belong to the ATR band (an earlier version of this sheet said they did) | `ChartStyleSettings.<init>(...,II,DefaultConstructorMarker)` mask bits 7, 25, 30, 31 matched to the field order of `ChartStyleSettings.toString` |
| ATR range look, light preset | fill colorAtrFillInner 0x38D0D0D0; inner lines colorAtrStrokeInner 0x802A2A2A, thicknessAtrStrokeInner 0.5; top outer colorAtrOuterTop 0x99FF9193, thicknessAtrOuterTop 1.7; bottom outer colorAtrOuterBottom 0xFF91FFAE, thicknessAtrOuterBottom 1.7 | `ChartStyleSettings$a.f()` (constructor args 16–22) |
| ATR range look, dark preset | fill 0x128C929B; inner 0xFF737980 @ 0.5; top 0xFFA6383D @ 1.7; bottom 0xFF32795C @ 1.7 | `ChartStyleSettings$a.g()` |
| Window minimum | 768 × 680 (640 + 40 title bar) — used here as the smallest window (that MainKt.d/e set the minimum is *inferred* from their use) | `com.uniqlab.desktop.MainKt.<clinit>` (`sipush 768`, `sipush 640`, `bipush 40` via `course.impl.b.a.a.f.f.d()/e()`) |
| Chart logo | the original draws no logo on its chart (no logo/watermark resource in the chart module); the rdrflow watermark is the person's own branding request | `composeResources/com.uniqlab.chart.impl.generated.resources` |
| Chart background (light) | chartBackground 0xFFFFFFFF, pageBackground 0xFFFCFCF8, border 0xFF212119; used whenever the style's colorChartBackground is unset (both presets leave it unset). Dark theme comes from `y$a.b(...)` | `com.uniqlab.chart.a.y$a.a(FontFamily,I,I,Z)`; selection `y$a.a(Z,...)`; fallback `com.uniqlab.chart.a.z.a(y, ChartStyleSettings)` |
| ATR painter | for each hourly record i: x from its bar to the next record's bar (step); fill a rectangle from min(y(atrRUp), y(atrRDn)) to max(...) with the fill colour (drawn even when the two have crossed); a horizontal inner-stroke segment at atrRUp and at atrRDn; a segment at atrRUpOuter (top colour/width) and at atrRDnOuter (bottom colour/width); a NaN value breaks that line | `com.uniqlab.chart.a.b.b.a(b.a,b.b,b.b,b.g)` |
| Crisp lines | with the crisp-lines flag on, every ATR stroke is drawn at least 1 px wide (`max(width, 1)`) and the width it wanted turns into opacity: alpha × clamp(wanted / drawn, 0.25, 1). Off, widths and opacity are left as they are. The rebuild draws crisp (flag default *estimated* on) | `com.uniqlab.chart.a.b.b.a(ZF)F`, `com.uniqlab.chart.b.d.l.a(FFF)F` (painter passes 0.25f) |
| Layer opacity | ChartLayerAlpha(atrBand, pinBars, qubes, extremes), each 1.0 by default; the chart passes atrBand to the ATR painter (`b.b(F)` from `k.a()` in `com.uniqlab.chart.a.q.a`), which multiplies the fill and line colours by it (`l.a(color, f)`). Rebuilt as the ATR range's "Opacity" setting, default 1.0 | `com.uniqlab.chart.a.k` (toString names, `<init>(FFFFI,…)` `fconst_1` ×4) |
| ATR line widths on screen | width = full + (full·floor − full) · clamp((z − 5)/(250 − 5), 0, 1); outer floor 0.23529412, at least 0.5 px; inner floor 0.3, at least 0.2 px; times screen density. z is the chart's zoom number passed in by `com.uniqlab.chart.a.q.a` (taken here as bars on screen, *inferred* from its 5..250 range). With a second zoom limit set the curve bends at z = 84 | painter (`ldc 0.23529412f`, `0.3f`, `0.5f`, `0.2f`); curve `com.uniqlab.chart.a.r.a(DFFDD)F`; defaults 5 and 250 in `r.a(Lr;DFFDDILObject;)F`; 84 in `r.a(DFFLDouble;)F` |
| ATR records to bars | each record's hour is matched to a bar index by its timestamp (`j.a([J,J)`), shifted −0.5 bar when the candle-centre flag is on | `com.uniqlab.chart.a.j.a(List,b.d)` |
| Crosshair readout | O/H/L/C plus atrRUp, atrRDn, atrRUpOuter, atrRDnOuter of the hourly record nearest in time to the bar under the cursor | `components.y.a(b.d, b.c)` |
| Style holder mapping | ChartStyleConfig fields colorAtrOuterTop/Bottom, colorAtrFillInner, colorAtrStrokeInner, thicknessAtrOuterTop/Bottom, thicknessAtrStrokeInner are read by the painter through `b.d.c.o/p/q/r` and `P/Q/R` | `com.uniqlab.chart.b.d.c.a(b.d.h)`, `b.d.h.toString` field names |
| Style settings that exist | candle up/down fill+border, ATR inner fill/stroke, ATR outer top/bottom, day extremum, global extremum top/bottom, level default/volume/volume-max, prolongation, support/resistance default/H1, touch now/support/resistance, last price, ask | `ChartStyleSettings$$serializer` field names |
| Drawing tools | trend line, ray, horizontal line, vertical line, rectangle, arrow (up/down), text, trajectory; line styles solid/dashed/dotted; widths 1–4 px | chart string resources (`strings.commonMain.cvr`) |
| Chart periods | minute / hour / day processors (`MinutePeriodProcessor`, `HourPeriodProcessor`, `DayPeriodProcessor`) | `com.uniqlab.chart.impl.presentation.screens.chart.handlers` |

## Rebuild formulas

The indicator *values* are made on the original's server, so no formula could be read from its
code. On 2026-11-17 they were fitted on the server output the original keeps on this computer:
174 example charts (`~/.uniqunits/guidebook_charts`, `trading_case_charts`, hourly, 6A 6B 6C 6E
6J 6N 6S, about 34,800 hours) and the chart cache of its database (EURUSD, 2,125 hours). The full
report with every rejected alternative is `PREMINDI_RULES_FROM_DATA.md`; the code is `src/premindi.rs`.
"Fit" below is how often the rule gives the server's own answer on those hours; the candles are
the CFD while the server computes on the CME future, so a right rule still misses near a
threshold. The test `premindi_rules_match_the_saved_example_charts` (run with `--ignored`) repeats
the comparison with the Rust code: hourly ATR 3.1% mean error, ATR range boundaries 2.6% of the
daily range, spread grade 96.9% the same, pin bar present or not 95.8%, volume mark present 276
of 299, accumulation day 94.3%.

| Rule | Value | Source and fit |
|---|---|---|
| Trading day | from 18:00 New York to the bar that starts at 16:00; the 17:00 New York hour (the exchange break) is left out of every calculation; follows US daylight time | `dayInfos.from/to` and `hours[]` of the saved output: the 17:00 candle exists but never has indicators |
| Inverted pairs | USDCAD, USDJPY, USDCHF are computed on the future (1 / price) and turned over, so pin up/down and support/resistance swap. The rebuild computes on the CFD chart itself: the same picture, differences only from 1/x not being a straight line | saved output of 6C, 6J, 6S |
| Hourly ATR (`atr`) | plain average of (high - low) of the last 69 hourly bars (3 sessions of 23), the bar itself included | chart cache, 1,966 hours: mean error 0.3 tick; windows 68 and 70 are next best; true range, EMA, Wilder rejected |
| Daily range D | average (session high - session low) of the previous 5 sessions, the running one not counted | `atrRUpOuter - atrRUpInner = D` exactly; median error of D 0.6-1.4% (6J 2.9%); 3, 4, 6, 7, 10, 14 sessions give 4.5-18% |
| ATR range lines | `atrRUp = running low + 1.0 D`, `atrRDn = running high - 1.0 D`, outer at 1.5 D, inner at 0.5 D (sent, never drawn by the original; a switch here, off by default); running since 18:00 New York | holds on 100% of 35,114 hours |
| Spread grade | b = body / hourly ATR: above average (LIGHT_GREY) from 1.0, high (DARK_GREY) from 1.4, extreme (BLACK) from 2.85 | 97.4% of 34,701 hours; fitted cuts 0.97, 1.42, 2.87 |
| Spread "blue" | *approximate*: range of 3 ATR and more with a body under 1 ATR | 50 right, 15 false, 23 missed of 73 |
| Volume mark present | hourly volume of at least 0.95 of the largest of the previous 56 hourly bars | 678 right, 10 false, 52 missed |
| Volume mark grade | r = volume / average of the last 115 hours: above average (PINK_LIGHT) under 3; from 3 "high" (PINK_DARK) when a larger hour stands inside those 115, "record" (RED) when none does; very high (BLACK) from 5.5 | pink light / dark 99.2%; red against black 83%; all five colours 70% - *partial* |
| Volume mark "blue" | *estimate*: very high and the largest of the last 1380 hours (60 sessions), from 460 loaded hours on | the saved charts are too short to fit it; in them blue is almost always the largest hour of the whole chart |
| Pin bar | wicks and body in hourly ATRs: long from 0.95; short from 0.45 when the wick is at least 2 bodies; next to a long wick the other wick counts from 0.6 (double); "candle pin" = long pin whose body is 1 ATR or more and longer than both wicks | 94.3% of 34,701 hours; present or not 95.4%. The true constants are probably 0.5 / 1.0 on futures prices; 0.45 / 0.95 fit CFD candles better |
| Pin marker offset | 0.15 x (high - low) beyond the extreme | from the code (`com.uniqlab.chart.b.b.j`) |
| Accumulation day (`qubes`) | X = sum of hourly bodies / (highest close - lowest close) of the session's 23 hours; average potential (QUBE_S) from 3.45, increased (QUBE_MAX) from 4.7; stamped on the session's last bar | 94% of 1,458 days; day range / ATR, volume, inside day rejected |
| Liquidity levels (LEVEL_100) | high (RES) / low (SUP) of an hourly bar with no more extreme bar for 100 bars on each side; removed 14 days after the day it is broken | price: median error 0.04 ATR; 85% have 100 clear bars; 257 of 442 broken ones leave after exactly 14 days. "Broken" = a session with two or more hourly closes beyond (2026-11-17: of the level-days with exactly one such close 70 are "static" and 5 "broken" on the server; with two or more, 22 against 390) |
| Volume levels (VOL_LEVEL) | the **close** of the marked hour; alive 6 calendar months (183 days), not removed when broken | close in 185 of 202; 183-188 days in 92%. Made by the hours marked RED_1, BLACK_1, BLACK_2 (310 of 310) and BLUE (93%) |
| ... which hours make one | a marked hour whose volume is one of the two highest of the last 460 hourly bars (20 sessions): at most one of them is as high. The old rule (every very high / extreme mark) is the second choice of "Made by" | fitted 2026-11-17 on the 188 marked hours with 700 bars of history: 39 right, 2 false, 6 missed (Jaccard 0.83); windows of 437 and 483 bars give 0.81 and 0.80, "the record only" and "top three" are far worse. It explains the suffixes: BLACK_1 = record of the window, BLACK_2 and RED_1 = second |
| Level rating (`touches`) | +1 for every session that reached the level and held (never more than 1 a day); top rated (`isMax`) = the highest rating among the volume levels alive | 604 of 607; 135 of 135. Fitted 2026-11-17 on 2,024 marked level-days: **reached** = a bar came within 0.2 hourly ATR of the level from the side of the session's open (0.2 gives 32 missed and 23 false; 0.15: 68 / 12; 0.25: 17 / 52); **held** = at most one hourly close on the far side (95.2%; "no close beyond" 86.9%, "at most two" 91.4%). The day that makes the level counts too, on its hours after the marked one (96.0% of 199). A day that broke the level adds nothing and the level stays; the server then leaves later crossings unmarked until a day holds again. Check on the saved live EURUSD (26 levels, Jul-Nov 2026): server 61 touches, this rule 65, the old rule 36; 19 levels exact, 25 within one |
| Prolonged level (PROLONGATION) | a volume level that is top rated when its 6 months end goes on for 30 days under the letter P, rating from 0 | 46 of 46 |
| Day extremes (DAY_EXTREM) | previous session's high and low, for one session; broken = an hourly close beyond | 978 of 982 |
| Global extreme (`globalExtremeTop/Bottom`) | a counter: 1 on the bar that makes a new high (low), +1 a bar up to 23, then nothing | 5,622 of 5,627 |
| ... of what period | *estimate*: since the start of the futures quarter before the current one (quarters start on the Monday before the third Wednesday of March, June, September, December), from 230 bars of history on | the server counts on the contract's own prices and restarts in the roll weeks (2025-03-14..18, 2025-06-12..16); the exact start cannot be told from CFD candles |
| Level reaction | *reconstructed from the help text and the level states*: a session that reached a level and held it reacted - towards buying when it came from above, towards selling from below; the running session's reaction is unconfirmed (the original's purple) | help text `chart_help_reaction_text`; `state` = static / broken and `isResistance` of the saved level days. The saved output has no reaction records to compare with |
| IVL (minute marks) | price = the close of the marked 1-minute bar (7 of 7); about 32 marks a day, of them about 1 blue and 6 black; only blue (extreme) and black (high) become lines; modes "full" and "last 3 days" | saved output; class names near `MinuteVolumeMarkLevel`; style `thicknessIvlExtreme` / `thicknessIvlHigh` 0.7 |
| ... thresholds | *estimate, could not be recovered* (minute volume is not saved anywhere): "high" = the largest minute of the previous 4 hours, "extreme" = of the previous 23 hours; in the full history a line lives 24 h (high) / 48 h (extreme) | shaped after the hourly rule (a record of a window) and sized to give the saved daily counts; 24, 48 and 3600 are constants the original keeps next to these levels, their meaning is a guess |

How the rebuild draws them (`src/indicators.rs`, category "Premium indicators"):

* **ATR Range** (`atrbands`): as before (painter, widths and zoom floors from the code), now with
  D of 5 sessions and plain high - low. Setting "Sessions" 5.
* **Pin Bars** (`pinbars`): since 2026-11-18 drawn as the original draws them (see "Original
  look, decompiled 2026-11-18"): a triangle standing on the mark's price and pointing away from
  the candle, one neutral colour, no text. The long and candle grades still decide whether a pin
  exists, but are no longer shown.
* **Spread** (`spreads`, lower pane): body / hourly ATR of each hour with guide lines at 1.0, 1.4
  and 2.85; the stronger the grade the brighter the bar, gold = the "blue" case.
* **Volume Marks** (`volmarks`, lower pane): hourly exchange volume; grades from dim grey through
  gold to white, violet = extreme.
* **Accumulation Day** (`accrual`): since 2026-11-18 the original's battery with a bolt at the
  foot of the price pane, under the session's last bar (gold; the stronger grade in the text
  colour). No text.
* **Liquidity Levels** (`srlevels`): R / S lines, 9.8 wide on the 1-hour chart and 2.38 on other
  timeframes before zoom; broken ones look the same; "R" / "S" as plain text after the end.
* **Volume Levels** (`vollevels`): gold lines 0.65 wide, the top rated and prolonged ones 3.25;
  the name is the rating alone ("P" for a prolonged level), as plain text after the end.
* **Previous Period Extremes** (`dayext`): high and low 0.84 wide in one neutral colour, long
  dashes, no name. Open / close lines, week / month periods and "FB" marks are ours only.
* **Global Extreme** (`globalext`): since 2026-11-18 a stretch near the top of the pane (a high)
  or near its foot (a low) over the marked hours; not a price line, no name. The switch "Keep
  the last one" went with the price line.
* **Level Reaction** (`reaction`): decompiled 2026-11-18 (drawing only; which day reacts is still
  our reconstruction, see "Rebuild formulas"). In the original a reaction is not a separate
  object: each day's stretch of a level (`LevelUIModel(levelId, startDate, endDate, price,
  touchCount, isMax, highlightType, hasLastDayTouch, touchIndicator, isFirstSegment)`, class
  `com.uniqlab.chart.api.model.r`) carries a `highlightType` RESISTANCE / SUPPORT (enum `r$a`),
  made in `com.uniqlab.chart.b.b.f.a(Integer, String)` from the server's `levelReactionType`
  (1 / 0 / none) and the level's side.
  * Mapper `com.uniqlab.chart.a.j.a(List, b.d, float)` turns it into the "touch area" of a
    `LevelLine(..., touchAreaColorArgb, touchAreaThickness, touchAreaStatic, labelText,
    touchCount, levelType, ...)` (class `com.uniqlab.chart.a.b.g`): colour = `colorTouchNow` when
    `hasLastDayTouch`, else `colorTouchResistance` / `colorTouchSupport` by `highlightType`;
    thickness = 10.0 x scale; `touchAreaStatic` = not `hasLastDayTouch`. For a day extreme the
    finished colour is the fixed grey 0x9CBBBBBB.
  * Style defaults (`com.uniqlab.chart.b.d.c` static init, same three values in
    `ChartStyleSettings$a`): `colorTouchResistance` 0x9CFF9193, `colorTouchSupport` 0x9C91FFAE,
    `colorTouchNow` 0x9CF691FF - all with alpha 0x9C = 156 of 255. (0x9CF691FF is the value once
    wrongly linked to the ATR band.)
  * Painter `com.uniqlab.chart.a.b.h.a(b.a, b.b, b.b, b.g)`: after the level line, a filled
    rectangle from the stretch's start to its end, centred on the level, half-height =
    max(touchAreaThickness x zoomFactor / 2, (static ? 4.0 : 2.5) x scale), where zoomFactor is
    `com.uniqlab.chart.a.r.d(zoom)`, an interpolation between 1.0 and 0.3. When `touchCount` > 0
    and the level is not a day extreme, LEVEL_RESISTANCE or LEVEL_SUPPORT (so: volume levels and
    prolonged ones), the count is written at the middle of the stretch at y = level - half-height
    - 2 x scale, i.e. always over the band; `h.a(List, int, float)` only blanks one of two
    numbers that would overlap.
  * Ours: band 10 px (floors 8 px finished / 5 px running), fill opacity 156, number over the
    band, grey for finished day-extreme reactions. Kept different on purpose: our buy / sell /
    violet brand colours instead of the original's green / red / violet, and the number in the
    band's colour (the original uses its common label colour, `h.q`, value not read). The zoom
    is the original's own since 2026-11-18 (`r.d`: 1.0 at 5 bars on screen, 0.3 from 250 on);
    before that it was an estimate from our bar width.
    History: 2026-11-17 a 7 px band replaced a triangle at the touching bar; 2026-11-18 by-eye
    opacity 150 with 1 px edges and the number under bounce-up days were replaced by the
    decompiled values above.
* **Levels step by day** (decompiled 2026-11-18). The server sends each level as a list of days:
  `DayInfoResponse(ts, from, to, state, percentage, levelPrice, isMax, isResistance, touches)`
  (`com.uniqlab.data.chart.dto.HistoricalHourIndicatorsDto$Payload$DayInfoResponse`), kept as
  `LevelDayInfo(symbol, dayInfoId, period, parentLevelId, from, to, percentage, levelPrice,
  state, isMax, isResistance, touches)` (`com.uniqlab.chart.api.model.LevelDayInfo`; getters
  b() = from, c() = to, d() = levelPrice, e() = state). The mapper
  `com.uniqlab.chart.b.b.f.a(List, List, String, j, List)` loops over those days and makes one
  `LevelUIModel` per day with that day's `from`, `to` and `levelPrice` (state "dynamic" sets
  `hasLastDayTouch`, state "broken" ends the level), so a level is drawn as one stretch a day,
  each at its own price, and its reaction band lies on that day's stretch.
  * Ours (`Hours::day_steps`, `Level::steps`, stepped drawing in `chart.rs`): liquidity levels,
    volume levels and reaction bands take, for each session, the level's futures price less the
    futures - CFD difference at that session's last hour. Before this the whole line and every
    band used today's difference, so on XAUUSD in September 2026 (difference then about +35,
    +2.3 in November) a band stood about 33 dollars over the candles that made it.
  * Estimate: which difference of the day the server uses (ours: the session's last hour,
    smoothed over 30 bars). The +35 for September is inferred from the 34 - 37 dollar gap on the
    owner's screenshot, not read from futures bars.
* **IVL** (`ivl`): thin lines to the right edge; white = extreme, grey = high. Uses the chart's
  1-minute bars, or the finer exchange bars that came with the chart (1-minute under 1-30 minute
  charts, 5-minute under 1-hour and 4-hour ones with the free feed).
* **Premium indicators** (2026-11-17, the person's wording; the original's name is not shown
  anywhere in the program): the eleven above form the list section "Premium indicators". The
  toolbar button "Premium" opens them (plus Volume) as a list of switches that stays open while
  they are switched; "Turn all on" there, and the button under "Ready sets" in the Indicators
  window, put all twelve of `indicators::PREMIUM_SET` on the chart.
* **Side-by-side check with the original (2026-11-17, EURUSD H1, the person's screenshot)**:
  - IVL lines in the original are segments, not rays: about 24 hourly bars long for a "high"
    mark and about 48 for the "extreme" (blue) one, also in the "3D" mode, and a fresh one runs
    on past the last bar. The rebuild now draws them so (length counted in bars).
  - Levels: the original keeps a level at the futures price it was made at and brings it to
    the chart with the day's futures - CFD difference (`levelPrice` drifts daily, steps at the
    roll). The rebuild now finds liquidity and volume levels on bars moved to the futures level
    (`Hours::at_futures_level`) and draws them day by day (see "Levels step by day" below;
    until 2026-11-18 the whole line stood at price - today's difference). Result on that
    screen: the volume level at 1.1145 is at 1.1146 here; the two liquidity levels are there
    but about 10 pips higher (made before a contract roll: the free continuous future rolls
    on another day than the original's); a third one (1.1076) is older than the loaded history.
  - History: the free CFD feed's hourly file of the running month can lag by weeks, which left
    a hole of two weeks in the chart; missing days are now filled from one-minute days (up to
    31). The 1-hour chart loads 2 years of CFD bars and 2 years of futures bars (was 3 months of each). With Exness as the CFD source the older hours are asked page by page (1000 bars a request, a pause between) and kept in `cache/exness/<symbol>_H1.json` (prices only).
* The rules are for hourly bars: finer charts are joined into hours first; on 4-hour and daily
  charts they are applied to the chart's own bars and the legend says so.
* Colours follow the rdrflow brand book (no red / green): the original's blue / black / red /
  pink ranks became violet / white / gold / grey.
* A layer saved by an older version for `atrbands`, `pinbars`, `srlevels`, `vollevels` or
  `globalext` is opened with the new default settings (its old numbers meant something else).
* **Volatility alerts** (`volatility`): unchanged - first bar where the day's range reaches 1.0
  and 1.5 of a 14-day true-range ATR (*estimated*, not refitted).

## Original look, decompiled 2026-11-18

A comparison of the original's drawing code with ours, made on 2026-11-18. Class names are under
`com.uniqlab.chart.` unless written in full. **Checked** = read in the bytecode by the session
that changed the code; **audit** = read by a helper pass and not re-read (treat as a strong lead,
re-read before building on it). The owner chose which rows to follow; "ours" says what the
rebuild does now.

### What is drawn at all

* `IndicatorType` (`api.model.n`, audit) holds only: ATR, CHART_SPREADS, CHART_VOLUME,
  CHART_VOLUME_MARKS, DAY_EXTREMUM, GLOBAL_EXTREMUM, LEVELS_PROLONGATION / RESISTANCE / SUPPORT /
  VOLUME, LEVEL_REACTION, MINUTE_MARKS, PINBARS, QUBES.
* ELEVATED_VOLATILITY_1_0_ATR, EXTREME_VOLATILITY_1_5_ATR, FALSE_BREAKOUT_PREV_DAY,
  TREND_BY_MAX_VOLUME, TREND_BY_TOP_RATED_VOLUME, DYNAMIC_LEVEL_REACTION (with `_LONG` /
  `_SHORT`) are checklist keys of its paper trades (`api.model.v`); CANDLE_REVERSAL, PIN_BAR,
  VOLATILITY_1_ATR, VOLATILITY_1_5_ATR are paper-order entry conditions (`api.model.x`). None is
  drawn on the chart (audit). So our "1 ATR" / "1.5 ATR" and "FB" marks are ours only.
* The client computes nothing for the indicators: it colours and sizes by the server's values.
* Draw order (`a.q`, audit): global-extreme strip, ATR band, levels, the person's drawings,
  candles, pin bars, qubes, top overlay. **Ours: levels are still drawn over the candles** (not
  chosen for change on 2026-11-18).

### Desktop sizes (checked)

`com.uniqlab.desktop.a.<clinit>` builds `ChartElementScales(qube 0.667, qubeMin 2.0,
supResThickness 1.4, levelThickness 1.3, drawingStroke 2.0, atrThickness 1.25,
atrOuterMinCandles 1260, pinBar 1.5, pinBarMin 0.75, levelLabelText 1.275, levelLabelGap 2.5)`;
`desktop.a.b()` puts it into `FullChartLook(textScale 1.25, elementScales, desktopStyle)` unless
the static flag `desktop.O.a` is set, and that flag has no initialiser (false). So the desktop
program uses these multipliers. Ours applies them to level widths, level names, pins and the
battery; whether `textScale` also multiplies the level names was not read.

Zoom curves (`a.r`, checked): `r.d(bars)` runs from 1.0 at 5 bars on screen to 0.3 at 250 (line
widths, touch area), `r.c(bars)` from 1.0 to 0.8 (level names).

### Level lines (painter `a.b.h`, mapper `a.j`; audit unless marked)

| Aspect | Original | Ours now |
|---|---|---|
| Width on screen | max(thickness x `r.d` x type scale, floor), at least 1 px; under 1 px it is drawn 1 px wide with alpha x clamp(width, 0.5, 1) (`b.d.l`, thinLineCompensation) | the same, for `srlevels`, `vollevels`, `dayext`, `reaction`, `ivl` |
| Type scale | supResThickness for support / resistance, 1 for a day extreme, levelThickness for the rest | the same |
| Liquidity level | `thicknessSupportResistanceH1` 7.0 on the 1-hour chart, `...Default` 1.7 elsewhere; floor 2 px; solid; one colour for both sides (light 0xFFC9DCFE; dark 0x995B7FBF on H1, 0xFF7C9CD6 else); "R" / "S", swapped on symbols other than EURUSD, GBPUSD, AUDUSD, NZDUSD; when `isMax`: colour 0xEB2D6CE2 and thickness + 2 | 7.0 x 1.4 on 1 hour, 1.7 x 1.4 elsewhere, floor 2; brand colours by side, alpha 170; no `isMax` look |
| Broken liquidity level | not dimmed or cut; the state only removes the touch count and the highlight | not dimmed (was alpha 90) |
| Volume level | `thicknessLevelVolume` 0.5, colour light 0x99121212 / dark 0xFF4A5059; name = the rating alone | 0.5 x 1.3, gold; the rating alone |
| Top rated volume level | `thicknessLevelVolumeMax` 2.5, colour 0xEB2D6CE2, solid | 2.5 x 1.3, gold |
| Prolonged level | `thicknessProlongation` 2.5, colour light 0xFFA09999 / dark 0xFF6E747C; name "P" | 2.5 x 1.3, gold alpha 150; "P" |
| Day extreme | `thicknessDayExtremum` 1.4 x 0.6 = 0.84, floor 0.5; DASHED; colour light 0xB3000000 / dark 0xFF767D87, the same for high and low; no name | 0.84, floor 0.5, long dashes, the muted colour, no name |
| Dashes | DASHED [16, 16], DOTTED [4, 8] (`b.d.c.<clinit>`), shortened so a stretch holds at least 8 periods | 16 / 16 with the same shortening for the indicators above; 6 / 4 elsewhere |
| Name | plain text right of the line's end, gap 2 x levelLabelGap, centred on the line, size 16 x `r.c` x levelLabelText, the theme's text colour, no box; only for a level whose last stretch reaches the last candle; overlapping names are dropped (`h.a(List,int,float)`) | the same for `srlevels` and `vollevels` (mono font) |
| Edge tag | only when the level runs past the visible right edge: a square at the edge in the theme's fill and stroke with the text centred (`a.h`) | the same (side = text size + 6, our choice) |
| Extent | from the stretch's start to its end time; never a ray; the end is extrapolated past the last candle from the end time, at most 500 bars | a live level ends at the last candle |
| Daily chart | every stretch except a day extreme collapses to one bar | not done |
| Selected level | magenta 0xFFFF00FF blend, width + 3 up to 10, animated | not done |
| Other line types | STOP_LINE, PAPER_LEVEL, PAPER_ORDER, PRICE_ALERT | not done |

### Global extreme (`a.b.e`, `a.b.f`; checked)

A horizontal line at a fixed height of the pane: `0.02 x f` for the top series and `0.98 x f`
for the bottom one (`f` = the pane's height, inferred), from x(startIndex) to x(endIndex) of each
`GlobalExtremumSegment`, width `1.6 x g` (`g` = density, inferred), colours
`colorGlobalExtremumTop` 0xFFF3390B and `...Bottom` 0xFF74D584 (audit), no name. A segment is a
run of hours whose counter is set (audit). Ours: `Output::strips`, the same heights and width,
brand colours; a stretch runs from the hour of the extreme for the hours it stays marked.

### Pin bars (painter `a.b.j`, point `a.b.k` = `PinBarPoint(index, topY, bottomY)`; checked)

* A filled triangle with no outline and no text. For `topY`: apex at y - h, base (x - half, y)
  to (x + half, y), so it stands on the mark and points up, away from the candle; for `bottomY`
  the mirror. x and y are rounded to pixels; half = rint(h / 2).
* Height (audit): dp = max(table(bars on screen) x pinBar, minSize x pinBarMin); table `a.r.b`:
  up to 20 bars 11, 30 -> 6, 50-75 -> 5, 110 -> 4, 180 -> 3, 220 -> 2, 400 -> 1.7, 700 -> 1.4,
  1260 -> 1, read between the points; minSize 2 (1 on a view narrower than 400 dp); at least
  2 px.
* One colour for both sides: the theme's `contentPrimary2` (dark 0xFFE9EBEE; light not resolved),
  times `ChartLayerAlpha.pinBars` (audit). Only PIN_UP / PIN_DOWN / PIN_DOUBLE exist; there is no
  long or candle look (audit).
* Placed on the candle whose time equals the hour's, with that candle's high and low (audit).
  Ours still uses the bar inside the hour that made the extreme and the hour's range.
* Ours: this triangle, the table x 1.5 with the 1.5 minimum, the text colour, no text.

### Accumulation day, "qubes" (painter `a.b.l`, point `a.b.m`; checked)

* A battery on a 29 x 18 grid: body rectangle (0.25, 1.25)-(24.75, 14.75) and terminal
  (25.25, 5.25) sized 3.5 x 6.5, both filled and stroked in the mark's colour; a bolt with the
  points (12.503, 10.488), (6.349, 10.145), (13.069, 0.343), (12.720, 6.609), (18.874, 6.952),
  (12.154, 16.754), filled white (as two quads: 1-2-3-4 and 1-4-6-5) and outlined in the mark's
  colour at 0.7 of the stroke.
* Colour: `b.d.c.y()` when the point's max flag is set, else `b.d.c.x()`; audit: `colorAccrualMax`
  0xFF000000 light / 0xFFE9EBEE dark, `colorAccrual` 0xFFFE6163.
* Position and size (audit): centred on the bar, top = pane height x 0.985 - icon height; width
  2.9 x base, height 1.8 x base, base = max(10 x qube x clamp(view width / 400, 1, 1.25) x
  clamp(bar spacing / 6, 0.15, 1), 1.5 x qubeMin); stroke max(0.5 x width / 29, 0.3).
* Ours: the same shape, place and size; gold, the stronger grade in the text colour; the bolt is
  filled with the chart's background instead of white.

### Lower strips (audit; **not changed, ours still draws histograms**)

* Three strips in fixed order Volume, V. Marks, Spreads (`a.q`, painters `a.b.d`), each 32 dp
  (22 on a compact window; setting `bottomPanelHeight`, 0 = auto; at most half the chart /
  count). No header, ticks, guide lines or hover value.
* Spread: value 1.0 on a graded hour, nothing on the others (`b.b.p`), scale 0..1.05. Colours:
  LIGHT_GREY 0xFFD3D3D3, DARK_GREY 0xFFA9A9A9, BLACK 0xFF000000, BLUE 0xFF0000FF; in the dark
  theme only BLACK changes, to 0xFF35509E (`a.j.a(I)`).
* Volume marks: value 1.0 on a marked hour, nothing on the others. Colours (`b.b.r.b`, by
  "contains"): PINK_DARK 0xFFFA9A9B, PINK_LIGHT 0xFFFFD7D7, RED 0xFFFF0000, BLACK 0xFF000000
  (dark 0xFF35509E), BLUE 0xFF0000FF. The suffixes _1 / _2 change nothing in the drawing.
* Volume: a staircase, not the volume itself: 1 when volume > 0, 2 for a pink mark, 3 red,
  4 black, 5 blue, on a fixed 0..5.25 scale; coloured by the candle (up 0xFFBBBBBB, down
  0xFF000000; dark 0xFFAEB4BD / 0xFF35509E).
* Bar width: step x (0.97 down to 0.6 as the bars on screen go from 5 to 250).
* Our panes show the real body / ATR and the real volume with guides, headers and values.

### Candles in the original's own style (painter `a.b.c`; audit; not changed)

* Body width from a step table (`b.d.b.<clinit>`, step dp -> width dp): 1 -> 0.6, 1.2 -> 1.1,
  1.4 -> 1.3, 1.7 -> 1.6, 2 -> 2, 2.5 -> 2.1, 3 -> 2.1, 3.5 -> 2.4, 4 -> 2.7, 5 -> 3.6, 6 -> 4.3,
  7 -> 5.3, 8 -> 6.3, 10 -> 7.7, 12 -> 9.7, 14 -> 11.6, 17 -> 14.3, 20 -> 16.8, 24 -> 20.3,
  28 -> 23.3, 34 -> 28.3, 40 -> 33.3, 48 -> 39.6; the largest step not over the spacing, no
  interpolation. Under a 2 px body only the high-low line is drawn.
* Every body has a border (0.3-0.6 dp, at least 1 px); the wick has the border's width.
* Light: up fill 0xFFFFFFFF with a 0xFF000000 border and wick, down 0xFF000000. Dark: up
  0xFFE9EBEE (wick 0xFFB9BEC6), down 0xFF3E63DD (wick 0xFF5C7FE6). (The pair 0xFFBBBBBB /
  0xFF000000 in "Values read from the code" colours the volume bars, not the candles.)
* Ours: 0.72 of the bar width, no border, brand colours.

### IVL (audit; not changed)

* Extreme (mark contains "BLUE"): `colorBlue` light 0xFF0000FF / dark 0xFF7C9CD6,
  `thicknessIvlExtreme` 0.7 / 1.5, solid, with an outline (the line's colour at 0.4 alpha,
  each channel 70% towards white, max(density, 1) px a side). High: `colorGrey` light 0xFF6B6B6B /
  dark 0xFF767D87, `thicknessIvlHigh` 0.7 / 1.5, no outline.
* Length: 48 trading hours (blue) or 24 (black) by the clock, stepping over Friday 22:00 -
  Sunday 23:00 UTC (`b.b.i`). "Last 3 days" keeps marks newer than the last 72 candles on the
  1-hour chart, 4320 on 1 minute, 3 on other timeframes (`b.c.e`).
* Ours: no outline, the extreme line 1.2 wide, "last 3 days" = three sessions; only the zoom
  thinning was added on 2026-11-18.

## CFD + futures (the person's request)

* The screen never names the source: the chart, title, watchlist and price are the pair's own
  (e.g. XAUUSD); indicators marked "real vol" quietly take volume, delta and trades from the matching
  exchange contract. No futures rows, futures price tag, difference line or source text are shown
  (the person's follow-up request). The price offset is still computed and used internally.

* Chart prices are the CFD. Volume, delta, CVD, VWAP, volume profile, big trades, absorption,
  delta divergence use the matching futures (GC, ES, NQ, YM, 6E, MBT, CL, FDAX), matched to CFD
  bars by time.
* **Difference** = futures close − CFD close at the same time; shown live, as a lower pane with
  a 50-bar average, and futures prints are moved onto the CFD scale by subtracting it.
* Delta with only OHLCV (free delayed data) is estimated as (2·close location − 1)·volume.

## Options / GEX

* Black–Scholes gamma/delta (r = 4%). GEX per strike = gamma × OI × 100 × S² × 1%; calls +,
  puts −. Call wall = largest call GEX strike, put wall = largest put GEX strike, zero gamma =
  spot where total GEX changes sign (re-priced over ±15%), max pain, P/C OI, net DEX.
* Levels go onto the CFD chart with ratio CFD price ÷ options underlying price.
* Sources: practice chain, free CBOE delayed quotes, dxFeed (paid, needs token).


## rdrflow brand pass (2026-11-12)

- Indicator list is now 62 entries (the `dom` depth-of-market layer was added on 2026-11-13; it was 61 after this pass) (`indicators::DEFS`): the made-up `spread` pane was removed; `sessionvp`, `tpo`, `clusterstat` and `stackedimb` were added (own algorithms, not from the original).
- ATR range colours no longer use the original's light preset (`ChartStyleSettings$a.f()`: 0x38D0D0D0 / 0x802A2A2A / 0x99FF9193 / 0xFF91FFAE). The rdrflow brand book forbids red / green for direction, so the outer lines take the brand's `sell` (top) and `buy` (bottom) and the inner zone the muted grey. Widths, multiples, zoom floors and the stepped min..max fill are unchanged and still come from the decompiled painter (`com.uniqlab.chart.a.b.b.a`). The original's dark preset (`ChartStyleSettings$a.g()`) has not been decompiled.
- Trading day (2026-11-13): `indicators::day_of` now rolls at 22:00 UTC (17:00 New York) instead of UTC midnight, so the Sunday-evening open is part of Monday. This changes where every per-day indicator starts a day (previous-day extremes, session VWAP, session profile, TPO, pivots, ATR range). The original takes its ATR values from its server, so its own day boundary is not known from the client code.
- ATR range outer boundaries (2026-11-13, the person's request): the 1.5x lines are drawn as one continuous staircase (`Style::StepJoined`, risers included) instead of separate per-step segments. Values, widths and zoom floors are unchanged; the inner zone still uses separate steps as the original painter does.
- ATAS settings pass (2026-11-13): 73 indicators. Eleven were added as counterparts of open ATAS indicators (Cluster Search, Unfinished Auction, Exhaustion, Delta Turnaround, Bid Ask, Bid Ask Volume Ratio, Market Power, Dynamic Levels, Cumulative Daily Volume, Relative Volume, Initial Balance) and existing ones gained ATAS-style settings. Setting names, defaults' meaning and formulas were taken from the published source (AtasPlatform/Indicators, `Technical/`); the code is our own.
- Premium indicators pass (2026-11-17): 80 indicators. `atrbands`, `pinbars`, `srlevels`, `vollevels`, `globalext` were rewritten by the rules fitted on the original's saved server output, and `spreads`, `volmarks`, `accrual`, `reaction`, `ivl` were added (`src/premindi.rs`). See "Rebuild formulas" for each rule, its source and its fit.

## Older history on scrolling back (2026-11-17)

The person's request: scrolling left past the first bars loads older history by itself, as far as
the source gives it. This is the terminal's own behaviour (nothing of the original is modelled).

* Trigger (`chart.rs`): the view was moved by hand and its left edge is within 40 bars
  (`app::OLDER_MARGIN`) of the first bar -> `App::want_older`. One step at a time; the next one is
  asked when the bars of the previous came and the view is still there. Not during a replay, not
  on range / Renko bars, not while the chart shows the estimate.
* State per chart: `App::older` (`depth`, `pending`, `done`, `wait`); a new symbol, timeframe or
  source starts from 0. Every later refresh loads the same depth, so the older bars stay.
* The answer is the whole series again; the bars in front of the old first bar are counted by
  time (`feeds::bars_in_front`) and the view moves right by that many, so what is on screen
  stays in place. No bars in front = the source has nothing older (`done`, a note is shown). A
  failed step is tried again after a minute.
* What a step adds, and how many steps (`feeds::older_steps`):

| Source | Step | Steps |
|---|---|---|
| Dukascopy, 1 hour / 4 hours | 12 monthly files | 8 / 10 (about 10 years) |
| Dukascopy, day / week | 3 / 4 yearly files | 5 / 4 |
| Dukascopy, 1 / 5 / 15 / 30 minutes | 1 / 2 / 4 / 6 days of tick files (24 requests a day, one every 1.1 s) | 4 / 5 / 5 / 5 |
| Exness, 1 hour | a year (pages of 1000, kept in `cache/exness`) | 12 |
| Exness, other timeframes | about 1000 trading bars (kept in memory for the run) | 12 |
| OANDA | a page of 1500 candles before the first one (kept in memory for the run) | 12 |
| AllTick | - (its history call gives only the newest bars) | 0 |
| Demo | 500 bars | 6 |

* Futures side: once a chart was scrolled back, the delayed feed is asked for its longest range at
  that interval (7 days of minutes, 60 days of 5-30 minutes, 2 years of hours, 10 years of days).
  Older candles than that have no volume, delta or volume-based indicators: the free feed has no
  more. Binance and Rithmic history is not deepened by scrolling.
* Checked: demo chart, `--older 2` -> 1,700 bars, `--older 7` -> 3,700 bars and the "all the
  history" note, view unchanged. Not checked on live Dukascopy / Exness / OANDA from here.

