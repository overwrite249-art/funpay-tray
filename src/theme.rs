//! Themes are plain data: colors, a wallpaper and a few shape settings.
//! They travel as JSON, so a theme can be copied, pasted and shared.
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

const fn hex(v: u32) -> Rgb {
    Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Rgb {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().trim_start_matches('#');
        (s.len() == 6 && s.is_ascii()).then(|| u32::from_str_radix(s, 16).ok().map(hex)).flatten()
    }

    pub fn mix(self, to: Rgb, t: f32) -> Rgb {
        let f = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * t).round() as u8;
        Rgb(f(self.0, to.0), f(self.1, to.1), f(self.2, to.2))
    }

    /// WCAG relative luminance.
    pub fn luminance(self) -> f32 {
        let f = |c: u8| {
            let c = f32::from(c) / 255.0;
            if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * f(self.0) + 0.7152 * f(self.1) + 0.0722 * f(self.2)
    }

    pub fn contrast(self, other: Rgb) -> f32 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// Black or white, whichever reads better on this color.
    pub fn ink(self) -> Rgb {
        let (dark, light) = (hex(0x14_12_18), hex(0xff_ff_ff));
        if self.contrast(dark) >= self.contrast(light) { dark } else { light }
    }
}

impl Serialize for Rgb {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(&format_args!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2))
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Rgb::parse(&s).ok_or_else(|| serde::de::Error::custom("expected a color like #1a2b3c"))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pattern {
    #[default]
    None,
    Dots,
    Grid,
    Waves,
    Rain,
}

impl Pattern {
    pub const ALL: [Pattern; 5] = [Self::None, Self::Dots, Self::Grid, Self::Waves, Self::Rain];
}

/// How a conversation is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Talk {
    /// Picture, name and time above the text, as on funpay.com.
    #[default]
    Site,
    /// Time, name and text in columns.
    Log,
    Bubbles,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    pub name: String,
    /// Window edge and side rail.
    pub base: Rgb,
    /// Lists and pages.
    pub panel: Rgb,
    /// Cards, fields and the selected row.
    pub raised: Rgb,
    pub line: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    /// My message bubbles.
    pub mine: Rgb,
    /// Their message bubbles.
    pub theirs: Rgb,
    pub wall_top: Rgb,
    pub wall_bottom: Rgb,
    pub pattern: Pattern,
    /// 0..1, how visible the pattern is.
    pub pattern_strength: f32,
    /// Optional picture behind the conversation.
    pub picture: String,
    /// 0..1, how much the picture is dimmed towards the wallpaper color.
    pub picture_dim: f32,
    pub radius: f32,
    pub scale: f32,
    pub mono: bool,
    pub talk: Talk,
    /// Round pictures of people instead of square ones.
    pub round: bool,
    /// Raised and sunken edges, like software used to have.
    pub bevel: bool,
    pub motion: bool,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: "Classic".into(),
            base: hex(0xff_ff_ff),
            panel: hex(0xff_ff_ff),
            raised: hex(0xf3_f4_f6),
            line: hex(0xe2_e4_e8),
            text: hex(0x22_22_22),
            muted: hex(0x69_6d_73),
            accent: hex(0x2f_74_c0),
            mine: hex(0xf3_f4_f6),
            theirs: hex(0xff_ff_ff),
            wall_top: hex(0xff_ff_ff),
            wall_bottom: hex(0xff_ff_ff),
            pattern: Pattern::None,
            pattern_strength: 0.35,
            picture: String::new(),
            picture_dim: 0.75,
            radius: 4.0,
            scale: 1.0,
            mono: false,
            talk: Talk::Site,
            round: true,
            bevel: false,
            motion: true,
        }
    }
}

