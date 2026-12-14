# yo-monitor

**1.0.0 · Windows x64 · Yooioi**　|　English · [简体中文](README.zh-CN.md)

Keep an eye on your PC from a small desktop bar. When memory use climbs or a fan speeds up, expand the panel to see which processes are busy, check temperatures and inspect recent download speeds.

![yo-monitor showing its floating bar, memory ranking and temperature panel](docs/images/overview-en.png)

[Watch the 24-second product film](yo-monitor.mp4) · Chinese captions and original music. The film and screenshots use sample readings.

## Key features

- **Two views.** The floating bar measures 352 × 44 logical pixels and the panel measures 400 × 604. Drag the background to move either one. The bar stays below ordinary windows by default.
- **Five gauges.** Select RAM, CPU, disk or network to see up to eight processes ranked by that metric. Select temperature for sensor readings and the download chart.
- **Memory cleanup.** Click the round logo on the bar or beside the language button. The result appears for three seconds. Both buttons share a 15-second cooldown.
- **Desktop controls.** Switch languages, choose a theme, set transparency or start in the tray at sign-in. Preferences are local to your Windows profile.

## Tech stack

| Layer | Implementation |
| --- | --- |
| Interface | HTML, CSS, JavaScript and Canvas in Microsoft Edge WebView2 |
| Desktop host | Rust, Tauri 2, sysinfo, Windows performance counters and ETW |
| Hardware | WMI, NVML, Windows storage APIs and LibreHardwareMonitor |
| Collector | Self-contained .NET 10 x64 executable, TraceEvent and a WinForms driver assistant |
| Distribution | Portable ZIP with a matched executable and collector |

## Prerequisites

**To run** you need 64-bit Windows 10 or 11 and the [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). The portable build includes the collector runtime and PawnIO installer. No separate .NET SDK is needed to run it.

**To build** use an x64 Windows machine with these tools on PATH.

