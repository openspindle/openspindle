//! The packaged tool catalogs and the tools a new library starts with (without fetching and caching): `catalogs.json` lists the catalogs
//! and the starter tools, and each catalog's files are tool libraries, read in order. The host
//! reads the files (`read`, by name in the catalog directory, assets/tool-libraries) and keeps
//! what this returns.

use openspindle_domain::tools::tool::{Tool, ToolSource};
use serde::Deserialize;

use super::library_file::import_tool_library;
use crate::json::to_json;

/// The catalog list.
pub const CATALOG_INDEX: &str = "catalogs.json";

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedToolCatalog {
    pub id: String,
    pub name: String,
    pub tools: Vec<Tool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    /// Autodesk Fusion JSON or native libraries in the catalog directory, read in order.
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StarterTool {
    pub catalog: String,
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CatalogIndex {
    pub catalogs: Vec<CatalogEntry>,
    pub starter: Vec<StarterTool>,
}

/// A catalog file's name: letters, digits, `_`, `.` and `-`, ending in .json.
fn is_catalog_file(file: &str) -> bool {
    file.strip_suffix(".json").is_some_and(|stem| {
        !stem.is_empty()
            && stem.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
    })
}

impl CatalogIndex {
    pub fn validate(&self) -> Result<(), String> {
        for catalog in &self.catalogs {
            if catalog.id.is_empty() || catalog.name.is_empty() {
                return Err("The tool catalog list is unreadable.".into());
            }
            if catalog.files.is_empty() || !catalog.files.iter().all(|file| is_catalog_file(file)) {
                return Err("The tool catalog list is unreadable.".into());
            }
        }
        Ok(())
    }
}

/// The catalog list, read from `catalogs.json`'s text.
pub fn read_index(text: &str) -> Result<CatalogIndex, String> {
    let index: CatalogIndex =
        serde_json::from_str(text).map_err(|_| "The tool catalog list is unreadable.".to_owned())?;
    index.validate()?;
    Ok(index)
}

/// A catalog's tools: its files' libraries, read in order, each after the ones before it.
pub fn read_catalog(
    entry: &CatalogEntry,
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<LoadedToolCatalog, String> {
    let mut tools: Vec<Tool> = vec![];
    for file in &entry.files {
        let bytes = read(file)?;
        let imported = import_tool_library(&bytes, &format!("catalog:{}/{file}", entry.id), &tools).map_err(
            |error| if error.is_empty() { format!("Could not load {} tools.", entry.name) } else { error },
        )?;
        tools.extend(imported.tools);
    }
    Ok(LoadedToolCatalog { id: entry.id.clone(), name: entry.name.clone(), tools })
}

/// The tools a new library starts with, read from the catalogs that hold them.
pub fn load_starter_tools(read: &dyn Fn(&str) -> Result<Vec<u8>, String>) -> Result<Vec<Tool>, String> {
    let text = read(CATALOG_INDEX).map_err(|_| "The tool catalog list is unreadable.".to_owned())?;
    let index = read_index(&String::from_utf8_lossy(&text))?;
    let mut loaded: Vec<LoadedToolCatalog> = vec![];
    let mut tools = vec![];
    for starter in &index.starter {
        let Some(entry) = index.catalogs.iter().find(|catalog| catalog.id == starter.catalog) else {
            return Err(format!("Starter tool {} names no catalog.", starter.tool));
        };
        if !loaded.iter().any(|catalog| catalog.id == entry.id) {
            loaded.push(read_catalog(entry, read)?);
        }
        let catalog = loaded.iter().find(|catalog| catalog.id == entry.id);
        let Some(tool) =
            catalog.and_then(|catalog| catalog.tools.iter().find(|tool| tool.id == starter.tool))
        else {
            return Err(format!("{} has no starter tool {}.", entry.name, starter.tool));
        };
        tools.push(tool.clone());
    }
    Ok(tools)
}

/// Every packaged catalog, with what could not be read; a catalog that fails leaves the others.
pub fn load_tool_catalogs(
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> (Vec<LoadedToolCatalog>, Option<String>) {
    let index = match read(CATALOG_INDEX)
        .map_err(|_| "The tool catalog list is unreadable.".to_owned())
        .and_then(|text| read_index(&String::from_utf8_lossy(&text)))
    {
        Ok(index) => index,
        Err(error) => return (vec![], Some(error)),
    };
    let mut catalogs = vec![];
    let mut errors = vec![];
    for entry in &index.catalogs {
        match read_catalog(entry, read) {
            Ok(catalog) => catalogs.push(catalog),
            Err(error) => errors.push(error),
        }
    }
    let error = (!errors.is_empty()).then(|| errors.join(" "));
    (catalogs, error)
}

/// Whether two tools are the same, but for the file a catalog tool was read from: a tool saved
/// from one catalog file and the same tool read again may name different files.
fn same_tool(a: &Tool, b: &Tool) -> bool {
    let comparable = |tool: &Tool| {
        let mut tool = tool.clone();
        if let Some(source) = tool.source.as_mut() {
            *source = ToolSource { file_name: None, ..source.clone() };
        }
        to_json(&tool).unwrap_or_default()
    };
    comparable(a) == comparable(b)
}

fn matches_catalog_id(id: &str, catalog_id: &str, original_id: &str) -> bool {
    if id == original_id {
        return true;
    }
    let alias = format!("catalog:{catalog_id}:{original_id}");
    if id == alias {
        return true;
    }
    id.strip_prefix(&alias)
        .and_then(|rest| rest.strip_prefix(':'))
        .is_some_and(|suffix| !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit()))
}

/// The catalog a tool is from: exact identity and contents, never just a Fusion GUID shared by
/// custom copies.
pub fn catalog_for_tool<'a>(tool: &Tool, catalogs: &'a [LoadedToolCatalog]) -> Option<&'a LoadedToolCatalog> {
    catalogs.iter().find(|catalog| {
        catalog
            .tools
            .iter()
            .find(|entry| matches_catalog_id(&tool.id, &catalog.id, &entry.id))
            .is_some_and(|bundled| same_tool(tool, &Tool { id: tool.id.clone(), ..bundled.clone() }))
    })
}

/// The stored tools and the catalogs' together: stored edits and snapshots win, and browsing
/// never overwrites a user's tool definition.
pub fn merge_catalog_tools(stored: &[Tool], catalogs: &[LoadedToolCatalog]) -> Vec<Tool> {
    let mut entries: indexmap::IndexMap<String, Tool> = indexmap::IndexMap::new();
    let saved: std::collections::HashMap<&str, &Tool> =
        stored.iter().map(|tool| (tool.id.as_str(), tool)).collect();
    for catalog in catalogs {
        for tool in &catalog.tools {
            let saved_alias = stored.iter().find(|entry| {
                entry.id != tool.id
                    && matches_catalog_id(&entry.id, &catalog.id, &tool.id)
                    && same_tool(entry, &Tool { id: entry.id.clone(), ..tool.clone() })
            });
            let mut id = saved_alias.map_or_else(|| tool.id.clone(), |alias| alias.id.clone());
            let taken = saved.get(id.as_str()).is_some_and(|existing| {
                catalog_for_tool(existing, catalogs).map(|found| found.id.as_str())
                    != Some(catalog.id.as_str())
            });
            if entries.contains_key(&id) || taken {
                let alias = format!("catalog:{}:{}", catalog.id, tool.id);
                id = alias.clone();
                let mut suffix = 2;
                while entries.contains_key(&id)
                    || saved
                        .get(id.as_str())
                        .is_some_and(|saved| !same_tool(saved, &Tool { id: id.clone(), ..tool.clone() }))
                {
                    id = format!("{alias}:{suffix}");
                    suffix += 1;
                }
            }
            let entry = if id == tool.id { tool.clone() } else { Tool { id: id.clone(), ..tool.clone() } };
            entries.insert(id, entry);
        }
    }
    for tool in stored {
        entries.insert(tool.id.clone(), tool.clone());
    }
    entries.into_values().collect()
}
