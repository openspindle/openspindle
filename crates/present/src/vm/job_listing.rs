//! The G-code listing (P26): the program as the machine runs it, by line, with header rows naming
//! what starts below them, the lines the firmware's dialect changes marked, and the line on show.

use std::collections::BTreeMap;
use std::sync::Arc;

use openspindle_app::{Command, PlaybackCmd};

use super::{CodeListingVm, EmptyVm, HeaderVm, LoadingVm};
use crate::icon::IconId;

/// The listing column's top part.
#[derive(Clone, Debug, PartialEq)]
pub struct ListingVm {
    /// "G-code".
    pub header: HeaderVm,
    /// Why the machine's firmware refuses the program, while it does.
    pub rejected: Option<String>,
    /// The program; None until the selected setup's toolpath is ready.
    pub code: Option<CodeListingVm>,
    /// The program being prepared, in place of the listing.
    pub loading: Option<LoadingVm>,
    /// "No program", while there is none.
    pub empty: EmptyVm,
}

impl ListingVm {
    /// What showing `line` emits (a click on it, or a key moving to it).
    pub fn seek_line(&self, line: u32) -> Command {
        Command::Playback(PlaybackCmd::SeekLine(line))
    }
}

/// A row above a program line naming what starts there.
#[derive(Clone, Debug, PartialEq)]
pub struct ListingHeaderVm {
    /// The header sits directly above this 1-based line.
    pub line: u32,
    pub label: String,
    pub icon: IconId,
    /// The label is a line of NC, set as code.
    pub code: bool,
}

/// A row of the listing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListingRow<'a> {
    Header(&'a ListingHeaderVm),
    Line {
        /// 1-based.
        line: u32,
        /// What the machine receives.
        text: &'a str,
        /// The source's comment where the machine receives an empty line, shown muted.
        note: &'a str,
        /// "Uppercased: g0 → G0" when the dialect changes the line.
        change: Option<&'a str>,
    },
}

/// The program's lines with headers between them, addressable both ways;
/// made once per program and check.
#[derive(Debug, PartialEq)]
pub struct ListingModel {
    /// What the machine runs: the prepared program once checked, else the source.
    lines: Listing,
    /// The source, when `lines` is the prepared program (for the comments it drops).
    source: Option<Listing>,
    /// In line order.
    headers: Vec<ListingHeaderVm>,
    /// The row of each header: its line's row pushed down by every header above it.
    header_rows: Vec<usize>,
    changes: BTreeMap<u32, String>,
    /// The longest line, which sizes the rows' width so they scroll sideways together.
    widest: String,
    /// The number of the first line: 1 for a whole program, more for a part of one.
    first: u32,
}

impl ListingModel {
    pub(crate) fn new(
        lines: Listing,
        source: Option<Listing>,
        headers: Vec<ListingHeaderVm>,
        changes: BTreeMap<u32, String>,
    ) -> Self {
        Self::starting_at(1, lines, source, headers, changes)
    }

    /// A listing of lines numbered from `first` (a part of a program), its headers' lines in the
    /// same numbers.
    pub(crate) fn starting_at(
        first: u32,
        lines: Listing,
        source: Option<Listing>,
        headers: Vec<ListingHeaderVm>,
        changes: BTreeMap<u32, String>,
    ) -> Self {
        let header_rows = headers
            .iter()
            .enumerate()
            .map(|(index, h)| h.line.saturating_sub(first) as usize + index)
            .collect();
        let widest = (0..lines.len())
            .filter_map(|index| lines.line(index))
            .max_by_key(|text| text.chars().count())
            .unwrap_or_default()
            .to_owned();
        Self { lines, source, headers, header_rows, changes, widest, first }
    }

    /// The number of program lines.
    pub fn line_count(&self) -> u32 {
        u32::try_from(self.lines.len()).unwrap_or(u32::MAX)
    }

    /// The number of rows: lines and headers.
    pub fn row_count(&self) -> usize {
        self.lines.len() + self.headers.len()
    }

    /// How many headers are above row `row`.
    pub fn headers_before(&self, row: usize) -> usize {
        self.header_rows.partition_point(|&r| r < row)
    }

    /// Row `index`.
    pub fn row(&self, index: usize) -> Option<ListingRow<'_>> {
        let above = self.headers_before(index);
        if self.header_rows.get(above) == Some(&index) {
            return self.headers.get(above).map(ListingRow::Header);
        }
        let line_index = index.checked_sub(above)?;
        let text = self.lines.line(line_index)?;
        let line = u32::try_from(line_index).ok()?.checked_add(self.first)?;
        let note = match (&self.source, text.trim().is_empty()) {
            (Some(source), true) => source.line(line_index).unwrap_or_default().trim(),
            _ => "",
        };
        Some(ListingRow::Line { line, text, note, change: self.changes.get(&line).map(String::as_str) })
    }

    /// The row of 1-based `line`.
    pub fn row_of_line(&self, line: u32) -> usize {
        let line = line.max(self.first);
        let above = self.headers.partition_point(|header| header.line <= line);
        (line - self.first) as usize + above
    }

    /// The longest line.
    pub fn widest(&self) -> &str {
        &self.widest
    }
}

/// A program, virtualised by line: the UI asks for the lines it shows.
#[derive(Clone)]
pub struct Listing {
    program: Arc<str>,
    /// The byte offset each line starts at, one per line.
    starts: Arc<[usize]>,
    /// Where the last line ends.
    end: usize,
}

impl std::fmt::Debug for Listing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listing").field("lines", &self.len()).finish()
    }
}

impl PartialEq for Listing {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.program, &other.program)
            && self.end == other.end
            && self.starts.len() == other.starts.len()
            && self.starts.first() == other.starts.first()
    }
}

impl Listing {
    pub fn new(program: Arc<str>) -> Self {
        let mut starts = vec![0];
        starts.extend(program.match_indices('\n').map(|(at, _)| at + 1).filter(|&at| at < program.len()));
        if program.is_empty() {
            starts.clear();
        }
        let end = program.len();
        Self { program, starts: starts.into(), end }
    }

    /// The lines `first` to `last` (0-based, both included) of `program`, whose lines start at
    /// `starts`.
    pub(crate) fn part(program: &Arc<str>, starts: &[usize], first: usize, last: usize) -> Option<Self> {
        let own = starts.get(first..=last)?;
        let end = starts.get(last + 1).copied().unwrap_or(program.len());
        Some(Self { program: Arc::clone(program), starts: own.into(), end })
    }

    /// The number of lines.
    pub fn len(&self) -> usize {
        self.starts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    /// Line `index` (0-based) without its line break.
    pub fn line(&self, index: usize) -> Option<&str> {
        let start = *self.starts.get(index)?;
        let end = self.starts.get(index + 1).copied().unwrap_or(self.end);
        let text = self.program.get(start..end)?;
        Some(text.trim_end_matches(['\n', '\r']))
    }

    /// The whole program.
    pub fn program(&self) -> &Arc<str> {
        &self.program
    }

    /// Whether it lists `program` (the same `Arc`).
    pub fn lists(&self, program: &Arc<str>) -> bool {
        Arc::ptr_eq(&self.program, program)
    }
}
