//! The tools: three that read, four that run commands by what they do, and Stop.

use openspindle_app::{Effect, catalog, spec};
use serde_json::{Value, json};

/// What a command-running tool runs, by the commands' effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolClass {
    View,
    Edit,
    File,
    Machine,
    Stop,
}

impl ToolClass {
    /// The class of the commands with effect `effect`.
    pub fn of(effect: Effect) -> Self {
        match effect {
            Effect::Read | Effect::View => Self::View,
            Effect::Edit => Self::Edit,
            Effect::File => Self::File,
            Effect::Machine(_) => Self::Machine,
            Effect::Stop => Self::Stop,
        }
    }

    /// The MCP annotations of a tool that runs commands of this class.
    fn annotations(self) -> Value {
        let (read_only, destructive, idempotent, open_world) = match self {
            Self::View => (true, false, true, false),
            // Undoable, and recorded as the agent's.
            Self::Edit => (false, false, false, false),
            // Writes or replaces files.
            Self::File => (false, true, false, false),
            // Moves a physical machine, once the user approves.
            Self::Machine => (false, true, false, true),
            // Halts whatever runs: the safe direction, and the same however often it is sent.
            Self::Stop => (false, false, true, true),
        };
        json!({
            "readOnlyHint": read_only,
            "destructiveHint": destructive,
            "idempotentHint": idempotent,
            "openWorldHint": open_world,
        })
    }

    /// The catalog ids it runs.
    fn ids(self) -> Vec<&'static str> {
        catalog().iter().filter(|spec| Self::of(spec.effect) == self).map(|spec| spec.id).collect()
    }
}

/// What a tool does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    ListCommands,
    Inspect,
    Wait,
    Run(ToolClass),
    Stop,
}

pub struct Tool {
    pub name: &'static str,
    title: &'static str,
    description: &'static str,
    kind: Kind,
}

/// Every tool.
pub const TOOLS: &[Tool] = &[
    Tool {
        name: "list_commands",
        title: "List commands",
        description: "Every command with its id, label, effect, whether it needs the user's approval, \
                      whether it takes a payload, and whether it can run now and why not. `filter` \
                      matches ids and labels.",
        kind: Kind::ListCommands,
    },
    Tool {
        name: "inspect",
        title: "Inspect",
        description: "The app's state: the project (setups, operations, models, selection, undo and \
                      redo with who made each step), the toolpaths, the machine snapshot (state, \
                      positions, availability with reasons, job), requests waiting for approval and \
                      how earlier ones ended, background tasks, notices and the revision.",
        kind: Kind::Inspect,
    },
    Tool {
        name: "wait",
        title: "Wait",
        description: "Waits until a condition holds or timeoutMs (10 s by default, 120 s at most) \
                      passes, and says whether it held. `until` is one of devices.found, \
                      machine.connected, machine.disconnected, machine.idle, machine.at {x,y,z,tolerance}, \
                      toolpaths.ready, job.running, job.paused, job.ended, task.done {task}, \
                      approval.answered {request}, revision.after {revision}, run.checked (Run's \
                      checks have their results), command.available {id, payload?} (the command is \
                      available now, as list_commands shows; agent policy and approval still apply). Before asking for Run, wait for run.checked, then \
                      command.available {id: \"machine.run\"}.",
        kind: Kind::Wait,
    },
    Tool {
        name: "view_command",
        title: "Run a view command",
        description: "Runs a command that changes only what the app shows (page, camera, preview \
                      playback) or reads (finding machines).",
        kind: Kind::Run(ToolClass::View),
    },
    Tool {
        name: "edit_command",
        title: "Edit the project",
        description: "Runs a command that changes the project. Each is one undo step, recorded as yours.",
        kind: Kind::Run(ToolClass::Edit),
    },
    Tool {
        name: "file_command",
        title: "Open or save a project",
        description: "Runs a command that opens, saves or replaces the project. Give a path: no file \
                      dialog opens for you.",
        kind: Kind::Run(ToolClass::File),
    },
    Tool {
        name: "request_machine_command",
        title: "Ask to run a machine command",
        description: "Puts a machine command (connect, jog, home, spindle, run a program…) to the user \
                      in the app. It returns needsApproval with a request id, or refused with the \
                      reason; it runs only if the user approves it, once.",
        kind: Kind::Run(ToolClass::Machine),
    },
    Tool {
        name: "stop_machine",
        title: "Stop the machine",
        description: "Stops whatever the machine does, at once. Never needs approval.",
        kind: Kind::Stop,
    },
];

