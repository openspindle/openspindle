//! `cargo run -p openspindle-adapters --example fusion_tree -- <tree.json> [<app data folder>]`: a
//! fixture's tree as the Fusion add-in sends it (`POST /v3/sends/{id}/tree`, sent as id "check")
//! read as the app reads it: each node's own bodies in the STEP Fusion sent with it
//! (`step_bodies`), or why the STEP was left out, and each node's mesh and its faces. With an app
//! data folder it keeps the fixture in that folder's Models library, as the app keeps a sent
//! fixture, for `cargo xtask kit-model` to bundle.

#![allow(clippy::print_stdout)]

use std::path::Path;

use openspindle_adapters::host::fusion::{step_bodies, tree_of};
use openspindle_adapters::host::models::HostModels;
use openspindle_formats::platform::fusion::read_fusion_tree;
use openspindle_ports::ModelsPort;

fn main() -> Result<(), String> {
    let mut arguments = std::env::args().skip(1);
    let path = arguments.next().ok_or("usage: fusion_tree <tree.json> [<app data folder>]")?;
    let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
    let tree = read_fusion_tree(&bytes, "check").map_err(|error| format!("{error:?}"))?;
    match tree.step.as_deref().map(openspindle_cad::read_step) {
        Some(Ok(step)) => match step_bodies(&tree.root, &step) {
            Ok(bodies) => {
                for (node, part) in &bodies {
                    let geometry = &part.geometry;
                    let (faces, edges, vertices) =
                        (geometry.faces.len(), geometry.edges.len(), geometry.vertices.len());
                    println!("{node}: {faces} faces, {edges} edges, {vertices} vertices");
                }
            }
            Err(reason) => println!("Its STEP is left out: {reason}"),
        },
        Some(Err(reason)) => println!("Its STEP does not read: {reason}"),
        None => println!("It came without a STEP."),
    }
    let sent = tree_of(&tree).map_err(|error| error.to_string())?;
    for (node, mesh) in &sent.meshes {
        let faces = mesh.geometry.as_ref().map(|geometry| geometry.faces.len());
        println!("{node}: a mesh of {} bytes, {faces:?} faces", mesh.glb.len());
    }
    if let Some(folder) = arguments.next() {
        let models = HostModels::new(Path::new(&folder));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let kept = runtime.block_on(models.keep_sent(sent)).map_err(|error| error.to_string())?;
        println!("Kept {} as {}.", kept.name, kept.id);
    }
    Ok(())
}
