# OpenSpindle

OpenSpindle is a desktop app for preparing, checking and running jobs on a Makera Z1 CNC machine. Nothing moves the machine until you run a job or use a control, and every command is checked against what the machine reports.

![The Job tab running a PCB job on a Z1: the run's stages, the 3D view with the machine's camera feed, the G-code as the machine receives it and the console](docs/images/job.webp)

> [!WARNING]
> OpenSpindle is early ALPHA software for a machine that can hurt you and itself. Some features have not run on a real Z1 yet: see [Status and safety](#status-and-safety). Review every program before you run it, and keep the machine's emergency stop within reach.

> [!NOTE]
> OpenSpindle is a native app, written in Rust. It connects to a Z1 on your network, or to the Z1 simulator built into it (**Settings › General › Z1 Simulator**).

## Features

- Setups, each on a model of the machine, with its stock, part, fixtures, work origin and tool table. A setup's stock comes with its program: the stock its CAM program describes, else none
- The **Setups** tree: each setup's **Models** (the machine and what is on it), **Operations** and **Coordinates** (the work origin, the saved positions, and where the machine is, its work offset and its anchors), with **Ground** and **Suppress** on models and operations
- Models placed as Autodesk Fusion places components: a joint (Rigid, Slider or Revolute) with its offset and angle, or constraints (Coincident, Concentric and Coplanar on a primary and a secondary datum), with move, snap and lock in the 3D view
- The **Models** library (**Library › Models…**): machines and fixtures from STEP files, each drawn as what it is made of. A program from Autodesk Fusion finds its fixtures in it by name
- The machine's anchors as points of its own model, read from the machine (**Read Anchors**)
- The 3D view lit and edged as CAD and CAM programs draw a model (**Shaded with Visible Edges Only**), or **Shaded**, in **Perspective with Ortho Faces** as Autodesk Fusion shows it, or always in **Perspective** or **Orthographic**
- Import of `.nc`, `.cnc`, `.gcode`, `.tap` and `.ngc` programs (**File › Import NC Files…**, or dropped on the window), split into one operation per toolpath
- Autodesk Fusion (**File › Connect Autodesk Fusion…**): setups sent from Fusion through the installable Python add-in, with **Send to OpenSpindle** there or a document's tile on Home, each with its stock, work origin, fixtures and the design's model as the setup's part, and imported operations updated by sending their setup again
- Probing chosen by what it does, with a probe from your tool library that can do it: **Z Surface** sets work Z on the stock top, **Height Map** compensates later cuts for an uneven surface, **Outline Trace** traces where the setup cuts or the edges you choose, **Straightness** measures an edge's straightness and angle, and **Rectangular Feature** a boss's or pocket's size, center and squareness
- The work origin found with the Makera 3D Probe: **Outside Corner**, **Inside Corner**, **Pocket Center** or **Boss Center**, from a start picked in the 3D view that snaps to the corners, holes and centres there
- Height maps: probed, kept with the project, and read from and cleared on the machine
- **Set Work Offset…** and **Touch Off** on the Machine tab's **Position** card, and positions saved by name in a setup's **Coordinates**, to go to again
- Design rules that catch what the Z1 would not run as written, with fixes, checked before Run (**Check Design Rules**)
- Playback of the program as the firmware runs it, with how long it takes
- The G-code exactly as the machine receives it, and a glossary of the Z1's codes (**Help › G-code Glossary**)
- A run checklist, upload read-back and large programs sent in parts
- The job followed live in the 3D view, with the moves ahead and the time left
- Machine controls, a console to send the machine one line at a time, the machine's camera, its height map and its anchors
- Machine alarms by name, with what clears them; a pressed E-stop and failed homing diagnosed, with a read of the home switches
- A built-in Z1 simulator to try jobs on without a machine. It requires Node.js 22.18 or later, including in the installed app. The installer includes the simulator's npm dependencies.
- A firmware configuration editor with verified saves, the vacuum, and the work light
- A tool library (**Library › Tool Library…**) with Autodesk Fusion import and Makera, Genmitsu, SpeTool, Dreanique and FoxAlien catalogs
- STEP-NC project files
- Built-in PCB preparation from KiCad boards and their Gerber and Excellon files, using your local pcb2gcode
- AI agents (**File › AI Agents…**): Claude Desktop, Claude Code and other MCP clients work with the project, and every machine command they ask for waits for your approval
- Error reports and logs under your control; no account or cloud service
- An app for Windows, and a signed and notarized app for Apple silicon and Intel Macs

![The Prepare tab with three setups for a double-sided PCB, each on the Z1's bed with its fixtures, and the selected setup's stock placed relative to Anchor 1](docs/images/prepare.webp)

## Install

**macOS:** download `OpenSpindle-<version>-universal.dmg` from the [latest release](../../releases/latest) and drag OpenSpindle to **Applications**. Allow local network access when macOS asks, or OpenSpindle cannot reach the machine; you can turn it on later in **System Settings › Privacy & Security › Local Network**.

The Mac app asks to show notifications when it starts: while it is in the background, they announce completed jobs, tool changes and pauses that need you, and machine alarms, and sends from Autodesk Fusion ([notifications](docs/device-jobs.md#notifications)). **Settings › General › Notifications** shows whether macOS allows them, with **Open Notification Settings**.

**Windows:** download `OpenSpindle-Setup-<version>.exe` from the [latest release](../../releases/latest) and run it: it installs OpenSpindle for your user, without administrator rights, and starts it. The installer is for x64 PCs and runs on Windows on Arm too. It is not signed, so Windows warns before running it: choose **More info**, then **Run anyway**. Allow OpenSpindle through the firewall when Windows asks, or it does not find machines on the network; entering a machine's IP address works either way.

## Quick start

1. **Connect:** choose **Machine › Connect…** and your Z1 under **Machines**, or enter its IP address.
2. **Import:** drop your CAM's NC files on the window, or choose **File › Import NC Files…**; or send setups from Autodesk Fusion, connected with **File › Connect Autodesk Fusion…**. A program comes in split into one operation per toolpath, in a new setup with the stock it describes; a Fusion setup sent before updates the setup made of it instead. When a program holds what the Z1 would not run as written, OpenSpindle asks first how to fix it.
3. **Set up:** place the fixtures, set the work origin and assign the tools that were not matched from your library.
4. **Check:** **Check Design Rules**, and play the program back on the **Job** tab.
5. **Run:** once the run checklist passes. **Machine › Stop** (⌘. on macOS, Ctrl+. on Windows) stops at any time.

## Status and safety

Machine behaviour follows the source of [Makera's Z1 firmware](https://github.com/MakeraInc/MakeraZ1Firmware/tree/b3a2e26a9eaa2b01358f74ccdef549b993a08175) and is tested against a simulator; on a Z1 Pro, uploads and their read-back are verified. Not yet verified on a real Z1:

- starting a job, and its completion report
- pauses (`M600`) and **Resume**
- tool changes, including the bare `M6` and `M3` lines pcb2gcode writes
- Stop ending in Alarm
- programs sent in parts

Importing, previewing and saving projects never send anything to the machine, and Run lives only on the Job tab. The Machine tab explicitly saves firmware configuration and vacuum defaults; startup settings take effect after a separate restart. The work light turns off after the configured inactivity period. Controls the machine's state does not allow are refused, and a command whose outcome is unknown is never retried. Stop does not replace the machine's emergency stop.

If something behaves differently, **Help › Export Log…** saves the app's log. Please open an issue with what you saw and the log.

## Documentation

- [Probing](docs/probing.md): [Z surface](docs/touch-off.md), [height map](docs/height-map.md), [outline trace](docs/outline-trace.md), and [corners and centres](docs/3d-probing.md) with the 3D probe
- [PCB operations](docs/pcb.md) from KiCad boards and their Gerber and Excellon files, and setting up pcb2gcode
- [Autodesk Fusion](docs/fusion360.md): install the add-in, connect, and import and update NC programs
- [Anchors](docs/stored-anchors.md), [models](docs/models.md) and [design rules](docs/design-rules.md)
- [Machine controls](docs/device-controls.md), [running programs](docs/device-jobs.md) and [the height map](docs/device-height-map.md)
- [Project files](docs/step-nc-projects.md) and [the setup an NC file carries](docs/setup-definition.md)
- [AI agents and the MCP server](docs/automation.md)
- For developers: [architecture](docs/architecture.md), [the workspace model](docs/workspace-model.md), [the firmware in the preview and its timing](docs/firmware-preview.md) and [releasing](docs/releasing.md)

## Contributing

Contributions are welcome, from people and their coding agents: testing on a real Z1 (the open release pull request has a [build to try](docs/releasing.md#trying-the-next-release)), support for more machines, tool catalogs, testing on Windows, and fixes. [AGENTS.md](AGENTS.md) holds the project's conventions.

### Development

You need Rust 1.90 or later with Cargo, and on macOS the Xcode command line tools. With Homebrew's `rustup`, put `/opt/homebrew/opt/rustup/bin` ahead of `~/.cargo/bin` in your `PATH`.

```sh
cargo run -p openspindle   # the app, connecting to machines on your network and to its built-in simulator
cargo xtask ci             # the format check, clippy and the crate layering check
```

The workspace has no automated tests: `cargo xtask ci` is the only check, and CI runs it too. `cargo build --release -p openspindle` builds the app as `target/release/openspindle`, a program without an app bundle or installer; `cargo xtask bundle` packages it ([releasing](docs/releasing.md)). A build reports errors to Sentry when `SENTRY_DSN` is set in its environment as it compiles; without it, errors are only logged ([.env.example](.env.example)).

A development build keeps its settings and log in `OpenSpindle-egui-dev`, in `~/Library/Application Support` on macOS, `%APPDATA%` on Windows and `$XDG_CONFIG_HOME` (or `~/.config`) elsewhere; `--user-data <dir>` (or `OPENSPINDLE_USER_DATA`) names another folder, for a run with a profile of its own. `cargo run -p openspindle -- --help` lists the options.

`W6_STEPS="wait 60; shot /tmp/a.ppm; quit" cargo run -p openspindle --example drive` runs the app on its own composition in a scratch data folder, driven by a script of clicks, keys, agent commands and screenshots, so a change can be checked without anyone at the window. The header of `apps/openspindle/examples/drive.rs` lists the steps.

`tools/z1-simulator` is the Z1 simulator, over TCP, which the app's built-in simulator runs on 127.0.0.1:2223. It needs Node.js 22.18 or later. To run it on its own, run `npm install` and then `npm start` in its folder, and it listens on 127.0.0.1:2222. `npm start -- --help` lists its options, fault injection among them. The app finds it under **Machines** in the Connect dialog, or connects to it at 127.0.0.1, port 2222.

Before you open a pull request, `cargo xtask ci` must pass (`cargo fmt --all` fixes the format). Say in the pull request how you checked your change, and for anything sent to the machine whether that was against the simulator or on a real machine.

### Pull requests

Branch from `main` and keep each pull request to one change; it is squash-merged once CI passes. Its title becomes the commit on `main`, so it is a [Conventional Commit](https://www.conventionalcommits.org/) in the present tense, such as `fix(job): A pause is found by the line the machine reports`:

- `feat`, `fix`, `perf` and `revert` go into the release notes and decide the next version
- `docs`, `style`, `refactor`, `test`, `build`, `ci` and `chore` stay out of them
- `!` before the colon marks a breaking change

The release pull request updates the version and CHANGELOG.md ([releasing](docs/releasing.md)).

## Acknowledgements

Framing, model identification and the probing sequences are documented in [Makera's Z1 firmware](https://github.com/MakeraInc/MakeraZ1Firmware/tree/b3a2e26a9eaa2b01358f74ccdef549b993a08175), and discovery and the file transfer in [Makera's controller](https://github.com/MakeraInc/CarveraController/tree/3914c912452f83fbd5b5d90c730cb78795198438). The camera stream is the one the Z1's own web page shows, at the frame size its configuration sets, numbered as in [Espressif's camera driver](https://github.com/espressif/esp32-camera/blob/2bba0d1d57219ddacd18d2c5701927e1884a51d1/driver/sensor.c#L26-L54). OpenSpindle implements these protocols itself and includes none of that code.

**Help › Open-Source Licenses…** lists the icons, fonts and Rust crates OpenSpindle is built with, with their licenses.
