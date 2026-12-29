# Agent-ready OpenSpindle: what the Craft apps do, and what to take

This proposal compares figcraft, cadcraft and photocraft (`resources/`) and applies what they do to the Rust app on `worktree-rust-egui` / `worktree-tauri-rust`. It is not a feature doc: nothing here is built yet.

## 1. How the Craft apps deliver "agent ready"

All three use the same recipe, and the recipe works. They differ only in how much hardening sits around it.

**What is real in all three**

- **One command registry.** `CommandSpec { id, label, menu, shortcut, params, enabled, run: fn(&mut Session, &Value) -> Result<Value> }`. There are 400 to 700 commands with dotted ids. Menus, shortcuts, the CLI, the control channel and MCP all dispatch the same ids. Menus are built from the catalog, and parity tests stop a menu item from losing its command.
- **One choke point.** `Session::execute` snapshots the `Arc<Document>`, runs the command under `catch_unwind`, then runs post-validators (non-finite geometry and others). It rolls back on any error and otherwise records one undo step. Programmatic calls never open dialogs.
- **Cheap snapshot undo.** An immutable or copy-on-write document makes rollback, grouping and diffs nearly free. figcraft has `grouped(label, f)` for all-or-nothing scripts and `$step` references between batch steps. photocraft has a `coalesce` key for drags.
- **Generic MCP tools, not one tool per command.** Each app has 14 to 20 tools: `list_commands {filter}` reads the live registry, with whether each command is enabled and why not; `run_command {id, params}`; `batch`; `inspect`; `render`; `undo`; and pointer/key/screenshot when attached to the app. New commands reach agents with no MCP change.
- **Two backends behind one trait.** Headless runs an in-process `Session`. Attached connects to the running app's loopback JSON-lines control channel, and requests run on the UI thread at the next frame. cadcraft's timeout reply is the best idea in the set: `"not-run"` (safe to resend) or `"may-have-run"` (inspect first). Edits are never resent automatically; read-only calls may be.
- **Inspect JSON that uses the setter's keys.** An agent can read, change and write back. It includes stable ids, selection, `revision`, `dirty` and the last undo labels.
- **Headless pixels.** A CPU render (tiny-skia) of the document or a region is returned as an MCP image, so an agent can look at its result.
- **Agent task suites.** About 10 to 12 scripted tasks drive the server only through MCP and verify only through `inspect`. On top of that, every command is swept with junk params and must not panic.
- **Agent-facing docs.** AGENTS.md has the non-negotiables and how to drive the app with `--control` and screenshots. There is a large `docs/mcp.md`, and an MCP `instructions` string carries the conventions.
- **File confinement** (figcraft, photocraft). Read and write roots are enforced structurally: clippy `disallowed-methods` bans `std::fs` outside one module, and photocraft uses `cap-std`.

**What the READMEs claim but the code does not do**

| Claim | Reality |
| --- | --- |
| Typed params / schemas | `params` is a free-text doc string. Unknown keys are silently ignored, and `run_command.params` is `{"type":"object"}`. photocraft's architecture promises schemars but never built it. |
| Journal / replay | The figcraft and cadcraft journals are write-only. Only photocraft replays its journal, as Actions. Gestures are not journaled. |
| Safety for agents | No dry-run, except previews for about four commands. No attribution: agent and user edits look the same in history. No permission tiers for agents (figcraft has them only for plugins). Control ports are loopback-only, and only photocraft requires a token. |
| MCP annotations | figcraft marks `run_command` and `save_file` `destructiveHint: false`. photocraft derives the hints from a hardcoded read-only list. |
| Change notification | None. Agents poll. |
| Batch atomicity | Atomic in figcraft only. |

**Verdict.** The craft apps are agent-*drivable*: there is one seam, and everything goes through it. They are not agent-*safe*. None of them has to answer "may the agent do this, and what will it do?", because a bad edit in a design or photo app costs one undo. A bad command on a CNC costs a tool, a part or a spindle. Copy the recipe, and build the parts they skipped.

## 2. Where the Rust app already is

The egui session's `crates/app` already holds most of the recipe, and in some ways a better version of it:

