//! Cover templates: a set of layers placed in one click. The title's words
//! always carry over; a person slot takes whoever the user picked for
//! covers, and is left out when they picked no one.

use cap_project::{
    CoverLayer, CoverLayerKind, CoverPersonaRef, LayerPose, TextAlign, TextBackgroundStyle,
    TitleCardBackground, TitleCardSubjectSide, XY,
};
use gpui::{AsyncWindowContext, Context, Window};

use crate::{
    editor_window::EditorWindow,
    i18n::tr,
    personas::{self, Expression, Persona},
};

const STORE_SECTION: &str = "capwise_cover";

/// Who a generated cover or a template puts on the cover.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverPersona {
    #[default]
    Hanfu,
    Mine,
    None,
}

/// Target platform safe-zone guide drawn over the cover preview canvas
/// (never baked into exported video or PNGs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverSafeZone {
    #[default]
    Off,
    YouTube,
    Bilibili,
    Xiaohongshu,
    WeChatChannels,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SafeZoneGuideRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub is_crop_frame: bool,
    pub label: Option<&'static str>,
}

impl CoverSafeZone {
    const ALL: [Self; 5] = [
        Self::Off,
        Self::YouTube,
        Self::Bilibili,
        Self::Xiaohongshu,
        Self::WeChatChannels,
    ];
    const PLATFORMS: [Self; 4] = [
        Self::YouTube,
        Self::Bilibili,
        Self::Xiaohongshu,
        Self::WeChatChannels,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::YouTube => "youtube",
            Self::Bilibili => "bilibili",
            Self::Xiaohongshu => "xiaohongshu",
            Self::WeChatChannels => "wechat_channels",
        }
    }

    pub(crate) fn load() -> Self {
        crate::store::store_string(STORE_SECTION, "safe_zone")
            .and_then(|key| Self::ALL.into_iter().find(|value| value.key() == key))
            .unwrap_or_default()
    }

    pub(crate) fn save(self) {
        crate::store::set_store_setting(STORE_SECTION, "safe_zone", self.key().into());
        if self != Self::Off {
            crate::store::set_store_setting(STORE_SECTION, "last_safe_zone", self.key().into());
        }
    }

    pub(crate) fn last_platform() -> Self {
        crate::store::store_string(STORE_SECTION, "last_safe_zone")
            .and_then(|key| Self::PLATFORMS.into_iter().find(|value| value.key() == key))
            .unwrap_or_else(|| {
                if crate::i18n::current() == crate::i18n::Locale::ZhCn {
                    Self::Bilibili
                } else {
                    Self::YouTube
                }
            })
    }

    pub(crate) fn is_enabled(self) -> bool {
        self != Self::Off
    }

    pub(crate) fn toggle() -> Self {
        let next = if Self::load().is_enabled() {
            Self::Off
        } else {
            Self::last_platform()
        };
        next.save();
        next
    }

    #[cfg(test)]
    pub(crate) fn all() -> [Self; 5] {
        Self::ALL
    }

    pub(crate) fn platforms() -> [Self; 4] {
        Self::PLATFORMS
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Off => tr::editor::cover_templates::safe_zone_off(),
            Self::YouTube => tr::editor::cover_templates::safe_zone_youtube(),
            Self::Bilibili => tr::editor::cover_templates::safe_zone_bilibili(),
            Self::Xiaohongshu => tr::editor::cover_templates::safe_zone_xiaohongshu(),
            Self::WeChatChannels => tr::editor::cover_templates::safe_zone_wechat(),
        }
    }

    pub(crate) fn hint(self) -> Option<&'static str> {
        match self {
            Self::Off => None,
            Self::YouTube => Some(tr::editor::cover_templates::safe_zone_youtube_hint()),
            Self::Bilibili => Some(tr::editor::cover_templates::safe_zone_bilibili_hint()),
            Self::Xiaohongshu => Some(tr::editor::cover_templates::safe_zone_xiaohongshu_hint()),
            Self::WeChatChannels => Some(tr::editor::cover_templates::safe_zone_wechat_hint()),
        }
    }

    /// Safe outer margins `(mx, my)` used as magnetic snap lines when dragging.
    pub(crate) fn margins(self) -> Option<(f64, f64)> {
        match self {
            Self::Off => None,
            Self::YouTube => Some((0.05, 0.06)),
            Self::Bilibili => Some((0.05, 0.06)),
            Self::Xiaohongshu => Some((0.07, 0.09)),
            Self::WeChatChannels => Some((0.08, 0.15)),
        }
    }

    /// Danger zones (UI chrome / crop strips) and focal crop frames in normalised
    /// canvas coordinates.
    pub(crate) fn guides(self, output: (u32, u32)) -> Vec<SafeZoneGuideRect> {
        let aspect = f64::from(output.0.max(1)) / f64::from(output.1.max(1));
        match self {
            Self::Off => Vec::new(),
            Self::YouTube => vec![
                SafeZoneGuideRect {
                    x: 0.05,
                    y: 0.06,
                    w: 0.90,
                    h: 0.88,
                    is_crop_frame: true,
                    label: None,
                },
                SafeZoneGuideRect {
                    x: 0.82,
                    y: 0.85,
                    w: 0.18,
                    h: 0.15,
                    is_crop_frame: false,
                    label: Some(tr::editor::cover_templates::zone_duration()),
                },
            ],
            Self::Bilibili => vec![
                SafeZoneGuideRect {
                    x: 0.0,
                    y: 0.84,
                    w: 1.0,
                    h: 0.16,
                    is_crop_frame: false,
                    label: Some(tr::editor::cover_templates::zone_stats_bar()),
                },
                SafeZoneGuideRect {
                    x: 0.05,
                    y: 0.05,
                    w: 0.90,
                    h: 0.79,
                    is_crop_frame: true,
                    label: None,
                },
            ],
            Self::Xiaohongshu => vec![
                SafeZoneGuideRect {
                    x: 0.0,
                    y: 0.0,
                    w: 1.0,
                    h: 0.08,
                    is_crop_frame: false,
                    label: None,
                },
                SafeZoneGuideRect {
                    x: 0.0,
                    y: 0.90,
                    w: 1.0,
                    h: 0.10,
                    is_crop_frame: false,
                    label: Some(tr::editor::cover_templates::zone_feed_bar()),
                },
                SafeZoneGuideRect {
                    x: 0.07,
                    y: 0.08,
                    w: 0.86,
                    h: 0.82,
                    is_crop_frame: true,
                    label: None,
                },
            ],
            Self::WeChatChannels => {
                let (sq_w, sq_h) = if aspect >= 1.0 {
                    ((1.0 / aspect).clamp(0.2, 1.0), 1.0)
                } else {
                    (1.0, aspect.clamp(0.2, 1.0))
                };
                vec![
                    SafeZoneGuideRect {
                        x: 0.0,
                        y: 0.0,
                        w: 1.0,
                        h: 0.15,
                        is_crop_frame: false,
                        label: None,
                    },
                    SafeZoneGuideRect {
                        x: 0.0,
                        y: 0.82,
                        w: 1.0,
                        h: 0.18,
                        is_crop_frame: false,
                        label: Some(tr::editor::cover_templates::zone_wechat_chrome()),
                    },
                    SafeZoneGuideRect {
                        x: (1.0 - sq_w) * 0.5,
                        y: (1.0 - sq_h) * 0.5,
                        w: sq_w,
                        h: sq_h,
                        is_crop_frame: true,
                        label: Some(tr::editor::cover_templates::zone_profile_square()),
                    },
                ]
            }
        }
    }
}

/// How a generated cover is made: a plain background under our own layers,
/// or one finished image with the title and person painted in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverMode {
    #[default]
    Collage,
    Painted,
}

