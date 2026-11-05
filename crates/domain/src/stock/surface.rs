//! How a stock block takes light, as its machining material's name says: a metal, a wood, a
//! plastic, else matte. The stock keeps its own colour; this is its sheen.

/// How metallic and how rough a stock block is drawn, from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StockSurface {
    pub metallic: f64,
    pub roughness: f64,
}

pub const METAL: StockSurface = StockSurface { metallic: 1.0, roughness: 0.3 };
pub const PLASTIC: StockSurface = StockSurface { metallic: 0.0, roughness: 0.3 };
pub const WOOD: StockSurface = StockSurface { metallic: 0.0, roughness: 0.85 };
pub const MATTE: StockSurface = StockSurface { metallic: 0.0, roughness: 0.95 };

/// Whether `text` holds `word` between ASCII word boundaries, as `\bword\b` finds it.
fn has_word(text: &str, word: &str) -> bool {
    let is_word = |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
    let bytes = text.as_bytes();
    text.match_indices(word).any(|(start, _)| {
        let before = start.checked_sub(1).and_then(|before| bytes.get(before));
        !is_word(before) && !is_word(bytes.get(start + word.len()))
    })
}

/// How a stock of the machining material `name` is drawn, as the library and CAM name materials
/// ("Metal", "Aluminum 6061", "Birch plywood", "MDF", "Clear acrylic"); matte where it names
/// nothing known.
pub fn stock_surface(name: &str) -> StockSurface {
    let name = name.to_ascii_lowercase();
    let any = |words: &[&str]| words.iter().any(|word| name.contains(word));
    if any(&["metal", "alumin", "steel", "brass", "copper", "bronze", "titan", "iron"]) {
        return METAL;
    }
    if any(&["wood", "ply", "mdf", "hdf", "oak", "birch", "beech", "walnut", "maple", "pine", "bamboo"]) {
        return WOOD;
    }
    if any(&["plastic", "acryl", "pmma", "delrin", "acetal", "hdpe", "uhmw", "nylon", "pvc", "polycarb"])
        || has_word(&name, "pom")
        || has_word(&name, "abs")
    {
        return PLASTIC;
    }
    MATTE
}
