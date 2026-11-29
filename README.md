# rdrflow terminal

A fast desktop trading terminal that puts futures order flow on the gold, currency and index
chart you actually trade.

Most traders of gold, currencies and US indices trade them as CFDs, while the real volume is in
the matching futures. rdrflow shows the CFD price and brings the futures volume, delta, footprint
and order book onto it, moved to the CFD price scale. It is a native Windows program written in
Rust, so it opens at once and stays smooth with heavy charts.

![Gold chart with volume profile, VWAP, bar delta and cumulative delta](docs/screenshots/chart-orderflow.png)

> **Status:** in development, not released. The screenshots use the built-in demo data. The
> current market data sources are test sources and will be replaced before any release.

## What it does

### Order flow on the price you trade

Volume profile, session profile, VWAP, bar delta and cumulative delta sit on the CFD chart. The
status line shows which futures contract the volume comes from and the difference between the
two prices.

### Footprint

Every bar opened up into bought and sold volume at each price, with the delta and volume of the
bar underneath and a statistics table below the chart.

![Footprint chart of the Nasdaq 100](docs/screenshots/footprint.png)

### Depth of market and tape

A price ladder with the futures order book, the matching CFD price beside each level, and orders
placed by clicking a size. Time and sales has its own tab.

![Depth of market for gold](docs/screenshots/dom.png)

### Levels

The Premium indicators draw liquidity levels, volume levels, reactions to a level and pin bars.
Levels follow the difference between futures and CFD day by day, so an old level stays where the
price really was.

![Liquidity and volume levels on GBPUSD](docs/screenshots/levels.png)

### Options

Gamma exposure from the options chain: call wall, put wall and zero gamma drawn on the chart,
with the chain beside it.

![Options gamma panel on the S&P 500](docs/screenshots/options.png)

### Trading

Orders from the chart or the ladder, with stop and target lines you can drag. Exit templates move
the stop to breakeven and trail it. Risk limits block new orders after a daily loss. A paper
account with a journal and statistics is built in, and every live order asks for confirmation.

![Paper trade on gold with stop and target on the chart](docs/screenshots/trading.png)

### Light theme

![EURUSD in the light theme with session profiles](docs/screenshots/light.png)

## Feature list

| Area | What is there |
| --- | --- |
| Instruments | 7 currency pairs, gold, silver, US index CFDs, Bitcoin |
| Chart types | Candles, bars, line, Heikin Ashi, footprint |
| Bar types | Time (1 minute to weekly), range, volume, tick, Renko |
| Indicators | 80: trend, bands, oscillators, volume, order flow, levels, options, Premium |
| Order-flow views | Time and sales, depth of market, order-book heatmap, volume and session profile, TPO |
| Drawing | Lines, rays, rectangles, Fibonacci, anchored VWAP, measure, text, position tools |
| Alerts | On price, drawings and indicator lines; sound, in-app and Telegram |
| Layouts | 1 to 4 charts per window, workspace tabs, detached windows, indicator templates |
| Review | Bar replay with speed control and go-to-date; trade journal |
| Trading | Paper account; one live broker connection; risk limits and exit templates |
| Themes | Dark and light |

## Principles

- **Standalone.** It connects to brokers and data providers directly and does not depend on any
  other trading terminal.
- **Safe by default.** Live orders need confirmation, risk limits are enforced before an order is
  sent, and saved logins are encrypted on the computer.
- **One colour language.** Direction is sky blue and amber, never green and red. Gold marks risk
  and key levels. Numbers are set in a monospaced face.

## Repository

| Path | Contents |
| --- | --- |
| `app/` | The terminal: Rust source, assets and build scripts |
| `app/MECHANICS.md` | How each indicator is calculated and drawn |
| `docs/screenshots/` | The pictures on this page |
| `.claude/` | Development tooling: build and screenshot scripts, review agents |

The app is built with the toolchain kept inside `app/`, through the script in
`.claude/skills/build-and-shot`. It currently builds for Windows only.

## Licence

Private project. All rights reserved.