impl CoverPersona {
    const ALL: [Self; 3] = [Self::Hanfu, Self::Mine, Self::None];

    fn key(self) -> &'static str {
        match self {
            Self::Hanfu => "hanfu",
            Self::Mine => "mine",
            Self::None => "none",
        }
    }

    pub(crate) fn load() -> Self {
        crate::store::store_string(STORE_SECTION, "persona")
            .and_then(|key| Self::ALL.into_iter().find(|value| value.key() == key))
            .unwrap_or_default()
    }

    pub(crate) fn save(self) {
        crate::store::set_store_setting(STORE_SECTION, "persona", self.key().into());
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Hanfu => tr::editor::cover_templates::persona_hanfu(),
            Self::Mine => tr::editor::cover_templates::persona_mine(),
            Self::None => tr::editor::cover_templates::persona_none(),
        }
    }

    pub(crate) fn all() -> [Self; 3] {
        Self::ALL
    }

    /// The persona this choice stands for, when it has any poses.
    pub(crate) fn persona(self, personas: &[Persona]) -> Option<Persona> {
        let id = match self {
            Self::Hanfu => personas.iter().find(|persona| persona.builtin)?.id.clone(),
            Self::Mine => personas::PRIVATE_ID.to_owned(),
            Self::None => return None,
        };
        personas
            .iter()
            .find(|persona| persona.id == id && !persona.manifest.poses.is_empty())
            .cloned()
    }
}

impl CoverMode {
    pub(crate) fn load() -> Self {
        match crate::store::store_string(STORE_SECTION, "mode").as_deref() {
            Some("painted") => Self::Painted,
            _ => Self::Collage,
        }
    }

    pub(crate) fn save(self) {
        let key = match self {
            Self::Collage => "collage",
            Self::Painted => "painted",
        };
        crate::store::set_store_setting(STORE_SECTION, "mode", key.into());
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SilkPreset {
    pub id: &'static str,
    name: fn() -> &'static str,
    pub stops: [u32; 5],
    pub is_dark: bool,
    pub direction: f32,
    pub flow_scale: f32,
    pub flow_strength: f32,
    pub curvature: f32,
    pub relief: f32,
    pub light: f32,
    pub shade: f32,
    pub grain: f32,
    pub seed: u32,
}

impl SilkPreset {
    pub(crate) fn label(&self) -> &'static str {
        (self.name)()
    }

    pub(crate) fn to_config(&self) -> cap_project::AnimatedGradientConfig {
        let color_stops = self
            .stops
            .iter()
            .enumerate()
            .map(|(i, hex)| cap_project::AnimatedGradientStop {
                color: [
                    ((hex >> 16) & 0xFF) as u16,
                    ((hex >> 8) & 0xFF) as u16,
                    (hex & 0xFF) as u16,
                ],
                position: (i as f32) * 25.0,
            })
            .collect();
        cap_project::AnimatedGradientConfig {
            color_stops,
            direction: self.direction,
            flow_scale: self.flow_scale,
            flow_strength: self.flow_strength,
            curvature: self.curvature,
            detail: 2.0,
            relief: self.relief,
            light: self.light,
            shade: self.shade,
            ripples: 100.0,
            grain_amount: self.grain,
            grain_size: 1.0,
            exposure: 0.0,
            contrast: if self.is_dark { 102.0 } else { 101.0 },
            vibrance: 100.0,
            motion_speed: 0.0,
            seed: self.seed,
        }
        .normalized()
    }

    pub(crate) fn preview_hex(&self) -> (u32, u32, u32) {
        (self.stops[0], self.stops[2], self.stops[4])
    }
}

pub(crate) const SILK_PRESETS: &[SilkPreset] = &[
    SilkPreset {
        id: "studio_obsidian",
        name: tr::editor::cover_templates::silk_studio_obsidian,
        stops: [0x111214, 0x17181C, 0x1E2026, 0x15161A, 0x0C0D0F],
        is_dark: true,
        direction: 135.0,
        flow_scale: 0.85,
        flow_strength: 22.0,
        curvature: 42.0,
        relief: 8.0,
        light: 4.0,
        shade: 18.0,
        grain: 1.5,
        seed: 3,
    },
    SilkPreset {
        id: "studio_slate",
        name: tr::editor::cover_templates::silk_studio_slate,
        stops: [0x14171C, 0x1D222B, 0x262D38, 0x1B2028, 0x0F1216],
        is_dark: true,
        direction: 125.0,
        flow_scale: 0.85,
        flow_strength: 24.0,
        curvature: 40.0,
        relief: 9.0,
        light: 4.0,
        shade: 18.0,
        grain: 1.5,
        seed: 7,
    },
    SilkPreset {
        id: "studio_warm",
        name: tr::editor::cover_templates::silk_studio_warm,
        stops: [0x171412, 0x221C18, 0x2D241E, 0x1E1915, 0x110E0C],
        is_dark: true,
        direction: 140.0,
        flow_scale: 0.85,
        flow_strength: 22.0,
        curvature: 38.0,
        relief: 8.0,
        light: 4.0,
        shade: 16.0,
        grain: 1.5,
        seed: 12,
    },
    SilkPreset {
        id: "apple_silver",
        name: tr::editor::cover_templates::silk_apple_silver,
        stops: [0xF7F7F8, 0xEFEFF1, 0xE6E7EB, 0xF2F2F4, 0xFAFAFB],
        is_dark: false,
        direction: 135.0,
        flow_scale: 0.8,
        flow_strength: 16.0,
        curvature: 30.0,
        relief: 6.0,
        light: 2.0,
        shade: 8.0,
        grain: 0.0,
        seed: 17,
    },
    SilkPreset {
        id: "warm_paper",
        name: tr::editor::cover_templates::silk_warm_paper,
        stops: [0xF6F1E7, 0xEFE8DA, 0xE7DEC9, 0xF1EBDF, 0xFAF7F1],
        is_dark: false,
        direction: 120.0,
        flow_scale: 0.8,
        flow_strength: 18.0,
        curvature: 32.0,
        relief: 6.0,
        light: 2.0,
        shade: 8.0,
        grain: 2.0,
        seed: 21,
    },
    SilkPreset {
        id: "mist_grey",
        name: tr::editor::cover_templates::silk_mist_grey,
        stops: [0xE8E9EC, 0xDCDDE2, 0xD2D4DA, 0xE2E3E7, 0xF0F1F3],
        is_dark: false,
        direction: 130.0,
        flow_scale: 0.8,
        flow_strength: 18.0,
        curvature: 32.0,
        relief: 6.0,
        light: 2.0,
        shade: 9.0,
        grain: 1.0,
        seed: 27,
    },
    SilkPreset {
        id: "editorial_yellow",
        name: tr::editor::cover_templates::silk_editorial_yellow,
        stops: [0xF5C518, 0xF2BE0F, 0xE5AD08, 0xF4C214, 0xFAD34B],
        is_dark: false,
        direction: 135.0,
        flow_scale: 0.8,
        flow_strength: 18.0,
        curvature: 34.0,
        relief: 6.0,
        light: 2.0,
        shade: 8.0,
        grain: 0.5,
        seed: 31,
    },
    SilkPreset {
        id: "deep_navy",
        name: tr::editor::cover_templates::silk_deep_navy,
        stops: [0x0A192F, 0x0F2544, 0x16345E, 0x0D203B, 0x071222],
        is_dark: true,
        direction: 135.0,
        flow_scale: 0.85,
        flow_strength: 26.0,
        curvature: 42.0,
        relief: 10.0,
        light: 4.0,
        shade: 18.0,
        grain: 1.0,
        seed: 37,
    },
    SilkPreset {
        id: "forest_green",
        name: tr::editor::cover_templates::silk_forest_green,
        stops: [0x0B241D, 0x103329, 0x174538, 0x0E2B23, 0x071A14],
        is_dark: true,
        direction: 125.0,
        flow_scale: 0.85,
        flow_strength: 24.0,
        curvature: 40.0,
        relief: 10.0,
        light: 4.0,
        shade: 18.0,
        grain: 1.0,
        seed: 41,
    },
    SilkPreset {
        id: "crimson_dark",
        name: tr::editor::cover_templates::silk_crimson_dark,
        stops: [0x24090B, 0x3A0E12, 0x54161B, 0x2E0B0E, 0x180507],
        is_dark: true,
        direction: 130.0,
        flow_scale: 0.85,
        flow_strength: 26.0,
        curvature: 42.0,
        relief: 12.0,
        light: 4.0,
        shade: 20.0,
        grain: 1.5,
        seed: 47,
    },
    SilkPreset {
        id: "bronze_dark",
        name: tr::editor::cover_templates::silk_bronze_dark,
        stops: [0x14120F, 0x211C14, 0x332A1C, 0x1C1811, 0x0D0B09],
        is_dark: true,
        direction: 135.0,
        flow_scale: 0.85,
        flow_strength: 24.0,
        curvature: 40.0,
        relief: 10.0,
        light: 4.0,
        shade: 18.0,
        grain: 1.5,
        seed: 53,
    },
    SilkPreset {
        id: "olive_studio",
        name: tr::editor::cover_templates::silk_olive_studio,
        stops: [0x171A15, 0x22271F, 0x2E352A, 0x1D211A, 0x10120E],
        is_dark: true,
        direction: 140.0,
        flow_scale: 0.85,
        flow_strength: 22.0,
        curvature: 38.0,
        relief: 8.0,
        light: 3.0,
        shade: 16.0,
        grain: 1.5,
        seed: 61,
    },
];

pub(crate) fn silk_preset(id: &str) -> &'static SilkPreset {
    SILK_PRESETS
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&SILK_PRESETS[0])
}

