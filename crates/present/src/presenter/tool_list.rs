//! The tool library's list: the library's and the catalogs' tools in name order, those in the
//! dialog's scope, of its type and shank, matching its search, sorted by its column; the types and
//! shanks among them for its filters; and its status in words. Made again only where the entries
//! or the dialog's choices changed (`ListMemo`).

use std::cmp::Ordering;
use std::sync::Arc;

use openspindle_app::{AppState, ToolColumn, ToolScope, ToolStatus};
use openspindle_ports::Tool;

use crate::tool_shape::kind_key;

/// The list as the dialog shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ToolList {
    /// The entries shown, in their order: indices into the tools' entries.
    pub shown: Arc<[u32]>,
    /// The tool types and shank sizes among the entries, for the filters.
    pub kinds: Vec<String>,
    pub shanks: Vec<String>,
}

/// What the list was made of: the entries' revision and the dialog's choices.
#[derive(Clone, Debug, PartialEq)]
struct ListKey {
    revision: u64,
    search: String,
    kind: Option<String>,
    shank: Option<String>,
    scope: ToolScope,
    sort: (ToolColumn, bool),
    recent: Vec<String>,
}

/// The list kept between frames: the entries in name order, and the list made of them.
#[derive(Debug, Default)]
pub(crate) struct ListMemo {
    ordered: Option<(u64, Arc<[u32]>)>,
    list: Option<(ListKey, Arc<ToolList>)>,
}

impl ListMemo {
    /// The list for `state`'s tools and dialog, made again where they changed.
    pub(crate) fn list(&mut self, state: &AppState) -> Arc<ToolList> {
        let tools = &state.tools;
        let dialog = &tools.dialog;
        let key = ListKey {
            revision: tools.revision,
            search: dialog.search.clone(),
            kind: dialog.kind.clone(),
            shank: dialog.shank.clone(),
            scope: dialog.scope.clone(),
            sort: dialog.sort,
            recent: recent_and_project(state),
        };
        if let Some((held, list)) = &self.list
            && *held == key
        {
            return list.clone();
        }
        let ordered = match &self.ordered {
            Some((revision, ordered)) if *revision == tools.revision => ordered.clone(),
            _ => {
                let mut ordered: Vec<u32> =
                    (0..tools.entries.len()).filter_map(|index| u32::try_from(index).ok()).collect();
                ordered.sort_by(|a, b| {
                    compare_tool_names(
                        &tools.entries[*a as usize].tool.name,
                        &tools.entries[*b as usize].tool.name,
                    )
                });
                let ordered: Arc<[u32]> = ordered.into();
                self.ordered = Some((tools.revision, ordered.clone()));
                ordered
            }
        };
        let list = Arc::new(made(state, &ordered, &key));
        self.list = Some((key, list.clone()));
        list
    }
}

/// The list of the entries in name order (`ordered`) as `key` has the dialog's choices.
fn made(state: &AppState, ordered: &[u32], key: &ListKey) -> ToolList {
    let entries = &state.tools.entries;
    let entry = |index: &u32| &entries[*index as usize];
    let mut kinds: Vec<String> = entries.iter().map(|entry| kind_key(entry.tool.kind.name())).collect();
    kinds.sort();
    kinds.dedup();
    let mut shanks: Vec<(f64, String)> =
        entries.iter().filter_map(|entry| shank_key(entry.tool.geometry.shank_diameter)).collect();
    shanks.sort_by(|a, b| a.0.total_cmp(&b.0));
    shanks.dedup_by(|a, b| a.1 == b.1);
    let query = key.search.trim().to_lowercase();
    let mut shown: Vec<u32> = ordered
        .iter()
        .filter(|index| match &key.scope {
            ToolScope::All => true,
            ToolScope::Recent => key.recent.iter().any(|id| *id == entry(index).tool.id),
            ToolScope::Mine => entry(index).catalog.is_none(),
            ToolScope::Catalog(id) => entry(index).catalog.as_deref() == Some(id.as_str()),
        })
        .filter(|index| key.kind.as_ref().is_none_or(|kind| &kind_key(entry(index).tool.kind.name()) == kind))
        .filter(|index| {
            key.shank.as_ref().is_none_or(|shank| {
                shank_key(entry(index).tool.geometry.shank_diameter).is_some_and(|(_, held)| &held == shank)
            })
        })
        .filter(|index| query.is_empty() || search_text(&entry(index).tool).contains(&query))
        .copied()
        .collect();
    let (column, descending) = key.sort;
    let value = |index: &u32| {
        let tool = &entry(index).tool;
        match column {
            ToolColumn::Name => None,
            ToolColumn::Diameter => tool.diameter,
            ToolColumn::Shank => tool.geometry.shank_diameter,
            ToolColumn::Flutes => tool.flutes.map(|flutes| flutes as f64),
        }
    };
    match column {
        ToolColumn::Name if descending => shown.reverse(),
        ToolColumn::Name => {}
        _ => shown.sort_by(|a, b| match (value(a), value(b)) {
            (Some(x), Some(y)) if descending => y.total_cmp(&x),
            (Some(x), Some(y)) => x.total_cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }),
    }
    ToolList { shown: shown.into(), kinds, shanks: shanks.into_iter().map(|(_, key)| key).collect() }
}

