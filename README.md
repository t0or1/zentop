# zentop

A native Linux system monitor written in Rust with GTK3. It reads `/proc` and `/sys` directly, with no Python and no psutil.

## Look

zentop is typeset like a railway timetable:
* Every number uses tabular figures.
* Hairline rules separate the columns.
* A one-line header strip holds the wordmark, the tabs and live CPU/MEM figures.

Load is shown through type:
* Idle values fade back.
* Hot values turn bold in the theme's hot color.

The design system lives in `DESIGN.md`.

## Features

* **Processes:** List or tree view.
    * Sort by any column.
    * Search, plus All/My/Active filters.
    * Pause the table while you browse.
    * Optional per-process VRAM and GPU RAM columns.
* **Resources** has four sub-pages.
    * **General Measurements:** history graphs for CPU, memory + swap and network, plus a per-core board with each core's clock speed. Each section names its hardware: CPU model, RAM type/speed/modules, swap kind (zram, zswap, partition, file) and the network card.
    * **Power Consumption:** every power sensor the system exposes:
        * RAPL (CPU package, cores, iGPU, DRAM, platform)
        * hwmon power and energy (amdgpu, zenpower, zenergy, i915/xe)
        * batteries
        * NVIDIA GPUs through NVML
    * **Temperatures:** every hwmon and thermal-zone sensor, grouped by device (CPU, GPU, NVMe, chipset, Wi-Fi…).
        * Each sensor shows its min, peak and the driver's own warning and critical thresholds.
    * Both pages name each device (CPU model, GPU, drive, motherboard...) and say what every sensor measures.
    * **GPU Memory** shows usage and history for each GPU, with capacity, free memory and peak when available.
* **Pie Graph:** The top 7 processes by CPU% + memory%, each in its own color, plus the rest as "Others".
* **File Systems:** A partition table, plus a WizTree-style treemap or pie of any disk. Sizes are disk usage like `du`, scanned on several threads.
* **Themes:** 6 themes, switched live: Default (GitHub Dark), EVA-01, MAGI, EVA-00, EVA-02 and Pastel Pink. The three swatches show the background and two accents shared by both versions.
    * **Performance:** flat and still, the cheapest to draw. This is the default.
    * **Upgraded:** the same palette with depth and motion: lit surfaces, glowing meters, transitions, curved graphs that scroll, and charts and bars that ease between values. Animations only run when something changes.
* **Right-click menu on a process:**
    * Pin to Top
    * End / Kill / Stop / Continue
    * Priority
    * CPU Affinity
    * Open File Location
    * Highlight Color
    * Properties

## Install

The Linux release package contains the executable, themes and Inter fonts. It needs the GTK 3.24 and Fontconfig runtime libraries. Close any running ZENTOP window, extract the archive for your architecture, and run this in the extracted directory.

```bash
bash install.sh
```

Open **zentop** from the application menu. Run `bash install.sh --uninstall` to remove the per-user installation and keep your settings.

## Build from source

Build with Rust 1.92 or newer and the GTK 3.24 and Fontconfig development libraries. On Debian, Ubuntu or Linux Mint, install `libgtk-3-dev` and `libfontconfig-dev`. On Arch or CachyOS, install `gtk3` and `fontconfig`.

From the repository root, run ZENTOP with Cargo.

```bash
cargo run --manifest-path "ZENTOP RUST/Cargo.toml" --release --locked
```

To build and install it for your user, run the same `bash install.sh` command from the repository root. To build a binary archive and its SHA-256 checksum in `dist/`, run `bash release.sh`.

### RAPL power readings (CPU package, cores, DRAM)

On systems where the kernel restricts RAPL energy counters to root, the following option grants your user read access.

```bash
bash install.sh --rapl
```

It asks for sudo once. It does three things:
* creates a `rapl` group;
* adds you to it;
* installs a udev rule (`/etc/udev/rules.d/70-zentop-rapl.rules`) that makes the counters readable by that group at every boot.

Log out and back in once, and the counters show up in Power Consumption. To undo it, run `bash install.sh --remove-rapl`.

## Performance

See [the Rust port notes](ZENTOP%20RUST/PORT.md#rendimiento) for timings and measurement conditions.

* **Kept-open files:** `/proc` and `/sys` files stay open and are re-read with `pread`. That is about 3x cheaper than reopening them, and they are parsed in place.
* **Visible tab only:** only the visible tab or sub-page does any work, and tabs are built the first time you open them.
* **Minimised:** nothing runs while the window is minimised, not even a timer.
* **Table updates:** tables only redraw rows whose text changed.
* **Shaped text is kept:** table cells keep the shaped text of every value they have drawn, so a redraw only paints glyphs.

## Layout

```text
zentop/
├── ZENTOP RUST/    Rust sources, tests and Cargo files
├── themes/         Performance and Upgraded stylesheets
├── fonts/          Inter (SIL OFL)
├── install.sh      per-user installation and RAPL options
└── release.sh      builds a Linux binary archive and checksum
```

Settings live in `~/.config/system-monitor-pp/`.
