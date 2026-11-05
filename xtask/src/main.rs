//! Project tasks: `cargo xtask <task>`.
//!
//! - `ci`      fmt check, clippy -D warnings over the workspace, layers
//! - `layers`  the crate layering check (architecture §1)
//! - `bundle`  the installable app: the Mac app and its DMG, or the Windows installer
//! - `kit-model`  a kit model's node tree from a design sent from Autodesk Fusion (`kit_model`)

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::todo)]

mod bundle;
mod kit_model;
mod layers;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

fn run(cmd: &mut Command) -> bool {
    eprintln!("$ {cmd:?}");
    cmd.status().is_ok_and(|status| status.success())
}

fn cargo() -> Command {
    let mut cmd = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(root());
    cmd
}

/// The workspace root: the folder above xtask.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().map(Path::to_path_buf).unwrap_or_default()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let task = args.first().map_or("help", String::as_str);
    let ok = match task {
        "ci" => ci(),
        "layers" => layers::check(&root()),
        "bundle" => bundle::bundle(),
        "kit-model" => kit_model::kit_model(&args[1..]),
        _ => {
            eprintln!("tasks: ci, layers, bundle, kit-model");
            task == "help"
        }
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

/// What a change must pass before it is handed over. apps/desktop is outside the workspace, so
/// `--workspace` leaves it out. No tests: the project adds and runs them only when asked.
fn ci() -> bool {
    run(cargo().args(["fmt", "--all", "--check"]))
        && run(cargo().args(["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"]))
        && layers::check(&root())
}
