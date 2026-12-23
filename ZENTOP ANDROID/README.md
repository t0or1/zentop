# ZENTOP for Android · preview

Android 10+ (API 29). This is a separate Kotlin / Jetpack Compose app, with the six desktop palettes, Inter, Performance and Upgraded rendering. The Linux build and installer are unchanged. The five tabs share the width evenly. Swipe the strip if the text would otherwise be clipped.

## What works

* **Resources** samples memory, overall network rates, internal storage, battery level, battery temperature, battery current and thermal status. Select a 1, 2 or 5 second refresh. Memory refreshes at most once every 5 seconds. Storage refreshes once per minute. Network download (solid) and upload (dashed) share a single scale. Graphs retain up to 60 seconds in memory. Switching tabs or refresh intervals keeps the history while the app is visible. Battery and thermal readings are requested only on the Resources tab.
* **Apps** uses Android's optional Usage Access to rank recent foreground usage with a pie chart. Estimates use Android's aggregate buckets and may cross midnight. Select an entry to open Android's app settings for management. Labels are resolved for launcher apps. You can search by label or package. If Android hides the label, the package name is shown.
* **Processes** optionally connects to an already running Shizuku service. Grant access explicitly. The read-only service returns available CPU counters, thermal zones and process statistics. Sort by CPU or RSS, search by name or PID, pause sampling or tap a process for details. 100% equals one core. RSS includes shared pages. PID and start time identify each process. A disconnected service leaves the standard pages available.
* **Files** shows used, available and reserved space, with a shortcut to Android storage settings. The folder map uses the Android folder picker. It compares logical file sizes grouped by immediate child, with a 50,000-entry cap. A missing size or a truncated scan is flagged. The app does not ask for all-files access.
* **Themes** groups the dark and light palettes. Upgraded adds gradient highlights, curved lines and shaded graphs. Performance keeps flat surfaces and straight lines. Tap the ZENTOP wordmark five times to open the credits. The Steam link opens in an external handler only when tapped.

Usage access and Shizuku are optional. No Internet permission, analytics, persistent measurement logs or automatic startup. The launcher shows the last palette and refresh preferences. Sampling stops when the app leaves the screen. Missing readings show a dash or are omitted. Sensor availability varies by device and vendor.

## Build and tests

Use JDK 17, Android SDK platform 36, build tools 35.0.0 and the included Gradle wrapper. Run from this directory with ANDROID_HOME set.

```sh
./gradlew :app:testDebugUnitTest :app:lintDebug :app:assembleRelease
./gradlew :app:assembleDebug
```

The release output is unsigned. Sign it with your own private key outside the repository. For local development the debug APK uses the standard Android debug key. A debug signature cannot update a public release.

## Device checks

Use a dedicated test device with USB debugging for Macrobenchmark. The benchmark variant uses a separate package suffix and debug signature. It measures cold startup and scrolling over five runs and records Perfetto traces.

```sh
./gradlew :benchmark:connectedBenchmarkAndroidTest
```

For the regular app, use `adb shell dumpsys meminfo io.github.t0or1.zentop` to record PSS. Measure process CPU over a steady 60-second interval in Performance mode at a 2-second refresh. Compare Resources on screen with the app in the background. Check permission denial, screen-off, rotation, service loss and reconnect on a real device before treating the preview as stable.

This preview has no physical-device performance claims. It uses the repository license, with Inter under the bundled OFL. See the [Shizuku API](https://github.com/RikkaApps/Shizuku-API) for the optional service.
