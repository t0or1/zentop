---
name: zentop
description: A native GTK3 system monitor typeset like a railway timetable.
colors:
  ground: "#0D1117"
  strip: "#090C10"
  surface: "#1C1F26"
  raised: "#22252C"
  rule: "#32343C"
  rule-strong: "#898894"
  ink: "#F2EEFF"
  ink-dim: "#B6B4C3"
  ink-idle: "#92919E"
  accent: "#AC94FF"
  fill: "#AC94FF"
  hot: "#55D9BD"
  selection: "#685C9B"
  selection-ink: "#F2EEFF"
  graph-ground: "#13171D"
  graph-grid: "#272A32"
  graph-cpu: "#AC94FF"
  graph-mem: "#55D9BD"
  graph-swap: "#AC94FF"
  graph-rx: "#AC94FF"
  graph-tx: "#55D9BD"
  series-0: "#AC94FF"
  series-1: "#55D9BD"
  series-2: "#7F6FBE"
  series-3: "#AAE4E1"
  series-4: "#D2C5FF"
  series-5: "#409F8D"
  series-6: "#7FB8DD"
  series-7: "#CDCBDA"
typography:
  wordmark:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "14px"
    fontWeight: 800
    letterSpacing: "3px"
  tab:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "12px"
    fontWeight: 600
    letterSpacing: "1px"
  body:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "13px"
    fontWeight: 400
  figure:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "13px"
    fontWeight: 400
    fontFeature: "tnum"
  label:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "11px"
    fontWeight: 700
  column-head:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "11px"
    fontWeight: 600
    letterSpacing: "1px"
rounded:
  control: "4px"
  bar: "2px"
  none: "0px"
spacing:
  cell-x: "8px"
  cell-y: "3px"
  gutter: "12px"
  page: "20px"
components:
  tab:
    textColor: "{colors.ink-dim}"
    typography: "{typography.tab}"
    padding: "15px 14px 13px 14px"
  tab-active:
    textColor: "{colors.ink}"
  control:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.ink}"
    rounded: "{rounded.control}"
    padding: "3px 10px"
    height: "24px"
  header-strip:
    backgroundColor: "{colors.strip}"
    padding: "0 20px"
    height: "48px"
  table-cell:
    textColor: "{colors.ink}"
    typography: "{typography.figure}"
    padding: "3px 8px"
  table-cell-idle:
    textColor: "{colors.ink-idle}"
  table-cell-hot:
    textColor: "{colors.hot}"
  meter:
    backgroundColor: "{colors.surface}"
    rounded: "{rounded.bar}"
    height: "6px"
---
# Design System: zentop

## Overview

**Creative North Star: "The Departure Board"**

zentop reads like a Japanese railway timetable (jikokuhyō), not a spreadsheet. Figures sit in strict tabular columns, hairline rules separate them, and a single 48px header strip carries the wordmark, the tabs and the live CPU/MEM figures. Load is shown through type: a process that is costing you something is bold and in the hot colour, and an idle one fades back. Nothing decorative competes with the numbers.

The six themes are identities, not recolours. Every theme fills the same set of roles (ground, strip, rule, ink, dim ink, idle ink, accent, fill, hot, selection, graph roles, eight series colours), so layout and behaviour never change between them. Rendering must stay cheap: zentop runs for hours next to games on a 10th-gen i3.

**Key Characteristics:**
- Tabular figures everywhere a number appears (Inter `tnum`).
- Load bands: values are typeset idle, normal or hot instead of being uniformly grey.
- One-line header strip with underlined tabs instead of a big title and pills.
- Hairline 1px rules; no shadows, gradients or transitions.
- The app reads the colours from the theme CSS (`.zt-c-<role>`), so Cairo graphs follow the theme with no hard-coded palettes.

## Colors

Each theme has three principal colours. The catalogue shows them in the same order as the table below. Performance and Upgraded share one palette. The frontmatter lists the resolved GTK colours for Default.

### Theme roster

| Theme | Ground | Accent | Signal |
|---|---|---|---|
| default | `#0D1117` | `#AC94FF` | `#55D9BD` |
| eva01 | `#150E27` | `#B78AFF` | `#A4F566` |
| magi | `#100D09` | `#FFBF46` | `#FF8056` |
| eva00 | `#0B1C30` | `#FFAB5F` | `#72D5FF` |
| eva02 | `#240F16` | `#FF7869` | `#FFD077` |
| pastel | `#FFF2F7` | `#B32362` | `#7040A0` |