- **Typed commands.** `Command` is a typed serde enum, which beats the Crafts' `Value` plus a free-text doc. It has stable dotted ids (`Command::id`), a `CommandSpec` catalog with labels, shortcuts and menus, and a stated aim: "menus, shortcuts, buttons and a future control channel all dispatch the same values" (`crates/app/src/command.rs`).
- **Availability with reasons.** `availability(&AppState, &Command) -> Availability { allowed, reason }` is one function. Machine commands follow `snapshot.availability` only (`crates/app/src/availability.rs`).
- **Undo history.** `History<S>` keeps snapshots of an opaque immutable `WorkspaceDoc`, with merge keys and `StepId`s. Only `Command::Edit` records steps.
- **Layering.** `app` has no egui, so "automation and tests use it without egui" is already a design goal.
- **An RPC layer with subscriptions and cancellation** (`crates/rpc`: `Service::method`/`event`, `Emitter`, `CallContext::cancelled`). None of the Craft apps can push events.
- **Machine rules on the controller side.** The machine contract (`crates/machine-contract`, in progress on the Tauri branch) carries the rules admission holds a request to, and `validate` says what is wrong in words a user reads.
- **Product rules that already define agent policy.** "Only an explicit user action moves the machine, changes its settings or runs a program." "Machine commands are … never retried automatically; Stop stays available."

Gaps, against the recipe:

1. **`Core::dispatch(cmd)` returns `()`.** "Never fails: a refusal becomes a notice." An agent cannot tell applied, refused, started-async or which step it made.
2. **Some commands cannot be serialized.** `ViewCmd::Camera`, `Preset` and `VisualStyle` are `#[serde(skip)]` until `openspindle-scene` gets a `serde` feature. `PickTarget` cannot be serialized at all.
3. **`Edit` has 6 variants.** The TS `WorkspaceCommand` set is the real edit surface, and it has not been ported yet.
4. **Nothing inspects or renders without a window.** There is no journal, no origin on history steps, and no effect class on commands.

## 3. What is different about a CNC app

An agent that edits a project is like an agent that edits a design. An agent that drives a machine is not. Three things follow:

- **Effects have to be first-class.** Every command needs a declared effect, and the policy decides from that effect, never from the command's name.
- **Moving the machine stays a human act.** The product rule already says so. An agent may prepare, check, simulate and *propose*. Jog, home, go-to, spindle, set-work, probing and Run reach the machine only when the user approves them in the app. Stop is the exception, as it is today: any client can always send it.
- **"Did it run?" must be answered honestly.** If a reply is lost after a machine command, the client cannot know whether it ran. The control channel must say `not-run` or `may-have-run`, and the agent must read the machine snapshot before it does anything else. This is cadcraft's contract, and our "never retried automatically" rule already implies it.

## 4. Recommendations

In order of value. Each one names the crate it touches, and so which session owns it.

### R1. One contract: typed commands with generated schemas (`app`, `ports`, `scene`)

- Derive `schemars::JsonSchema` on `Command` and everything it carries, with `#[serde(deny_unknown_fields)]`. `commands.list` returns `{ id, label, menu, shortcut, effect, schema, available, reason }` from the catalog and `availability`. This is the thing all three Crafts promised and skipped. We get it nearly free because the enum is already typed.
- Add the `serde` feature to `openspindle-scene` and remove the `#[serde(skip)]`s. Transient pointer state (`Hover`, `Highlight`) can stay off the wire, marked as such in the catalog rather than skipped silently.
- Agents address commands by id and params: `{"id": "plate.rename", "params": {...}}`. A `Command::from_id(id, Value)` sits next to `CommandSpec::command()`.
- Port the TS `WorkspaceCommand` set into `Edit` as the domain lands. Each new edit then reaches agents with no further work.

### R2. Dispatch that answers (`app`)

```rust
pub enum Origin { User, Agent { client: ClientId }, Script { name: String } }

pub enum Outcome {
    Applied { step: Option<StepId>, revision: u64, created: Vec<ItemRef> },
    Refused { reason: String },
    Started { task: TaskId },          // async: compile, open, machine command
    NeedsApproval { request: ApprovalId },
}

impl Core {
    pub fn execute(&mut self, cmd: Command, origin: Origin) -> Outcome;
    pub fn dispatch(&mut self, cmd: Command) { let _ = self.execute(cmd, Origin::User); } // UI unchanged
}
```

