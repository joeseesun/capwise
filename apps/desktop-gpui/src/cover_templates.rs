//! Cover templates: a set of layers placed in one click. The title's words
//! always carry over; a person slot takes whoever the user picked for
//! covers, and is left out when they picked no one.

use cap_project::{
    CoverLayer, CoverLayerKind, CoverPersonaRef, LayerPose, TitleCardSubjectSide, XY,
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
    }

    pub(crate) fn all() -> [Self; 5] {
        Self::ALL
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
            Self::Off => Some((0.05, 0.06)),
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

/// Export format & target dimensions for cover stills across major video platforms.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverExportPreset {
    #[default]
    ProjectPng,
    YouTubeJpg,
    BilibiliPng,
    XiaohongshuPng,
    WeChatFeedPng,
    WeChatSquarePng,
}

impl CoverExportPreset {
    const ALL: [Self; 6] = [
        Self::ProjectPng,
        Self::YouTubeJpg,
        Self::BilibiliPng,
        Self::XiaohongshuPng,
        Self::WeChatFeedPng,
        Self::WeChatSquarePng,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::ProjectPng => "project_png",
            Self::YouTubeJpg => "youtube_jpg",
            Self::BilibiliPng => "bilibili_png",
            Self::XiaohongshuPng => "xiaohongshu_png",
            Self::WeChatFeedPng => "wechat_feed_png",
            Self::WeChatSquarePng => "wechat_square_png",
        }
    }

    pub(crate) fn load() -> Self {
        crate::store::store_string(STORE_SECTION, "export_preset")
            .and_then(|key| Self::ALL.into_iter().find(|value| value.key() == key))
            .unwrap_or_default()
    }

    pub(crate) fn save(self) {
        crate::store::set_store_setting(STORE_SECTION, "export_preset", self.key().into());
    }

    pub(crate) fn all() -> [Self; 6] {
        Self::ALL
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ProjectPng => tr::editor::cover_templates::export_project(),
            Self::YouTubeJpg => tr::editor::cover_templates::export_youtube(),
            Self::BilibiliPng => tr::editor::cover_templates::export_bilibili(),
            Self::XiaohongshuPng => tr::editor::cover_templates::export_xiaohongshu(),
            Self::WeChatFeedPng => tr::editor::cover_templates::export_wechat_feed(),
            Self::WeChatSquarePng => tr::editor::cover_templates::export_wechat_square(),
        }
    }

    pub(crate) fn extension(self) -> &'static str {
        match self {
            Self::YouTubeJpg => "jpg",
            _ => "png",
        }
    }

    pub(crate) fn default_filename(self, role: cap_project::TitleCardRole) -> &'static str {
        match (role, self) {
            (cap_project::TitleCardRole::Outro, Self::ProjectPng) => "outro.png",
            (_, Self::ProjectPng) => "cover.png",
            (_, Self::YouTubeJpg) => "cover-youtube-1280x720.jpg",
            (_, Self::BilibiliPng) => "cover-bilibili-1146x717.png",
            (_, Self::XiaohongshuPng) => "cover-xiaohongshu-1080x1440.png",
            (_, Self::WeChatFeedPng) => "cover-wechat-1080x1260.png",
            (_, Self::WeChatSquarePng) => "cover-wechat-1080x1080.png",
        }
    }

    pub(crate) fn target_dimensions(self) -> Option<(u32, u32)> {
        match self {
            Self::ProjectPng => None,
            Self::YouTubeJpg => Some((1280, 720)),
            Self::BilibiliPng => Some((1146, 717)),
            Self::XiaohongshuPng => Some((1080, 1440)),
            Self::WeChatFeedPng => Some((1080, 1260)),
            Self::WeChatSquarePng => Some((1080, 1080)),
        }
    }

    /// Native render aspect ratio and resolution base to render cleanly before
    /// any final center-crop/encoding.
    pub(crate) fn render_aspect_and_base(self) -> Option<(cap_project::AspectRatio, XY<u32>)> {
        match self {
            Self::ProjectPng => None,
            Self::YouTubeJpg => Some((cap_project::AspectRatio::Wide, XY::new(1280, 720))),
            Self::BilibiliPng => Some((cap_project::AspectRatio::Wide, XY::new(1920, 1080))),
            Self::XiaohongshuPng => Some((cap_project::AspectRatio::Tall, XY::new(1080, 1440))),
            Self::WeChatFeedPng => Some((cap_project::AspectRatio::Tall, XY::new(1080, 1440))),
            Self::WeChatSquarePng => Some((cap_project::AspectRatio::Square, XY::new(1080, 1080))),
        }
    }
}

const YOUTUBE_MAX_BYTES: usize = 1_950_000;

