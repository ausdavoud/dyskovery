//! Colours for both appearances. Surfaces are told apart by fill, not outlines: a dark "desk"
//! for the window chrome with one lighter "sheet" on it that holds all content.

use gpui::{Hsla, Rgba, WindowAppearance, rgb};

pub struct Theme {
    pub desk: Hsla,
    pub sheet: Hsla,
    /// Buttons, cards and bar tracks: a step off the sheet.
    pub field: Hsla,
    pub hover: Hsla,
    pub text: Hsla,
    pub text_dim: Hsla,
    pub text_faint: Hsla,
    /// Slice colours in a fixed order. Both sets pass the colour-blindness, chroma and
    /// lightness checks for neighbouring slices, so keep the order when changing one.
    pub slices: [Rgba; 8],
    /// Merged and small items.
    pub other: Rgba,
    /// The disc in the middle of the pie.
    pub hub: Rgba,
    pub shadow: f32,
}

impl Theme {
    pub fn of(appearance: WindowAppearance) -> Self {
        let color = |hex| Hsla::from(rgb(hex));
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self {
                desk: color(0x0b0b0c),
                sheet: color(0x161618),
                field: color(0x222225),
                hover: color(0x2a2a2e),
                text: color(0xf2f2f3),
                text_dim: color(0xa3a3a9),
                text_faint: color(0x85858c),
                slices: [
                    0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef, 0xeb6263,
                ]
                .map(rgb),
                other: rgb(0x5a5a62),
                hub: rgb(0x2b2b30),
                shadow: 0.6,
            },
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self {
                desk: color(0xf1f1f3),
                sheet: color(0xffffff),
                field: color(0xf1f1f3),
                hover: color(0xe8e8eb),
                text: color(0x18181a),
                text_dim: color(0x5f5f66),
                text_faint: color(0x707078),
                slices: [
                    0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2, 0xec4647,
                ]
                .map(rgb),
                other: rgb(0xa9a9b2),
                hub: rgb(0xf4f4f6),
                shadow: 0.2,
            },
        }
    }
}