impl Theme {
    pub fn presets() -> Vec<Theme> {
        // base, panel, raised, line, text, muted, accent, mine, theirs, wall top, wall bottom
        let t = |name: &str, c: [u32; 11], radius| Theme {
            name: name.into(),
            base: hex(c[0]),
            panel: hex(c[1]),
            raised: hex(c[2]),
            line: hex(c[3]),
            text: hex(c[4]),
            muted: hex(c[5]),
            accent: hex(c[6]),
            mine: hex(c[7]),
            theirs: hex(c[8]),
            wall_top: hex(c[9]),
            wall_bottom: hex(c[10]),
            radius,
            ..Theme::default()
        };
        vec![
            Theme::default(),
            t(
                "Classic dark",
                [0x1d1f22, 0x1d1f22, 0x2a2d31, 0x36393e, 0xe8e9eb, 0x9a9fa6, 0x6fadf0, 0x272a2e, 0x1d1f22, 0x1d1f22, 0x1d1f22],
                4.0,
            ),
            Theme {
                talk: Talk::Log,
                round: false,
                ..t(
                    "Graphite",
                    [
                        0x202223, 0x27292a, 0x333638, 0x3f4345, 0xe9eaea, 0xa2a7a9, 0xf0b93a, 0x2f3234, 0x27292a, 0x27292a,
                        0x27292a,
                    ],
                    3.0,
                )
            },
            t(
                "Black",
                [0x000000, 0x000000, 0x191919, 0x2b2b2b, 0xe6e6e6, 0x969696, 0xf0b93a, 0x121212, 0x000000, 0x000000, 0x000000],
                0.0,
            ),
            Theme {
                bevel: true,
                talk: Talk::Log,
                round: false,
                ..t(
                    "Olive 2004",
                    [
                        0x3e4637, 0x4c5844, 0x566549, 0x282e22, 0xeef1e7, 0xdae2d0, 0xe3d16a, 0x434e3c, 0x4c5844, 0x3e4637,
                        0x3e4637,
                    ],
                    0.0,
                )
            },
            Theme {
                talk: Talk::Bubbles,
                ..t(
                    "Messenger 2007",
                    [
                        0xb9cde3, 0xeef4fa, 0xd9e6f3, 0xa3bbd4, 0x14263a, 0x48607a, 0x1d5fa8, 0xd2e5fa, 0xffffff, 0xffffff,
                        0xe3edf7,
                    ],
                    4.0,
                )
            },
            t(
                "Harbor",
                [0x0f2e33, 0x143a40, 0x1e4c53, 0x2a5c63, 0xe7f0ee, 0x9dbdbc, 0xf2c55c, 0x194349, 0x143a40, 0x143a40, 0x143a40],
                5.0,
            ),
            Theme {
                talk: Talk::Bubbles,
                pattern: Pattern::Dots,
                ..t(
                    "Raspberry",
                    [
                        0xf3c9d6, 0xfdf0f4, 0xf9dfe7, 0xe8b4c4, 0x3a1220, 0x7d4a5b, 0xb01b52, 0xf7c4d4, 0xffffff, 0xfbe4eb,
                        0xfbe4eb,
                    ],
                    12.0,
                )
            },
            Theme {
                mono: true,
                talk: Talk::Log,
                round: false,
                ..t(
                    "Terminal",
                    [
                        0x030603, 0x060b06, 0x112011, 0x1d351d, 0xb4f0ab, 0x6cab67, 0x5dff6a, 0x0c180c, 0x060b06, 0x060b06,
                        0x060b06,
                    ],
                    0.0,
                )
            },
        ]
    }

    /// How much a buyer has ordered, in the colors every player already knows
    /// from item rarity. `None` until the first order.
    pub fn rank(&self, orders: u32) -> Option<Rgb> {
        let tier = match orders {
            0 => return None,
            1 => 0,
            2..=4 => 1,
            5..=9 => 2,
            _ => 3,
        };
        const ON_DARK: [Rgb; 4] = [hex(0x63_d4_71), hex(0x62_b2_ff), hex(0xc9_98_ff), hex(0xff_a0_4a)];
        const ON_LIGHT: [Rgb; 4] = [hex(0x16_70_28), hex(0x15_57_b0), hex(0x74_2f_c4), hex(0xa1_44_00)];
        let mut color = if self.dark() { ON_DARK[tier] } else { ON_LIGHT[tier] };
        // On mid-tone backgrounds, move towards the text color until readable.
        while color.contrast(self.panel) < 4.5 && color.contrast(self.text) > 1.1 {
            color = color.mix(self.text, 0.15);
        }
        Some(color)
    }

