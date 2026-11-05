# OpenSpindle

OpenSpindle is a native desktop app, written in Rust, for preparing and running jobs on a Makera Z1 CNC machine: an egui window on eframe's wgpu backend, with a 3D viewer drawn with wgpu. It runs on the project domain (`crates/domain`, `crates/formats`) and drives machines through the machine controller (`crates/machine`). This file holds the project's conventions, for people and for coding agents. README.md is the user guide; `docs/` holds the feature references, the file formats and the architecture.

# Commands

- The workspace needs Rust 1.90 or later. `cargo run -p openspindle` runs the app on the machine controller, which connects to real machines and to its built-in Z1 simulator. `--user-data <dir>` (or `OPENSPINDLE_USER_DATA`) gives it a data folder of its own, and `--help` lists the options.
- Before handing over a change, `cargo xtask ci` must pass: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings` and the layering check (`cargo xtask layers`). `cargo fmt --all` fixes what the format check finds. It is the only check; CI runs it too.
- `cargo xtask bundle` packages the app with cargo-packager: the universal Mac app and its DMG on macOS, the installer on Windows (docs/releasing.md).
- `W6_STEPS="wait 60; shot /tmp/a.ppm; quit" cargo run -p openspindle --example drive` runs the app on its own composition in a scratch data folder, driven by a script of clicks, keys, agent commands and screenshots, so a change can be checked without anyone at the window. The example's header lists the steps. It has no Autodesk Fusion unless `W6_FUSION_PORTS=<bridge>,<discovery>` names a stand-in's spare ports; the real add-in's (38764, 38765) are refused.
- The Z1 simulator in `tools/z1-simulator` needs Node.js 22.18 or later. The app's built-in simulator (Settings) runs this same server on 127.0.0.1:2223. To run it on its own: `npm install`, then `npm start` there. It listens on 127.0.0.1:2222, announces itself for discovery on UDP 3333 and serves the camera WebSocket on port 82. `npm start -- --help` lists its options: the name, port and camera port, a Z1 Pro, the ATC, the speed, fault injection and a `--truth` record. To try the machine controller against it, start it, run `cargo run -p openspindle`, and in the Connect dialog choose it under On your network or connect to 127.0.0.1, port 2222.

# Pull requests

- `main` is the trunk. Work on a short-lived branch and merge it through a pull request, which is squash-merged once CI passes; never push to `main`.
- The pull request's title becomes the commit on `main` and, for `feat`, `fix`, `perf` and `revert`, a line of the release notes installed apps show before updating. Write it as a Conventional Commit whose description says what changed for people using the app, in the present tense: `fix(job): A pause is found by the line the machine reports`. README.md's Pull requests section lists the types.
- Never edit the version (`workspace.package.version` in Cargo.toml and the workspace's crates in Cargo.lock), CHANGELOG.md or `.release-please-manifest.json`: release-please's release pull request owns them (docs/releasing.md).

# Design language

Every UI change follows [docs/design-language.md](docs/design-language.md): words, panels, spacing, trees and icons, the 3D view, loading and code. Run its checklist before a change is done.

# Project preferences

- The workspace has no automated tests. Do not add or run any; a change is checked with `cargo xtask ci` and in the app.
- Colours come only from the theme's tokens (`ui::theme`, `theme::tokens(ctx)`); never write a colour in a widget or page. The viewer gets its colours from the `Palette` the theme resolves.
- Preserve the typography: Space Grotesk for text, Space Mono for code, and Space Mono's numerals for numbers shown as values, such as fields, readouts, tables, badges and fact lines (`widgets::numeric_text` sets only digits and signs in it, so words and units stay in the text face). Numbers in names and sentences stay in the text face. Use `theme::regular`, `theme::medium`, `theme::mono` and `widgets::numeric_text`, and never name a font family elsewhere. Do not switch fonts or override font weights to address rendering issues.
- Widgets never change state. A panel takes `(ui, &view model, &mut Intents)` and pushes the `Command`s its view model's controls carry; a widget returns what the user did. `Core` applies the commands after the frame has drawn. Never hand a panel or widget `AppState`, a port or the runtime.
- What a field or control means goes in its label's tooltip, not in a paragraph under it. Keep panels lean.
- Rename a symbol by symbol (rust-analyzer's rename), never by find-and-replace, and then its mentions in strings, comments and docs.
- Do not nest value-producing `if` expressions. Use early returns, `match`, named functions or explicit branches.
- Each library crate has its own `thiserror` errors; no `anyhow` in libraries. No `unwrap`, `expect`, `panic!`, `todo!`, `unimplemented!` or `unsafe` in shipped code: every crate denies the clippy lints. The three exceptions are `unsafe` in `crates/cad/src/occt.rs`, the cxx bridge to OpenCASCADE, whose `unsafe extern "C++"` block cxx requires and checks; in `apps/openspindle/src/titlebar.rs`, which allows it for AppKit's `NSView::superview` (the binding marks it unsafe) to put the macOS window buttons in the header, and in `apps/openspindle/src/notifications.rs`, which allows it for the notification center's delegate class and its `init` (the binding declares them unsafely) and for reading the error and settings the system hands its callbacks, each block with its `SAFETY` comment; no other module may.
- Log through the `log` macros, never `println!` or `eprintln!`. The root sends every record to the host's `AppLog`.
- Problems the user must see are notices or diagnostics in the view models, not errors or panics. Machine disabled reasons come only from `snapshot.availability`.
- A machine command from an agent or a script waits for the user's approval, and approving runs it once, as the user's own command. Stop is never gated: it goes first, for every origin. Its button is active while there is something to stop (the machine's `machine/stop-needed` rule: a program or operation under way, the spindle turning, a Stop to confirm, a command unanswered, or a machine not freshly reporting itself at rest) and then stays clickable above every dialog.

# Product rules

- OpenSpindle is a native desktop app only. Do not add a browser build or browser fallbacks.
- Only an explicit user action moves the machine, changes its settings or runs a program. Importing, previewing, editing, saving and PCB generation never do, and Run lives only on the Job tab. Machine commands are verified by acknowledgement and telemetry and never retried automatically; Stop is available whenever there is something to stop.
- Keep machine and vendor specifics (anchor ids and names, factory positions, bed registration, firmware codes) in the machine's firmware adapter (`crates/machine/src/firmware/<vendor>`) or its machine definition in the domain (`crates/domain/src/machines/makera_z1`), never in generic code.
- Tools, tool catalogs and the starter library are data in `assets/tool-libraries/`: `catalogs.json` lists them and `provenance.json` records their sources and corrections. Never hard-code tools, brands or vendor special cases in code.
- Reuse the component that already does a job, with the same title, labels and behaviour, instead of making a variant. Keep panels lean: no helper links, explanatory notes or decorative icons unless asked.
- Tools that act on the 3D view's selection go in the Prepare toolbar (`crates/ui/src/pages/prepare/toolbar.rs`), next to Probing; the viewer's left toolbar (`crates/ui/src/viewport/toolbar.rs`) holds view options only. Prepare toolbar tools show only their icon; hovering one shows its name and what it does (`widgets::toolbar_button`).
- When behaviour changes, update the README paragraph or the `docs/` page that describes it in the same change. Describe behaviour as it is now, without the history of earlier versions or plans.

# Code layout

See docs/architecture.md. In short:

| Layer | Crate                                | Responsibility                                                                                  | Owner              |
| ----- | ------------------------------------ | ----------------------------------------------------------------------------------------------- | ------------------ |
| 0     | `crates/mesh`                        | A model's mesh, its box and colours, decoded from GLB                                            | UI                 |
| 0     | `crates/scene`                       | Render data, the orbit camera, picking; no GL                                                    | UI                 |
| 0     | `crates/ports`                       | The port traits and their data, `Services`                                                       | UI                 |
| 1     | `crates/host`, `crates/rpc`          | Host services (the log, error reports, storage, the Models library, Autodesk Fusion's add-in); the RPC server | Machine and domain |
| 1     | `crates/rules`                       | Rules and the one runner every stage of checking shares; how a project sets a rule               | Machine and domain |
| 1     | `crates/reasons`                     | Why a request is refused or not available, and what is wrong with a parameter, as data present words | Machine and domain |
| 1     | `crates/nc`                          | NC: the lexer, the codes, the interpreter and its events, the line writer, numbers as NC writes them | Machine and domain |
| 1     | `crates/machine-contract`            | What the app and a machine's controller say to each other: snapshots, commands, jobs, admission  | Machine and domain |
| 1     | `crates/machine`                     | The machine controller (`MachineHandle`) and its firmware adapters                               | Machine and domain |
| 1     | `crates/domain`, `crates/formats`    | The workspace domain (setups, assemblies, models, machine definitions, compile, probing, commands); STEP-NC projects, imports and tool libraries | Machine and domain |
| 1     | `crates/cad`                         | Reading STEP files with OpenCASCADE: the assembly tree, exact faces, edges and vertices, a mesh  | Machine and domain |
| 2     | `crates/app`                         | `AppState`, `Command` and its catalog, `Core`, undo, approvals, availability                     | UI                 |
| 2     | `crates/adapters`                    | The domain, formats, machine controller and host services behind the ports                       | UI                 |
| 3     | `crates/present`                     | View models, the scene memoised per layer, and the words for every reason                        | UI                 |
| 3     | `crates/viewer`                      | Draws a scene with wgpu inside egui-wgpu's render pass, or off the window                        | UI                 |
| 3     | `crates/control`                     | The loopback control channel for agents: token file, `Origin::Agent` from the connection         | Agent-ready        |
| 4     | `crates/pictures`                    | Home's and the model cards' pictures, drawn off the window and kept as PNG                        | UI                 |
| 4     | `crates/ui`                          | The egui shell, pages, dialogs, widgets, theme, viewport widget, shortcuts                       | UI                 |
| 5     | `apps/openspindle`                   | The composition root: runtime, log, error reports, the services (`compose`), macOS menu bar, window | UI              |
| 6     | `crates/automation`                  | A headless session on the app's own composition, in a scratch folder                             | Agent-ready        |
| 7     | `crates/mcp`                         | The MCP server over stdio, headless or attached through the control channel                      | Agent-ready        |

The layer 1 crates are the domain's and the machine's; `crates/adapters` maps them onto the ports. The ports are the contract between the UI crates and those crates: change a port or its data only with the architect's sign-off. `cargo xtask layers` enforces the layering (`xtask/src/layers.rs`):

- A crate depends only on the internal crates its row allows, all on lower layers.
- Only `ui` and `apps/openspindle` use egui, eframe, egui-wgpu, winit, rfd or muda; only `viewer` uses wgpu (pictures, ui and the root reach its types through it or egui-wgpu).
- Only `app`, `adapters`, `control`, `automation` and `apps/openspindle` enable tokio's runtime; any other crate declares tokio with `features = ["sync"]` only.
- The layer 1 crates use no UI crate and no UI or GL library; of the UI crates only `adapters` reaches them, `apps/openspindle` reaches `host` for the log and error reports, and `ports` re-exports the domain's composition, the reasons and the machine contract (named exceptions).
- `automation` is a harness: `apps/openspindle` and the crates below layer 4 may not depend on it.
- A new crate must be added to the check's table.
