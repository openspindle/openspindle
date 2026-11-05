# Automation

AI agents and scripts drive OpenSpindle in two ways: through the running app's control channel, or through a headless session of their own. Both run the app's own commands from the catalog (`crates/app/src/command/catalog.rs`) as the client, never as the user. What only the user does is refused, a machine command from a client waits for the user to approve it in the window, and Stop never waits ([architecture](architecture.md#agent-requests-and-approvals)).

## The control channel

`crates/control` serves the control channel on 127.0.0.1 while **Allow AI Agents** is on in the **AI Agents** dialog (**File › AI Agents…**, or the header's **AI Agents** button). `openspindle --control` keeps it on for that run on any free port, and `--control=<port>` on a given port, whatever the setting says. Turning **Allow AI Agents** off stops the channel, which drops every connection, and ends the agents' requests still waiting for approval. The dialog lists the connected clients.

The channel writes `control.json` into the data folder: its host, port, a token of 256 random bits and the app's process id. On macOS and Linux the file is created readable by the user alone before anything is written to it; on Windows it is protected by the access rules of the user's own data folder. It is removed when the channel stops. After a crash it stays behind, and the next start replaces it once its port no longer answers. While another OpenSpindle still serves a channel from the same data folder, a second one does not start, and the dialog and the log say why.

### Connecting

A client connects to the port and says `hello {token, client}`, naming itself in up to 64 letters, digits, spaces, dots, dashes or underscores. Every other call before `hello` is refused, and so is a wrong token. A connection says hello once.

From then on, everything the connection runs is the agent `client`'s (`Origin::Agent { client }`), whatever name it chose: undo steps carry that name, and the approval card shows it. The channel takes at most 8 connections, and each message up to 16 MiB.

Messages are the app's RPC protocol (`crates/rpc`), one frame at a time, each behind its length as a 4-byte little-endian number. `Client` in `crates/control` is the other end.

### Calls

The app answers calls between frames, at most 64 a frame, so a client never holds up the window. Stop goes first: a Stop that arrives with other calls is answered before them in that frame.

| Call | Answers |
| --- | --- |
| `commands.list {filter?}` | Every command, or those whose id or label contains `filter`: id, label, menu, shortcut, effect, whether it needs the user's approval and whether it takes a payload; for one without a payload, whether it can run now and why not, by the rules the window's controls follow |
| `command.run {id, payload?}` | Runs the command as the client. The outcome is `applied`, `refused` with the reason, `started` (it runs in the background) or `needsApproval` with a request id. The reply also lists the notices the command raised |
| `inspect` | The project (name, file, unsaved changes, the setups with their operations, assembly and tools, the selection, the undo and redo steps with who made each), the toolpaths, the page, documents and dialog, the view, the machine snapshot and the machines found, the last run, the requests waiting for approval and how earlier ones ended, the background tasks, the notices and the revision |
| `wait {until, timeoutMs?}` | Waits up to `timeoutMs` (10 s if left out, 120 s at most) for a condition, and says whether it held |

`wait` takes these conditions:

- `devices.found`, `machine.connected`, `machine.disconnected`;
- `machine.idle`: the machine idle, and the app with no machine request or background task under way;
- `machine.at {x, y, z, tolerance}`: idle at that machine position (any axis left out is not checked; the tolerance is 0.01 mm if left out);
- `toolpaths.ready`, `job.running`, `job.paused`, `job.ended`;
- `task.done {task}`, `approval.answered {request}`, `revision.after {revision}`;
- `run.checked`: Run's checks have their results, passed or not;
- `command.available {id, payload?}`: the command is available now, as `commands.list` shows; agent policy and approval still apply when it is sent.

Before asking for Run, an agent waits for `run.checked`, then `command.available {id: "machine.run"}`.

The `revision` event reports that the app's state changed, at most once every 100 ms.

A payload is the command's own JSON, and a field the command does not have is refused. Every reason in a reply is in the words the user's views show.

### What agents may not do

`refused_to_others` (`crates/app/src/policy.rs`) refuses these to every client but the user, with an `AgentReason` (`crates/reasons/src/agent.rs`), before availability:

- While the user has an interactive flow open, every machine command (`UserInFlow`). Starting a flow ends the agents' machine requests still waiting (`UserStartedFlow`). Picks for a flow, and a probing's datum while a flow is open, are the user's (`OnlyUserPicks`).
- The steps of an interactive flow (`OnlyUserFlows`): agents run a setup's program from the Job page, with approval.
- File dialogs (`NoDialogs`): opening, saving under a new name, saving a project that has no file, importing files, adding models and PCB files without a path, and importing from KiCad. Exporting the protocol trace or the log, even with a path (`NoExports`).
- Quitting (`OnlyUserQuits`), the unsaved-changes question (`OnlyUserUnsaved`), approving or denying requests (`OnlyUserAnswers`), and the system's appearance (`OnlyAppAppearance`).
- The dialogs only the user opens (`OnlyUserOpensDialog`); an agent may open Settings, the tool library, Connect and the confirmations.
- Installing in AI apps (`OnlyUserInstalls`) and these settings (`OnlyUserSettings`): diagnostics, **Allow AI Agents**, the built-in simulator and its speed, the work light settings and pcb2gcode's executable.
- The anchors: editing them, probing one, and the choices of **Save as Anchor** (`OnlyUserAnchors`).
- Autodesk Fusion: pairing (`OnlyUserPairsFusion`), importing and sends (`OnlyUserImportsFusion`), and updating from it (`OnlyUserUpdatesFusion`).
- Checking for updates, error reports, and importing or exporting tool libraries (`OnlyUserChecksUpdates`, `OnlyUserReports`, `OnlyUserToolLibraries`).
- Edits the app makes itself (`OnlyAppMachine`, `OnlyAppPcb2gcode`, `OnlyAppImport`, `OnlyAppLibrary`): what the machine reports (**Keep Height Map**, **Follow Tool Setter**), what pcb2gcode made, an import's batch and the Models library's updates.
- Confirming how the stock was set up on the machine (`OnlyUserStockSetup`), and batches nested more than 4 deep (`BatchesTooDeep`).

Everything else an agent may send: the view, project edits such as `setup.rename`, `setups.add`, `setup.occurrence`, `operation.suppress`, `savedPosition.add` and `edit.undo`, opening and saving with a path, and the machine commands, which wait for approval. Reads of the machine (**Find Machines**, **Read Anchors**, **Retrieve**, **Read Switches**, **Read Configuration**) are not machine commands and need none.

### Approvals

A machine command from a client (connecting, jogging, homing, **Set Work Offset**, **Touch Off**, the spindle, running a program and the rest) does not run. It becomes a request on the approval card next to Stop, which shows the exact command and values, who asked, and when it expires.

- The user's Approve runs the command once, as the user's own. Deny drops it.
- A request is checked when it is made: a command not available now is refused at once, with the reason, and is not put to the user.
- Each client has at most one request waiting, and 16 wait at most in all.
- A request expires after two minutes, and when the connection, the job or the machine's state changes. A request to run a program also expires when the project changes, and is refused at approval when the program is no longer the one asked for.
- Turning **Allow AI Agents** off and starting an interactive flow end the waiting requests.
- `inspect`'s `answered` keeps how the last requests ended: approved with the outcome, denied, or expired with the reason.
- Stop goes at once, for every client.

### Lost answers

`started` means a command was sent, not that it is done. Wait for the machine to show it, for example with `job.paused`, `machine.at` or `task.done`. The machine takes one command at a time, so wait for a command's `task.done` before you send the next. A machine command sent while another is still running is refused at once. Stop never waits.

`Client` has several calls in flight on one connection: a wait does not hold up a Stop or an `inspect` sent after it, and answers come as they are ready. When an answer is lost, the client cannot know whether the call ran. `Client` reports such a call as `mayHaveRun`, and a call that never left as `notRun`. When the connection closes, or an answer does not come in time (30 s, or the wait's 120 s at most plus 30 s, after which the app is told to drop the call), it sends a read (`commands.list`, `inspect`, `wait`) again once, on a fresh connection if the old one closed, and never sends a command again: read the machine's state first.

## The headless session

`openspindle_automation::Session` (`crates/automation`) runs the app's core without a window, for one client. It runs on the app's own composition (`ComposeOptions::scratch` in `apps/openspindle/src/compose.rs`), kept apart in a scratch folder of its own that goes with it: a new project on the project domain and the machine controller, with the bundled assets, the settings, the libraries and the AI agents' stand-ins all kept in that folder. It has neither Autodesk Fusion nor the built-in simulator, whose ports are the app's.

It answers the same calls as the channel (`call`, or `start` and `poll` for waits in flight), through the same code (`openspindle_control::calls`), and its commands run as `Origin::Agent { client }`. Nobody is there to approve its machine requests, so they wait and expire.

## The MCP server

`openspindle-mcp` (`crates/mcp`) is an MCP server over stdio, installed beside the app.

- **`--attach <control.json>`** drives the running app through its control channel. It starts whether or not the app is running and connects on its first call, reading the file again for every connection, as the app writes a new port and token each time it starts; while the app is not answering it tries again for about two seconds, then says OpenSpindle is not running, so a restarted app is found again without restarting the client. The **AI Agents** dialog's **Install**, which turns on **Allow AI Agents** where it is off, sets it up this way in Claude Desktop (an `openspindle` entry in `claude_desktop_config.json`, whose earlier copy is kept beside it once) and in Claude Code (`claude mcp add --scope user`, which **Copy Command** copies), as the clients `claude-desktop` and `claude-code`. An installed row offers **Reinstall**, which writes the entry again (in Claude Code after `claude mcp remove`); restart Claude Desktop afterwards.
- **Without it**, it runs a headless session.
- **`--client <name>`** names the client (`mcp` if left out).

Its tools are split by what their commands do, and each tool's annotations come from the commands' effect:

| Tool | Runs | Annotations |
| --- | --- | --- |
| `list_commands`, `inspect`, `wait` | the calls above | read-only |
| `view_command` | commands that change only the view, or read | read-only |
| `edit_command` | project edits, each one undo step | not destructive |
| `file_command` | opening and saving projects, with a path | destructive |
| `request_machine_command` | machine commands, put to the user for approval | destructive, open world |
| `stop_machine` | Stop (`machine.stop`) | not destructive, idempotent |

A command-running tool takes `{id, payload?}`, and its schema lists the ids it runs: `setup.*` and `setups.*`, `operation.*`, `savedPosition.*` and `edit.undo` in `edit_command`, `machine.setWorkOffset`, `machine.touchOff`, `machine.jog` and `machine.run` in `request_machine_command`, and so on. An id that belongs to another tool is refused, with that tool's name.

The server speaks the 2026-07-28 protocol (`server/discover`, the version in each request's `_meta`) and the earlier `initialize` handshake (2025-11-25, 2025-06-18 and 2025-03-26). Its instructions tell the model the units, the coordinates and how to wait for approvals. `openspindle://state` and `openspindle://commands` are its resources, as `inspect` and `list_commands` return them.

The server keeps reading while a call is pending: a `wait` does not hold up `stop_machine` or `inspect`, which are answered at once, and the wait's answer follows when it holds or times out. Answers can therefore come out of order, as JSON-RPC allows. `notifications/cancelled` with a pending request's id drops that call without an answer. When stdin ends, the server stops and drops what is still pending.
