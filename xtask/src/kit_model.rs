//! `cargo xtask kit-model <model> <out.rs> <models-name> [<app data folder>]`: a machine kit's
//! model from a design sent from Autodesk Fusion (Send fixture to OpenSpindle). It reads the model of
//! that name (or id) from the app's Models library, copies each node's mesh into `assets/models`
//! as `<models-name>-<node path>.glb` (removing the ones of that name it no longer writes), and
//! writes its tree as Rust to `out.rs`: a function `design` that builds its node tree (the
//! domain's `models::composition::Node`), each node as the library has it: its transform in its
//! parent, its mesh (its frame, box, collision boxes and exact geometry), its appearance, its
//! joint, its named points and its children. The parts' exact geometry (where Fusion's STEP of the
//! design held it) goes beside `out.rs` as JSON, `out.json`, by their meshes' files, which the
//! design reads once. Nodes are named and given ids by their names without what Fusion adds
//! to them. The root draws nothing of its own: its parts draw it. The app data folder is the dev
//! app's unless given.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::root;

/// The dev app's data folder (`OpenSpindle-egui-dev` in Application Support).
fn app_data() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Application Support/OpenSpindle-egui-dev"))
}

/// A name without what Autodesk Fusion adds to a component's: its number for each occurrence
/// ("Jig:1"), its copy number ("Jig (1)") and its version ("Jig v9"), in any order and together.
/// The Fusion import's rule (`model_name` in `crates/formats/src/import/fusion/naming.rs`), which
/// the xtask, depending on no crate of the workspace, follows here.
fn model_name(name: &str) -> &str {
    let mut name = trim_space(name);
    while let Some(shorter) = without_fusion_suffix(name) {
        name = shorter;
    }
    name
}

/// `name` without one of Autodesk Fusion's suffixes at its end, trimmed; None without one.
fn without_fusion_suffix(name: &str) -> Option<&str> {
    fn digits(text: &str) -> &str {
        text.trim_end_matches(|character: char| character.is_ascii_digit())
    }
    // "Jig (1)".
    if let Some(open) = name.strip_suffix(')').map(digits)
        && open.len() + 1 < name.len()
        && let Some(rest) = open.strip_suffix(" (")
    {
        return Some(trim_space(rest)).filter(|rest| !rest.is_empty());
    }
    let numbered = digits(name);
    if numbered.len() == name.len() {
        return None;
    }
    // "Jig:1", then "Jig v9".
    let rest = numbered.strip_suffix(':').or_else(|| numbered.strip_suffix(" v"))?;
    Some(trim_space(rest)).filter(|rest| !rest.is_empty())
}

/// `text` without the white space, the byte order mark among it, at its ends (NC's `trim_space`).
fn trim_space(text: &str) -> &str {
    text.trim_matches(|character: char| character.is_whitespace() || character as u32 == 0xFEFF)
}

/// A name as an id: lower case, its runs of other characters a dash.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for character in name.chars() {
        match character.is_ascii_alphanumeric() {
            true => out.push(character.to_ascii_lowercase()),
            false if !out.ends_with('-') && !out.is_empty() => out.push('-'),
            false => {}
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// `value` as an object whose fields are all among `known`: what the domain's type of it has,
/// so nothing the library holds is left out of the Rust unseen.
fn object<'a>(value: &'a Value, what: &str, known: &[&str]) -> Result<&'a Map<String, Value>, String> {
    let object = value.as_object().ok_or_else(|| format!("A {what} is not an object."))?;
    match object.keys().find(|key| !known.contains(&key.as_str())) {
        Some(key) => Err(format!("A {what} has {key}, which the task does not write.")),
        None => Ok(object),
    }
}

fn number(value: &Value) -> Result<String, String> {
    let value = value.as_f64().ok_or("A number is missing.")?;
    Ok(format!("{:?}", value + 0.0))
}

fn point_of(value: &Value) -> Result<String, String> {
    let list = value.as_array().filter(|list| list.len() == 3).ok_or("A point is not three numbers.")?;
    Ok(format!("[{}, {}, {}]", number(&list[0])?, number(&list[1])?, number(&list[2])?))
}