- History steps record their `Origin`. The undo menu can then say "Undo Rename setup (agent)", and the user can undo only what an agent did. No Craft app does this.
- A `revision: u64` goes on `AppState`, bumped on every state change. `inspect` and events carry it.
- `execute` wraps edits in `catch_unwind` and rolls back. A post-validator refuses non-finite or out-of-envelope coordinates. For us that validator is a safety check, not cosmetic.
- `Core::grouped(label, origin, |core| ...)` makes a batch one undo step that applies all or nothing, as figcraft does. A batch step can use an id an earlier step created (`{"$step": n}`).

### R3. Effects and an approval gate (`app`, plus a dialog in `ui`)

```rust
pub enum Effect { Read, View, Edit, File, Machine(MachineEffect), Stop }
pub enum MachineEffect { Connect, Motion, Spindle, Settings, Run }
```

- `CommandSpec` gets `effect: Effect`. MCP annotations are derived from it (`readOnlyHint`, `destructiveHint`), so they cannot be wrong as figcraft's are.
- Policy is one function, `policy(origin, effect, state) -> Allow | Refuse(reason) | Ask`:
  - `Read`, `View` and `Edit` are allowed. Edits are undoable and attributed.
  - `File` is allowed within the session's roots (R9).
  - `Machine(_)` from an agent becomes `Ask`. `execute` returns `NeedsApproval`, and the app shows the request in a dialog: what the agent asks for, the command's own label, and what it would do (R4). The user's click dispatches it with `Origin::User`, which keeps the product rule literally true.
  - `Stop` is always allowed.
- A headless session has no user to ask, so `Machine(_)` is refused there unless the backend is the simulator (R8).
- Approval lives in `app`, not in the MCP server, so the CLI, MCP and any future in-app assistant share one gate.

### R4. Check before you cut: dry-run (`app`, `present`, domain)

- `execute(cmd, origin, Mode::DryRun)` applies an `Edit` to a copy of the `WorkspaceDoc`. Cloning is cheap because the doc is an immutable `Arc`. It returns the outline diff and the diagnostics that changed, and commits nothing.
- For `Run`, a dry run returns what the user would want to know before pressing the button: the program's bounds against the machine envelope and fixtures, tools and tool changes, estimated time, and the design-rule results. These come from the existing one-type `Rule` runner and from `Diagnostic`s with their quick fixes. The approval dialog in R3 shows the same summary.
- This is the part the Crafts lack and the part a CNC app most needs. Our design rules and diagnostics are already the verifier an agent needs.

### R5. Seeing the state (`present`, `scene`)

- **`inspect`** returns JSON for the workspace outline (setups, setup items, operations, tools, with ids), the selection, diagnostics, the machine snapshot (state, positions, availability with reasons), the job state, the last undo labels with their origins, `revision` and `dirty`. Its keys are the keys `Edit` takes, as in figcraft. `present` already turns `AppState` into view models, so `inspect` is a serializable view of the same data rather than a second model.
- **`render`** returns a PNG of a setup or a viewport. Our viewer is three-d on GL, so headless needs an offscreen GL context. The cheaper first step is a CPU top-down plot, as cadcraft's tiny-skia raster: stock, fixtures, toolpaths coloured by operation, rapids dashed. Attached, `ui.screenshot` captures the real window.
- **`query`** commands for precise questions agents ask: `program.lines {from, to}`, `program.boundsAt`, `toolpath.moves {plate, operation, range}`, `machine.console {since}`.

### R6. Events, not polling (`rpc`, `app`)

- Our RPC already streams events. Expose `events.subscribe { kinds }` for `revision` changes, journal entries, notices, machine snapshots (latest wins), job progress and approvals answered.
- Add `wait_for { condition, timeout }` as a tool (state is Idle, job finished, toolpath ready). Without it, agents running machine jobs burn turns polling, as they do with every Craft app.

### R7. Surfaces (new crates, owned here)

- **`openspindle-automation`** holds `trait Backend { fn call(&mut self, method: &str, params: Value) -> Result<Value> }` and two backends:
  - **Headless:** `Core` with the demo, or with real adapters and the built-in simulator.
  - **Attached:** the app's control channel.

  It also holds the method table (`commands.list/run/batch`, `inspect`, `render`, `events`, `undo`) and the timeout contract (`not-run` / `may-have-run`, resend only read-only methods).