1. Visual Studio Build Tools with **Desktop development with C++**, MSVC and the Windows SDK.
2. [Rust stable](https://rustup.rs/) with the `x86_64-pc-windows-msvc` host toolchain.
3. [Node.js](https://nodejs.org/) with npm and the [.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0).

The first build downloads npm, Cargo and NuGet dependencies. No database, server, account or API keys are required.

## Getting started

### Run the portable build

1. Extract **all** of `yo-monitor-1.0.0-win-x64.zip` to a permanent local folder. Keep `resources/yo-monitor-collector.exe` next to the main executable in its `resources` subfolder.
2. Open `yo-monitor.exe` normally. The interface starts in Chinese. Click **EN** on the bottom left to switch to English.
3. The first visible view starts the collector. Windows may request administrator approval for this helper on each launch. Declining keeps the main panel available, but some temperatures and per-process network data may be missing.
4. If prompted for PawnIO, select **Install** to verify the embedded installer, install the driver, start its service and check for a CPU reading. Select **Later** to defer. The installer works offline. Driver setup and the collector are separate from memory cleanup.

### Read the panel

| View | What to look for |
| --- | --- |
| RAM | The gauge covers system memory. The list total covers only the displayed processes. |
| CPU | Overall utilization and the busiest processes. Process percentages are normalized across logical processors. |
| Disk | The gauge shows active time. The header shows read and write rates, and each row shows bytes transferred during the sample. |
| Network | The gauge and bar show download plus upload. The process list separates both directions and ranks by their sum. |
| Temp | The gauge shows the highest available temperature. Fan RPM is separate. Hover over the chart to inspect the last 60 download samples. |

**Clean memory** asks Windows to trim the working sets of accessible applications whose visible windows are all minimized and whose CPU and I/O activity is low. It skips foreground and critical processes, the monitor itself and programs in the Windows directory. The result is the change in system-wide available physical memory. Other activity can affect it. Reopening an app may bring pages back into memory.

**End task** terminates the selected processes after confirmation. Selections persist across tabs. Review the names before confirming because unsaved work may be lost.

### Tray and appearance

Left-click the tray icon to restore the panel. Right-click it to switch views or quit. Right-click either window for language, theme, login and display controls. The popup also supports arrow keys, Enter and Esc.

| Setting | Choices |
| --- | --- |
| Language | Simplified Chinese (default) and English |
| Theme | System (default), light or dark |
| Always on top | Off by default. Applies to both views. |
| Transparency | The 0–100% slider maps linearly to 0–20% transparency. The menu stays opaque. |
| Start at login | Off, show the panel or tray only. Tray-only startup defers collection and UAC until a view opens. |

### Develop locally

From the source checkout root, open PowerShell. Exit the running monitor first. A second launch can activate the existing instance.

```powershell
node --version
rustc --version
dotnet --version
npm.cmd ci
npm.cmd run dev
```

The build script publishes the collector automatically. To preview just the layout, open `src/index.html` in a browser. The browser uses simulated readings and cannot perform native operations.

## Architecture

```text
src/                  Main panel, bar, tray menu, translations and styles
src-tauri/
  build.rs            Publish the collector and embed its SHA-256 digest
  src/lib.rs          Window switching, samples and process actions
  src/perf.rs         Performance counters and event tracing
  src/sensors.rs      Hardware discovery and sensor selection
  src/collector.rs    Verify the helper and consume its snapshots
  src/cleanup.rs      Working-set trimming and cooldown
  src/startup.rs      Per-user sign-in settings and migration
  src/tray.rs         Tray icon, menu placement and focus
collector/            Hardware and network helper, driver setup
scripts/portable.ps1  Build and package the Windows release
docs/images/          Localized product screenshots
yo-monitor.mp4        Finished product film
```

1. A visible WebView requests `get_stats` about once per second. Rust retains prior samples to turn cumulative byte counts into rates. Silent startup leaves this state uninitialized.
2. Rust verifies the companion executable against the build-time digest before requesting elevation. The collector sends sensor rows, process IDs, byte counts and status through a one-way local named pipe. The host ignores snapshots aged five seconds or more.
3. The sensor worker polls every two seconds. Native disk temperatures refresh every ten seconds and disk discovery runs every thirty seconds. Available sources depend on hardware and drivers.
4. The UI keeps chart history in memory. Closing the process ends the session. The helper watches the parent process and pipe connection. Cleanup runs in the regular host, with no command channel to the elevated helper.

## Configuration

No project-specific environment variables or `.env` files are required. WebView2 local storage holds `language`, `theme`, `pin` and `transparency`. Login uses the `yo-monitor` value in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`. The `--silent` switch starts in the tray.

## Commands and testing

Run these from the project root in PowerShell.

| Command | Purpose |
| --- | --- |
| `npm.cmd run dev` | Start the desktop development build |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib` | Run the standard Rust tests |
| `cargo test --locked --manifest-path src-tauri/Cargo.toml --lib -- --include-ignored` | Include the live minimized-window cleanup fixture |
| `npm.cmd run portable` | Build and package the portable ZIP, then print its SHA-256 hash |
| `npm.cmd run build` | Request Tauri installer bundles under `src-tauri/target/release/bundle/` |

The interactive test needs a Windows desktop, Python, tkinter and psutil. It creates its own child window and restricts cleanup to that child. Startup tests use a temporary registry key. For a manual smoke test, collapse and restore the panel, change the theme, open the tray and verify the sensor page after authorizing the collector.

## Distribution and upgrades

Use `npm.cmd run portable` for the documented distribution. The output is `release/yo-monitor-1.0.0-win-x64.zip`. The script includes the application, matching collector, both guides, images and film. For another release, update the package manifests, lockfiles, Tauri configuration and collector project together.

Exit through the tray before replacing files. Keep the previous ZIP for rollback. When upgrading Desktop Monitor in the same directory, the release build recognizes a matching old startup command and preserves its normal or silent mode. The original Tauri data identifier stays in place to retain preferences. If moving folders, disable login startup in the old copy first and set it again in the new location.

To remove the portable app, turn off login startup, exit and remove its folder. PawnIO is a separate system driver and remains installed. Check whether other tools use it before uninstalling it through Windows Settings.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No window appears | Look under hidden tray icons. Click the icon or launch again without `--silent`. |
| Collector missing or version mismatch | Re-extract the complete ZIP. Do not combine executables from different builds. |
| CPU or board shows a dash | Allow the collector, finish PawnIO setup and use **Rescan** if offered. Restart Windows if requested. Some boards do not expose every reading. |
| Process network list is empty | Generate traffic and wait for a sample. If authorization was declined, restart and allow the helper. The system-wide rate is collected separately. |
| No memory gain | Eligible apps may be active or already trimmed. A successful trim can coincide with another app allocating memory. |
| Build fails during collector publishing | Check `dotnet --list-sdks` for .NET 10, NuGet connectivity and the presence of `collector/PawnIO_setup.exe`. |

### Related components

[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) · [PawnIO](https://github.com/namazso/PawnIO) · [PawnIO Setup 2.2.0](https://github.com/namazso/PawnIO.Setup/releases/tag/2.2.0) · [TraceEvent](https://github.com/microsoft/perfview)
