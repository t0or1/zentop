# zentop

A native desktop system monitor written in Rust with GTK3. On Linux it reads `/proc` and `/sys` directly.

[Download ZENTOP for Linux, Windows or Android](https://github.com/t0or1/zentop/releases/latest).

* **Linux x86_64** — Extract the tar.gz archive and run `bash install.sh` from the extracted directory. Arch Linux and CachyOS also support a [native package](#arch-linux-and-cachyos).
* **[Windows 10/11 x64](ZENTOP%20RUST/WINDOWS.md)** — Run the portable EXE or install the MSI for a Start menu shortcut. The Windows alpha shares the desktop UI and themes. Tested under Wine, pending native Windows validation.
* **[Android 10+](ZENTOP%20ANDROID/README.md)** — Install the signed alpha APK. Shizuku is optional for live process data.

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
    * Use **COLUMNS** or right-click a header to choose columns, including PID. Drag headers to reorder them. ZENTOP remembers the layout, sort direction and CPU scale. Use **Reset columns and sort** to restore the defaults.
    * Press **Ctrl+F** or type in the table to search by name. Use `pid:1234` for an exact process ID or `user:alice` for an exact username. Combine with All, My or Active Processes.
    * In the list, search filters the rows. In the tree, **Enter** and **Shift+Enter** cycle through matches and expand their parents. **Esc** clears the search.
    * Click the process count to see the combined CPU and resident memory (Σ RSS) of matching processes, including collapsed descendants that match. Shared pages may be counted more than once.
    * CPU defaults to 100% per logical processor. Choose **CPU as % of system** to divide by the number of online logical processors. The header changes to **CPU SYS**.
    * Press **Space** with the table focused to pause or resume updates.
    * **HISTORY** shows the last 60 seconds of CPU activity sampled on this page. The line tracks the busiest process in each sample. Hover or focus the graph and use **←** and **→** to see the three busiest processes before filtering. **End** returns to live data. Here 100% means one logical CPU. Short spikes between samples can be missed. History stays in memory and clears when switched off.
    * Enable **Usage bars on sorted CPU or memory** in **COLUMNS** for a small indicator in the active sort column. A full bar means 100% on the selected CPU scale or the full system RAM capacity.
    * **APPS** opens a read-only view of all processes. Expand a group to see its members. Double-click a process or press **Enter** to return to its row. This clears any filters hiding the target. The table's pause and CPU scale also apply here.
    * Right-click a process and choose **Properties** for a 60-second CPU and RSS history with minimum, latest and peak readings. CPU here always uses 100% per logical processor. The inspector follows one PID and start time, and stops when that instance disappears. **Copy PID** and **Copy path** work independently. **Read PSS** takes a one-time proportional memory reading in the background when permitted.
    * Choose **VRAM** or **GPU RAM** in **COLUMNS** for dedicated or shared GPU memory. Both start hidden. ZENTOP remembers each column and samples GPU memory per process only while either column is visible.
* **Resources** has four sub-pages.
    * **General Measurements:** history graphs for CPU, memory + swap and network, plus a per-core board with each core's clock speed. Each section names its hardware: CPU model, RAM type/speed/modules, swap kind (zram, zswap, partition, file) and the network card.
    * Expand **WAIT PRESSURE** at the bottom of General Measurements on systems with [Linux PSI](https://docs.kernel.org/accounting/psi.html). Each percentage is the ten-second average of time at least one task was waiting for CPU, memory or I/O. These values measure waiting separately from utilization.
    * **Power Consumption:** every power sensor the system exposes:
        * RAPL (CPU package, cores, iGPU, DRAM, platform)
        * hwmon power and energy (amdgpu, zenpower, zenergy, i915/xe)
        * batteries, including a separate charge trend for each system battery reporting a percentage. Capacity updates every 15 seconds or on a detected charging transition. After a minute of uninterrupted discharge the change is shown in percentage points over the observed interval, up to ten minutes.
        * NVIDIA GPUs through NVML
    * **Temperatures:** every hwmon and thermal-zone sensor, grouped by device (CPU, GPU, NVMe, chipset, Wi-Fi…).
        * Each sensor shows its min, peak and the driver's own warning and critical thresholds.
    * Both pages name each device (CPU model, GPU, drive, motherboard...) and say what every sensor measures.
    * **GPU Memory** shows memory usage and history for each GPU, with capacity, free memory and peak when available. The activity line uses [AMDGPU busy](https://docs.kernel.org/gpu/amdgpu/thermal.html) or [NVIDIA NVML](https://docs.nvidia.com/deploy/nvml-api/structnvmlUtilization__t.html) when available. On drivers exposing [DRM engine times](https://docs.kernel.org/gpu/drm-usage-stats.html), two samples can provide separate estimates for visible clients. Engines can overlap. Their percentages should not be added together.
* **Pie Graph** ranks seven processes and groups the rest as **Others**. **MIX** uses CPU % plus RSS as a percentage of system RAM. **CPU** shows each process’s share of sampled CPU use, excluding idle capacity. **RAM** shows its share of summed RSS, which may count shared pages more than once. Select an individual slice or name to locate the process in the table.
* **COMPACT** reduces the window to CPU, RAM and two small graphs. It uses the header readings every two seconds and skips process scans. **PIN** requests always-on-top placement where supported. **RESTORE** returns to the previous view.
* **HUD** creates optional MangoHud profiles for individual games. See [Gaming overlay](#gaming-overlay).
* **File Systems:** A partition table, plus a WizTree-style treemap or pie of any disk. Sizes are disk usage like `du`, scanned on several threads.
* **Themes:** Browse **Dark** (DEFAULT — GitHub Dark, EVA-01, MAGI, EVA-00, EVA-02, Dracula, Tokyo Night and Everforest) or **Light** (PASTEL PINK, Solarized Light, Catppuccin Latte and GitHub Light). Choose Performance or Upgraded independently. A theme only takes effect when you select its row. The swatches show the background and two accents.
    * **Performance:** flat panels, pill tabs and instant updates. DEFAULT — GitHub Dark in Performance mode is the default.
    * **Upgraded:** a sliding selection pill, a brief highlight on theme changes, sliding subpages and smooth charts. Animations stay on inside ZENTOP even when desktop animations are disabled. Select a Performance theme for instant updates.
* **Right-click menu on a process:**
    * Pin to Top
    * End / Kill / Stop / Continue
    * Priority
    * CPU Affinity
    * Open File Location
    * Highlight Color
    * Properties

### How APPS groups processes

ZENTOP looks for per-instance [systemd application units](https://systemd.io/DESKTOP_ENVIRONMENTS/) under `app.slice` in cgroup v2. Groups use the entire scope path. A group describes an OS scope, which can include helper programs and several profiles of the same app. Processes with missing or ambiguous metadata, including known terminal and game launcher scopes, stay individual. A desktop without dedicated scopes may show only individual processes.

Only the open APPS view requests group metadata. Membership is cached by PID and start time and rechecked every 12 seconds. The subtotal is summed RSS, so shared pages may be counted more than once. Group actions are disabled.

## Gaming overlay

Install MangoHud in the environment where your game runs. ZENTOP can edit profiles without it.

1. Open **HUD**. Keep the shared profile name `default` or type a name for one game. To edit an existing profile, select it and click **Load**.
2. Start with **Minimal** (FPS and frame time), **Gaming** or **Diagnostic**. Select metrics and use the arrows to reorder them. Choose a ZENTOP palette, position, offsets, orientation, font size, opacity, FPS refresh interval and toggle key. The color sample previews the palette.
3. Click **Save & copy Steam options**. Paste the copied line into the game’s **Properties → Launch Options** in Steam. If you already have launch options, keep a copy and combine them using a single `%command%`. Enable **OpenGL compatibility** only if the game needs `--dlsym`.
4. Launch the game. You can close ZENTOP. Press **Right Shift + F12** by default to hide or show the overlay. To disable it completely, remove the added launch options before starting the game again.

Profiles live in `~/.config/system-monitor-pp/hud/<name>.conf`. ZENTOP leaves MangoHud’s global configuration alone. Multiple games can use the same profile. For a native OpenGL test outside Steam, save the default profile and run this with `glxgears` installed.

```bash
MANGOHUD_CONFIGFILE="$HOME/.config/system-monitor-pp/hud/default.conf" mangohud glxgears
```

Game compatibility, metric order and available sensors vary with the renderer, driver and MangoHud version. Metrics marked with an asterisk need newer MangoHud features. Network readings cover an interface and can include traffic from other applications. GPU memory clock and temperature also enable the VRAM line. The editor offers optional junction temperature, GPU power limit and battery power for [compatible MangoHud builds](https://github.com/flightlessmango/MangoHud/blob/master/data/MangoHud.conf).

## Install

The Linux release package contains the executable, themes and Inter fonts. It needs the GTK 3.24 and Fontconfig runtime libraries. Close any running ZENTOP window, extract the archive for your architecture, and run this in the extracted directory.

```bash
bash install.sh
```

Open **zentop** from the application menu. Run `bash install.sh --uninstall` to remove the per-user installation and keep your settings.

### Arch Linux and CachyOS

The native x86_64 package uses the same Rust and GTK 3 desktop app on Arch Linux, CachyOS and compatible Arch derivatives. Close ZENTOP first. If switching from a per-user install, run `bash install.sh --uninstall` from the old bundle to remove the local launcher that takes precedence over the system one. Your preferences stay in `~/.config/system-monitor-pp`.

From the folder containing the package, install it with pacman. Adjust the filename to match your build.

```bash
sudo pacman -U ./zentop-0.101.5-1-x86_64.pkg.tar.zst
```

To build and install from a checkout, run these commands at the repository root as a regular user on an up-to-date Arch system.

```bash
sudo pacman -S --needed base-devel
bash release-arch.sh --install
```

Run `bash release-arch.sh` to build without installing. Both modes use makepkg, including GTK tests under Xvfb. To prepare the build on another Linux distribution, run `bash release-arch.sh --source-only`, copy the generated `PKGBUILD` and source tarball from `dist/arch/` to an empty folder on Arch, and run `makepkg -si` there. Cargo downloads the locked dependencies during preparation.

Launch **zentop** from the menu or run `zentop`. The package includes all themes and bundled fonts. MangoHud and NVIDIA monitoring use the optional `mangohud` and `nvidia-utils` packages. Sensor readings depend on your hardware, drivers and permissions.

For optional [RAPL access](#rapl-power-readings-cpu-package-cores-dram), use `bash /usr/share/zentop/install.sh --rapl`. If enabled, undo it with `bash /usr/share/zentop/install.sh --remove-rapl` before uninstalling with `sudo pacman -R zentop`.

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
├── release.sh      builds a Linux binary archive and checksum
└── release-arch.sh builds the native Arch package from packaging/arch/PKGBUILD.in
```

Settings live in `~/.config/system-monitor-pp/`.
