//! The preview's limits and a program's lines.

/// A move's feed without an F word before it, in mm/min: a rapid's, and a feed move's.
pub const RAPID_FEED: f64 = 3_000.0;
pub(super) const DEFAULT_FEED: f64 = 600.0;
/// Programs longer than this are not read: previews stop here and compiling refuses them. It
/// leaves room above stored NC's 10 MiB, about 500,000 lines as Makera CAM writes them.
pub const MAX_PROGRAM_LINES: usize = 1_000_000;
/// One line can tessellate into many arc segments; the preview stops at this many.
pub(super) const MAX_SEGMENTS: usize = 1_000_000;
pub(super) const EPSILON: f64 = 1e-7;

/// A text's lines, as `text.replace(/\r\n?/g, "\n").split("\n")` makes them: CR LF, CR and LF
/// each end one.
pub fn source_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\n' => {
                lines.push(text[start..index].to_owned());
                start = index + 1;
            }
            b'\r' => {
                lines.push(text[start..index].to_owned());
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    lines.push(text[start..].to_owned());
    lines
}