/// The library tools Recent shows: the one the dialog edits, those chosen lately, then this
/// project's (its library and its setups' tables), each once.
fn recent_and_project(state: &AppState) -> Vec<String> {
    let outline = &state.workspace.outline;
    let editing = state.tools.editing_id();
    let mut ids: Vec<&str> = editing.as_deref().into_iter().collect();
    ids.extend(state.prefs.prefs.recent_tools.iter().map(String::as_str));
    ids.extend(outline.tools.iter().map(|tool| tool.id.as_str()));
    ids.extend(
        outline.setups.iter().flat_map(|plate| plate.tools.iter().filter_map(|entry| entry.tool.as_deref())),
    );
    let mut seen: Vec<String> = Vec::with_capacity(ids.len());
    for id in ids {
        if !seen.iter().any(|known| known == id) {
            seen.push(id.to_owned());
        }
    }
    seen
}

/// The latest outcome in the dialog's footer.
pub(crate) fn status_text(status: &ToolStatus) -> String {
    match status {
        ToolStatus::Saved => "Saved".to_owned(),
        ToolStatus::Imported { added, skipped } => {
            let tools = |n: usize| match n {
                1 => "1 tool".to_owned(),
                n => format!("{n} tools"),
            };
            let added = format!("Added {} to your library.", tools(*added));
            match skipped {
                0 => added,
                skipped => format!("{added} Skipped {} already in the library.", tools(*skipped)),
            }
        }
        ToolStatus::Exported => "Library saved".to_owned(),
        ToolStatus::ExportCanceled => "Export canceled".to_owned(),
    }
}

/// What the search matches: name, type, vendor, product ID and diameter.
fn search_text(tool: &Tool) -> String {
    let diameter = tool.diameter.map(|d| d.to_string()).unwrap_or_default();
    format!(
        "{} {} {} {} {}",
        tool.name,
        tool.kind.name(),
        tool.vendor.as_deref().unwrap_or(""),
        tool.product_id.as_deref().unwrap_or(""),
        diameter
    )
    .to_lowercase()
}

/// A shank to the micrometre, so an inch shank's millimetres read as one size ("3.175").
fn shank_key(diameter: Option<f64>) -> Option<(f64, String)> {
    let diameter = diameter.filter(|d| d.is_finite())?;
    let rounded = (diameter * 1000.0).round() / 1000.0;
    Some((rounded, format!("{rounded}")))
}

/// A name as text and sizes, inches in millimetres so both units sort together.
fn name_parts(name: &str) -> Vec<NamePart> {
    let chars: Vec<char> = name.chars().collect();
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut i = 0;
    while i < chars.len() {
        let Some((value, end)) = size_at(&chars, i) else {
            text.push(chars[i]);
            i += 1;
            continue;
        };
        if !text.is_empty() {
            parts.push(NamePart::Text(std::mem::take(&mut text)));
        }
        let inches = matches!(chars.get(end), Some('″' | '"'));
        parts.push(NamePart::Size(if inches { value * 25.4 } else { value }));
        i = end;
    }
    if !text.is_empty() {
        parts.push(NamePart::Text(text));
    }
    parts
}

enum NamePart {
    Text(String),
    Size(f64),
}

/// The digits from `start`: "1-1/4", "3/8", "0.25" or "12", with its value and end.
fn size_at(chars: &[char], start: usize) -> Option<(f64, usize)> {
    let digits = |from: usize| {
        let mut end = from;
        while chars.get(end).is_some_and(char::is_ascii_digit) {
            end += 1;
        }
        (end > from).then(|| (chars[from..end].iter().collect::<String>(), end))
    };
    let (whole, end) = digits(start)?;
    let number = |text: &str| text.parse::<f64>().unwrap_or(0.0);
    // whole-numerator/denominator
    if chars.get(end) == Some(&'-')
        && let Some((numerator, slash)) = digits(end + 1)
        && chars.get(slash) == Some(&'/')
        && let Some((denominator, stop)) = digits(slash + 1)
    {
        let fraction = number(&numerator) / number(&denominator).max(1.0);
        return Some((number(&whole) + fraction, stop));
    }
    if chars.get(end) == Some(&'/')
        && let Some((denominator, stop)) = digits(end + 1)
    {
        return Some((number(&whole) / number(&denominator).max(1.0), stop));
    }
    if chars.get(end) == Some(&'.')
        && let Some((decimals, stop)) = digits(end + 1)
    {
        return Some((number(&format!("{whole}.{decimals}")), stop));
    }
    Some((number(&whole), end))
}

/// Tool names alphabetically, sizes by value: "Ø0.25" before "Ø0.3", "1/8″" before "1/4″".
fn compare_tool_names(a: &str, b: &str) -> Ordering {
    let left = name_parts(a);
    let right = name_parts(b);
    for (x, y) in left.iter().zip(right.iter()) {
        let order = match (x, y) {
            (NamePart::Size(x), NamePart::Size(y)) => x.total_cmp(y),
            (NamePart::Size(x), NamePart::Text(y)) => x.to_string().to_lowercase().cmp(&y.to_lowercase()),
            (NamePart::Text(x), NamePart::Size(y)) => x.to_lowercase().cmp(&y.to_string()),
            (NamePart::Text(x), NamePart::Text(y)) => x.to_lowercase().cmp(&y.to_lowercase()),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}