#[derive(Clone, Copy)]
pub(crate) struct MoodPalette {
    pub id: &'static str,
    name: fn() -> &'static str,
    pub silk_id: &'static str,
    pub swatch_a: &'static str,
    pub swatch_b: &'static str,
    pub ink: &'static str,
    pub sub: &'static str,
    pub accent: &'static str,
    pub accent_ink: &'static str,
    pub is_dark: bool,
}

impl MoodPalette {
    pub(crate) fn label(&self) -> &'static str {
        (self.name)()
    }
}

pub(crate) const MOOD_PALETTES: &[MoodPalette] = &[
    MoodPalette {
        id: "mkbhd_orange",
        name: tr::editor::cover_templates::mood_mkbhd_orange,
        silk_id: "studio_obsidian",
        swatch_a: "#111214",
        swatch_b: "#FF5A1F",
        ink: "#FFFFFF",
        sub: "#CBD5E1",
        accent: "#FF5A1F",
        accent_ink: "#FFFFFF",
        is_dark: true,
    },
    MoodPalette {
        id: "hetongxue_white",
        name: tr::editor::cover_templates::mood_hetongxue_white,
        silk_id: "apple_silver",
        swatch_a: "#F5F5F7",
        swatch_b: "#0066FF",
        ink: "#111318",
        sub: "#525866",
        accent: "#0066FF",
        accent_ink: "#FFFFFF",
        is_dark: false,
    },
    MoodPalette {
        id: "xiaolin_yellow",
        name: tr::editor::cover_templates::mood_xiaolin_yellow,
        silk_id: "editorial_yellow",
        swatch_a: "#F5C518",
        swatch_b: "#111111",
        ink: "#111111",
        sub: "#27272A",
        accent: "#111111",
        accent_ink: "#F5C518",
        is_dark: false,
    },
    MoodPalette {
        id: "obsidian_gold",
        name: tr::editor::cover_templates::mood_obsidian_gold,
        silk_id: "bronze_dark",
        swatch_a: "#14120F",
        swatch_b: "#E2B75B",
        ink: "#FAF7F0",
        sub: "#D4C5AA",
        accent: "#E2B75B",
        accent_ink: "#14120F",
        is_dark: true,
    },
    MoodPalette {
        id: "johnny_paper",
        name: tr::editor::cover_templates::mood_johnny_paper,
        silk_id: "warm_paper",
        swatch_a: "#F6F1E7",
        swatch_b: "#C82829",
        ink: "#181614",
        sub: "#57534E",
        accent: "#C82829",
        accent_ink: "#FFFFFF",
        is_dark: false,
    },
    MoodPalette {
        id: "tech_navy",
        name: tr::editor::cover_templates::mood_tech_navy,
        silk_id: "deep_navy",
        swatch_a: "#0A192F",
        swatch_b: "#38BDF8",
        ink: "#FFFFFF",
        sub: "#BAE6FD",
        accent: "#0EA5E9",
        accent_ink: "#FFFFFF",
        is_dark: true,
    },
    MoodPalette {
        id: "finance_green",
        name: tr::editor::cover_templates::mood_finance_green,
        silk_id: "forest_green",
        swatch_a: "#0B241D",
        swatch_b: "#EAB308",
        ink: "#F7F5EE",
        sub: "#A7F3D0",
        accent: "#EAB308",
        accent_ink: "#0B241D",
        is_dark: true,
    },
    MoodPalette {
        id: "cinema_crimson",
        name: tr::editor::cover_templates::mood_cinema_crimson,
        silk_id: "crimson_dark",
        swatch_a: "#24090B",
        swatch_b: "#F5C518",
        ink: "#FFFFFF",
        sub: "#FECACA",
        accent: "#F5C518",
        accent_ink: "#180507",
        is_dark: true,
    },
];

pub(crate) const SOLID_SWATCHES: &[&str] = &[
    "#111214", "#1A1D24", "#0A192F", "#0B241D", "#B91C1C", "#F5C518", "#F6F1E7", "#F4F4F6",
];

fn rgb_luminance(r: u8, g: u8, b: u8) -> f32 {
    (0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b)) / 255.0
}

pub(crate) fn hex_luminance(hex: &str) -> f32 {
    let raw = hex.trim().trim_start_matches('#');
    let value = if raw.len() == 3 {
        let mut expanded = String::with_capacity(6);
        for ch in raw.chars() {
            expanded.push(ch);
            expanded.push(ch);
        }
        u32::from_str_radix(&expanded, 16).unwrap_or(0x111214)
    } else {
        u32::from_str_radix(&raw[..raw.len().min(6)], 16).unwrap_or(0x111214)
    };
    rgb_luminance(
        ((value >> 16) & 0xFF) as u8,
        ((value >> 8) & 0xFF) as u8,
        (value & 0xFF) as u8,
    )
}

pub(crate) fn hex_is_dark(hex: &str) -> bool {
    hex_luminance(hex) < 0.45
}

pub(crate) fn background_is_dark(bg: &TitleCardBackground) -> bool {
    match bg {
        TitleCardBackground::Solid { color } => hex_is_dark(color),
        TitleCardBackground::Gradient { from, to, .. } => {
            (hex_luminance(from) + hex_luminance(to)) * 0.5 < 0.45
        }
        TitleCardBackground::Silk { config } => {
            if config.color_stops.is_empty() {
                return true;
            }
            let sum: f32 = config
                .color_stops
                .iter()
                .map(|stop| {
                    rgb_luminance(
                        stop.color[0].min(255) as u8,
                        stop.color[1].min(255) as u8,
                        stop.color[2].min(255) as u8,
                    )
                })
                .sum();
            sum / (config.color_stops.len() as f32) < 0.45
        }
        TitleCardBackground::ProjectImage { dim, scrim, .. } => *dim >= 0.25 || *scrim >= 0.35,
    }
}

