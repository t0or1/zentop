# Product

<!-- impeccable:product-schema 1 -->

## Platform

native desktop — GTK3 on Linux (not one of web/ios/android/adaptive; recorded as-is)

## Users
- Primary: the author (Tor1), running zentop daily on a Linux Mint laptop (Acer TravelMate, i3 10th gen, 12 GB) and a Ryzen 7 5700G desktop, often left open for hours next to games.
- Secondary: people who find the GitHub repo (github.com/t0or1/zentop), judge it from screenshots, and install it.

## Product Purpose
A native Linux system monitor that matches GNOME System Monitor's functionality, adds power-user process controls, and looks far better — while using no more CPU than the stock monitor. Success: it can stay open all day without costing frame time, and the repo screenshots make people want to install it.

## Positioning
Not a terminal monitor (htop/btop) and not a stock GTK app: native GTK, deep process control (pin, highlight, affinity, priority), a WizTree-style disk breakdown, and twelve desktop palettes with two rendering modes.

## Operating Context
- Tabs: Processes (flat/tree table, sortable, filter, search, pause), Resources (General measurements: per-core CPU and CPU/memory/swap/network graphs; Power consumption; Temperatures), Pie Graph (top consumers), File Systems (partition table + treemap/pie disk breakdown), Themes (live switcher).
- Right-click process menu: Pin to Top, End/Kill/Stop/Continue, Change Priority, CPU Affinity, Open File Location, Highlight Color, Properties.
- Config persisted in ~/.config/system-monitor-pp/ (process_config.json, app_config.json).
- A native Rust and GTK3 implementation (`ZENTOP RUST/src/`) reads `/proc` and `/sys` directly.

## Capabilities and Constraints
- Performance is a hard constraint: keep Performance flat and limit Upgraded motion to finite transitions. Keep the existing refresh paths.
- UI copy is English.
- The catalog in `ZENTOP RUST/src/theme.rs` maps themes to their Performance and Upgraded GTK3 stylesheets under `themes/`.

## Brand Commitments
- Name: zentop.
- Eight dark and four light themes each use a ground and two accents. See [DESIGN.md](DESIGN.md) for palette values and saved IDs.

## Evidence on Hand
- Original Penpot mockup (tall condensed uppercase type, pill tabs, dense data table).
- No user counts, stars, testimonials or benchmarks exist — do not invent any.

## Product Principles
1. Cost nothing: the monitor must never be the process eating your CPU.
2. Data first: numbers are scannable at a glance; decoration never competes with them.
3. Themes are identities, not recolors — each one should feel like its source.
4. Native over novel: GTK behaviours (menus, dialogs, sorting) stay where users expect them.