/// Converts a rendered still PNG into the selected platform cover bytes,
/// applying center-crop + Lanczos3 resize and YouTube's <2 MB JPEG cap.
pub(crate) fn encode_cover_export(
    png_bytes: Vec<u8>,
    width: u32,
    height: u32,
    preset: CoverExportPreset,
) -> Result<(Vec<u8>, u32, u32), String> {
    let Some((target_w, target_h)) = preset.target_dimensions() else {
        return Ok((png_bytes, width, height));
    };
    let decoded = image::load_from_memory(&png_bytes).map_err(|error| error.to_string())?;
    let (src_w, src_h) = (decoded.width().max(1), decoded.height().max(1));
    let src_aspect = f64::from(src_w) / f64::from(src_h);
    let dst_aspect = f64::from(target_w) / f64::from(target_h);
    let cropped = if (src_aspect - dst_aspect).abs() > 0.002 {
        if src_aspect > dst_aspect {
            let crop_w = ((f64::from(src_h) * dst_aspect).round() as u32).clamp(1, src_w);
            let x = (src_w - crop_w) / 2;
            decoded.crop_imm(x, 0, crop_w, src_h)
        } else {
            let crop_h = ((f64::from(src_w) / dst_aspect).round() as u32).clamp(1, src_h);
            let y = (src_h - crop_h) / 2;
            decoded.crop_imm(0, y, src_w, crop_h)
        }
    } else {
        decoded
    };
    let resized = if cropped.width() != target_w || cropped.height() != target_h {
        cropped.resize_exact(target_w, target_h, image::imageops::FilterType::Lanczos3)
    } else {
        cropped
    };
    if preset == CoverExportPreset::YouTubeJpg {
        let rgb = resized.to_rgb8();
        let mut best = Vec::new();
        for quality in [92_u8, 86, 80, 74, 68, 60, 52] {
            let mut out = Vec::new();
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
            encoder
                .encode_image(&rgb)
                .map_err(|error| error.to_string())?;
            best = out;
            if best.len() <= YOUTUBE_MAX_BYTES {
                break;
            }
        }
        return Ok((best, target_w, target_h));
    }
    let rgba = resized.to_rgba8();
    let mut out = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut out);
    image::ImageEncoder::write_image(
        encoder,
        rgba.as_raw(),
        target_w,
        target_h,
        image::ExtendedColorType::Rgba8,
    )
    .map_err(|error| error.to_string())?;
    Ok((out, target_w, target_h))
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

#[derive(Clone, Copy)]
pub(crate) struct Style {
    color: &'static str,
    stroke: Option<&'static str>,
    band: Option<&'static str>,
}

const WHITE_OUTLINE: Style = Style {
    color: "#FFFFFF",
    stroke: Some("#111111"),
    band: None,
};
const YELLOW_OUTLINE: Style = Style {
    color: "#FACC15",
    stroke: Some("#111111"),
    band: None,
};
const RED_BAND: Style = Style {
    color: "#FFFFFF",
    stroke: None,
    band: Some("#EF4444"),
};
const YELLOW_BAND: Style = Style {
    color: "#111111",
    stroke: None,
    band: Some("#FACC15"),
};
const LIGHT_BAND: Style = Style {
    color: "#111111",
    stroke: None,
    band: Some("#F8FAFC"),
};
const CYAN_OUTLINE: Style = Style {
    color: "#38BDF8",
    stroke: Some("#0F172A"),
    band: None,
};