pub(crate) fn image_bytes_is_dark(bytes: &[u8], dim: f32, scrim: f32) -> bool {
    let Ok(image) = image::load_from_memory(bytes) else {
        return true;
    };
    let thumb = image.thumbnail_exact(16, 16).to_rgb8();
    let count = thumb.pixels().len();
    if count == 0 {
        return true;
    }
    let sum: f32 = thumb
        .pixels()
        .map(|p| rgb_luminance(p[0], p[1], p[2]))
        .sum();
    let avg = sum / count as f32;
    let attenuated = avg * (1.0 - dim.clamp(0.0, 0.9)) * (1.0 - scrim.clamp(0.0, 0.9) * 0.45);
    attenuated < 0.46
}

pub(crate) fn adapt_cover_text_contrast(card: &mut cap_project::TitleCard, bg_is_dark: bool) {
    for layer in &mut card.layers {
        let is_title = matches!(layer.kind, CoverLayerKind::Title { .. });
        let Some(mut style) = layer.kind.text_style() else {
            continue;
        };
        if let Some(band_hex) = style.band.clone() {
            let band_lum = hex_luminance(&band_hex);
            if bg_is_dark && band_lum < 0.14 {
                style.band = Some("#FFFFFF".into());
                style.color = "#111318".into();
            } else if !bg_is_dark && band_lum > 0.86 {
                style.band = Some("#111318".into());
                style.color = "#FFFFFF".into();
            }
        } else {
            let text_lum = hex_luminance(&style.color);
            if bg_is_dark && text_lum < 0.42 {
                style.color = if is_title { "#FFFFFF" } else { "#E2E8F0" }.into();
                layer.shadow = Some(layer.shadow.unwrap_or(0.55).max(0.45));
            } else if !bg_is_dark && text_lum > 0.58 {
                style.color = if is_title { "#111318" } else { "#475569" }.into();
                layer.gradient_color = None;
                layer.glow = None;
                layer.shadow = None;
            }
        }
        layer.kind.set_text_style(style);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverTemplateCategory {
    #[default]
    All,
    Knowledge,
    TalkingHead,
    Versus,
    Editorial,
    Mine,
}

impl CoverTemplateCategory {
    pub(crate) const ALL: [Self; 6] = [
        Self::All,
        Self::Knowledge,
        Self::TalkingHead,
        Self::Versus,
        Self::Editorial,
        Self::Mine,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::All => tr::editor::cover_templates::cat_all(),
            Self::Knowledge => tr::editor::cover_templates::cat_knowledge(),
            Self::TalkingHead => tr::editor::cover_templates::cat_talking_head(),
            Self::Versus => tr::editor::cover_templates::cat_versus(),
            Self::Editorial => tr::editor::cover_templates::cat_editorial(),
            Self::Mine => tr::editor::cover_templates::mine(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct CoverTemplateBg {
    pub silk_id: &'static str,
}

#[derive(Clone, Copy)]
pub(crate) struct Style {
    pub color: &'static str,
    pub gradient_color: Option<&'static str>,
    pub stroke: Option<&'static str>,
    pub stroke_width: Option<f32>,
    pub band: Option<&'static str>,
    pub band_opacity: Option<f32>,
    pub background_style: Option<TextBackgroundStyle>,
    pub font: Option<&'static str>,
    pub font_weight: Option<f32>,
    pub italic: bool,
    pub align: Option<TextAlign>,
    pub shadow: Option<f32>,
    pub glow: Option<f32>,
    pub letter_spacing: Option<f32>,
    pub line_height: Option<f32>,
}

const WHITE_OUTLINE: Style = Style {
    color: "#F7F5F0",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Noto Sans SC"),
    font_weight: Some(800.0),
    italic: false,
    align: None,
    shadow: Some(0.55),
    glow: None,
    letter_spacing: Some(1.0),
    line_height: Some(1.18),
};
const YELLOW_OUTLINE: Style = Style {
    color: "#FEF08A",
    gradient_color: Some("#E5B85B"),
    stroke: Some("#1C1917"),
    stroke_width: Some(3.5),
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Noto Sans SC"),
    font_weight: Some(900.0),
    italic: false,
    align: None,
    shadow: Some(0.55),
    glow: None,
    letter_spacing: Some(0.5),
    line_height: Some(1.16),
};
const GOLD_GRADIENT: Style = Style {
    color: "#F5E6C4",
    gradient_color: Some("#D4A853"),
    stroke: Some("#1A1612"),
    stroke_width: Some(2.5),
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Noto Serif SC"),
    font_weight: Some(800.0),
    italic: false,
    align: None,
    shadow: Some(0.55),
    glow: Some(0.22),
    letter_spacing: Some(1.5),
    line_height: Some(1.2),
};
const RED_BAND: Style = Style {
    color: "#FFF8F0",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: Some("#BE3144"),
    band_opacity: Some(0.95),
    background_style: Some(TextBackgroundStyle::Pill),
    font: Some("Noto Sans SC"),
    font_weight: Some(800.0),
    italic: false,
    align: None,
    shadow: Some(0.28),
    glow: None,
    letter_spacing: Some(1.5),
    line_height: None,
};
const YELLOW_BAND: Style = Style {
    color: "#15120C",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: Some("#C9A64B"),
    band_opacity: Some(0.96),
    background_style: Some(TextBackgroundStyle::Pill),
    font: Some("Noto Sans SC"),
    font_weight: Some(800.0),
    italic: false,
    align: None,
    shadow: None,
    glow: None,
    letter_spacing: Some(1.5),
    line_height: None,
};
const LIGHT_BAND: Style = Style {
    color: "#1A1816",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: Some("#F7F5F0"),
    band_opacity: Some(0.92),
    background_style: Some(TextBackgroundStyle::Pill),
    font: Some("Noto Sans SC"),
    font_weight: Some(700.0),
    italic: false,
    align: None,
    shadow: None,
    glow: None,
    letter_spacing: Some(2.0),
    line_height: None,
};
const DARK_PILL: Style = Style {
    color: "#F5F2EB",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: Some("#18191C"),
    band_opacity: Some(0.88),
    background_style: Some(TextBackgroundStyle::Pill),
    font: Some("Noto Sans SC"),
    font_weight: Some(700.0),
    italic: false,
    align: None,
    shadow: None,
    glow: None,
    letter_spacing: Some(2.0),
    line_height: None,
};
const HIGHLIGHT_AMBER: Style = Style {
    color: "#1F1A14",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: Some("#F3D98B"),
    band_opacity: Some(0.94),
    background_style: Some(TextBackgroundStyle::Highlight),
    font: Some("Noto Sans SC"),
    font_weight: Some(800.0),
    italic: false,
    align: Some(TextAlign::Left),
    shadow: None,
    glow: None,
    letter_spacing: Some(0.5),
    line_height: Some(1.24),
};
const CYAN_OUTLINE: Style = Style {
    color: "#E0F2FE",
    gradient_color: Some("#4CC9F0"),
    stroke: None,
    stroke_width: None,
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Smiley Sans"),
    font_weight: Some(800.0),
    italic: false,
    align: None,
    shadow: Some(0.5),
    glow: Some(0.3),
    letter_spacing: Some(1.5),
    line_height: Some(1.18),
};
const WENKAI_INK: Style = Style {
    color: "#1F1A14",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("LXGW WenKai Lite"),
    font_weight: Some(700.0),
    italic: false,
    align: Some(TextAlign::Center),
    shadow: None,
    glow: None,
    letter_spacing: Some(2.0),
    line_height: Some(1.28),
};
const WENKAI_CREAM: Style = Style {
    color: "#F5EFE6",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("LXGW WenKai Lite"),
    font_weight: Some(700.0),
    italic: false,
    align: Some(TextAlign::Center),
    shadow: Some(0.45),
    glow: None,
    letter_spacing: Some(1.5),
    line_height: Some(1.25),
};
const SERIF_MAGAZINE: Style = Style {
    color: "#1A1816",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Noto Serif SC"),
    font_weight: Some(800.0),
    italic: false,
    align: Some(TextAlign::Left),
    shadow: None,
    glow: None,
    letter_spacing: Some(1.0),
    line_height: Some(1.22),
};
const SMILEY_PUNCH: Style = Style {
    color: "#FFF8F0",
    gradient_color: Some("#F2C49A"),
    stroke: Some("#1F1210"),
    stroke_width: Some(3.5),
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Smiley Sans"),
    font_weight: Some(800.0),
    italic: false,
    align: None,
    shadow: Some(0.55),
    glow: Some(0.18),
    letter_spacing: Some(2.0),
    line_height: Some(1.14),
};
const SUB_LIGHT: Style = Style {
    color: "#DDD8CE",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Noto Sans SC"),
    font_weight: Some(500.0),
    italic: false,
    align: None,
    shadow: Some(0.3),
    glow: None,
    letter_spacing: Some(2.5),
    line_height: Some(1.25),
};
const SUB_DARK: Style = Style {
    color: "#635E53",
    gradient_color: None,
    stroke: None,
    stroke_width: None,
    band: None,
    band_opacity: None,
    background_style: None,
    font: Some("Noto Serif SC"),
    font_weight: Some(500.0),
    italic: false,
    align: None,
    shadow: None,
    glow: None,
    letter_spacing: Some(3.0),
    line_height: Some(1.25),
};

#[derive(Clone, Copy)]
enum Slot {
    Title(Style),
    Text(&'static str, Style),
    Person {
        side: TitleCardSubjectSide,
        expression: Expression,
    },
    Sticker(&'static str),
}

type Box4 = (f64, f64, f64, f64);

#[derive(Clone, Copy)]
struct TemplateLayer {
    wide: Box4,
    tall: Box4,
    slot: Slot,
}

#[derive(Clone, Copy)]
pub(crate) struct TemplatePreviewItem {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub fill: &'static str,
    pub is_person: bool,
    pub is_pill: bool,
    pub is_title: bool,
    pub sample: Option<&'static str>,
    pub text_color: &'static str,
}

pub(crate) struct CoverTemplate {
    pub id: &'static str,
    pub category: CoverTemplateCategory,
    pub bg: CoverTemplateBg,
    name: fn() -> &'static str,
    layers: &'static [TemplateLayer],
}

impl CoverTemplate {
    pub(crate) fn name(&self) -> &'static str {
        (self.name)()
    }

    pub(crate) fn has_person(&self) -> bool {
        self.layers
            .iter()
            .any(|layer| matches!(layer.slot, Slot::Person { .. }))
    }

    pub(crate) fn preview_items(&self, tall: bool) -> Vec<TemplatePreviewItem> {
        self.layers
            .iter()
            .map(|item| {
                let b = if tall { item.tall } else { item.wide };
                match item.slot {
                    Slot::Title(style) => TemplatePreviewItem {
                        x: b.0 as f32,
                        y: b.1 as f32,
                        w: b.2 as f32,
                        h: b.3 as f32,
                        fill: style.band.unwrap_or("transparent"),
                        is_person: false,
                        is_pill: style.band.is_some(),
                        is_title: true,
                        sample: Some("主标题"),
                        text_color: style.color,
                    },
                    Slot::Text(text, style) => TemplatePreviewItem {
                        x: b.0 as f32,
                        y: b.1 as f32,
                        w: b.2 as f32,
                        h: b.3 as f32,
                        fill: style.band.unwrap_or("transparent"),
                        is_person: false,
                        is_pill: style.band.is_some(),
                        is_title: false,
                        sample: Some(text),
                        text_color: style.color,
                    },
                    Slot::Person { .. } => TemplatePreviewItem {
                        x: b.0 as f32,
                        y: 1.0 - (b.3 as f32).min(0.86) * 0.5,
                        w: if tall { 0.34 } else { 0.24 },
                        h: (b.3 as f32).min(0.86),
                        fill: "#94A3B8",
                        is_person: true,
                        is_pill: false,
                        is_title: false,
                        sample: None,
                        text_color: "#FFFFFF",
                    },
                    Slot::Sticker(_) => TemplatePreviewItem {
                        x: b.0 as f32,
                        y: b.1 as f32,
                        w: 0.10,
                        h: 0.16,
                        fill: "#EF4444",
                        is_person: false,
                        is_pill: true,
                        is_title: false,
                        sample: Some("?"),
                        text_color: "#FFFFFF",
                    },
                }
            })
            .collect()
    }
}

const fn layer(wide: Box4, tall: Box4, slot: Slot) -> TemplateLayer {
    TemplateLayer { wide, tall, slot }
}

const fn bg(silk_id: &'static str) -> CoverTemplateBg {
    CoverTemplateBg { silk_id }
}

pub(crate) const HERO_CENTER: &str = "hero_center";
pub(crate) const TITLE_LEFT_PERSON_RIGHT: &str = "title_left_person_right";

pub(crate) static TEMPLATES: &[CoverTemplate] = &[
    CoverTemplate {
        id: HERO_CENTER,
        category: CoverTemplateCategory::Knowledge,
        bg: bg("studio_obsidian"),
        name: tr::editor::cover_templates::hero_center,
        layers: &[layer(
            (0.5, 0.48, 0.84, 0.34),
            (0.5, 0.46, 0.84, 0.28),
            Slot::Title(WHITE_OUTLINE),
        )],
    },
    CoverTemplate {
        id: "big_number",
        category: CoverTemplateCategory::Knowledge,
        bg: bg("bronze_dark"),
        name: tr::editor::cover_templates::big_number,
        layers: &[
            layer(
                (0.5, 0.30, 0.42, 0.16),
                (0.5, 0.30, 0.72, 0.14),
                Slot::Text("3 个关键", YELLOW_BAND),
            ),
            layer(
                (0.5, 0.58, 0.84, 0.26),
                (0.5, 0.54, 0.84, 0.22),
                Slot::Title(GOLD_GRADIENT),
            ),
        ],
    },
    CoverTemplate {
        id: "editorial_tag",
        category: CoverTemplateCategory::Knowledge,
        bg: bg("deep_navy"),
        name: tr::editor::cover_templates::editorial_tag,
        layers: &[
            layer(
                (0.5, 0.22, 0.28, 0.09),
                (0.5, 0.24, 0.50, 0.075),
                Slot::Text("实测干货", LIGHT_BAND),
            ),
            layer(
                (0.5, 0.49, 0.84, 0.30),
                (0.5, 0.48, 0.84, 0.26),
                Slot::Title(WHITE_OUTLINE),
            ),
            layer(
                (0.5, 0.73, 0.56, 0.065),
                (0.5, 0.70, 0.72, 0.06),
                Slot::Text("看完就能直接上手", SUB_LIGHT),
            ),
        ],
    },
    CoverTemplate {
        id: "knowledge_highlight",
        category: CoverTemplateCategory::Knowledge,
        bg: bg("editorial_yellow"),
        name: tr::editor::cover_templates::tpl_highlight,
        layers: &[
            layer(
                (0.24, 0.22, 0.26, 0.09),
                (0.5, 0.22, 0.50, 0.07),
                Slot::Text("深度拆解", DARK_PILL),
            ),
            layer(
                (0.50, 0.52, 0.82, 0.32),
                (0.5, 0.50, 0.84, 0.28),
                Slot::Title(SERIF_MAGAZINE),
            ),
        ],
    },
    CoverTemplate {
        id: TITLE_LEFT_PERSON_RIGHT,
        category: CoverTemplateCategory::TalkingHead,
        bg: bg("studio_slate"),
        name: tr::editor::cover_templates::title_left_person_right,
        layers: &[
            layer(
                (0.32, 0.44, 0.54, 0.34),
                (0.5, 0.24, 0.84, 0.22),
                Slot::Title(YELLOW_OUTLINE),
            ),
            layer(
                (0.76, 0.5, 0.0, 0.92),
                (0.5, 0.5, 0.0, 0.56),
                Slot::Person {
                    side: TitleCardSubjectSide::Right,
                    expression: Expression::Smile,
                },
            ),
        ],
    },
    CoverTemplate {
        id: "title_right_person_left",
        category: CoverTemplateCategory::TalkingHead,
        bg: bg("forest_green"),
        name: tr::editor::cover_templates::title_right_person_left,
        layers: &[
            layer(
                (0.68, 0.42, 0.54, 0.34),
                (0.5, 0.24, 0.84, 0.22),
                Slot::Title(WHITE_OUTLINE),
            ),
            layer(
                (0.24, 0.5, 0.0, 0.92),
                (0.5, 0.5, 0.0, 0.56),
                Slot::Person {
                    side: TitleCardSubjectSide::Left,
                    expression: Expression::Point,
                },
            ),
        ],
    },
    CoverTemplate {
        id: "question",
        category: CoverTemplateCategory::TalkingHead,
        bg: bg("crimson_dark"),
        name: tr::editor::cover_templates::question,
        layers: &[
            layer(
                (0.33, 0.44, 0.54, 0.32),
                (0.5, 0.24, 0.84, 0.22),
                Slot::Title(RED_BAND),
            ),
            layer(
                (0.76, 0.5, 0.0, 0.9),
                (0.5, 0.5, 0.0, 0.54),
                Slot::Person {
                    side: TitleCardSubjectSide::Right,
                    expression: Expression::Confused,
                },
            ),
            layer(
                (0.62, 0.2, 0.0, 0.18),
                (0.82, 0.42, 0.0, 0.1),
                Slot::Sticker("red-question-mark"),
            ),
        ],
    },
    CoverTemplate {
        id: "talking_warm",
        category: CoverTemplateCategory::TalkingHead,
        bg: bg("studio_warm"),
        name: tr::editor::cover_templates::tpl_talking_warm,
        layers: &[
            layer(
                (0.20, 0.24, 0.26, 0.09),
                (0.5, 0.14, 0.46, 0.07),
                Slot::Text("经验复盘", LIGHT_BAND),
            ),
            layer(
                (0.33, 0.52, 0.54, 0.32),
                (0.5, 0.30, 0.84, 0.22),
                Slot::Title(WENKAI_CREAM),
            ),
            layer(
                (0.76, 0.5, 0.0, 0.92),
                (0.5, 0.5, 0.0, 0.52),
                Slot::Person {
                    side: TitleCardSubjectSide::Right,
                    expression: Expression::Smile,
                },
            ),
        ],
    },
    CoverTemplate {
        id: "versus_hook",
        category: CoverTemplateCategory::Versus,
        bg: bg("studio_obsidian"),
        name: tr::editor::cover_templates::versus_hook,
        layers: &[
            layer(
                (0.5, 0.21, 0.34, 0.10),
                (0.5, 0.24, 0.58, 0.08),
                Slot::Text("实测对比", RED_BAND),
            ),
            layer(
                (0.5, 0.51, 0.84, 0.32),
                (0.5, 0.49, 0.84, 0.28),
                Slot::Title(YELLOW_OUTLINE),
            ),
        ],
    },
    CoverTemplate {
        id: "versus_smiley",
        category: CoverTemplateCategory::Versus,
        bg: bg("crimson_dark"),
        name: tr::editor::cover_templates::tpl_versus_punch,
        layers: &[
            layer(
                (0.5, 0.22, 0.24, 0.10),
                (0.5, 0.25, 0.44, 0.08),
                Slot::Text("VS", YELLOW_BAND),
            ),
            layer(
                (0.5, 0.52, 0.86, 0.32),
                (0.5, 0.50, 0.84, 0.28),
                Slot::Title(SMILEY_PUNCH),
            ),
        ],
    },
    CoverTemplate {
        id: "versus_neon",
        category: CoverTemplateCategory::Versus,
        bg: bg("deep_navy"),
        name: tr::editor::cover_templates::tpl_versus_neon,
        layers: &[
            layer(
                (0.5, 0.22, 0.32, 0.09),
                (0.5, 0.24, 0.54, 0.07),
                Slot::Text("硬核测评", LIGHT_BAND),
            ),
            layer(
                (0.5, 0.51, 0.84, 0.32),
                (0.5, 0.50, 0.84, 0.28),
                Slot::Title(CYAN_OUTLINE),
            ),
        ],
    },
    CoverTemplate {
        id: "versus_verdict",
        category: CoverTemplateCategory::Versus,
        bg: bg("studio_slate"),
        name: tr::editor::cover_templates::tpl_versus_verdict,
        layers: &[
            layer(
                (0.5, 0.22, 0.36, 0.09),
                (0.5, 0.24, 0.60, 0.075),
                Slot::Text("结论先说", YELLOW_BAND),
            ),
            layer(
                (0.5, 0.49, 0.84, 0.30),
                (0.5, 0.48, 0.84, 0.26),
                Slot::Title(WHITE_OUTLINE),
            ),
            layer(
                (0.5, 0.73, 0.48, 0.065),
                (0.5, 0.70, 0.66, 0.06),
                Slot::Text("哪个更值得选", SUB_LIGHT),
            ),
        ],
    },
    CoverTemplate {
        id: "wechat_square",
        category: CoverTemplateCategory::Editorial,
        bg: bg("apple_silver"),
        name: tr::editor::cover_templates::wechat_square,
        layers: &[
            layer(
                (0.5, 0.26, 0.32, 0.09),
                (0.5, 0.30, 0.50, 0.075),
                Slot::Text("建议收藏", DARK_PILL),
            ),
            layer(
                (0.5, 0.52, 0.66, 0.30),
                (0.5, 0.50, 0.80, 0.26),
                Slot::Title(WENKAI_INK),
            ),
        ],
    },
    CoverTemplate {
        id: "editorial_wenkai",
        category: CoverTemplateCategory::Editorial,
        bg: bg("warm_paper"),
        name: tr::editor::cover_templates::tpl_wenkai,
        layers: &[
            layer(
                (0.5, 0.23, 0.26, 0.085),
                (0.5, 0.25, 0.46, 0.07),
                Slot::Text("随笔笔记", DARK_PILL),
            ),
            layer(
                (0.5, 0.49, 0.80, 0.30),
                (0.5, 0.48, 0.82, 0.26),
                Slot::Title(WENKAI_INK),
            ),
            layer(
                (0.5, 0.73, 0.52, 0.065),
                (0.5, 0.70, 0.68, 0.06),
                Slot::Text("慢慢讲透一件事", SUB_DARK),
            ),
        ],
    },
    CoverTemplate {
        id: "editorial_magazine",
        category: CoverTemplateCategory::Editorial,
        bg: bg("apple_silver"),
        name: tr::editor::cover_templates::tpl_magazine,
        layers: &[
            layer(
                (0.22, 0.22, 0.24, 0.085),
                (0.5, 0.22, 0.44, 0.07),
                Slot::Text("ISSUE 01", DARK_PILL),
            ),
            layer(
                (0.5, 0.49, 0.82, 0.32),
                (0.5, 0.48, 0.84, 0.28),
                Slot::Title(SERIF_MAGAZINE),
            ),
            layer(
                (0.5, 0.73, 0.58, 0.065),
                (0.5, 0.70, 0.72, 0.06),
                Slot::Text("精选洞察与实操", SUB_DARK),
            ),
        ],
    },
    CoverTemplate {
        id: "editorial_matcha",
        category: CoverTemplateCategory::Editorial,
        bg: bg("mist_grey"),
        name: tr::editor::cover_templates::tpl_matcha,
        layers: &[
            layer(
                (0.5, 0.24, 0.28, 0.085),
                (0.5, 0.26, 0.50, 0.07),
                Slot::Text("清单指南", DARK_PILL),
            ),
            layer(
                (0.5, 0.51, 0.80, 0.30),
                (0.5, 0.50, 0.82, 0.26),
                Slot::Title(WENKAI_INK),
            ),
        ],
    },
];

pub(crate) fn template(id: &str) -> Option<&'static CoverTemplate> {
    TEMPLATES.iter().find(|template| template.id == id)
}

fn portrait(output: (u32, u32)) -> bool {
    f64::from(output.1) > f64::from(output.0) * 1.15
}

fn pose((x, y, w, h): Box4) -> LayerPose {
    LayerPose {
        center: XY::new(x, y),
        size: XY::new(w, h),
        rotation: 0.0,
        opacity: 1.0,
    }
}

fn build_text_layer(place: Box4, style: Style, content: Option<&str>) -> CoverLayer {
    let kind = match content {
        Some(content) => CoverLayerKind::Text {
            content: content.to_owned(),
            color: style.color.to_owned(),
            stroke: style.stroke.map(str::to_owned),
            band: style.band.map(str::to_owned),
            font: style.font.map(str::to_owned),
        },
        None => CoverLayerKind::Title {
            color: style.color.to_owned(),
            stroke: style.stroke.map(str::to_owned),
            band: style.band.map(str::to_owned),
            font: style.font.map(str::to_owned),
        },
    };
    let mut layer = CoverLayer::new(pose(place), kind);
    layer.stroke_width = style.stroke_width;
    layer.band_opacity = style.band_opacity;
    layer.background_style = style.background_style;
    layer.font_weight = style.font_weight;
    layer.italic = style.italic;
    layer.align = style.align;
    layer.shadow = style.shadow;
    layer.glow = style.glow;
    layer.gradient_color = style.gradient_color.map(str::to_owned);
    layer.letter_spacing = style.letter_spacing;
    layer.line_height = style.line_height;
    layer
}

/// A picture of `source` pixels `height` tall, centred on `x` and standing
/// on the bottom edge (or centred on `y` when `stand` is false).
fn picture_box(
    x: f64,
    y: f64,
    height: f64,
    source: (u32, u32),
    output: (u32, u32),
    stand: bool,
) -> LayerPose {
    let aspect = f64::from(source.0.max(1)) / f64::from(source.1.max(1));
    let card = f64::from(output.0.max(1)) / f64::from(output.1.max(1));
    let width = (height * aspect / card).min(0.95);
    let height = width * card / aspect;
    let x = x.clamp(width / 2., 1. - width / 2.);
    let y = if stand { 1. - height / 2. } else { y };
    pose((x, y, width, height))
}

/// A finished layer list for a template: the files a person or sticker
/// needs are written into the project first. Runs off the main thread.
fn build_layers(
    project: &std::path::Path,
    template: &CoverTemplate,
    persona: Option<&Persona>,
    output: (u32, u32),
) -> Result<(Vec<CoverLayer>, Vec<crate::asset_library::AssetRecord>), String> {
    let tall = portrait(output);
    let skip_person = template.has_person() && persona.is_none();
    let mut layers = Vec::new();
    let mut records = Vec::new();
    for item in template.layers {
        let place = if tall { item.tall } else { item.wide };
        match item.slot {
            Slot::Title(style) => {
                let place = if skip_person {
                    if tall {
                        TEMPLATES[0].layers[0].tall
                    } else {
                        TEMPLATES[0].layers[0].wide
                    }
                } else {
                    place
                };
                layers.push(build_text_layer(place, style, None));
            }
            Slot::Text(content, style) => {
                layers.push(build_text_layer(place, style, Some(content)));
            }
            Slot::Person {
                side, expression, ..
            } => {
                let Some(persona) = persona else {
                    continue;
                };
                let poses = &persona.manifest.poses;
                let Some(chosen) = poses
                    .iter()
                    .find(|pose| pose.expression == expression)
                    .or_else(|| poses.first())
                else {
                    continue;
                };
                let (record, size) = personas::place_in_project(project, persona, chosen)?;
                let side = if tall {
                    TitleCardSubjectSide::Right
                } else {
                    side
                };
                layers.push(CoverLayer::new(
                    picture_box(place.0, place.1, place.3, size, output, true),
                    CoverLayerKind::Image {
                        path: record.path.clone(),
                        mirror: personas::mirror_for(chosen.facing, side),
                        persona: Some(CoverPersonaRef {
                            persona: persona.id.clone(),
                            file: chosen.file.clone(),
                        }),
                    },
                ));
                records.push(record);
            }
            Slot::Sticker(id) => {
                let Some(sticker) = crate::stickers::STICKERS
                    .emoji
                    .iter()
                    .chain(crate::stickers::STICKERS.icons.iter())
                    .find(|sticker| sticker.id == id)
                else {
                    continue;
                };
                let png = crate::stickers::write_png(sticker, "#EF4444", 2.)?;
                let bytes = std::fs::read(&png).map_err(|error| error.to_string())?;
                let (record, size) =
                    personas::save_layer_image(project, bytes, sticker.name.clone())?;
                layers.push(CoverLayer::new(
                    picture_box(place.0, place.1, place.3, size, output, false),
                    CoverLayerKind::Image {
                        path: record.path.clone(),
                        mirror: false,
                        persona: None,
                    },
                ));
                records.push(record);
            }
        }
    }
    Ok((layers, records))
}

impl EditorWindow {
    pub(crate) fn apply_cover_template(
        &mut self,
        index: usize,
        id: &'static str,
        keep_background: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(template) = template(id) else {
            return;
        };
        let Some(card_id) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.text_segments.get(index))
            .and_then(|segment| segment.title_card.as_ref())
            .map(|card| card.id.clone())
        else {
            return;
        };
        if self.sidebar.title_cards.layers_busy() {
            return;
        }
        let personas = self.sidebar.title_cards.subject.persona_list();
        let persona = template
            .has_person()
            .then(|| CoverPersona::load().persona(&personas))
            .flatten();
        let output = self.cover_output();
        let project_path = self.project_path.clone();
        self.sidebar.title_cards.set_layers_busy(true);
        self.sidebar.title_cards.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let built = cx
                .background_executor()
                .spawn(
                    async move { build_layers(&project_path, template, persona.as_ref(), output) },
                )
                .await;
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.set_layers_busy(false);
                match built {
                    Ok((layers, records)) => {
                        for record in records {
                            this.remember_project_asset(record, cx);
                        }
                        let Some(index) = this.card_index_by_id(&card_id) else {
                            return;
                        };
                        this.canvas_selection = None;
                        this.update_title_card(index, window, cx, move |segment| {
                            let card = segment.title_card.as_mut().unwrap();
                            let is_photo =
                                matches!(card.background, TitleCardBackground::ProjectImage { .. });
                            card.layers = layers;
                            if keep_background || is_photo {
                                if let TitleCardBackground::ProjectImage { scrim, .. } =
                                    &mut card.background
                                {
                                    *scrim = (*scrim).max(0.38);
                                }
                                let bg_dark = background_is_dark(&card.background);
                                adapt_cover_text_contrast(card, bg_dark);
                            } else {
                                let preset = silk_preset(template.bg.silk_id);
                                card.background = TitleCardBackground::Silk {
                                    config: preset.to_config(),
                                };
                            }
                            card.kicker.clear();
                            card.subtitle.clear();
                            card.subject = None;
                            card.custom_text_layout = false;
                            card.hide_title = false;
                        });
                    }
                    Err(error) => this.title_card_error(error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn apply_cover_mood_palette(
        &mut self,
        index: usize,
        palette: MoodPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_title_card(index, window, cx, move |segment| {
            let card = segment.title_card.as_mut().unwrap();
            let preset = silk_preset(palette.silk_id);
            match &mut card.background {
                TitleCardBackground::ProjectImage { dim, scrim, .. } => {
                    *dim = (*dim).max(0.12);
                    *scrim = (*scrim).max(if palette.is_dark { 0.45 } else { 0.15 });
                }
                _ => {
                    card.background = TitleCardBackground::Silk {
                        config: preset.to_config(),
                    };
                }
            }
            for layer in &mut card.layers {
                let is_title = matches!(layer.kind, CoverLayerKind::Title { .. });
                if let Some(mut style) = layer.kind.text_style() {
                    if is_title {
                        if style.band.is_some() {
                            style.band = Some(palette.accent.into());
                            style.color = palette.accent_ink.into();
                        } else {
                            style.color = palette.ink.into();
                            style.stroke = None;
                            layer.stroke_width = None;
                            layer.gradient_color = None;
                            layer.shadow = palette.is_dark.then_some(0.5);
                        }
                    } else if style.band.is_some() {
                        style.band = Some(palette.accent.into());
                        style.color = palette.accent_ink.into();
                    } else {
                        style.color = palette.sub.into();
                    }
                    layer.kind.set_text_style(style);
                }
            }
        });
    }

    pub(crate) fn cover_untouched(&self, index: usize) -> bool {
        let Some(card) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.text_segments.get(index))
            .and_then(|segment| segment.title_card.as_ref())
        else {
            return false;
        };
        let output = self.cover_output();
        let start = if portrait(output) {
            TEMPLATES[0].layers[0].tall
        } else {
            TEMPLATES[0].layers[0].wide
        };
        matches!(card.layers.as_slice(), [only]
            if matches!(only.kind, CoverLayerKind::Title { .. }) && only.pose == pose(start))
            || card.layers.is_empty()
    }
}

/// The card's pixel shape for a project: tall for portrait ratios.
pub(crate) fn project_output(project: &cap_project::ProjectConfiguration) -> (u32, u32) {
    match project.aspect_ratio {
        Some(cap_project::AspectRatio::Vertical) => (1080, 1920),
        Some(cap_project::AspectRatio::Tall) => (1080, 1440),
        Some(cap_project::AspectRatio::Square) => (1080, 1080),
        _ => (1920, 1080),
    }
}

pub(crate) fn starting_layers(output: (u32, u32)) -> Vec<CoverLayer> {
    let item = TEMPLATES[0].layers[0];
    let place = if portrait(output) {
        item.tall
    } else {
        item.wide
    };
    let Slot::Title(style) = item.slot else {
        return Vec::new();
    };
    vec![build_text_layer(place, style, None)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_have_one_title_and_unique_ids() {
        let mut ids = std::collections::HashSet::new();
        for template in TEMPLATES {
            assert!(ids.insert(template.id));
            assert_eq!(
                template
                    .layers
                    .iter()
                    .filter(|layer| matches!(layer.slot, Slot::Title(_)))
                    .count(),
                1,
                "{}",
                template.id
            );
        }
        assert_eq!(starting_layers((1920, 1080)).len(), 1);
    }

    #[test]
    fn a_standing_picture_keeps_its_shape_and_touches_the_bottom() {
        let placed = picture_box(0.76, 0.5, 0.92, (600, 1000), (1920, 1080), true);
        let pixels = (placed.size.x * 1920., placed.size.y * 1080.);
        assert!((pixels.0 / pixels.1 - 0.6).abs() < 1e-9);
        assert!((placed.center.y + placed.size.y / 2. - 1.).abs() < 1e-9);
        assert!(placed.center.x + placed.size.x / 2. <= 1. + 1e-9);
    }

    #[test]
    fn platform_safe_zones_stay_normalised_and_wechat_profile_frame_is_square() {
        for output in [(1920, 1080), (1080, 1440), (1080, 1260), (1080, 1920)] {
            for zone in CoverSafeZone::all() {
                let guides = zone.guides(output);
                if zone == CoverSafeZone::Off {
                    assert!(guides.is_empty());
                    continue;
                }
                assert!(!guides.is_empty());
                for guide in &guides {
                    assert!(guide.x >= 0.0 && guide.y >= 0.0);
                    assert!(guide.w > 0.0 && guide.h > 0.0);
                    assert!(guide.x + guide.w <= 1.0 + 1e-9);
                    assert!(guide.y + guide.h <= 1.0 + 1e-9);
                }
            }
            let wechat_frame = CoverSafeZone::WeChatChannels
                .guides(output)
                .into_iter()
                .find(|guide| guide.is_crop_frame)
                .unwrap();
            let px_w = wechat_frame.w * f64::from(output.0);
            let px_h = wechat_frame.h * f64::from(output.1);
            assert!((px_w - px_h).abs() < 1e-6);
        }
        assert!(CoverSafeZone::Off.margins().is_none());
        assert_eq!(CoverSafeZone::platforms().len(), 4);
    }

    #[test]
    fn auto_contrast_flips_black_text_on_dark_and_white_text_on_light() {
        let mut card = cap_project::TitleCard::new(cap_project::TitleCardRole::Intro);
        card.background = TitleCardBackground::Solid {
            color: "#111214".into(),
        };
        let mut title = CoverLayer::new(
            pose((0.5, 0.5, 0.8, 0.3)),
            CoverLayerKind::Title {
                color: "#1A1816".into(),
                stroke: None,
                band: None,
                font: None,
            },
        );
        let pill = CoverLayer::new(
            pose((0.2, 0.2, 0.2, 0.1)),
            CoverLayerKind::Text {
                content: "ISSUE 01".into(),
                color: "#FFFFFF".into(),
                stroke: None,
                band: Some("#111111".into()),
                font: None,
            },
        );
        title.shadow = None;
        card.layers = vec![title, pill];

        adapt_cover_text_contrast(&mut card, true);
        assert_eq!(card.layers[0].kind.text_style().unwrap().color, "#FFFFFF");
        assert!(card.layers[0].shadow.unwrap_or(0.0) >= 0.45);
        assert_eq!(
            card.layers[1].kind.text_style().unwrap().band.as_deref(),
            Some("#FFFFFF")
        );
        assert_eq!(card.layers[1].kind.text_style().unwrap().color, "#111318");

        adapt_cover_text_contrast(&mut card, false);
        assert_eq!(card.layers[0].kind.text_style().unwrap().color, "#111318");
        assert!(card.layers[0].shadow.is_none());
        assert_eq!(
            card.layers[1].kind.text_style().unwrap().band.as_deref(),
            Some("#111318")
        );
        assert_eq!(card.layers[1].kind.text_style().unwrap().color, "#FFFFFF");
    }

    #[test]
    fn silk_presets_reference_valid_ids_and_templates_fit_bottom_margin() {
        assert_eq!(SILK_PRESETS.len(), 12);
        assert_eq!(MOOD_PALETTES.len(), 8);
        for tpl in TEMPLATES {
            assert!(
                SILK_PRESETS.iter().any(|p| p.id == tpl.bg.silk_id),
                "missing preset {} for template {}",
                tpl.bg.silk_id,
                tpl.id
            );
            for item in tpl.layers {
                if !matches!(item.slot, Slot::Person { .. }) {
                    assert!(
                        item.wide.1 + item.wide.3 * 0.5 <= 0.80,
                        "template {} overflows bottom edge",
                        tpl.id
                    );
                }
            }
        }
    }
}
