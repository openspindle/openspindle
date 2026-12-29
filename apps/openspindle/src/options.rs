//! The command line: where the app keeps its data, its control channel and the project it opens.

use std::path::PathBuf;

pub const USAGE: &str = "\
Usage: openspindle [--user-data <dir>] [--control[=<port>]] [<project>]

  <project>           open this project file at start
  --user-data <dir>   keep settings and logs in <dir> (also OPENSPINDLE_USER_DATA)
  --control[=<port>]  serve the control channel for agents on 127.0.0.1 (any free port
                      unless given); its token is in control.json in the data folder
  -h, --help          show this help";

#[derive(Debug)]
pub struct Options {
    pub user_data: Option<PathBuf>,
    /// Serve the control channel on this loopback port (0: any free one). Off unless asked.
    pub control: Option<u16>,
    /// The project file to open at start.
    pub open: Option<PathBuf>,
}

/// What the command line asks for.
pub enum Parsed {
    Run(Options),
    Help,
    Invalid(String),
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Parsed {
    let mut options = Options { user_data: None, control: None, open: None };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--control" => options.control = Some(0),
            "-h" | "--help" => return Parsed::Help,
            "--user-data" => match args.next() {
                Some(dir) if !dir.is_empty() => options.user_data = Some(PathBuf::from(dir)),
                _ => return Parsed::Invalid("--user-data needs a folder".into()),
            },
            // macOS passes a process serial number to apps started from the Finder.
            _ if arg.starts_with("-psn_") => {}
            _ if arg.starts_with("--control=") => match arg["--control=".len()..].parse::<u16>() {
                Ok(port) => options.control = Some(port),
                Err(_) => return Parsed::Invalid("--control takes a port number".into()),
            },
            _ if !arg.starts_with('-') => {
                if options.open.is_some() {
                    return Parsed::Invalid("only one project opens at start".into());
                }
                options.open = Some(PathBuf::from(arg));
            }
            _ => match arg.strip_prefix("--user-data=") {
                Some(dir) if !dir.is_empty() => options.user_data = Some(PathBuf::from(dir)),
                Some(_) => return Parsed::Invalid("--user-data needs a folder".into()),
                None => return Parsed::Invalid(format!("unknown argument {arg}")),
            },
        }
    }
    Parsed::Run(options)
}
