//! The 3D views' Visibility panel: each row's choice, and what each of its controls sends (the
//! whole `ViewVisibility`, that row changed). Picking a choice pins it and turns Auto off;
//! turning Auto off pins what the app shows now, so nothing changes until the user picks.

use openspindle_app::{AppState, Command, ViewCmd};
use openspindle_ports::{ViewVisibility, Visibility};

use super::action;
use crate::scene_build::Visibilities;
use crate::vm::{
    ActionVm, CellVm, ChoiceActionVm, ColumnWidth, FieldKindVm, TableColumnVm, TableRowVm, TableVm, ToggleVm,
    VisibilityVm,
};

/// A row of the panel but All.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Part,
    Stock,
    Fixtures,
    Toolpaths,
    Bed,
    Grid,
}

/// What the workspace's views draw.
pub(super) const WORKSPACE: [Kind; 6] =
    [Kind::Part, Kind::Stock, Kind::Fixtures, Kind::Toolpaths, Kind::Bed, Kind::Grid];

/// What a model's view draws besides the model.
pub(super) const MODEL: [Kind; 1] = [Kind::Grid];

/// A row's name.
fn label(kind: Kind) -> &'static str {
    match kind {
        Kind::Part => "Part",
        Kind::Stock => "Stock",
        Kind::Fixtures => "Fixture",
        Kind::Toolpaths => "Toolpath",
        Kind::Bed => "Bed",
        Kind::Grid => "Grid",
    }
}

fn chosen(visibility: &mut ViewVisibility, kind: Kind) -> &mut Option<Visibility> {
    match kind {
        Kind::Part => &mut visibility.part,
        Kind::Stock => &mut visibility.stock,
        Kind::Fixtures => &mut visibility.fixtures,
        Kind::Toolpaths => &mut visibility.toolpaths,
        Kind::Bed => &mut visibility.bed,
        Kind::Grid => &mut visibility.grid,
    }
}

fn shown(visibilities: &Visibilities, kind: Kind) -> Visibility {
    match kind {
        Kind::Part => visibilities.part,
        Kind::Stock => visibilities.stock,
        Kind::Fixtures => visibilities.fixtures,
        Kind::Toolpaths => visibilities.toolpaths,
        Kind::Bed => visibilities.bed,
        Kind::Grid => visibilities.grid,
    }
}

/// The panel of a view that draws `kinds`.
pub(super) fn vm(state: &AppState, kinds: &[Kind]) -> VisibilityVm {
    let current = state.view.visibility;
    let row = |kind: Kind| {
        let mut now = current;
        let auto = chosen(&mut now, kind).is_none();
        let showing = shown(&Visibilities::of(&current), kind);
        let with = |value: Option<Visibility>| {
            let mut next = current;
            *chosen(&mut next, kind) = value;
            next
        };
        let pick = |choice: Visibility, name: &str| set(state, name, with(Some(choice)));
        Choices {
            label: label(kind),
            shown: Some(showing),
            show: pick(Visibility::Show, "Show"),
            semi: pick(Visibility::Semi, "Transparent"),
            hide: pick(Visibility::Hide, "Hide"),
            auto: ToggleVm {
                hint: None,
                label: "Auto".to_owned(),
                on: Some(auto),
                action: set(state, "Auto", with(if auto { Some(showing) } else { None })),
            },
        }
    };
    let all = (kinds.len() > 1).then(|| all(state, current, kinds));
    let rows = all.into_iter().chain(kinds.iter().map(|&kind| row(kind))).map(Choices::into_row).collect();
    VisibilityVm {
        label: "Visibility",
        table: TableVm {
            columns: vec![
                TableColumnVm::new(""),
                TableColumnVm::new("Show").with_width(ColumnWidth::Fit),
                TableColumnVm::new("Transparent").with_width(ColumnWidth::Fit),
                TableColumnVm::new("Hide").with_width(ColumnWidth::Fit),
                TableColumnVm::new("Auto").with_width(ColumnWidth::Fit),
            ],
            rows,
        },
    }
}

/// A row's choice and what picking each emits.
struct Choices {
    label: &'static str,
    /// The choice that shows as picked: the user's, else the app's; none for All while the rows
    /// differ.
    shown: Option<Visibility>,
    show: ActionVm,
    semi: ActionVm,
    hide: ActionVm,
    /// On while the app chooses; for All, `None` while some rows do and some do not.
    auto: ToggleVm,
}

impl Choices {
    fn into_row(self) -> TableRowVm {
        let radio = |choice: Visibility, action: ActionVm| {
            CellVm::Choice(ChoiceActionVm { selected: self.shown == Some(choice), action })
        };
        TableRowVm::new(
            self.label,
            vec![
                CellVm::Text(self.label.to_owned()),
                radio(Visibility::Show, self.show.clone()),
                radio(Visibility::Semi, self.semi.clone()),
                radio(Visibility::Hide, self.hide.clone()),
                CellVm::Control(FieldKindVm::Check(self.auto)),
            ],
        )
    }
}

/// All: shows a choice only while every row shows it, Auto mixed while only some rows are on it.
/// Picking sets every row; Auto turns every row on, or, while all are on, pins each as it shows.
fn all(state: &AppState, current: ViewVisibility, kinds: &[Kind]) -> Choices {
    let showing = Visibilities::of(&current);
    let first = kinds.first().map(|&kind| shown(&showing, kind));
    let same = kinds.iter().all(|&kind| Some(shown(&showing, kind)) == first);
    let mut probe = current;
    let autos = kinds.iter().filter(|&&kind| chosen(&mut probe, kind).is_none()).count();
    let auto = match autos {
        0 => Some(false),
        n if n == kinds.len() => Some(true),
        _ => None,
    };
    let every = |value: &dyn Fn(Kind) -> Option<Visibility>| {
        let mut next = current;
        for &kind in kinds {
            *chosen(&mut next, kind) = value(kind);
        }
        next
    };
    let pick = |choice: Visibility, name: &str| set(state, name, every(&|_| Some(choice)));
    let toggled = match auto {
        Some(true) => every(&|kind| Some(shown(&showing, kind))),
        Some(false) | None => ViewVisibility::default(),
    };
    Choices {
        label: "All",
        shown: first.filter(|_| same),
        show: pick(Visibility::Show, "Show All"),
        semi: pick(Visibility::Semi, "Transparent All"),
        hide: pick(Visibility::Hide, "Hide All"),
        auto: ToggleVm {
            hint: None,
            label: "Auto".to_owned(),
            on: auto,
            action: set(state, "Auto", toggled),
        },
    }
}

fn set(state: &AppState, label: &str, visibility: ViewVisibility) -> ActionVm {
    action(state, label, Command::View(ViewCmd::Visibility(visibility)))
}
