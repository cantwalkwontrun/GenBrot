use serde::{Deserialize, Serialize};

const fn rgb(hex: u32) -> [u8; 3] {
    [(hex >> 16) as u8, (hex >> 8) as u8, hex as u8]
}

// Each variant's name is part of the project and checkpoint format. Declare its
// family, display label and colour stops together so the menus stay in sync.
macro_rules! palettes {
    ($($family:literal { $($variant:ident $label:literal [$($stop:literal),+];)+ })+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum Palette {
            $($($variant,)+)+
            Custom,
        }

        impl Palette {
            pub const ALL: &[Self] = &[Self::Custom, $($(Self::$variant,)+)+];

            pub fn name(self) -> &'static str {
                match self {
                    Self::Custom => "Custom",
                    $($(Self::$variant => $label,)+)+
                }
            }

            pub fn family(self) -> &'static str {
                match self {
                    Self::Custom => "My colours",
                    $($(Self::$variant => $family,)+)+
                }
            }

            pub fn preset_stops(self) -> &'static [[u8; 3]] {
                match self {
                    Self::Custom => Self::Ember.preset_stops(),
                    $($(Self::$variant => {
                        const STOPS: &[[u8; 3]] = &[$(rgb($stop)),+];
                        STOPS
                    },)+)+
                }
            }
        }
    }
}

palettes! {
    "Studio" {
        Ember       "Ember"        [0x0c0720, 0x411452, 0x9f2a3d, 0xef7538, 0xffd387];
        Ocean       "Ocean"        [0x050d23, 0x0e2a66, 0x0d7c9a, 0x54d7d2, 0xdbf9eb];
        Aurora      "Aurora"       [0x0c0821, 0x351d75, 0x8241b7, 0x56c9a2, 0xe2f3aa];
        Classic     "Classic"      [0x00071e, 0x204a87, 0x79b4cc, 0xfaf5df, 0xd0742f];
        FireIce     "Fire and ice" [0x091028, 0x2e86da, 0xd2f8ff, 0xfec96c, 0xf23c26, 0x4d112d];
        Pearl       "Pearl"        [0x202549, 0x7577af, 0xfacbe3, 0xfffde0, 0x8ae8db, 0x486aa6];
        Twilight    "Twilight"     [0x18172e, 0x203a79, 0x7654bd, 0xeb8997, 0xffcf7c, 0xb03b64];
        Spectrum    "Spectrum"     [0xf45142, 0xffac32, 0xffef61, 0x44e467, 0x20dcdc, 0x3272f7, 0x7825c5, 0xef3dbc];
    }
    "Fire and metal" {
        Magma       "Magma"         [0x080508, 0x350613, 0x990c03, 0xfc521c, 0xffe252, 0xffffee, 0xac3317];
        Brass       "Brass"         [0x18150e, 0x553f1b, 0xbd8737, 0xfde69d, 0xfff7e6, 0x83683e];
        Rust        "Rust"          [0x140b0b, 0x5b2317, 0xb65621, 0xe9995b, 0xf3d7ae, 0x6c7974];
        RoseGold    "Rose gold"     [0x2c1428, 0x7b3a49, 0xd88573, 0xffd2b5, 0xf9ead7, 0x9c576b];
        SolarFlare  "Solar flare"   [0x160528, 0x942464, 0xff583b, 0xffb100, 0xfff779, 0xffe760, 0xdd5216];
        Cinder      "Cinder"        [0x000000, 0x222331, 0x503a47, 0xea4127, 0xffc7a9, 0x9f1923];
        Garnet      "Garnet"        [0x130612, 0x500e1e, 0xb50029, 0xf23957, 0xfbc1be, 0x8f3b68];
        Kiln        "Kiln"          [0x26152a, 0x6b3144, 0xde7154, 0xffb677, 0xffe5b7, 0x5a9387];
    }
    "Water and sky" {
        Lagoon      "Lagoon"        [0x071d39, 0x036b91, 0x00c5ba, 0x83ffdf, 0xfff6c7, 0x40848a];
        IceCave     "Ice cave"      [0x121130, 0x204e95, 0x86c6ff, 0xf5fffe, 0x8fe4ee, 0x584698];
        Cobalt      "Cobalt"        [0x010523, 0x021a73, 0x151cf5, 0x168cef, 0x97ddff, 0xf9e9ff];
        Reef        "Reef"          [0x002333, 0x127684, 0x46dfc9, 0xf8ffe5, 0xf59e7c, 0xb63e5b, 0x573864];
        Rain        "Rain"          [0x192535, 0x30485a, 0x6293a5, 0x91b9c1, 0xd2eaef, 0x6e7691];
        Midnight    "Midnight"      [0x040319, 0x0c1761, 0x3e3f91, 0x8896ed, 0xf7f6ff, 0x3b84b1];
        Dawn        "Dawn"          [0x16253e, 0x5267a6, 0xc6bad5, 0xffe3b0, 0xff9a75, 0x984172];
        Abyss       "Abyss"         [0x000511, 0x031933, 0x003851, 0x009ea8, 0x00f9cf, 0x034e65];
    }
    "Garden" {
        Moss        "Moss"          [0x111800, 0x213e17, 0x508637, 0xa6bd42, 0xfff5bb, 0x986f24];
        Fern        "Fern"          [0x051b1c, 0x0b563f, 0x27a767, 0x72dd63, 0xe2ffa1, 0x649646];
        Orchid      "Orchid"        [0x241036, 0x78228e, 0xe26daa, 0xffe4f4, 0xeeaf51, 0x813b6c];
        Sakura      "Sakura"        [0x391e3c, 0x9d5279, 0xf199b2, 0xffecdd, 0xe3d8ff, 0x67648d];
        Lavender    "Lavender"      [0x130d2e, 0x433880, 0x9f80d1, 0xe5c7ff, 0xfffbef, 0x9382bf];
        Citrus      "Citrus"        [0x18362c, 0x38803a, 0xafdc34, 0xffff82, 0xffc222, 0xf9741c];
        Autumn      "Autumn"        [0x2b0e1a, 0x80250e, 0xd75c0a, 0xeeb334, 0xffedc5, 0x829642];
        Desert      "Desert"        [0x2c1c2b, 0x865537, 0xcd8553, 0xe9c692, 0xfff5d3, 0x529c9c];
    }
    "Arcade" {
        Neon        "Neon"          [0x080828, 0x31249b, 0x03ebff, 0xe7ffff, 0xff21b7, 0x6b0567];
        Vaporwave   "Vaporwave"     [0x2b1561, 0x7550df, 0x5edefa, 0xffdda3, 0xff8cb4, 0xed3b96];
        Laser       "Laser"         [0x0c0628, 0x1016a0, 0x00fbff, 0x120e41, 0xff003b, 0xffffff, 0x9a002d];
        Toxic       "Toxic"         [0x031418, 0x07493f, 0x4fe52b, 0xe2ff00, 0xf9ffcf, 0x122724];
        PixelPop    "Pixel pop"     [0x25164a, 0xe63874, 0xff884b, 0xffdc42, 0x64eda6, 0x098dc4];
        Plasma      "Plasma"        [0x100430, 0x510cce, 0xb700d9, 0xf5327c, 0xffb836, 0xffff83];
        Glitch      "Glitch"        [0x0c1420, 0x00d5ee, 0x0c1420, 0xf23589, 0xffffff, 0xffd200, 0x0c1420];
        Bubblegum   "Bubblegum"     [0x480b5d, 0xbf1b93, 0xff7ec5, 0xffe2fb, 0x87e2ff, 0x5074db];
    }
    "Print and film" {
        Ink         "Ink"           [0x080808, 0x474747, 0x999999, 0xffffff, 0xc1c1c1, 0x555555];
        Negative    "Negative"      [0xffffff, 0x000000];
        Sepia       "Sepia"         [0x130e0c, 0x4c3221, 0x987955, 0xe7cf9d, 0xfff6e1, 0x785f4b];
        Blueprint   "Blueprint"     [0x022149, 0x074380, 0x3e77b0, 0xdbfdff, 0x0a487a];
        Newsprint   "Newsprint"     [0x16161b, 0x414241, 0x8f9289, 0xf4eeda, 0xd8c6ad, 0x892a29];
        Graphite    "Graphite"      [0x090c11, 0x3b4251, 0x8d97a4, 0xeef2f6, 0x677589, 0x272f3b];
        Noir        "Noir"          [0x020206, 0x282836, 0x85869a, 0xfff3c8, 0xef4136, 0x330b09];
        Cyanotype   "Cyanotype"     [0x11223b, 0x065579, 0x2e8fa5, 0x9dc6d0, 0xf9f4dd, 0x427997];
    }
}

