//! The Connect dialog's view models.

use openspindle_app::{Command, MachineCmd};

use super::{ActionVm, EmptyVm, LoadingVm, Submit, SubmitVm};
use crate::ImageVm;

/// The Connect dialog.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectVm {
    /// "Connect Machine".
    pub title: &'static str,
    /// "Machines".
    pub network_title: &'static str,
    /// "Find Machines", pending while a search is under way.
    pub search: ActionVm,
    /// The search, in place of the list while it is empty.
    pub searching: Option<LoadingVm>,
    /// "No devices found" when the list is empty after a search.
    pub empty: Option<EmptyVm>,
    /// The devices found, by name and address; the connected one with Disconnect.
    pub devices: Vec<DeviceRowVm>,
    /// "IP Address", with its placeholder, and "Port".
    pub host_label: &'static str,
    pub host_placeholder: &'static str,
    pub port_label: &'static str,
    /// The port a Connect with none typed uses, the default machine definition's, shown as the placeholder.
    pub port_placeholder: String,
    /// The form's "Connect" ("Connecting…" while connecting to an address no row lists): the
    /// address and port typed, once an address is.
    pub connect: SubmitVm<ConnectSubmit>,
    /// Why the last connect or search failed.
    pub error: Option<String>,
    pub close: ActionVm,
}

impl ConnectVm {
    /// What is wrong with each of the address and port typed, shown under its field once Connect
    /// found them wrong.
    pub fn problems(&self, typed: &HostPort) -> ConnectProblems {
        ConnectProblems {
            host: host_problem(&typed.host),
            port: port_of(&typed.port, self.connect.target().default_port).err(),
        }
    }
}

/// The IP address form's fields as typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HostPort {
    pub host: String,
    pub port: String,
}

/// Connect on the IP address form: the device at the address and port typed, once both are
/// right; refused until an address is typed.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectSubmit {
    /// The port used when none is typed: the default machine definition's.
    pub default_port: Option<u16>,
}

impl Submit for ConnectSubmit {
    type Input = HostPort;

    fn refusal(&self, typed: &HostPort) -> Option<String> {
        typed.host.trim().is_empty().then(|| "Enter an IP address.".to_owned())
    }

    fn command(&self, typed: &HostPort) -> Option<Command> {
        let port =
            port_of(&typed.port, self.default_port).ok().filter(|_| host_problem(&typed.host).is_none())?;
        Some(Command::Machine(MachineCmd::Connect(openspindle_ports::ConnectRequest {
            host: typed.host.trim().to_owned(),
            port,
            name: None,
            confirmed: None,
        })))
    }
}

/// What is wrong with the IP address form's fields, each shown under its field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConnectProblems {
    pub host: Option<&'static str>,
    pub port: Option<&'static str>,
}

/// A device in the dialog: its machine's picture, name, where it is, and what to do with it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceRowVm {
    /// Which device it is: "host:port".
    pub id: String,
    pub name: String,
    /// "host:port".
    pub description: String,
    /// The picture of the model it reports once connected; None draws the Cpu icon in its place.
    pub picture: Option<ImageVm>,
    /// "Connect" ("Connecting…", or refused while it is in use), or "Disconnect".
    pub action: ActionVm,
}

/// Why `host` is not an address the form connects to ("Enter a local IPv4 address."): a
/// private, loopback or link-local IPv4 address in dotted-decimal form without leading zeros, as
/// the machine contract checks it.
pub fn host_problem(host: &str) -> Option<&'static str> {
    let parts: Vec<&str> = host.trim().split('.').collect();
    let well_formed = parts.len() == 4
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= 3
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (*part == "0" || !part.starts_with('0'))
                && part.parse::<u16>().is_ok_and(|number| number <= 255)
        });
    let number = |index: usize| parts.get(index).and_then(|part| part.parse::<u16>().ok()).unwrap_or(0);
    let (a, b) = (number(0), number(1));
    let local = a == 10
        || a == 127
        || (a == 192 && b == 168)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 169 && b == 254);
    (!(well_formed && local)).then_some("Enter a local IPv4 address.")
}

/// The port `text` names, `default` when none is typed, or why it names none ("Enter a port from 1 to 65535.").
pub fn parse_port(text: &str) -> Result<u16, &'static str> {
    let text = text.trim();
    let digits = (1..=5).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit());
    match text.parse::<u16>() {
        Ok(port) if digits && port >= 1 => Ok(port),
        _ => Err("Enter a port from 1 to 65535."),
    }
}

/// The port typed, else the default; or why there is none.
fn port_of(text: &str, default: Option<u16>) -> Result<u16, &'static str> {
    match (text.trim().is_empty(), default) {
        (true, Some(port)) => Ok(port),
        _ => parse_port(text),
    }
}
