---
name: zentop
description: A native GTK3 system monitor with compact tables, pill navigation and grouped resource panels.
colors:
  ground: "#0C101A"
  strip: "#191D27"
  surface: "#21252F"
  raised: "#282C35"
  rule: "#30343D"
  rule-strong: "#8F929A"
  ink: "#F6F8FF"
  ink-dim: "#C0C2CA"
  ink-idle: "#A6A9B1"
  accent: "#98AEFF"
  fill: "#98AEFF"
  hot: "#5DE2C6"
  selection: "#586596"
  selection-ink: "#F6F8FF"
  graph-ground: "#121620"
  graph-grid: "#292D36"
  graph-cpu: "#98AEFF"
  graph-mem: "#5DE2C6"
  graph-swap: "#98AEFF"
  graph-rx: "#98AEFF"
  graph-tx: "#5DE2C6"
  series-0: "#98AEFF"
  series-1: "#5DE2C6"
  series-2: "#7182BF"
  series-3: "#AFEEE5"
  series-4: "#CCD7FF"
  series-5: "#46A594"
  series-6: "#79C9E1"
  series-7: "#D0D3DA"
typography:
  wordmark:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "15px"
    fontWeight: 800
    letterSpacing: "2px"
  tab:
    fontFamily: "Inter, Noto Sans, Ubuntu, sans-serif"
    fontSize: "12px"
    fontWeight: 600
    letterSpacing: "0.4px"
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
  control: "18px"
  island: "16px"
  tab: "24px"
  bar: "8px"
  none: "0px"
spacing:
  cell-x: "8px"
  cell-y: "3px"
  gutter: "12px"
  page: "12px"
components:
  tab:
    textColor: "{colors.ink-dim}"
    typography: "{typography.tab}"
    rounded: "{rounded.tab}"
    padding: "4px 8px"
  tab-active:
    backgroundColor: "{colors.accent}"
    textColor: "{colors.ground}"
  control:
    backgroundColor: "{colors.surface}"
    textColor: "{colors.ink}"
    rounded: "{rounded.control}"
    padding: "3px 10px"
    height: "24px"
  header-strip:
    backgroundColor: "{colors.strip}"
    padding: "8px 12px 8px 16px"
    rounded: "{rounded.island}"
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

## Desktop layout

Linux and Windows use the same GTK 3 widgets. Keep the header, toolbar and table in separate rounded panels. A filled pill marks the current tab. Smaller pills group CPU and memory readings. Keep the keyboard focus cue independent from the selected state.

- Use a 4 px grid, 8 px between related controls, 12 px between panels and 16 px inside resource panels horizontally. Use 16 px corners on islands, fully rounded controls and 10 px corners on history plots.
- Group the processor graph with its cores, RAM with swap, and network rates with their graph. Each GPU gets a panel. Preserve width for values and let long hardware descriptions ellipsize.
- Reserve individual cards for the short theme list. The process table uses one shared surface and keeps its dense rows, sorting and keyboard navigation. Keep the pie legend compact enough to show all eight entries.
- Preserve the three stored palette roles across rendering modes. The initial palette is DEFAULT — GitHub Dark. Existing preferences use the stable IDs below. The frontmatter records DEFAULT — GitHub Dark as resolved by GTK.

## Desktop palettes

| Name | Stored ID | Ground | Accent | Signal |
|---|---|---|---|---|
| DEFAULT — GitHub Dark | `default` | `#0C101A` | `#98AEFF` | `#5DE2C6` |
| EVA-01 | `eva01` | `#181224` | `#C5A2FF` | `#FF95CF` |
| MAGI | `magi` | `#18130F` | `#FFBD78` | `#ADDE9A` |
| EVA-00 | `eva00` | `#081B20` | `#60E1D2` | `#92BAFF` |
| EVA-02 | `eva02` | `#200F1A` | `#FF94A5` | `#FFCF78` |
| PASTEL PINK | `pastel` | `#FFF2F7` | `#A51D59` | `#673598` |
| Dracula | `dracula` | `#191927` | `#C49FFF` | `#50FA7B` |
| Tokyo Night | `tokyo-night` | `#151622` | `#8BB3FF` | `#FF9E64` |
| Everforest | `everforest` | `#101F1B` | `#B9DF80` | `#EBA8D1` |
| Solarized Light | `solarized-light` | `#FDF6E3` | `#00598F` | `#9F3400` |
| Catppuccin Latte | `catppuccin-latte` | `#EFF1F5` | `#7026BE` | `#006569` |
| GitHub Light | `github-light` | `#F6F8FA` | `#0653B0` | `#004E24` |