- **Control channel in the app.** `crates/rpc` serves it over loopback TCP or a Unix socket, behind a 256-bit token in a 0600 file (photocraft's `security.rs`). It is off by default and turned on in Settings or with `--control`. Requests are handed to `Core` on the UI thread at the next `pump`.
- **`openspindle-mcp`** is built on `rmcp` with schemars-derived tool arguments and `deny_unknown_fields`, as photocraft does, rather than hand-rolled JSON-RPC. It has about 10 generic tools, resources `openspindle://workspace`, `openspindle://commands` and `openspindle://machine`, and an `instructions` string with the conventions: millimetres, Z up, machine and work coordinates, setup and item ids, and "never assume a machine command ran".
- **`openspindle-cli`**: `inspect <project>`, `commands --json`, `run --cmd 'id {json}' --save`, `compile <project> --plate`, `simulate <project>`, and `mcp`.

### R8. The simulator is the agent's sandbox

The Crafts' sandbox is "work on a copy". Ours can be better: the built-in Z1 simulator. A headless backend wired to the simulator lets an agent connect, home, probe and run a whole program, with motion allowed because nothing physical moves. It can then read back the job's timing, faults and final positions. This is the CNC counterpart to `render`, and it lets the agent task suite (R10) cover machine flows. The approval gate (R3) treats the simulator device as `Allow`. That rests on a device-kind flag the controller reports, not on a name or a port.

### R9. Hardening, all cheap

- File roots: the automation session gets read and write roots, enforced with `cap-std`, plus clippy `disallowed-methods` for `std::fs` outside `host::fs`. This is figcraft's structural trick: new code cannot bypass it.
- Bounded inputs: request size, JSON depth, batch length (photocraft caps batches at 256), and render size.
- Every command reachable by automation is `catch_unwind`-guarded. Crates already deny `unwrap`/`expect`/`panic` in the machine contract; extend that to `app`.

### R10. Keeping it honest

AGENTS.md says no automated tests unless asked. This section needs your yes. The Crafts' "agent-ready" holds only because of the following checks, which are what stop it from rotting:

- Catalog checks: every `Command` variant has a catalog entry, an effect and a schema; every menu item and shortcut names a command; `docs/control-protocol.md`'s method table matches `control.methods` (cadcraft).
- A junk-params sweep over every command id: no panic, and a refusal rather than a silent no-op.
- An agent task suite over MCP, headless with the simulator. It verifies only through `inspect`. Example tasks: rename and suppress operations, then undo only the agent's steps; prepare a setup and dry-run it, then read the rule results; ask for Run and get `NeedsApproval`; run on the simulator and wait for completion.
- `cargo xtask layers`, already planned.

### R11. Docs for agents

Once the surfaces exist: an AGENTS.md section on driving the app (`--control`, MCP setup, the approval rule); `docs/automation.md` as the protocol reference; and command descriptions written for agents in the catalog, since that is what `commands.list` shows them.

## 5. Ownership and order

`app`, `ports`, `present` and `ui` belong to the egui session, and `rpc`, `host` and `machine-contract` to the Tauri session. This worktree should add new crates (`automation`, `mcp`, `apps/openspindle-cli`) and propose small, reviewed changes to `app`, not rework it in parallel.

| Phase | What | Touches | Owner |
| --- | --- | --- | --- |
| 0 | `Outcome`, `Origin`, `Effect` on `CommandSpec`, `revision`, schemars on `Command`, scene `serde` | app, ports, scene | agree with the egui session, then here |
| 1 | `inspect`, `commands.list/run/batch`, grouped batches, headless `Backend`, CLI | automation, cli | here |
| 2 | MCP server over the headless backend | mcp | here |
| 3 | Control channel in the app, approval dialog, attached backend | rpc, ui, apps/openspindle | here + egui session for the dialog |
| 4 | Events / `wait_for`, dry-run for edits and Run, CPU plot render | rpc, app, present | here |
| 5 | Simulator backend, agent task suite, catalog checks (if you agree) | automation, tests | here |

Phase 0 is small, but every later phase depends on it, and it changes types the egui session is editing right now (its working tree has uncommitted changes to `command.rs`, `app_core.rs` and `availability.rs`). It should go to that session as a request rather than land here first.

## 6. Decisions for you

1. **Agents and machine motion: decided (2026-10-17).** Agents may request motion and Run, and the user approves each request in the app (R3). Any client may send Stop at any time.
2. **Tests: decided (2026-10-17).** Build the R10 catalog checks and an agent task suite that runs against the simulator.
3. **Phase 0: decided (2026-10-17).** The egui session builds it in `crates/app`, `ports` and `scene`, with its own user's approval. It is change 28 in its architecture log (`rust-egui/architecture.md` §10). This differs from R1–R3 above in a few ways:
   - schemars sits behind a `schema` feature.
   - `Outcome::Applied` has no `created` field yet.
   - `Command::effect()` is an exhaustive match, not a catalog column.
   - Approvals form a queue, at most one per client. An approval expires on a state change and is dispatched as `Origin::User`.
   - Undo stays linear: an agent's step can be undone only while it is the latest step.
   - Agents are refused `Open(None)`, `SaveAs(None)`, `RequestClose` and `ConfirmQuit`.

## 7. Built on this branch so far

`crates/automation` (`openspindle-automation`, layer 3) is the first slice of R7, together with the R10 checks. It sits on Phase 0 (3239b2f) and touches no crate the other sessions own. The one exception is its rows in `xtask/src/layers.rs`: the TABLE row, `RUNTIME_USERS`, and a rule that neither the root app nor any crate below L4 may depend on a test harness.

### `Session`

`Session` runs `Core` headless for one client, on the demo services: the demo project and the simulated Z1 (`openspindle_demo::SimMachine`).
- Every command runs through `Core::execute` as `Origin::Agent { client }`. The session has no path that sends a client's command as the user's.
- `core_mut()` is the embedding program's own access, the user's side. No call reaches it.

It answers four JSON calls:
- **`commands.list {filter?}`** gives, for each command: its id, label, menu and shortcut; its effect; whether it needs the user's approval; whether it takes a payload; and, for a command without a payload, whether it can run now and why not.
- **`command.run {id, payload?}`** builds the command with `Command::from_id`, which refuses unknown fields. It runs the command under `catch_unwind` and replies with its effect, its `Outcome` (`applied`, `refused`, `started` or `needsApproval`) and the notices it raised.
- **`inspect`** returns:
  - the revision;
  - the outline, dirty, can undo and can redo;
  - the undo and redo steps, with who made each;
  - the toolpath slots, with their plan keys;
  - the page and dialog, and the hidden items;
  - the machine snapshot and devices;
  - the last run;
  - the requests waiting for approval (exact id and payload, origin);
  - how earlier requests ended (`answered`);
  - the tasks and the notices.
- **`wait {until, timeoutMs}`** waits for one of these conditions:
  - `devices.found`;
  - `machine.connected`, `machine.disconnected`, `machine.idle`, or `machine.at {x,y,z,tolerance}`;
  - `toolpaths.ready`;
  - `job.running`, `job.paused` or `job.ended`;
  - `task.done {task}`, `approval.answered {request}` or `revision.after {revision}`.

`effect_of(id)` lists a command's effect by id. `commands.list` needs that for commands that take a payload, since `Command::effect()` needs a whole command. A catalog check holds it equal to `Command::effect()` for every command.

### `tests/catalog.rs` (11 checks)

- Ids are unique dotted camelCase, and shortcuts are unique.
- `spec.command()` dispatches its own id.
- Run has no menu item or shortcut.
- Every command is in the catalog, and every catalog entry has a command. `samples()` holds a compile-time exhaustive match over the app's enums.
- Every command round-trips through `payload()` and `from_id`.
- `effect_of` matches `Command::effect()`.
- Only machine commands need approval, and Stop never does.
- Agents are refused what only the user does: `Open(None)`, `SaveAs(None)`, Save without a file, every `Unsaved` choice, `RequestClose`, `ConfirmQuit`, `Approve` and `Deny`.
- `commands.list` shows the whole catalog.
- A junk sweep sends about 3,100 mutated payloads. None panics, and every refusal is in words. File commands are only decoded.

### `tests/agent_tasks.rs` (11 tasks)

The tasks use only the JSON calls, plus a scripted user in the harness that answers requests with `ShellCmd::Approve` or `Deny` as `Origin::User`.
- Read why Home cannot run. A request the machine cannot take is refused at once and never put to the user.
- Rename a setup and undo it. The undo step names the agent.
- Suppress the pocket and see the program shrink.
- A misspelt field, an unknown command and an unknown method are refused in words.
- Machine commands wait for the user:
  - the request shows the exact values;
  - one request waits per client;
  - a denied jog moves nothing;
  - Stop goes at once.
- An approved request runs once. Approving it again is refused.
- A request expires when the machine changes, for example when the user disconnects.
- A request expires after two minutes. This test uses a hand-moved clock.
- A Run request expires when the program changes, and nothing runs.
- Connect (approved), jog X −5 and home the simulator.
- Run a program, pause it (it stays put), resume and stop it, each approved except Stop.

### Status

- The suite runs in about 1.2 s and passed 5 runs in a row. `cargo xtask ci` passes: fmt, clippy on the whole workspace, and layers.
- To run it: `cargo test -p openspindle-automation`.

### What it showed

- An outcome of `started` means only that the command was sent. Right after Pause, the job still shows as running, so waits on the machine's own state (`job.paused`) are needed. Use `revision.after` for "after this command".
- There is no Rust Z1 simulator yet: the TypeScript one (`npm run sim:z1`) is the real one. Once the Tauri session's Rust controller sits behind the ports, the same suite can run against it over TCP, through the adapters.

### `crates/mcp` (`openspindle-mcp`, L4)

An MCP server over stdio, built on `Session` behind a `Backend` trait so an attached backend can replace it later. It hand-rolls JSON-RPC, as figcraft and cadcraft do, and adds no new dependencies. It speaks both protocol versions:
- the 2026-07-28 protocol: `server/discover`, the version in each request's `_meta`, `-32022` for an unsupported version, and `resultType` on results;
- the `initialize` handshake of 2025-11-25, 2025-06-18 and 2025-03-26.

**Tools.** There are eight, split by what their commands do. Their annotations come from `Effect` through `ToolClass::of`, never from a command's name:

| Tool | Runs | readOnly | destructive | idempotent | openWorld |
| --- | --- | --- | --- | --- | --- |
| `list_commands`, `inspect`, `wait` | the automation calls | yes | no | yes | no |
| `view_command` | `Read` and `View` commands | yes | no | yes | no |
| `edit_command` | `Edit` commands (undoable, recorded as the agent's) | no | no | no | no |
| `file_command` | `File` commands (a path is required: no dialogs) | no | yes | no | no |
| `request_machine_command` | `Machine(_)` commands, put to the user for approval | no | yes | no | yes |
| `stop_machine` | Stop, never held | no | no | yes | yes |

Each command-running tool:
- takes `{id, payload?}`, with `id` an enum of exactly its catalog ids, also listed in its description;
- sends any other id to the right tool in words, for example "machine.home is not run by this tool: use request_machine_command."

**Resources.** `openspindle://state` returns what `inspect` returns, and `openspindle://commands` what `list_commands` returns.

**Instructions.** The `instructions` text carries the conventions:
- millimetres, Z up, machine and work coordinates;
- the approval flow, and that requests expire;
- `started` means sent, not done;
- never resend a machine command after a lost reply.

**The binary.** `openspindle-mcp [--client NAME]` runs a headless demo session. With no user to approve them, its machine requests wait and expire. Machine work through MCP needs the attached app, where the approval prompt is.

**Tests.** `tests/protocol.rs` has 6:
- both handshakes, and the unsupported-version error;
- notifications and junk lines;
- every command but Stop has exactly one tool, with annotations that match its `Effect`;
- an edit goes through `edit_command`, and wrong-tool ids are redirected in words;
- machine commands come back refused or needsApproval, and Stop comes back started;
- the resources.

### `crates/control` (`openspindle-control`, L3): the channel into the running app

`crates/control` holds the call handling (`calls::answer`, with waits as values the caller polls). The headless `Session` and the app's channel share it, and `Session` is now a thin loop over it.

**`ControlServer`.** The app starts it only with `openspindle --control[=PORT]`.
- It listens on 127.0.0.1 only.
- It writes `control.json` (host, port, a 256-bit token, pid) into the data folder. On Unix the file is created 0600 with `create_new` before anything is written.
- At start, a file whose port no longer answers is removed as stale. A live one makes the second start fail with the reason in the log.
- It removes the file on stop and on Drop. After a hard kill the file stays until the next start finds it stale.

**Connections.**
- Each connection speaks `openspindle_rpc`'s protocol, one length-prefixed frame at a time.
- Nothing is answered before `hello {token, client}`. The token is compared in constant time, and a wrong one is refused.
- `hello` sets the connection's `Origin::Agent { client }`. No call can change the origin: a client that names itself "user" is still an agent and is refused `shell.approve`.
- Calls go to the UI thread. `pump(&mut core)` answers them between frames with `try_recv` only, and returns when it wants to look again for `request_repaint_after`. Waits are polled there and never block a frame.
- A `revision` event reports state changes, coalesced to one event per 100 ms.
- At most 8 connections, and frames up to 16 MiB.

**`Client`.** A blocking client for tools. It reports a call that never reached the app as `notRun`, which is safe to resend, and an answer that never came as `mayHaveRun`. It sends reads (`inspect`, `commands.list`, `wait`) again once on a fresh connection, and never resends commands.

**`openspindle-mcp --attach <control.json>`** drives the running app through `Client`. Machine requests show in the window's approval prompt (the egui session's 0722e08), and the user answers them there.

**Root wiring in `apps/openspindle`.** The egui session asked me to write it and will take it through their architect:
- the `--control[=PORT]` flag;
- `ControlAt` passed to `window::App::new`;
- `control.pump` in `logic()`;
- `control.stop()` in `on_exit`.

**Layers.**
- control is L3, with `openspindle-rpc` as a named entry in `EXCEPTIONS`.
- automation is L4 and mcp is L5.
- The root depends on control, and control is a `RUNTIME_USERS` entry because it spawns on the app's runtime handle.

**Tests.** `crates/control/tests/channel.rs` has 7, over a real loopback connection. The test thread plays the window's frames and the user:
- the token file is 0600 and goes with the channel;
- a live channel is kept, and a stale file is replaced;
- a wrong token, and a call without hello, get nothing;
- a client named "user" is still an agent;
- an agent edits, then the user approves its connect request in the app, and Stop is never held;
- a 300 ms wait comes back unmet without holding a frame, and errors come back in words;
- a client with no app running is told so.

**Smoke test.** I ran the real app with `--control` and a temporary data folder, then drove it with `openspindle-mcp --attach`:
- the token file was `-rw-------`;
- `inspect` showed the origin as `{kind: agent, client: smoke}`;
- a rename applied;
- `machine.home` was refused with the reason "Connect a device first.";
- the log showed the connect and the leave.

### Through the Rust controller

`tests/z1_simulator.rs` is opt-in (`--ignored`). It starts the TS Z1 simulator on free ports and builds the session's `Services` with the egui session's `MachineAdapter` in place of the demo machine. It then runs three tasks with the scripted approver:
1. Connect (approved) and read the machine.
2. A denied jog moves nothing, an approved one arrives, and Home ends idle.
3. Set work zero at the setup's origin (Go to Clearance, then Set work position on X, Y and Z, each approved; a Set work position sent during Go to is refused at once), then Run the whole program, probe included. The app sends the simulator the bed first (the egui session's change 32). Then pause, resume and Stop (never held) end the job `stopped`. The run id is the job's id.

It passes 3 runs in a row, with the tests in parallel, in about 2.6 s.

What it found:
- **The probe needs the bed.** The demo program starts with its probe, and the simulator halted it with "ALARM: Probe fail" while it had no stock to touch. Change 32 (`MachinePort::simulate_bed`, sent by Run on a simulator) fixed that.
- **One machine command at a time.** At first, commands sent back to back failed as tasks with "the machine is busy". The egui session's change 33 refuses a new machine command at once while one is running ("Wait for … to finish.", or the machine's own availability reason), with no request, task or notice. The suite checks this during Go to. Agents wait for each command's `task.done` before the next, as the MCP instructions and `docs/automation.md` say.
- **Run does not set work zero yet.** The suite sets it through approvals until run preparation does.

### Next

- Expose the `revision` event as MCP resource subscriptions, so clients need not poll.
- Add a Settings switch for the control channel next to the flag.
