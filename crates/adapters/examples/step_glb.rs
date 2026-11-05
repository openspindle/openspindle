//! `cargo run -p openspindle-adapters --example step_glb -- <in.step> [<out.glb>]`: a STEP file as
//! the Models library's Import reads it (`openspindle_cad`) and writes its mesh. It prints the
//! file's parts, their frames and the bounds of the whole in the file's axes (millimetres); with
//! `<out.glb>` it writes the model as the Import stores it (glTF metres, Y up).

#![allow(clippy::print_stdout)]

use std::path::Path;
use std::process::ExitCode;

use openspindle_adapters::host::models::step_model;

type Bounds = ([f64; 3], [f64; 3]);

fn bounds(points: impl Iterator<Item = [f64; 3]>) -> Option<Bounds> {
    points.fold(None, |held, point| match held {
        None => Some((point, point)),
        Some((min, max)) => Some((
            [0, 1, 2].map(|axis| min[axis].min(point[axis])),
            [0, 1, 2].map(|axis| max[axis].max(point[axis])),
        )),
    })
}

fn run(arguments: &[String]) -> Result<(), String> {
    let [input, rest @ ..] = arguments else { return Err("usage: step_glb <in.step> [<out.glb>]".into()) };
    let bytes = std::fs::read(input).map_err(|error| error.to_string())?;
    let model = openspindle_cad::read_step(&bytes)?;
    for (occurrence, frame) in model.occurrences.iter().zip(model.frames()) {
        println!(
            "{:?} parent {:?} part {:?} frame {frame:?}",
            occurrence.name, occurrence.parent, occurrence.part
        );
        let part = occurrence.part.and_then(|part| model.parts.get(part));
        let points = part.into_iter().flat_map(|part| &part.runs).flat_map(|run| {
            run.positions.as_chunks::<3>().0.iter().map(|point| frame.apply(*point)).collect::<Vec<_>>()
        });
        println!("  bounds {:?}", bounds(points));
    }
    let flat = model.flattened("Model");
    for face in &flat.geometry.faces {
        let heights =
            face.edges.iter().filter_map(|edge| flat.geometry.edges.get(*edge as usize)).flat_map(|edge| {
                edge.vertices
                    .iter()
                    .filter_map(|vertex| flat.geometry.vertices.get(*vertex as usize).map(|point| point[2]))
            });
        let (low, high) = heights.fold((f64::MAX, f64::MIN), |(low, high), z| (low.min(z), high.max(z)));
        println!("face {:?} z {low:.3}..{high:.3}", face.surface);
    }
    let points = flat.runs.iter().flat_map(|run| run.positions.as_chunks::<3>().0.iter().copied());
    println!("bounds (mm, the file's axes) {:?}", bounds(points));
    let name = Path::new(input).file_stem().and_then(|stem| stem.to_str()).unwrap_or("Model");
    if let Some(output) = rest.first() {
        let (_, glb) = step_model(name, &bytes)?;
        std::fs::write(output, glb).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match run(&arguments) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}