The accent marks focus, active tabs, CPU load, swap and received traffic. The signal colour identifies high load, memory and sent traffic. Text, borders and surfaces use lighter or darker tones. Charts alternate the two accents and their mixes so the legend keeps a separate swatch for each series.

The twelve base stylesheets set the ink and selection blends to suit each ground. Shared rules live in `themes/common/performance.css`. The Upgraded sheets import the base palette and add `themes/common/upgraded.css`. Tests use GTK to check text at 4.5:1 or higher and graph strokes against the graph surface at 3:1 or higher.

### Named Rules
**The Load Band Rule.** CPU below 0.5% and memory below 0.5% use idle ink; CPU from 20% and memory from 5% use hot ink at weight 700. Zero disk rates use idle ink. A row highlight overrides the band with its own contrast colour.
**The Role Rule.** Use GTK colour roles for drawing. Keep the three catalogue swatches in sync with the base palette.

## Typography

**Inter** is bundled in `fonts/` (OFL) and registered per-app through fontconfig, so the timetable look does not depend on what is installed. The fallbacks are Noto Sans and Ubuntu.

### Hierarchy
- **Wordmark**: 15px / 800, tracked 2px, uppercase.
- **Tabs**: 12px / 600, tracked 0.4px, uppercase.
- **Column heads and section labels**: 11px / 600–700, uppercase, dim ink.
- **Body and figures**: 13px / 400. Figures use `tnum`; hot figures use 700.

### Named Rules
**The Tracking Rule.** Letter-spacing goes only on single-line uppercase strings inside a fixed-height container (the wordmark, tabs, column heads, stat keys). On free-standing GTK3 labels that contain a space, letter-spacing makes the label reserve two lines.

## Rendering and motion

Performance draws flat fills and 1 px rules. It applies values and navigation changes immediately.

Upgraded preserves the panel layout during motion. Buttons respond to a press in 85 ms. Text and hover feedback take 150 and 210 ms. Main pages crossfade for 280 ms and secondary pages slide for 320 ms. The full selection pill travels for 380 ms, stretching by up to 24 px and settling at the new label width. Keep labels stationary and change their ink where the pill crosses them. When a second click interrupts travel, resume from the current position. A single 480 ms highlight confirms a theme selection.

The moving pill uses the GTK display clock while it travels. The plot advances over 360 ms per sample, bars settle over 380 ms and the pie interpolates for 480 ms. Recurring chart and bar redraws retain a 33 ms minimum frame interval. Override GTK animations inside ZENTOP according to the active rendering mode, regardless of desktop settings. Apply the mode on startup and on selection. Keep sampling independent of animation and avoid looping effects.

## Design references

- [Microsoft spacing](https://learn.microsoft.com/en-us/windows/apps/design/basics/content-basics) informs the spacing scale. Panel radii and chart dimensions are ZENTOP choices.
- [GNOME boxed lists](https://developer.gnome.org/hig/patterns/containers/boxed-lists.html) explains when to group short lists and when to use a dynamic list.
- [Windows motion](https://learn.microsoft.com/en-us/windows/apps/design/signature-experiences/motion) guides timing and easing. Use [GTK stack transitions](https://docs.gtk.org/gtk3/class.Stack.html) and [frame callbacks](https://docs.gtk.org/gtk3/method.Widget.add_tick_callback.html).
- Follow the [WCAG text contrast target](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum) for small labels and values. Check all twelve combinations with the GTK tests in `ZENTOP RUST/tests/theme.rs`.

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