#[derive(Clone, Copy)]
enum Slot {
    Title(Style),
    Text(&'static str, Style),
    /// A person standing on the bottom edge, `height` of the card tall.
    Person {
        side: TitleCardSubjectSide,
        expression: Expression,
    },
    Sticker(&'static str),
}

/// (centre x, centre y, width, height), all shares of the card.
type Box4 = (f64, f64, f64, f64);

#[derive(Clone, Copy)]
struct TemplateLayer {
    wide: Box4,
    tall: Box4,
    slot: Slot,
}

pub(crate) struct CoverTemplate {
    pub id: &'static str,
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
}

const fn layer(wide: Box4, tall: Box4, slot: Slot) -> TemplateLayer {
    TemplateLayer { wide, tall, slot }
}

pub(crate) const HERO_CENTER: &str = "hero_center";
pub(crate) const TITLE_LEFT_PERSON_RIGHT: &str = "title_left_person_right";

pub(crate) static TEMPLATES: &[CoverTemplate] = &[
    CoverTemplate {
        id: HERO_CENTER,
        name: tr::editor::cover_templates::hero_center,
        layers: &[layer(
            (0.5, 0.45, 0.82, 0.34),
            (0.5, 0.44, 0.84, 0.28),
            Slot::Title(WHITE_OUTLINE),
        )],
    },
    CoverTemplate {
        id: TITLE_LEFT_PERSON_RIGHT,
        name: tr::editor::cover_templates::title_left_person_right,
        layers: &[
            layer(
                (0.31, 0.43, 0.52, 0.34),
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
        name: tr::editor::cover_templates::title_right_person_left,
        layers: &[
            layer(
                (0.69, 0.41, 0.52, 0.34),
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
        id: "big_number",
        name: tr::editor::cover_templates::big_number,
        layers: &[
            layer(
                (0.5, 0.30, 0.46, 0.34),
                (0.5, 0.30, 0.76, 0.22),
                Slot::Text("3 个", YELLOW_BAND),
            ),
            layer(
                (0.5, 0.64, 0.82, 0.22),
                (0.5, 0.56, 0.84, 0.18),
                Slot::Title(WHITE_OUTLINE),
            ),
        ],
    },
    CoverTemplate {
        id: "question",
        name: tr::editor::cover_templates::question,
        layers: &[
            layer(
                (0.32, 0.43, 0.54, 0.34),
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
        id: "editorial_tag",
        name: tr::editor::cover_templates::editorial_tag,
        layers: &[
            layer(
                (0.5, 0.22, 0.34, 0.11),
                (0.5, 0.22, 0.56, 0.08),
                Slot::Text("实测干货", LIGHT_BAND),
            ),
            layer(
                (0.5, 0.52, 0.82, 0.34),
                (0.5, 0.48, 0.84, 0.28),
                Slot::Title(WHITE_OUTLINE),
            ),
        ],
    },
    CoverTemplate {
        id: "versus_hook",
        name: tr::editor::cover_templates::versus_hook,
        layers: &[
            layer(
                (0.5, 0.21, 0.38, 0.12),
                (0.5, 0.24, 0.62, 0.09),
                Slot::Text("实测对比", RED_BAND),
            ),
            layer(
                (0.5, 0.52, 0.82, 0.34),
                (0.5, 0.49, 0.84, 0.28),
                Slot::Title(YELLOW_OUTLINE),
            ),
        ],
    },
    CoverTemplate {
        id: "wechat_square",
        name: tr::editor::cover_templates::wechat_square,
        layers: &[
            layer(
                (0.5, 0.26, 0.36, 0.11),
                (0.5, 0.30, 0.54, 0.08),
                Slot::Text("建议收藏", YELLOW_BAND),
            ),
            layer(
                (0.5, 0.52, 0.52, 0.32),
                (0.5, 0.50, 0.80, 0.26),
                Slot::Title(CYAN_OUTLINE),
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

fn text_kind(style: Style, content: Option<&str>) -> CoverLayerKind {
    let (color, stroke, band) = (
        style.color.to_owned(),
        style.stroke.map(str::to_owned),
        style.band.map(str::to_owned),
    );
    match content {
        Some(content) => CoverLayerKind::Text {
            content: content.to_owned(),
            color,
            stroke,
            band,
            font: None,
        },
        None => CoverLayerKind::Title {
            color,
            stroke,
            band,
            font: None,
        },
    }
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
                // Without its person the title takes the middle.
                let place = if skip_person {
                    if tall {
                        TEMPLATES[0].layers[0].tall
                    } else {
                        TEMPLATES[0].layers[0].wide
                    }
                } else {
                    place
                };
                layers.push(CoverLayer::new(pose(place), text_kind(style, None)));
            }
            Slot::Text(content, style) => {
                layers.push(CoverLayer::new(
                    pose(place),
                    text_kind(style, Some(content)),
                ));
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
    /// Replaces the card's layers with a template's. The title's words stay.
    pub(crate) fn apply_cover_template(
        &mut self,
        index: usize,
        id: &'static str,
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
                            card.layers = layers;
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

    /// The cover is still as a new card starts: only its centred title.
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

/// The layers a new card starts with: its title in the middle.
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
    vec![CoverLayer::new(pose(place), text_kind(style, None))]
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
    }

    #[test]
    fn cover_export_presets_produce_exact_dimensions_and_cap_youtube_under_2mb() {
        let mut source = image::RgbaImage::new(1920, 1080);
        for (x, y, pixel) in source.enumerate_pixels_mut() {
            let hash = x.wrapping_mul(2654435761) ^ y.wrapping_mul(2246822519);
            *pixel = image::Rgba([
                (hash & 0xff) as u8,
                ((hash >> 8) & 0xff) as u8,
                ((hash >> 16) & 0xff) as u8,
                255,
            ]);
        }
        let mut raw_png = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut raw_png);
        image::ImageEncoder::write_image(
            encoder,
            source.as_raw(),
            1920,
            1080,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();

        for preset in [
            CoverExportPreset::YouTubeJpg,
            CoverExportPreset::BilibiliPng,
            CoverExportPreset::XiaohongshuPng,
            CoverExportPreset::WeChatFeedPng,
            CoverExportPreset::WeChatSquarePng,
        ] {
            let (bytes, w, h) = encode_cover_export(raw_png.clone(), 1920, 1080, preset).unwrap();
            let (expected_w, expected_h) = preset.target_dimensions().unwrap();
            assert_eq!((w, h), (expected_w, expected_h));
            let decoded = image::load_from_memory(&bytes).unwrap();
            assert_eq!(
                (decoded.width(), decoded.height()),
                (expected_w, expected_h)
            );
            if preset == CoverExportPreset::YouTubeJpg {
                assert!(bytes.len() <= YOUTUBE_MAX_BYTES, "bytes={}", bytes.len());
            }
        }
    }
}
