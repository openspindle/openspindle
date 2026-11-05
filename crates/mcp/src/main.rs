//! `openspindle-mcp [--client NAME] [--attach CONTROL_FILE]`: an MCP server over stdio.
//!
//! With `--attach`, it drives the running app through its control channel (the app started with
//! `--control`; CONTROL_FILE is the `control.json` in its data folder). Machine requests then wait
//! for the user's approval in the window.
//!
//! Without it, it runs a headless session on the app's composition, kept in a scratch folder of
//! its own. There is no user there to approve machine requests, so they wait and expire; the
//! project, its toolpaths and Stop work as in the app.
//!
//! It reads stdin on a thread of its own, so a pending wait never holds the next line: Stop and
//! `inspect` are answered at once, and the wait's answer follows when it comes.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use openspindle_automation::Session;
use openspindle_control::Client;
use openspindle_mcp::{Backend, Server};

const USAGE: &str = "usage: openspindle-mcp [--client NAME] [--attach CONTROL_FILE]";
/// How often pending calls are looked at while no line comes.
const POLL_EVERY: Duration = Duration::from_millis(20);

fn main() -> ExitCode {
    let mut client = "mcp".to_owned();
    let mut attach: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match (arg.as_str(), args.next()) {
            ("--client", Some(name)) => client = name,
            ("--attach", Some(file)) => attach = Some(PathBuf::from(file)),
            _ => {
                eprintln!("{USAGE}");
                return ExitCode::FAILURE;
            }
        }
    }
    match attach {
        // Connected on its first call, so it starts before the app does and follows the app
        // when it restarts.
        Some(file) => serve(Server::new(Client::new(&file, &client))),
        None => match Session::new(&client) {
            Ok(session) => serve(Server::new(session)),
            Err(error) => {
                eprintln!("openspindle-mcp: the session did not start: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

/// Answers stdin's lines on stdout until stdin ends; what is still pending then is dropped.
/// Only this thread writes stdout.
fn serve(mut server: Server<impl Backend>) -> ExitCode {
    let (lines_tx, lines) = mpsc::channel::<Option<String>>();
    let reader = std::thread::Builder::new().name("stdin".into()).spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if lines_tx.send(Some(line)).is_err() {
                return;
            }
        }
        // The end of input.
        let _ = lines_tx.send(None);
    });
    if let Err(error) = reader {
        eprintln!("openspindle-mcp: stdin could not be read: {error}");
        return ExitCode::FAILURE;
    }
    let mut stdout = std::io::stdout().lock();
    loop {
        let next = if server.has_pending() {
            lines.recv_timeout(POLL_EVERY)
        } else {
            lines.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        let mut replies = Vec::new();
        match next {
            Ok(Some(line)) => replies.extend(server.accept_line(&line)),
            Ok(None) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        replies.extend(server.poll(Duration::ZERO));
        for reply in replies {
            if writeln!(stdout, "{reply}").and_then(|()| stdout.flush()).is_err() {
                return ExitCode::SUCCESS;
            }
        }
    }
    ExitCode::SUCCESS
}
