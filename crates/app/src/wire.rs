//! Commands by catalog id and payload: how a client names a command. The payload is the value the
//! serialised `Command` holds for that id, where the id's row routes it, so the serialised
//! `Command` stays the wire format.

use serde_json::{Map, Value};

use crate::command::{Command, Route, spec};

/// Why `Command::from_id` made no command.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    #[error("there is no command “{0}”")]
    Unknown(String),
    #[error("{id}: {message}")]
    Payload { id: String, message: String },
}

fn tagged(tag: &str, value: Value) -> Value {
    let mut object = Map::new();
    object.insert("type".to_owned(), Value::String(tag.to_owned()));
    object.insert("value".to_owned(), value);
    Value::Object(object)
}

fn is_empty(payload: &Value) -> bool {
    match payload {
        Value::Null => true,
        Value::Object(object) => object.is_empty(),
        _ => false,
    }
}

impl Command {
    /// The command a catalog id names, with its payload: the value the serialised command holds
    /// for that id (none, `null` or `{}` for commands without one). Unknown fields are refused.
    pub fn from_id(id: &str, payload: Value) -> Result<Command, CommandError> {
        let error = |message: String| CommandError::Payload { id: id.to_owned(), message };
        let route = spec(id).ok_or_else(|| CommandError::Unknown(id.to_owned()))?.route;
        let wire = match route {
            Route::Unit(command) => {
                return if is_empty(&payload) {
                    Ok(command())
                } else {
                    Err(error("takes no payload".into()))
                };
            }
            Route::Tagged { family, tag, .. } => tagged(family, tagged(tag, payload)),
            Route::Top(tag) => tagged(tag, payload),
            Route::Machine(tag) => {
                let mut fields = match payload {
                    Value::Null => Map::new(),
                    Value::Object(fields) => fields,
                    _ => return Err(error("the payload is an object of the command's fields".into())),
                };
                if fields.contains_key("type") {
                    return Err(error("unknown field `type`".into()));
                }
                fields.insert("type".to_owned(), Value::String(tag.to_owned()));
                tagged("machine", tagged("command", Value::Object(fields)))
            }
        };
        serde_json::from_value(wire).map_err(|e| error(e.to_string()))
    }

    /// The payload `from_id(self.id(), …)` takes to make this command again.
    pub fn payload(&self) -> Result<Value, CommandError> {
        let id = self.id();
        let error = |message: String| CommandError::Payload { id: id.to_owned(), message };
        let wire = serde_json::to_value(self).map_err(|e| error(e.to_string()))?;
        let content = |value: &Value| value.get("value").cloned().unwrap_or(Value::Null);
        match self.spec().route {
            Route::Unit(_) => Ok(Value::Null),
            Route::Tagged { .. } => Ok(content(&content(&wire))),
            Route::Top(_) => Ok(content(&wire)),
            Route::Machine(_) => match content(&content(&wire)) {
                Value::Object(mut fields) => {
                    fields.remove("type");
                    Ok(Value::Object(fields))
                }
                other => Ok(other),
            },
        }
    }
}