The accent marks focus, active tabs, CPU load, swap and received traffic. The signal colour identifies high load, memory and sent traffic. Text, borders and surfaces use lighter or darker tones. Charts alternate the two accents and their mixes so the legend keeps a separate swatch for each series.

The six base stylesheets set the ink and selection blends to suit each ground. Shared rules live in `themes/common/performance.css`. The Upgraded sheets import the base palette and add `themes/common/upgraded.css`. Tests use GTK to check text at 4.5:1 or higher and graph strokes against the graph surface at 3:1 or higher.

### Named Rules
**The Load Band Rule.** CPU below 0.5% and memory below 0.5% use idle ink; CPU from 20% and memory from 5% use hot ink at weight 700. Zero disk rates use idle ink. A row highlight overrides the band with its own contrast colour.
**The Role Rule.** Use GTK colour roles for drawing. Keep the three catalogue swatches in sync with the base palette.

## Typography

**Inter** is bundled in `fonts/` (OFL) and registered per-app through fontconfig, so the timetable look does not depend on what is installed. The fallbacks are Noto Sans and Ubuntu.

### Hierarchy
- **Wordmark**: 14px / 800, tracked 3px, uppercase.
- **Tabs**: 12px / 600, tracked 1px, uppercase.
- **Column heads and section labels**: 11px / 600–700, uppercase, dim ink.
- **Body and figures**: 13px / 400. Figures use `tnum`; hot figures use 700.

### Named Rules
**The Tracking Rule.** Letter-spacing goes only on single-line uppercase strings inside a fixed-height container (the wordmark, tabs, column heads, stat keys). On free-standing GTK3 labels that contain a space, letter-spacing makes the label reserve two lines.

## Layout

- The header strip is 48px: wordmark on the left, tabs inline, live figures on the right.
- Pages use a 20px side margin. Toolbars are one row: filter, tree, search (fills the row), count, pause.
- Table cells are padded 8px × 3px. Resources stacks each figure, then its graph, then its bars. The per-core grid has 2 columns up to 4 cores and 4 columns above that.
- The Pie and File Systems tabs put the graph on the left and a 320px legend column on the right.

## Elevation & Depth

Performance themes have none. Depth comes from flat planes (strip, then ground, then surface) and 1px rules. Shadows, gradients and transitions are explicitly turned off for render cost.

Upgraded themes (`themes/upgraded/<id>.css`) import their performance theme and add one layer of depth and motion:
- **Depth:** the header is lit from above and casts a soft shadow, controls are raised surfaces, meters glow in their own colour, and the treemap and pie are shaded.
- **Motion:** 160–200 ms ease-out transitions on hover, checked and focus; a 160 ms crossfade between tabs and a 220 ms slide between sub-pages.
- **Graphs:** curves instead of polylines, and the plot slides one step as each sample arrives (300 ms). The pie eases between shares (400 ms) and the bars ease to new values (280 ms). Animation frames are capped at 30 per second.
- **The rule:** nothing loops. Every animation starts from a change and ends, so an idle window draws nothing in either tier.

## Shapes

Controls have a 4px radius and meters a 2px radius. Tabs, tables and treemap tiles are square, with 1px gutters between tiles. Pie wedges are separated by 2px gaps in the ground colour around a hollow centre at 0.58 of the radius.

## Components

### Navigation
GTK StackSwitcher, not homogeneous. Each tab is transparent with a 2px bottom border that turns to the accent colour when checked.

### Inputs / Fields
The combobox, tree toggle, search entry and buttons share one recipe: surface background, 1px rule border, 4px radius and 24px minimum height.

### Load-band table (signature)
A TreeView drawn with one text cell (`ZENTOP RUST/src/table_text.rs`). Each cell's ink role and weight is a single model int, resolved against the theme at draw time. The cell keeps the shaped text of every value it has drawn. A pinned row gets a symbolic pin icon, in the row's ink, after a 600-weight name.

### Graphs
Cairo DrawingAreas on the graph ground with a hairline grid. History graphs pin the newest sample to the right edge and draw a 0.16-alpha fill under a 1.5px stroke. The treemap picks label ink per tile for contrast.

## Do's and Don'ts

### Do:
- Define the ground and two accents in the base sheet. Reuse both shared stylesheets.
- Do keep numbers in tabular figures and let weight and colour carry load.
- Do update widgets by setting text or values; build them once.

### Don't:
- Don't add transitions, box-shadow, gradients or text-shadow to a performance theme; they cost frame time. Upgraded themes are where they live.
- Don't add an animation that loops or runs without a change behind it.
- Don't hard-code colours in the code.
- Don't use letter-spacing on free-standing labels that contain spaces.
- Don't use per-cell `cell_data_func` on the process table.