impl Palette {
    pub fn stops(self, custom: &[[u8; 3]]) -> &[[u8; 3]] {
        if self == Self::Custom && custom.len() >= 2 {
            custom
        } else {
            self.preset_stops()
        }
    }
}

// The last stop blends back into the first. This is also the curve shown
// in the palette picker and the editor.
pub(super) fn sample(stops: &[[u8; 3]], t: f32) -> [f32; 3] {
    let scaled = t.rem_euclid(1.0) * stops.len() as f32;
    let i = (scaled.floor() as usize).min(stops.len() - 1);
    let next = (i + 1) % stops.len();
    let f = scaled - i as f32;
    [0, 1, 2].map(|channel| stops[i][channel] as f32 * (1.0 - f) + stops[next][channel] as f32 * f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_library_is_unique_editable_and_round_trips() {
        let mut labels = std::collections::HashSet::new();
        let mut gradients = std::collections::HashSet::new();
        for &palette in Palette::ALL {
            assert!(labels.insert(palette.name()));
            let serialised = serde_json::to_string(&palette).unwrap();
            assert_eq!(
                serde_json::from_str::<Palette>(&serialised).unwrap(),
                palette
            );
            if palette != Palette::Custom {
                let stops = palette.preset_stops();
                assert!((2..=8).contains(&stops.len()));
                assert!(gradients.insert(stops));
                assert_eq!(Palette::Custom.stops(stops), stops);
                assert_eq!(sample(stops, 0.), sample(stops, 1.));
            }
        }
        assert_eq!(gradients.len(), 48);
        assert_eq!(Palette::Ember.preset_stops()[1], [65, 20, 82]);
    }
}