fn text(value: &Value) -> Result<String, String> {
    let text = value.as_str().ok_or("A text is missing.")?;
    Ok(format!("{text:?}"))
}

/// What the generated file uses of the domain, as it is written.
#[derive(Default)]
struct Uses {
    frame: bool,
    mesh: bool,
    material: bool,
    joint: bool,
    point: bool,
    feature: bool,
    alias: bool,
    geometry: bool,
}

fn bounding_box(value: &Value, uses: &mut Uses) -> Result<String, String> {
    object(value, "box", &["min", "max"])?;
    uses.mesh = true;
    Ok(format!("BoundingBox {{ min: {}, max: {} }}", point_of(&value["min"])?, point_of(&value["max"])?))
}

/// A frame as the composition's files write it (`offset`, and `axes` where it turns; none for
/// the identity) as Rust.
fn frame(value: &Value, uses: &mut Uses) -> Result<String, String> {
    if value.is_null() {
        return Ok("Frame3::IDENTITY".to_owned());
    }
    object(value, "frame", &["offset", "axes"])?;
    uses.frame = true;
    let origin = point_of(&value["offset"])?;
    if value["axes"].is_null() {
        return Ok(match origin.as_str() {
            "[0.0, 0.0, 0.0]" => "Frame3::IDENTITY".to_owned(),
            _ => format!("Frame3::at({origin})"),
        });
    }
    let axes =
        value["axes"].as_array().filter(|axes| axes.len() == 3).ok_or("A frame's axes are not three.")?;
    Ok(format!(
        "Frame3 {{ origin: {origin}, x: {}, y: {}, z: {} }}",
        point_of(&axes[0])?,
        point_of(&axes[1])?,
        point_of(&axes[2])?
    ))
}

/// The material a node is drawn in, as Rust.
fn material(value: &Value, uses: &mut Uses) -> Result<String, String> {
    let fields = object(value, "material", &["library", "model"])?;
    uses.material = true;
    match fields.iter().next() {
        Some((key, id)) if fields.len() == 1 => {
            let variant = match key.as_str() {
                "library" => "Library",
                _ => "Model",
            };
            Ok(format!("MaterialRef::{variant}({}.to_owned())", text(id)?))
        }
        _ => Err("A material names one material.".to_owned()),
    }
}

/// A node's named points as Rust, each with its direction, the feature of size it is the centre
/// of and what other software calls it, where the library says.
fn points(node: &Value, uses: &mut Uses) -> Result<String, String> {
    let mut rs = String::new();
    for item in node["points"].as_array().map(Vec::as_slice).unwrap_or_default() {
        object(item, "point", &["id", "name", "position", "direction", "feature", "aliases"])?;
        uses.point = true;
        let mut point = format!(
            "Point::new({}, {}, {})",
            text(&item["id"])?,
            text(&item["name"])?,
            point_of(&item["position"])?
        );
        if !item["direction"].is_null() {
            let _ = write!(point, ".with_axis({})", point_of(&item["direction"])?);
        }
        if let Some(feature) = item["feature"].as_str() {
            uses.feature = true;
            let variant = match feature {
                "internal" => "Internal",
                "external" => "External",
                _ => return Err(format!("A point is the centre of an {feature} feature, which none is.")),
            };
            let _ = write!(point, ".with_feature(FeatureOfSize::{variant})");
        }
        let mut aliases = Vec::new();
        for alias in item["aliases"].as_array().map(Vec::as_slice).unwrap_or_default() {
            object(alias, "point's alias", &["importer", "name", "offset"])?;
            uses.alias = true;
            let offset = match alias["offset"].is_null() {
                true => "[0.0, 0.0, 0.0]".to_owned(),
                false => point_of(&alias["offset"])?,
            };
            aliases.push(format!(
                "Alias {{ importer: {}.to_owned(), name: {}.to_owned(), offset: {offset} }}",
                text(&alias["importer"])?,
                text(&alias["name"])?
            ));
        }
        match aliases.is_empty() {
            true => {
                let _ = write!(rs, "{point}, ");
            }
            false => {
                let _ = write!(rs, "Point {{ aliases: vec![{}], ..{point} }}, ", aliases.join(", "));
            }
        }
    }
    Ok(rs)
}

