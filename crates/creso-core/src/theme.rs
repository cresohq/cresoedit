//! Built-in theme identities and RGB colors shared by the picker, tabs and terminal.
use serde::{Deserialize, Serialize};

pub const DARK_DEFAULT: &str = "creso-one-dark";
pub const LIGHT_DEFAULT: &str = "creso-daylight";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeAppearance {
    Dark,
    Light,
}

impl ThemeAppearance {
    /// Id of the built-in default theme for this appearance.
    #[cfg(test)]
    const fn default_id(self) -> &'static str {
        match self {
            Self::Dark => DARK_DEFAULT,
            Self::Light => LIGHT_DEFAULT,
        }
    }
}

/// Visual tone category displayed as a badge in theme lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeCategory {
    Dark,
    Light,
    Matte,
}

impl ThemeCategory {
    /// Returns the default category for a dark or light mode.
    pub const fn from_is_dark(is_dark: bool) -> Self {
        if is_dark { Self::Dark } else { Self::Light }
    }

    /// Returns the short UI badge label for this category.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Matte => "Matte",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalAnsiPalette(pub [u32; 16]);

/// An opaque RGB color read from a `#RRGGBB` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Rgb24(u32);

impl Rgb24 {
    /// Returns the packed RGB value.
    pub const fn value(self) -> u32 {
        self.0
    }
}

impl TryFrom<String> for Rgb24 {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let hex = value
            .strip_prefix('#')
            .filter(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("expected #RRGGBB")?;
        u32::from_str_radix(hex, 16)
            .map(Self)
            .map_err(|_| "invalid RGB color")
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BuiltinThemeMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub appearance: ThemeAppearance,
    pub category: ThemeCategory,
    pub preview_swatches: [u32; 4],
    pub active_tab_accent: Option<u32>,
    pub ansi: TerminalAnsiPalette,
}

pub const DEFAULT_DARK: BuiltinThemeMeta = BuiltinThemeMeta {
    id: DARK_DEFAULT,
    name: "Creso One Dark",
    appearance: ThemeAppearance::Dark,
    category: ThemeCategory::Dark,
    preview_swatches: [0x0028_2c34, 0x00ab_b2bf, 0x00c6_78dd, 0x0061_afef],
    active_tab_accent: None,
    ansi: TerminalAnsiPalette([
        0x003f_4451,
        0x00e0_5561,
        0x008c_c265,
        0x00d1_8f52,
        0x004a_a5f0,
        0x00c1_62de,
        0x0042_b3c2,
        0x00d7_dae0,
        0x008c_94a6,
        0x00ff_616e,
        0x00a5_e075,
        0x00f0_a45d,
        0x004d_c4ff,
        0x00de_73ff,
        0x004c_d1e0,
        0x00e6_e6e6,
    ]),
};

pub const DEFAULT_LIGHT: BuiltinThemeMeta = BuiltinThemeMeta {
    id: LIGHT_DEFAULT,
    name: "Creso Daylight",
    appearance: ThemeAppearance::Light,
    category: ThemeCategory::Light,
    preview_swatches: [0x00ff_ffff, 0x0018_1c24, 0x00c8_1e4e, 0x000d_7490],
    active_tab_accent: Some(0x004f_46e5),
    ansi: TerminalAnsiPalette([
        0x001f_2430,
        0x00dc_2626,
        0x0005_9669,
        0x00b4_5309,
        0x0025_63eb,
        0x007c_3aed,
        0x0008_91b2,
        0x0063_6d80,
        0x004b_5568,
        0x00ef_4444,
        0x0010_b981,
        0x00d9_7706,
        0x003b_82f6,
        0x008b_5cf6,
        0x0006_b6d4,
        0x0094_a0b5,
    ]),
};

pub const BUILTIN_THEMES: &[BuiltinThemeMeta] = &[
    DEFAULT_DARK,
    DEFAULT_LIGHT,
    BuiltinThemeMeta {
        id: "creso-obsidian",
        name: "Creso Obsidian",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x0009_0b10, 0x00e6_edf7, 0x00c0_84fc, 0x005e_ead4],
        active_tab_accent: Some(0x00a7_8bfa),
        ansi: TerminalAnsiPalette([
            0x001e_2433,
            0x00f8_7171,
            0x0034_d399,
            0x00fb_bf24,
            0x0060_a5fa,
            0x00c0_84fc,
            0x0022_d3ee,
            0x00cf_d8e8,
            0x006b_7a9a,
            0x00fc_a5a5,
            0x006e_e7b7,
            0x00fd_e68a,
            0x0093_c5fd,
            0x00d8_b4fe,
            0x0067_e8f9,
            0x00f8_fafc,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-neon-noir",
        name: "Creso Neon Noir",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x000c_0a14, 0x00f0_e8ff, 0x00ff_6ac1, 0x005e_f2a8],
        active_tab_accent: Some(0x00f4_72b6),
        ansi: TerminalAnsiPalette([
            0x0021_1933,
            0x00ff_5c7c,
            0x004a_de80,
            0x00fd_e073,
            0x007a_a2ff,
            0x00ff_6ac1,
            0x0038_e8ff,
            0x00e3_d7fa,
            0x0085_70a6,
            0x00ff_859d,
            0x0086_efac,
            0x00fe_f08a,
            0x00a5_bfff,
            0x00ff_99d6,
            0x007e_f2ff,
            0x00ff_ffff,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-espresso",
        name: "Creso Espresso",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x0017_1311, 0x00ec_e2d6, 0x00e0_7a7a, 0x009e_c488],
        active_tab_accent: Some(0x00e0_8a4b),
        ansi: TerminalAnsiPalette([
            0x002a_211d,
            0x00e0_6c65,
            0x008f_b878,
            0x00e5_b567,
            0x007a_a8c7,
            0x00c9_92c9,
            0x007e_c4b6,
            0x00df_d2c3,
            0x008d_7b6c,
            0x00ed_8b85,
            0x00a8_cf93,
            0x00f0_ca86,
            0x0098_c1db,
            0x00de_b0de,
            0x009c_d9cd,
            0x00f7_efe6,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-forest",
        name: "Creso Forest",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x000e_1513, 0x00dc_e8e2, 0x00f0_8a7e, 0x006e_e7b7],
        active_tab_accent: Some(0x0034_d399),
        ansi: TerminalAnsiPalette([
            0x001a_2824,
            0x00f0_7178,
            0x0034_d399,
            0x00e5_c07b,
            0x006c_b6eb,
            0x00c7_92ea,
            0x005e_ead4,
            0x00cd_e0d7,
            0x0064_867a,
            0x00f5_9298,
            0x006e_e7b7,
            0x00f0_d39a,
            0x0094_ccf2,
            0x00da_b2f2,
            0x0099_f6e4,
            0x00ee_f7f2,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-arctic",
        name: "Creso Arctic",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x001a_202c, 0x00e2_e8f0, 0x008c_b8ff, 0x007f_d4c9],
        active_tab_accent: Some(0x005c_c8ff),
        ansi: TerminalAnsiPalette([
            0x0026_3040,
            0x00ef_7b83,
            0x007f_d4a8,
            0x00eb_d086,
            0x007a_a8f8,
            0x00c7_a8e8,
            0x007f_d4c9,
            0x00d5_dee9,
            0x007a_89a1,
            0x00f5_9ca2,
            0x00a2_e3c2,
            0x00f4_dfaa,
            0x00a3_c4fa,
            0x00db_c4f2,
            0x00a3_e6dd,
            0x00f8_fafc,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-sakura-night",
        name: "Creso Sakura Night",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x0016_121b, 0x00ef_e7f3, 0x00f2_9cb8, 0x008f_d9b6],
        active_tab_accent: Some(0x00f2_9cb8),
        ansi: TerminalAnsiPalette([
            0x0026_1f30,
            0x00f0_7b8a,
            0x008f_d9b6,
            0x00f4_d1a0,
            0x009e_c5f8,
            0x00f2_9cb8,
            0x009e_d8e8,
            0x00e1_d5e8,
            0x0089_779b,
            0x00f7_9da9,
            0x00b2_e8ce,
            0x00f8_e0be,
            0x00bd_d8fb,
            0x00f7_bacc,
            0x00bc_e7f2,
            0x00fb_f7fd,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-graphite",
        name: "Creso Graphite",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x0014_1414, 0x00e8_e8e8, 0x00f9_7316, 0x00a7_d3a6],
        active_tab_accent: Some(0x00f9_7316),
        ansi: TerminalAnsiPalette([
            0x0026_2626,
            0x00ef_6b6b,
            0x007b_c98f,
            0x00e8_b954,
            0x007e_b6e6,
            0x00c9_9ce6,
            0x007e_c9c9,
            0x00d4_d4d4,
            0x007f_7f7f,
            0x00f5_8e8e,
            0x009c_d9ac,
            0x00f2_cd7c,
            0x00a1_ccf0,
            0x00db_b9f0,
            0x00a1_dcdc,
            0x00fa_fafa,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-abyssal",
        name: "Creso Abyssal",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x000a_1524, 0x00df_eaf7, 0x00ff_7e75, 0x004f_d1c5],
        active_tab_accent: Some(0x00f5_b841),
        ansi: TerminalAnsiPalette([
            0x0015_273d,
            0x00ff_7e75,
            0x0034_d399,
            0x00f5_b841,
            0x0060_a5fa,
            0x00c4_b5fd,
            0x004f_d1c5,
            0x00cd_ddf0,
            0x0065_81a3,
            0x00ff_a29b,
            0x006e_e7b7,
            0x00f9_d078,
            0x0093_c5fd,
            0x00dd_d6fe,
            0x0081_e6d9,
            0x00f2_f8ff,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-carbon-hc",
        name: "Creso Carbon High Contrast",
        appearance: ThemeAppearance::Dark,
        category: ThemeCategory::Dark,
        preview_swatches: [0x0000_0000, 0x00f7_f9fc, 0x00ff_8585, 0x00d8_a6ff],
        active_tab_accent: Some(0x004d_a6ff),
        ansi: TerminalAnsiPalette([
            0x003c_4657,
            0x00ff_6b6b,
            0x003e_e67b,
            0x00ff_d147,
            0x004d_a6ff,
            0x00d8_a6ff,
            0x005c_e1ff,
            0x00e6_edf5,
            0x0073_8096,
            0x00ff_9494,
            0x0075_f5a4,
            0x00ff_e07d,
            0x0085_c7ff,
            0x00e8_c9ff,
            0x0094_ecff,
            0x00ff_ffff,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-paper",
        name: "Creso Paper",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Light,
        preview_swatches: [0x00fa_f7f2, 0x0026_221e, 0x00b5_3c3c, 0x002f_7349],
        active_tab_accent: Some(0x00c2_5938),
        ansi: TerminalAnsiPalette([
            0x002e_2924,
            0x00c4_3e3e,
            0x002f_7a4d,
            0x00a8_6b14,
            0x002d_6496,
            0x007b_439c,
            0x002c_6870,
            0x0073_6a5e,
            0x0059_5148,
            0x00d9_5555,
            0x003d_9460,
            0x00c2_7f1d,
            0x003d_7db5,
            0x0094_59b8,
            0x003a_828c,
            0x009c_9284,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-matcha-light",
        name: "Creso Matcha Light",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Light,
        preview_swatches: [0x00f4_f7f4, 0x001d_2922, 0x008c_3568, 0x001e_6e50],
        active_tab_accent: Some(0x0023_7a57),
        ansi: TerminalAnsiPalette([
            0x0022_3027,
            0x00c2_3b49,
            0x0023_7a57,
            0x009e_6712,
            0x001d_5d7a,
            0x008c_3568,
            0x001f_6f78,
            0x005d_7365,
            0x0048_5c50,
            0x00d9_5260,
            0x002e_966c,
            0x00ba_7c1c,
            0x002a_7596,
            0x00a8_4880,
            0x002a_8b96,
            0x0086_9c8e,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-linen",
        name: "Creso Linen",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Matte,
        preview_swatches: [0x00e8_e1d5, 0x002b_251f, 0x00a6_352e, 0x0025_613b],
        active_tab_accent: Some(0x00b3_4a28),
        ansi: TerminalAnsiPalette([
            0x0031_2a23,
            0x00b3_3434,
            0x0027_643e,
            0x008f_570e,
            0x0021_5580,
            0x006d_388a,
            0x001e_5b63,
            0x0063_5a4e,
            0x0052_4a40,
            0x00c9_4646,
            0x0032_7a4d,
            0x00a8_6814,
            0x002e_6b9e,
            0x0085_48a6,
            0x0029_717a,
            0x0085_7b6c,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-mist",
        name: "Creso Mist",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Matte,
        preview_swatches: [0x00dd_e3ea, 0x001c_2430, 0x009e_2248, 0x000e_5c73],
        active_tab_accent: Some(0x003b_4cc0),
        ansi: TerminalAnsiPalette([
            0x0022_2b38,
            0x00b5_2836,
            0x0018_6e51,
            0x008f_4e0c,
            0x0024_52b3,
            0x0068_35b3,
            0x000e_647a,
            0x0053_6073,
            0x0043_4f61,
            0x00cc_3b49,
            0x0020_8563,
            0x00a8_6114,
            0x0035_68cc,
            0x007d_4ac9,
            0x0017_7b94,
            0x0073_8196,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-sage",
        name: "Creso Sage",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Matte,
        preview_swatches: [0x00dc_e4dc, 0x001b_2720, 0x0080_2b5d, 0x0018_5c42],
        active_tab_accent: Some(0x001e_6b4d),
        ansi: TerminalAnsiPalette([
            0x0020_2e25,
            0x00ad_313f,
            0x001d_664a,
            0x0087_540f,
            0x001b_4e6b,
            0x0080_2b5d,
            0x0018_5d66,
            0x004f_6356,
            0x0040_5246,
            0x00c4_4351,
            0x0026_805d,
            0x00a1_6718,
            0x0026_6485,
            0x0099_3c73,
            0x0023_7580,
            0x006f_8577,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-dusk-rose",
        name: "Creso Dusk Rose",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Matte,
        preview_swatches: [0x00e2_dbe3, 0x0026_1f2b, 0x0096_2450, 0x0018_5c52],
        active_tab_accent: Some(0x0099_3366),
        ansi: TerminalAnsiPalette([
            0x002d_2533,
            0x00ad_2b45,
            0x001a_6156,
            0x008a_4d12,
            0x0026_448a,
            0x006b_3194,
            0x001c_586b,
            0x005f_5466,
            0x004d_4354,
            0x00c4_3d58,
            0x0024_786b,
            0x00a3_5e1a,
            0x0036_58a6,
            0x0083_43b0,
            0x0027_6e85,
            0x007d_7085,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-e-ink",
        name: "Creso E-Ink",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Matte,
        preview_swatches: [0x00da_dad6, 0x001f_2020, 0x008f_3224, 0x0021_5437],
        active_tab_accent: Some(0x002f_5475),
        ansi: TerminalAnsiPalette([
            0x0025_2626,
            0x009e_2e2e,
            0x0023_593a,
            0x0080_4e10,
            0x0025_4b6e,
            0x0064_3680,
            0x0023_4e59,
            0x0057_5957,
            0x0048_4a48,
            0x00b5_3e3e,
            0x002d_704a,
            0x0099_6018,
            0x0032_628f,
            0x007c_489c,
            0x002f_6473,
            0x0075_7874,
        ]),
    },
    BuiltinThemeMeta {
        id: "creso-sand",
        name: "Creso Sand",
        appearance: ThemeAppearance::Light,
        category: ThemeCategory::Matte,
        preview_swatches: [0x00d4_cab9, 0x0026_2019, 0x0094_2b26, 0x001e_5232],
        active_tab_accent: Some(0x009e_4422),
        ansi: TerminalAnsiPalette([
            0x002c_251d,
            0x0099_2c28,
            0x0021_5435,
            0x007d_490a,
            0x001d_4a70,
            0x0061_2e7a,
            0x0018_4f57,
            0x0057_4e42,
            0x0047_3f35,
            0x00b3_3c37,
            0x002b_6b44,
            0x0096_5a12,
            0x002a_618f,
            0x0078_3d94,
            0x0024_6670,
            0x0073_6859,
        ]),
    },
];

#[cfg(test)]
mod tests {
    use super::{BUILTIN_THEMES, Rgb24, ThemeAppearance, ThemeCategory};
    use std::collections::BTreeSet;

    fn luminance(rgb: u32) -> f64 {
        let channel = |shift: u32| {
            let value = f64::from((rgb >> shift) & 0xff) / 255.0;
            if value <= 0.03928 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.0722f64.mul_add(
            channel(0),
            0.2126f64.mul_add(channel(16), 0.7152 * channel(8)),
        )
    }

    /// PowerShell and many command-line tools print text in "bright black".
    #[test]
    fn terminal_gray_is_readable_in_every_builtin() {
        for meta in BUILTIN_THEMES {
            let background = luminance(meta.preview_swatches[0]);
            let gray = luminance(meta.ansi.0[8]);
            let contrast = (background.max(gray) + 0.05) / (background.min(gray) + 0.05);
            assert!(contrast >= 4.5, "{}: {contrast:.2}", meta.id);
        }
    }

    #[test]
    fn appearance_selects_a_builtin_of_the_same_mode() -> Result<(), serde_json::Error> {
        for (wire, mode) in [
            ("\"dark\"", ThemeAppearance::Dark),
            ("\"light\"", ThemeAppearance::Light),
        ] {
            let appearance: ThemeAppearance = serde_json::from_str(wire)?;
            assert_eq!(appearance, mode);
            let mut defaults = BUILTIN_THEMES
                .iter()
                .filter(|meta| meta.id == mode.default_id());
            assert_eq!(defaults.next().map(|meta| meta.appearance), Some(mode));
            assert!(defaults.next().is_none());
        }
        assert!(serde_json::from_str::<ThemeAppearance>("\"sepia\"").is_err());
        Ok(())
    }

    #[test]
    fn category_roundtrips_and_matches_builtin_invariants() -> Result<(), serde_json::Error> {
        for (wire, expected, label) in [
            ("\"dark\"", ThemeCategory::Dark, "Dark"),
            ("\"light\"", ThemeCategory::Light, "Light"),
            ("\"matte\"", ThemeCategory::Matte, "Matte"),
        ] {
            let parsed: ThemeCategory = serde_json::from_str(wire)?;
            assert_eq!(parsed, expected);
            assert_eq!(parsed.label(), label);
        }
        assert_eq!(ThemeCategory::from_is_dark(true), ThemeCategory::Dark);
        assert_eq!(ThemeCategory::from_is_dark(false), ThemeCategory::Light);
        assert!(serde_json::from_str::<ThemeCategory>("\"frosted\"").is_err());

        let mut ids = BTreeSet::new();
        let mut names = BTreeSet::new();
        for meta in BUILTIN_THEMES {
            assert!(ids.insert(meta.id), "duplicate theme id {}", meta.id);
            assert!(
                names.insert(meta.name),
                "duplicate theme name {}",
                meta.name
            );
            if meta.category == ThemeCategory::Matte {
                assert_eq!(meta.appearance, ThemeAppearance::Light);
            }
        }
        let matte_count = BUILTIN_THEMES
            .iter()
            .filter(|meta| meta.category == ThemeCategory::Matte)
            .count();
        assert_eq!(matte_count, 6);
        Ok(())
    }

    #[test]
    fn rgb_deserializes_only_full_prefixed_hex_colors() -> Result<(), serde_json::Error> {
        let color: Rgb24 = serde_json::from_value("#01aBcD".into())?;
        assert_eq!(color.value(), 0x0001_abcd);
        for invalid in [
            "01abcd",
            "#abc",
            "#01abcdff",
            "#+1abcd",
            "#xxabcd",
            "#éabcd",
            " #01abcd",
        ] {
            assert!(
                serde_json::from_value::<Rgb24>(invalid.into()).is_err(),
                "{invalid}"
            );
        }
        Ok(())
    }
}