pub(crate) fn find(name: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|tool| tool.name == name)
}

/// The tools as `tools/list` gives them.
pub fn tool_definitions() -> Vec<Value> {
    TOOLS.iter().map(definition).collect()
}

fn definition(tool: &Tool) -> Value {
    let read = || json!({ "readOnlyHint": true, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false });
    let (schema, annotations, description) = match tool.kind {
        Kind::ListCommands => (
            object(json!({ "filter": { "type": "string", "description": "Part of an id or label." } }), &[]),
            read(),
            tool.description.to_owned(),
        ),
        Kind::Inspect => (object(json!({}), &[]), read(), tool.description.to_owned()),
        Kind::Wait => (
            json!({
                "type": "object",
                "properties": {
                    "until": { "type": "string" },
                    "timeoutMs": { "type": "integer", "minimum": 0 },
                    "x": { "type": "number" }, "y": { "type": "number" }, "z": { "type": "number" },
                    "tolerance": { "type": "number" },
                    "task": { "type": "integer" }, "request": { "type": "integer" }, "revision": { "type": "integer" },
                    "id": { "type": "string" }, "payload": {},
                },
                "required": ["until"],
                "additionalProperties": false,
            }),
            read(),
            tool.description.to_owned(),
        ),
        Kind::Run(class) => (
            object(
                json!({
                    "id": { "type": "string", "enum": class.ids() },
                    "payload": { "description": "The command's values, as list_commands' takesPayload says; \
                                                  omit for a command without any." },
                }),
                &["id"],
            ),
            class.annotations(),
            format!("{} Its commands: {}.", tool.description, class.ids().join(", ")),
        ),
        Kind::Stop => (object(json!({}), &[]), ToolClass::Stop.annotations(), tool.description.to_owned()),
    };
    let mut annotations = annotations;
    if let Value::Object(map) = &mut annotations {
        map.insert("title".into(), json!(tool.title));
    }
    json!({
        "name": tool.name,
        "title": tool.title,
        "description": description,
        "inputSchema": schema,
        "annotations": annotations,
    })
}

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required, "additionalProperties": false })
}

/// The automation call `tool` makes with `arguments`, or why it makes none, for the model.
pub(crate) fn request(tool: &Tool, arguments: Value) -> Result<(&'static str, Value), String> {
    Ok(match tool.kind {
        Kind::ListCommands => ("commands.list", arguments),
        Kind::Inspect => ("inspect", json!({})),
        Kind::Wait => ("wait", arguments),
        Kind::Stop => ("command.run", json!({ "id": "machine.stop" })),
        Kind::Run(class) => ("command.run", command(class, &arguments)?),
    })
}

/// The `command.run` params for a command-running tool of `class`, once the id is one it runs.
fn command(class: ToolClass, arguments: &Value) -> Result<Value, String> {
    let Some(id) = arguments.get("id").and_then(Value::as_str) else {
        return Err("Give the command's id; list_commands lists them.".into());
    };
    let Some(spec) = spec(id) else {
        return Err(format!("There is no command {id:?}; list_commands lists them."));
    };
    let owner = ToolClass::of(spec.effect);
    if owner != class {
        let name = TOOLS.iter().find(|t| t.kind == Kind::Run(owner)).map_or("stop_machine", |t| t.name);
        return Err(format!("{id} is not run by this tool: use {name}."));
    }
    let mut params = json!({ "id": id });
    if let (Some(payload), Value::Object(map)) = (arguments.get("payload"), &mut params) {
        map.insert("payload".into(), payload.clone());
    }
    Ok(params)
}