    /// The name to show; built-in themes have translated ones.
    pub fn label(&self) -> &str {
        use crate::i18n::t;
        match self.name.as_str() {
            "Classic" => t("Classic", "Класична"),
            "Classic dark" => t("Classic dark", "Класична темна"),
            "Graphite" => t("Graphite", "Графіт"),
            "Black" => t("Black", "Чорна"),
            "Olive 2004" => t("Olive 2004", "Олива 2004"),
            "Messenger 2007" => t("Messenger 2007", "Месенджер 2007"),
            "Harbor" => t("Harbor", "Гавань"),
            "Raspberry" => t("Raspberry", "Малина"),
            "Terminal" => t("Terminal", "Термінал"),
            own => own,
        }
    }

    pub fn is_preset(name: &str) -> bool {
        Self::presets().iter().any(|p| p.name == name)
    }

    pub fn dark(&self) -> bool {
        self.panel.luminance() < 0.25
    }

    pub fn to_code(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_code(s: &str) -> Option<Theme> {
        let v: serde_json::Value = serde_json::from_str(s.trim()).ok()?;
        // Any JSON object would deserialize thanks to the defaults; ask for real theme keys.
        v.get("accent").and(v.get("panel"))?;
        let mut t: Theme = serde_json::from_value(v).ok()?;
        t.tidy();
        Some(t)
    }

    /// Keeps values from hand-edited or shared themes in a usable range.
    pub fn tidy(&mut self) {
        let fix = |v: &mut f32, lo: f32, hi: f32, d: f32| *v = if v.is_finite() { v.clamp(lo, hi) } else { d };
        fix(&mut self.pattern_strength, 0.0, 1.0, 0.3);
        fix(&mut self.picture_dim, 0.0, 1.0, 0.5);
        fix(&mut self.radius, 0.0, 24.0, 12.0);
        fix(&mut self.scale, 0.8, 1.5, 1.0);
        self.name = self.name.trim().chars().take(32).collect();
        if self.name.is_empty() {
            self.name = crate::i18n::t("Theme", "Тема").into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_readable() {
        for t in Theme::presets() {
            for (what, fg, bg) in [
                ("text/panel", t.text, t.panel),
                ("text/raised", t.text, t.raised),
                ("text/mine", t.text, t.mine),
                ("text/theirs", t.text, t.theirs),
                ("muted/panel", t.muted, t.panel),
                ("muted/raised", t.muted, t.raised),
                ("accent/panel", t.accent, t.panel),
                ("ink/accent", t.accent.ink(), t.accent),
                ("rank 1", t.rank(1).unwrap(), t.panel),
                ("rank 2", t.rank(2).unwrap(), t.panel),
                ("rank 5", t.rank(5).unwrap(), t.panel),
                ("rank 10", t.rank(10).unwrap(), t.panel),
            ] {
                assert!(fg.contrast(bg) >= 4.5, "{} {what}: {:.2}", t.name, fg.contrast(bg));
            }
        }
    }

    #[test]
    fn codes_round_trip() {
        for t in Theme::presets() {
            assert_eq!(Theme::from_code(&t.to_code()), Some(t));
        }
        assert!(Theme::from_code("{}").is_none());
        assert!(Theme::from_code("hello").is_none());
        let odd = Theme::from_code(r##"{"accent":"#ff0000","panel":"#000000","radius":900,"name":" "}"##).unwrap();
        assert_eq!((odd.radius, odd.name.as_str()), (24.0, "Theme"));
    }
}