/// The joint a node moves by in its parent, as Rust; None for a rigid one.
fn joint(value: &Value, uses: &mut Uses) -> Result<Option<String>, String> {
    if value.is_null() {
        return Ok(None);
    }
    object(value, "joint", &["kind", "axis", "min", "max"])?;
    let kind = match value["kind"].as_str() {
        Some("rigid") => return Ok(None),
        Some("slider") => "Slider",
        Some("revolute") => "Revolute",
        _ => {
            return Err(format!("A part moves by a {} joint, which a model's part does not.", value["kind"]));
        }
    };
    uses.joint = true;
    Ok(Some(format!(
        "JointMotion::{kind} {{ axis: {}, min: {}, max: {} }}",
        point_of(&value["axis"])?,
        number(&value["min"])?,
        number(&value["max"])?
    )))
}

/// What writes the tree: where the meshes go.
struct Writer<'a> {
    data: &'a Path,
    models_name: &'a str,
    meshes: Vec<String>,
    /// The parts' exact geometry, by their meshes' files.
    geometry: Map<String, Value>,
    uses: Uses,
}

impl Writer<'_> {
    /// The mesh `file` of the library's mesh `mesh` draws, copied into the bundled models, as
    /// Rust.
    fn source(&mut self, value: &Value, file: String) -> Result<String, String> {
        let fields = object(value, "mesh's source", &["kind", "id", "path", "size"])?;
        match (value["kind"].as_str(), fields.len()) {
            (Some("library"), 2) => {
                let id = value["id"].as_str().ok_or("A library mesh has no id.")?;
                let source = self.data.join("models").join(id).join("mesh.glb");
                fs::copy(&source, root().join("assets/models").join(&file))
                    .map_err(|error| format!("{}: {error}", source.display()))?;
                let path = format!("models/{file}");
                self.meshes.push(file);
                Ok(format!("ModelRef::Bundled {{ path: {path:?}.to_owned() }}"))
            }
            (Some("bundled"), 2) => {
                Ok(format!("ModelRef::Bundled {{ path: {}.to_owned() }}", text(&value["path"])?))
            }
            (Some("box"), 2) => Ok(format!("ModelRef::Box {{ size: {} }}", point_of(&value["size"])?)),
            _ => Err(format!("A part's mesh is {value}, which a kit model does not bundle.")),
        }
    }

    /// A node's mesh, its file `file` where it is the library's, as Rust.
    fn mesh(&mut self, value: &Value, file: String) -> Result<String, String> {
        object(value, "mesh", &["source", "frame", "boundingBox", "collisionBoxes", "geometry"])?;
        let geometry = match value["geometry"].is_null() {
            true => "None".to_owned(),
            false => {
                self.uses.geometry = true;
                self.geometry.insert(file.clone(), value["geometry"].clone());
                format!("geometry({file:?})")
            }
        };
        let source = self.source(&value["source"], file)?;
        self.uses.frame = true;
        let mut collision_boxes = Vec::new();
        for item in value["collisionBoxes"].as_array().map(Vec::as_slice).unwrap_or_default() {
            collision_boxes.push(bounding_box(item, &mut self.uses)?);
        }
        Ok(format!(
            "MeshSource {{ source: {source}, frame: {}, bounding_box: {}, collision_boxes: vec![{}], geometry: {geometry} }}",
            frame(&value["frame"], &mut self.uses)?,
            bounding_box(&value["boundingBox"], &mut self.uses)?,
            collision_boxes.join(", ")
        ))
    }

    /// A node's fields but its id and name as Rust, `path` the ids from the root down to it.
    fn fields(&mut self, node: &Value, path: &[String]) -> Result<String, String> {
        object(
            node,
            "part",
            &["id", "name", "mesh", "appearance", "transform", "joint", "points", "children"],
        )?;
        let mut fields = String::new();
        if !node["mesh"].is_null() {
            let file = format!("{}-{}.glb", self.models_name, path.join("-"));
            if self.meshes.contains(&file) {
                return Err(format!("Two parts draw {file}."));
            }
            let mesh = self.mesh(&node["mesh"], file)?;
            let _ = write!(fields, "mesh: Some({mesh}), ");
        }
        if !node["appearance"].is_null() {
            let _ = write!(fields, "appearance: Some({}), ", material(&node["appearance"], &mut self.uses)?);
        }
        let transform = frame(&node["transform"], &mut self.uses)?;
        if transform != "Frame3::IDENTITY" {
            let _ = write!(fields, "transform: {transform}, ");
        }
        if let Some(joint) = joint(&node["joint"], &mut self.uses)? {
            let _ = write!(fields, "joint: {joint}, ");
        }
        let points = points(node, &mut self.uses)?;
        if !points.is_empty() {
            let _ = write!(fields, "points: vec![{points}], ");
        }
        let children = self.children(node, path)?;
        if !children.is_empty() {
            let _ = write!(fields, "children: vec![{children}], ");
        }
        Ok(fields)
    }

    /// The parts of the node down `path` as Rust, each its id its name's.
    fn children(&mut self, node: &Value, path: &[String]) -> Result<String, String> {
        let mut rs = String::new();
        let mut ids: Vec<String> = Vec::new();
        for child in node["children"].as_array().map(Vec::as_slice).unwrap_or_default() {
            let name = model_name(child["name"].as_str().ok_or("A part has no name.")?);
            let id = slug(name);
            if ids.contains(&id) {
                return Err(format!("Two parts of one part are named {name}."));
            }
            ids.push(id.clone());
            let below = [path, std::slice::from_ref(&id)].concat();
            let fields = self.fields(child, &below)?;
            let _ = write!(rs, "Node {{ {fields}..Node::empty({id:?}, {name:?}) }}, ");
        }
        Ok(rs)
    }
}

/// The Models library's models as kept in the app's data folder (`models/records`).
fn library(data: &Path) -> Result<Vec<Value>, String> {
    let folder = data.join("models/records");
    let entries = fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut models = Vec::new();
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let record: Value =
            serde_json::from_str(&fs::read_to_string(&path).map_err(|error| error.to_string())?)
                .map_err(|error| format!("{}: {error}", path.display()))?;
        models.push(record["model"].clone());
    }
    Ok(models)
}

/// Removes the bundled meshes named for `models_name` that `kept` does not hold: an earlier run's.
fn remove_stale(models_name: &str, kept: &[String]) -> Result<(), String> {
    let folder = root().join("assets/models");
    let entries = fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let prefix = format!("{models_name}-");
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        let Some(file) = path.file_name().and_then(|name| name.to_str()) else { continue };
        if file.starts_with(&prefix) && file.ends_with(".glb") && !kept.iter().any(|kept| kept == file) {
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            eprintln!("Removed {file}.");
        }
    }
    Ok(())
}

fn generate(args: &[String]) -> Result<(), String> {
    let [wanted, out, models_name, rest @ ..] = args else {
        return Err(
            "Usage: cargo xtask kit-model <model> <out.rs> <models-name> [<app data folder>]".to_owned()
        );
    };
    let data = match rest.first() {
        Some(folder) => PathBuf::from(folder),
        None => app_data().ok_or("No HOME to find the app's data in.")?,
    };
    let model = library(&data)?
        .into_iter()
        .find(|model| model["id"] == *wanted.as_str() || model["name"] == *wanted.as_str())
        .ok_or_else(|| format!("The Models library has no model {wanted}."))?;
    let design = &model["root"];
    if !design["mesh"].is_null() {
        return Err("The design's root draws a mesh of its own.".to_owned());
    }
    if !design["transform"].is_null() || !design["joint"].is_null() {
        return Err("The design's root is placed or moves in a parent, which a root has none of.".to_owned());
    }
    let mut writer =
        Writer { data: &data, models_name, meshes: Vec::new(), geometry: Map::new(), uses: Uses::default() };
    let fields = writer.fields(design, &[])?;
    if design["children"].as_array().is_none_or(Vec::is_empty) {
        return Err("The design has no parts.".to_owned());
    }
    remove_stale(models_name, &writer.meshes)?;
    let name = model_name(design["name"].as_str().unwrap_or_default());
    let uses = &writer.uses;
    let mut composition = vec!["Node"];
    for (used, item) in
        [(uses.alias, "Alias"), (uses.joint, "JointMotion"), (uses.mesh, "MeshSource"), (uses.point, "Point")]
    {
        if used {
            composition.push(item);
        }
    }
    composition.sort_unstable();
    let mut rs = String::new();
    let _ = writeln!(
        rs,
        "//! Made by `cargo xtask kit-model` from the Models library's \"{name}\", as Send fixture to\n//! OpenSpindle sent it from Autodesk Fusion: do not edit. Send the design again and run the task.\n"
    );
    let json = Path::new(out).with_extension("json");
    let json_name =
        json.file_name().and_then(|name| name.to_str()).ok_or("The output has no file name.")?.to_owned();
    if uses.geometry {
        let _ = writeln!(rs, "use std::collections::HashMap;\nuse std::sync::{{Arc, LazyLock}};\n");
    }
    if uses.frame {
        let _ = writeln!(rs, "use crate::geometry::rotation::Frame3;");
    }
    if uses.material {
        let _ = writeln!(rs, "use crate::materials::material::MaterialRef;");
    }
    let _ = writeln!(rs, "use crate::models::composition::{{{}}};", composition.join(", "));
    match (uses.feature, uses.geometry) {
        (true, true) => {
            let _ = writeln!(rs, "use crate::models::geometry::{{FeatureOfSize, Geometry}};");
        }
        (true, false) => {
            let _ = writeln!(rs, "use crate::models::geometry::FeatureOfSize;");
        }
        (false, true) => {
            let _ = writeln!(rs, "use crate::models::geometry::Geometry;");
        }
        (false, false) => {}
    }
    if uses.mesh {
        let _ = writeln!(rs, "use crate::models::model::{{BoundingBox, ModelRef}};");
    }
    if uses.geometry {
        let _ = writeln!(
            rs,
            "\n/// The parts' exact geometry, by their meshes' files, as Fusion's STEP of the design held it.\nstatic GEOMETRY: LazyLock<HashMap<String, Arc<Geometry>>> =\n    LazyLock::new(|| serde_json::from_str(include_str!({json_name:?})).unwrap_or_default());\n\n/// The exact geometry of the part `file` draws.\nfn geometry(file: &str) -> Option<Arc<Geometry>> {{\n    GEOMETRY.get(file).cloned()\n}}"
        );
    }
    let _ = writeln!(rs, "\n/// The design's node tree, in the frame it was authored in.");
    let _ = writeln!(rs, "pub(crate) fn design() -> Node {{");
    let _ = writeln!(rs, "    Node {{ {fields}..Node::empty({models_name:?}, {name:?}) }}");
    let _ = writeln!(rs, "}}");
    fs::write(root().join(out), rs).map_err(|error| error.to_string())?;
    let json_path = root().join(&json);
    match uses.geometry {
        true => {
            let text = serde_json::to_string(&Value::Object(writer.geometry.clone()))
                .map_err(|error| error.to_string())?;
            fs::write(&json_path, text).map_err(|error| error.to_string())?;
        }
        false if json_path.exists() => fs::remove_file(&json_path).map_err(|error| error.to_string())?,
        false => {}
    }
    // As `cargo fmt` lays it out, so the check that the workspace is formatted holds.
    if !crate::run(crate::cargo().args(["fmt", "--", out])) {
        return Err(format!("{out} could not be formatted."));
    }
    eprintln!("Wrote {out} and {} meshes from {name}.", writer.meshes.len());
    Ok(())
}

pub fn kit_model(args: &[String]) -> bool {
    match generate(args) {
        Ok(()) => true,
        Err(message) => {
            eprintln!("{message}");
            false
        }
    }
}
