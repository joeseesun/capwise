//! Things placed on top of a cover: words, people, stickers and pictures.
//! They sit over whatever the cover shows -- a template, a generated
//! background or a finished cover image -- and move and scale on the canvas.

mod text_style;

use std::path::{Path, PathBuf};

use cap_project::{
    CoverLayer, CoverLayerKind, CoverPersonaRef, CoverTextStyle, LayerPose, TextAlign,
    TextBackgroundStyle, XY,
};
use gpui::{
    AnyElement, AppContext as _, AsyncWindowContext, Context, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, prelude::FluentBuilder, px, rgb,
};

use crate::{
    editor_canvas::CanvasSelection,
    editor_panels::FieldKey,
    editor_sidebar::ColorTarget,
    editor_window::EditorWindow,
    i18n::tr,
    personas::{self, Persona},
    ui,
};

#[derive(Clone, Copy)]
pub(crate) struct WordArtPreset {
    pub id: &'static str,
    pub label: fn() -> &'static str,
    pub color: &'static str,
    pub gradient_color: Option<&'static str>,
    pub stroke: Option<&'static str>,
    pub stroke_width: Option<f32>,
    pub band: Option<&'static str>,
    pub band_opacity: Option<f32>,
    pub background_style: Option<cap_project::TextBackgroundStyle>,
    pub font: Option<&'static str>,
    pub font_weight: Option<f32>,
    pub shadow: Option<f32>,
    pub glow: Option<f32>,
    pub letter_spacing: Option<f32>,
}

pub(crate) const WORD_ART_PRESETS: &[WordArtPreset] = &[
    WordArtPreset {
        id: "studio_white",
        label: tr::editor::cover_controls::wa_white_stroke,
        color: "#FFFFFF",
        gradient_color: None,
        stroke: None,
        stroke_width: None,
        band: None,
        band_opacity: None,
        background_style: None,
        font: Some("Noto Sans SC"),
        font_weight: Some(900.0),
        shadow: Some(0.55),
        glow: None,
        letter_spacing: Some(0.5),
    },
    WordArtPreset {
        id: "studio_ink",
        label: tr::editor::cover_controls::wa_wenkai_ink,
        color: "#111318",
        gradient_color: None,
        stroke: None,
        stroke_width: None,
        band: None,
        band_opacity: None,
        background_style: None,
        font: Some("Noto Sans SC"),
        font_weight: Some(900.0),
        shadow: None,
        glow: None,
        letter_spacing: Some(0.5),
    },
    WordArtPreset {
        id: "mkbhd_orange_pill",
        label: tr::editor::cover_controls::wa_yellow_pill,
        color: "#FFFFFF",
        gradient_color: None,
        stroke: None,
        stroke_width: None,
        band: Some("#FF5A1F"),
        band_opacity: Some(0.96),
        background_style: Some(cap_project::TextBackgroundStyle::Pill),
        font: Some("Noto Sans SC"),
        font_weight: Some(800.0),
        shadow: Some(0.25),
        glow: None,
        letter_spacing: Some(1.5),
    },
    WordArtPreset {
        id: "xiaolin_yellow_black",
        label: tr::editor::cover_controls::wa_highlight,
        color: "#111111",
        gradient_color: None,
        stroke: None,
        stroke_width: None,
        band: Some("#F5C518"),
        band_opacity: Some(0.98),
        background_style: Some(cap_project::TextBackgroundStyle::Highlight),
        font: Some("Noto Sans SC"),
        font_weight: Some(900.0),
        shadow: None,
        glow: None,
        letter_spacing: Some(0.5),
    },
    WordArtPreset {
        id: "yellow_viral_outline",
        label: tr::editor::cover_controls::wa_yellow_viral,
        color: "#F5C518",
        gradient_color: Some("#FDE047"),
        stroke: Some("#111111"),
        stroke_width: Some(4.0),
        band: None,
        band_opacity: None,
        background_style: None,
        font: Some("Noto Sans SC"),
        font_weight: Some(900.0),
        shadow: Some(0.55),
        glow: None,
        letter_spacing: Some(0.5),
    },
    WordArtPreset {
        id: "champagne_gold",
        label: tr::editor::cover_controls::wa_gold_grad,
        color: "#FAF3E0",
        gradient_color: Some("#E2B75B"),
        stroke: Some("#14120F"),
        stroke_width: Some(2.5),
        band: None,
        band_opacity: None,
        background_style: None,
        font: Some("Noto Serif SC"),
        font_weight: Some(800.0),
        shadow: Some(0.55),
        glow: None,
        letter_spacing: Some(1.2),
    },
    WordArtPreset {
        id: "documentary_red",
        label: tr::editor::cover_controls::wa_red_pill,
        color: "#FFFFFF",
        gradient_color: None,
        stroke: None,
        stroke_width: None,
        band: Some("#C82829"),
        band_opacity: Some(0.96),
        background_style: Some(cap_project::TextBackgroundStyle::Pill),
        font: Some("Noto Sans SC"),
        font_weight: Some(800.0),
        shadow: Some(0.25),
        glow: None,
        letter_spacing: Some(1.5),
    },
    WordArtPreset {
        id: "serif_card",
        label: tr::editor::cover_controls::wa_serif,
        color: "#111318",
        gradient_color: None,
        stroke: None,
        stroke_width: None,
        band: Some("#F6F1E7"),
        band_opacity: Some(0.94),
        background_style: Some(cap_project::TextBackgroundStyle::Box),
        font: Some("Noto Serif SC"),
        font_weight: Some(800.0),
        shadow: None,
        glow: None,
        letter_spacing: Some(1.2),
    },
];

const QUICK_TEXT_COLORS: &[&str] = &[
    "#FFFFFF", "#F5F3EE", "#111318", "#F5C518", "#FF5A1F", "#EF4444", "#38BDF8", "#10B981",
];

pub(crate) fn effective_cover_font_size(item: &CoverLayer, content: &str) -> f32 {
    if let Some(size) = item.font_size {
        return size;
    }
    let lines = content.lines().count().max(1) as f32;
    let line_height = item.line_height.unwrap_or(1.15);
    (item.pose.size.y as f32 * 1080.0 / (lines * line_height))
        .clamp(16.0, 320.0)
        .round()
}

pub(crate) fn set_cover_font_size_and_fit(item: &mut CoverLayer, content: &str, next: f32) {
    let clamped = next.clamp(12.0, 360.0);
    item.font_size = Some(clamped);
    let lines = content.lines().count().max(1) as f32;
    let line_height = item.line_height.unwrap_or(1.15);
    let needed_h = f64::from(clamped * lines * line_height / 1080.0 * 1.18).clamp(0.06, 0.88);
    if needed_h > item.pose.size.y {
        item.pose.size.y = needed_h;
        let half = item.pose.size.y * 0.5;
        item.pose.center.y = item.pose.center.y.clamp(half, 1.0 - half);
    }
}

pub(crate) const COVER_FONTS: &[&str] = &[
    "LXGW WenKai Lite",
    "Noto Serif SC",
    "Noto Sans SC",
    "Smiley Sans",
    "宋骨黑体",
];

#[derive(Default)]
pub(crate) struct CoverLayerUi {
    adding_person: Option<String>,
    busy: bool,
    pub(crate) advanced_style_open: bool,
    pub(crate) crop: Option<crate::editor_cover_crop::CoverCrop>,
    pub(crate) menu: Option<(CanvasSelection, ui::MenuState)>,
    sizes: std::cell::RefCell<std::collections::HashMap<String, Option<(u32, u32)>>>,
}

impl CoverLayerUi {
    pub(crate) fn close_person_picker(&mut self) {
        self.adding_person = None;
    }

    /// Opens the person picker on one persona.
    pub(crate) fn show_persona(&mut self, id: &str) {
        self.adding_person = Some(id.to_owned());
    }
}

impl crate::editor_title_cards::TitleCardUi {
    pub(crate) fn layers_busy(&self) -> bool {
        self.layers.busy
    }

    pub(crate) fn set_layers_busy(&mut self, busy: bool) {
        self.layers.busy = busy;
    }
}

/// A layer's box from its pose, normalised to the card.
pub(crate) fn pose_rect(pose: &LayerPose) -> crate::editor_canvas::NormRect {
    crate::editor_canvas::NormRect {
        x: pose.center.x - pose.size.x / 2.,
        y: pose.center.y - pose.size.y / 2.,
        w: pose.size.x,
        h: pose.size.y,
    }
}

/// A picture `height` tall (share of the card), keeping its own shape on a
/// card of `output` pixels.
fn picture_pose(
    center: (f64, f64),
    height: f64,
    source: (u32, u32),
    output: (u32, u32),
) -> LayerPose {
    let aspect = f64::from(source.0.max(1)) / f64::from(source.1.max(1));
    let card = f64::from(output.0.max(1)) / f64::from(output.1.max(1));
    let mut size = XY::new(height * aspect / card, height);
    if size.x > 0.9 {
        let scale = 0.9 / size.x;
        size = XY::new(size.x * scale, size.y * scale);
    }
    LayerPose {
        center: XY::new(center.0, center.1),
        size,
        rotation: 0.0,
        opacity: 1.0,
    }
}

fn read_layer_picture(source: &Path) -> Result<(Vec<u8>, String), String> {
    let bytes = std::fs::read(source).map_err(|error| error.to_string())?;
    let name = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("image")
        .to_owned();
    Ok((bytes, name))
}

impl EditorWindow {
    pub(crate) fn cover_card(&self, index: usize) -> Option<&cap_project::TextSegment> {
        self.project
            .timeline
            .as_ref()?
            .text_segments
            .get(index)
            .filter(|segment| segment.title_card.is_some())
    }

    /// The cover's person (when drawn) and its layers, bottom to top.
    pub(crate) fn cover_elements(&self, index: usize) -> Vec<CanvasSelection> {
        let Some(card) = self
            .cover_card(index)
            .and_then(|segment| segment.title_card.as_ref())
        else {
            return Vec::new();
        };
        let mut elements = Vec::new();
        if card.subject.is_some() && !card.hide_title {
            elements.push(CanvasSelection::CoverSubject(index));
        }
        elements.extend(
            card.layers
                .iter()
                .enumerate()
                .filter(|(_, item)| !item.hidden)
                .map(|(layer, _)| CanvasSelection::CoverLayer(index, layer)),
        );
        elements
    }

    pub(crate) fn cover_layer(&self, index: usize, layer: usize) -> Option<&CoverLayer> {
        self.cover_card(index)?
            .title_card
            .as_ref()?
            .layers
            .get(layer)
    }

    pub(crate) fn is_cover_picture(&self, element: CanvasSelection) -> bool {
        match element {
            CanvasSelection::CoverLayer(index, layer) => self
                .cover_layer(index, layer)
                .is_some_and(|item| matches!(item.kind, CoverLayerKind::Image { .. })),
            _ => false,
        }
    }

    pub(crate) fn cover_element_locked(&self, element: CanvasSelection) -> bool {
        match element {
            CanvasSelection::CoverLayer(index, layer) => self
                .cover_layer(index, layer)
                .is_some_and(|item| item.locked),
            _ => false,
        }
    }

    pub(crate) fn open_cover_layer_menu(
        &mut self,
        element: CanvasSelection,
        point: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let items = self.cover_layer_menu_items(element);
        self.sidebar.title_cards.layers.menu = Some((element, ui::MenuState::new(point, &items)));
        cx.notify();
    }

    fn cover_layer_menu_items(&self, element: CanvasSelection) -> Vec<ui::MenuItem> {
        if self.cover_element_locked(element) {
            return vec![ui::MenuItem::new(
                tr::editor::cover_controls::unlock(),
                false,
            )];
        }
        vec![
            ui::MenuItem::new(tr::editor::crop::title(), false),
            ui::MenuItem::new(tr::editor::cover_controls::lock(), false),
        ]
    }

    pub(crate) fn render_cover_layer_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (element, state) = self.sidebar.title_cards.layers.menu.as_ref()?;
        let element = *element;
        let locked = self.cover_element_locked(element);
        self.is_cover_picture(element).then(|| {
            ui::Menu::editor(
                &self.theme,
                "cover-layer-menu",
                self.cover_layer_menu_items(element),
                state,
            )
            .on_select(cx.listener(move |this, choice, window, cx| {
                this.sidebar.title_cards.layers.menu = None;
                if !locked && *choice == 0 {
                    this.open_cover_image_crop(element, window, cx);
                } else {
                    this.toggle_cover_lock(element, window, cx);
                }
                cx.notify();
            }))
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.sidebar.title_cards.layers.menu = None;
                cx.notify();
            }))
            .into_any_element()
        })
    }

    fn toggle_cover_lock(
        &mut self,
        element: CanvasSelection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let CanvasSelection::CoverLayer(index, layer) = element
            && self.is_cover_picture(element)
        {
            self.edit_cover_layer(index, layer, window, cx, |layers, layer| {
                layers[layer].locked = !layers[layer].locked;
            });
            if self.cover_element_locked(element) && self.canvas_selection == Some(element) {
                self.canvas_selection = None;
            }
        }
    }

    /// People and pictures keep their shape when resized; text boxes do not.
    pub(crate) fn cover_keeps_shape(&self, element: CanvasSelection) -> bool {
        match element {
            CanvasSelection::CoverSubject(_) => true,
            CanvasSelection::CoverLayer(index, layer) => self
                .cover_card(index)
                .and_then(|segment| segment.title_card.as_ref()?.layers.get(layer))
                .is_some_and(|item| matches!(item.kind, CoverLayerKind::Image { .. })),
            _ => false,
        }
    }

    pub(crate) fn cover_element_rect(
        &self,
        element: CanvasSelection,
    ) -> Option<crate::editor_canvas::NormRect> {
        match element {
            CanvasSelection::CoverLayer(index, layer) => {
                let card = self.cover_card(index)?.title_card.as_ref()?;
                let item = card.layers.get(layer)?;
                let pose = match &item.kind {
                    CoverLayerKind::Image {
                        path,
                        persona: Some(_),
                        ..
                    } => {
                        let size = *self
                            .sidebar
                            .title_cards
                            .layers
                            .sizes
                            .borrow_mut()
                            .entry(path.clone())
                            .or_insert_with(|| {
                                image::image_dimensions(self.project_path.join(path)).ok()
                            });
                        size.map_or(item.pose, |size| {
                            item.display_pose(size, self.cover_output())
                        })
                    }
                    _ => item.pose,
                };
                Some(pose_rect(&pose))
            }
            CanvasSelection::CoverSubject(index) => {
                let segment = self.cover_card(index)?;
                let subject = segment.title_card.as_ref()?.subject.as_ref()?;
                if let Some(pose) = &subject.pose {
                    return Some(pose_rect(pose));
                }
                let source = *self
                    .sidebar
                    .title_cards
                    .layers
                    .sizes
                    .borrow_mut()
                    .entry(subject.path.clone())
                    .or_insert_with(|| {
                        image::image_dimensions(self.project_path.join(&subject.path)).ok()
                    });
                let output = self.cover_output();
                let bounds = cap_rendering::title_card_subject_bounds(output, segment, source?)?;
                Some(crate::editor_canvas::NormRect {
                    x: f64::from(bounds[0]) / f64::from(output.0),
                    y: f64::from(bounds[1]) / f64::from(output.1),
                    w: f64::from(bounds[2] - bounds[0]) / f64::from(output.0),
                    h: f64::from(bounds[3] - bounds[1]) / f64::from(output.1),
                })
            }
            _ => None,
        }
    }

    /// Writes a dragged cover element's box. Returns whether it changed.
    pub(crate) fn write_cover_pose(
        &mut self,
        element: CanvasSelection,
        center: XY<f64>,
        size: XY<f64>,
    ) -> bool {
        if self.cover_element_locked(element)
            || ![center.x, center.y, size.x, size.y]
                .iter()
                .all(|value| value.is_finite())
        {
            return false;
        }
        let Some(index) = element.cover_card() else {
            return false;
        };
        let Some(card) = self
            .project
            .timeline
            .as_mut()
            .and_then(|timeline| timeline.text_segments.get_mut(index))
            .and_then(|segment| segment.title_card.as_mut())
        else {
            return false;
        };
        let pose = match element {
            CanvasSelection::CoverLayer(_, layer) => match card.layers.get_mut(layer) {
                Some(item) => &mut item.pose,
                None => return false,
            },
            CanvasSelection::CoverSubject(_) => match card.subject.as_mut() {
                Some(subject) if subject.pose.is_none() => {
                    subject.pose = Some(LayerPose {
                        center,
                        size,
                        rotation: 0.0,
                        opacity: 1.0,
                    });
                    return true;
                }
                Some(subject) => subject.pose.as_mut().unwrap(),
                None => return false,
            },
            _ => return false,
        };
        if pose.center == center && pose.size == size {
            return false;
        }
        pose.center = center;
        pose.size = size;
        true
    }

    pub(crate) fn cover_output(&self) -> (u32, u32) {
        self.frame_layout
            .as_ref()
            .map(|layout| (layout.output_size[0], layout.output_size[1]))
            .filter(|size| size.0 > 0 && size.1 > 0)
            .unwrap_or((1920, 1080))
    }

    pub(crate) fn card_index_by_id(&self, card_id: &str) -> Option<usize> {
        self.project
            .timeline
            .as_ref()?
            .text_segments
            .iter()
            .position(|segment| {
                segment
                    .title_card
                    .as_ref()
                    .is_some_and(|card| card.id == card_id)
            })
    }

    pub(crate) fn card_id_at(&self, index: usize) -> Option<String> {
        self.project
            .timeline
            .as_ref()?
            .text_segments
            .get(index)?
            .title_card
            .as_ref()
            .map(|card| card.id.clone())
    }

    /// Appends a layer to the card and selects it on the canvas.
    fn push_cover_layer(
        &mut self,
        card_id: &str,
        layer: CoverLayer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.card_index_by_id(card_id) else {
            self.title_card_error(tr::editor::title_cards::changed().into(), window, cx);
            return;
        };
        let full = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.text_segments.get(index))
            .and_then(|segment| segment.title_card.as_ref())
            .is_some_and(|card| card.layers.len() >= cap_project::MAX_COVER_LAYERS);
        if full {
            self.title_card_error(tr::editor::title_cards::layers_full().into(), window, cx);
            return;
        }
        let layer_id = layer.id.clone();
        self.update_title_card(index, window, cx, move |segment| {
            segment.title_card.as_mut().unwrap().layers.push(layer);
        });
        if self
            .selected_title_card()
            .is_some_and(|(current, _)| current == index)
            && let Some(layer) = self
                .cover_card(index)
                .and_then(|segment| segment.title_card.as_ref())
                .and_then(|card| card.layers.iter().position(|item| item.id == layer_id))
        {
            self.show_cover_on_canvas(index, cx);
            self.canvas_selection = Some(CanvasSelection::CoverLayer(index, layer));
        }
        cx.notify();
    }

    pub(crate) fn title_card_at_playhead(&self, index: usize) -> bool {
        self.cover_card(index).is_some_and(|segment| {
            let time = self.playhead_time();
            time >= segment.start && time < segment.end
        })
    }

    pub(crate) fn show_cover_on_canvas(&mut self, index: usize, cx: &mut Context<Self>) {
        let time = self.cover_card(index).and_then(|segment| {
            crate::editor_title_cards::card_preview_time(
                segment,
                crate::editor_window::EDITOR_PREVIEW_FPS,
            )
        });
        if let Some(time) = time {
            if self.playing {
                self.stop_playback(cx);
            }
            let cleared_preview = self.clear_timeline_preview();
            if !self.title_card_at_playhead(index) {
                self.seek_to_time(time, cx);
            } else if cleared_preview {
                self.publish_project();
                cx.notify();
            }
        }
    }

    pub(crate) fn add_cover_text(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        let preset = WORD_ART_PRESETS[0];
        let mut layer = CoverLayer::new(
            LayerPose {
                center: XY::new(0.5, 0.2),
                size: XY::new(0.56, 0.14),
                rotation: 0.0,
                opacity: 1.0,
            },
            CoverLayerKind::Text {
                content: tr::editor::title_cards::layer_text_default().into(),
                color: preset.color.into(),
                stroke: preset.stroke.map(Into::into),
                band: preset.band.map(Into::into),
                font: preset.font.map(Into::into),
            },
        );
        layer.stroke_width = preset.stroke_width;
        layer.band_opacity = preset.band_opacity;
        layer.background_style = preset.background_style;
        layer.font_weight = preset.font_weight;
        layer.shadow = preset.shadow;
        layer.glow = preset.glow;
        layer.gradient_color = preset.gradient_color.map(Into::into);
        layer.letter_spacing = preset.letter_spacing;
        self.push_cover_layer(&card_id, layer, window, cx);
    }

    pub(crate) fn apply_word_art_preset(
        &mut self,
        index: usize,
        layer: usize,
        preset: WordArtPreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_cover_layer(index, layer, window, cx, move |layers, layer| {
            let item = &mut layers[layer];
            if item.locked {
                return;
            }
            if let Some(style) = item.kind.text_style() {
                item.kind.set_text_style(CoverTextStyle {
                    color: preset.color.into(),
                    stroke: preset.stroke.map(Into::into),
                    band: preset.band.map(Into::into),
                    font: preset.font.map(Into::into).or(style.font),
                });
                item.stroke_width = preset.stroke_width;
                item.band_opacity = preset.band_opacity;
                item.background_style = preset.background_style;
                item.font_weight = preset.font_weight;
                item.shadow = preset.shadow;
                item.glow = preset.glow;
                item.gradient_color = preset.gradient_color.map(Into::into);
                item.letter_spacing = preset.letter_spacing;
            }
        });
    }

    pub(crate) fn toggle_cover_layer_visibility(
        &mut self,
        index: usize,
        layer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now_hidden = self
            .cover_layer(index, layer)
            .is_some_and(|item| !item.hidden);
        self.edit_cover_layer(index, layer, window, cx, |layers, layer| {
            layers[layer].hidden = !layers[layer].hidden;
        });
        if now_hidden && self.canvas_selection == Some(CanvasSelection::CoverLayer(index, layer)) {
            self.canvas_selection = None;
        }
        cx.notify();
    }

    pub(crate) fn move_cover_layer_step(
        &mut self,
        index: usize,
        layer: usize,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(len) = self
            .cover_card(index)
            .and_then(|seg| seg.title_card.as_ref())
            .map(|card| card.layers.len())
        else {
            return;
        };
        let Some(target) = layer.checked_add_signed(delta).filter(|&i| i < len) else {
            return;
        };
        self.edit_cover_layer(index, layer, window, cx, move |layers, layer| {
            if target < layers.len() {
                layers.swap(layer, target);
            }
        });
        self.canvas_selection = Some(CanvasSelection::CoverLayer(index, target));
        cx.notify();
    }

    pub(crate) fn duplicate_cover_layer(
        &mut self,
        index: usize,
        layer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(segment) = self.cover_card(index) else {
            return;
        };
        let Some(card) = segment.title_card.as_ref() else {
            return;
        };
        if card.layers.len() >= cap_project::MAX_COVER_LAYERS {
            self.title_card_error(tr::editor::title_cards::layers_full().into(), window, cx);
            return;
        }
        let Some(source) = card.layers.get(layer).cloned() else {
            return;
        };
        let title_text = segment.content.clone();
        let mut copy = source;
        copy.id = uuid::Uuid::new_v4().simple().to_string();
        copy.locked = false;
        copy.hidden = false;
        copy.pose.center.x = (copy.pose.center.x + 0.03).clamp(0.05, 0.95);
        copy.pose.center.y = (copy.pose.center.y + 0.03).clamp(0.05, 0.95);
        if let CoverLayerKind::Title {
            color,
            stroke,
            band,
            font,
        } = copy.kind
        {
            copy.kind = CoverLayerKind::Text {
                content: title_text,
                color,
                stroke,
                band,
                font,
            };
        }
        let insert_at = (layer + 1).min(card.layers.len());
        self.update_title_card(index, window, cx, move |segment| {
            let layers = &mut segment.title_card.as_mut().unwrap().layers;
            if layers.len() < cap_project::MAX_COVER_LAYERS {
                let at = insert_at.min(layers.len());
                layers.insert(at, copy);
            }
        });
        self.canvas_selection = Some(CanvasSelection::CoverLayer(index, insert_at));
        cx.notify();
    }

    /// Copies a picture into the project and puts it on the card.
    pub(crate) fn add_cover_picture(
        &mut self,
        card_id: String,
        bytes: Vec<u8>,
        name: String,
        placement: (f64, f64, f64),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project_path = self.project_path.clone();
        let output = self.cover_output();
        self.sidebar.title_cards.layers.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let saved = cx
                .background_executor()
                .spawn(async move { personas::save_layer_image(&project_path, bytes, name) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.layers.busy = false;
                match saved {
                    Ok((record, size)) => {
                        this.remember_project_asset(record.clone(), cx);
                        let (x, y, height) = placement;
                        let mut pose = picture_pose((x, y), height, size, output);
                        // A person stands on the bottom edge.
                        if y >= 1.0 {
                            pose.center.y = 1.0 - pose.size.y / 2.;
                        }
                        let layer = CoverLayer::new(
                            pose,
                            CoverLayerKind::Image {
                                path: record.path,
                                mirror: false,
                                persona: None,
                            },
                        );
                        this.push_cover_layer(&card_id, layer, window, cx);
                    }
                    Err(error) => this.title_card_error(error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pick_cover_picture(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        if self.sidebar.title_cards.layers.busy {
            return;
        }
        self.sidebar.title_cards.layers.busy = true;
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let filters: [(&str, &[&str]); 1] = [(
                tr::editor::window::image::filter(),
                &["png", "jpg", "jpeg", "webp", "gif"],
            )];
            #[cfg(target_os = "linux")]
            let source = crate::platform::open_file_panel_async(&filters, None, cx).await;
            #[cfg(not(target_os = "linux"))]
            let source = crate::import::pick_import_file(&filters, cx).await;
            let read = match source {
                Some(source) => {
                    let source: PathBuf = source;
                    Some(
                        cx.background_executor()
                            .spawn(async move { read_layer_picture(&source) })
                            .await,
                    )
                }
                None => None,
            };
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.layers.busy = false;
                match read {
                    Some(Ok((bytes, name))) => {
                        this.add_cover_picture(card_id, bytes, name, (0.5, 0.5, 0.4), window, cx)
                    }
                    Some(Err(error)) => this.title_card_error(error, window, cx),
                    None => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    fn add_cover_person(
        &mut self,
        index: usize,
        persona: Persona,
        file: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        let Some(pose) = persona
            .manifest
            .poses
            .iter()
            .find(|pose| pose.file == file)
            .cloned()
        else {
            return;
        };
        if self.sidebar.title_cards.layers.busy {
            return;
        }
        let project_path = self.project_path.clone();
        let output = self.cover_output();
        let reference = CoverPersonaRef {
            persona: persona.id.clone(),
            file: file.clone(),
        };
        self.sidebar.title_cards.layers.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let facing = pose.facing;
            let placed = cx
                .background_executor()
                .spawn(async move { personas::place_in_project(&project_path, &persona, &pose) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.layers.busy = false;
                match placed {
                    Ok((record, size)) => {
                        this.remember_project_asset(record.clone(), cx);
                        let mut pose = picture_pose((0.76, 1.0), 0.86, size, output);
                        pose.center.y = 1.0 - pose.size.y / 2.;
                        pose.center.x = (1.0 - pose.size.x / 2.).min(0.76).max(pose.size.x / 2.);
                        let layer = CoverLayer::new(
                            pose,
                            CoverLayerKind::Image {
                                path: record.path,
                                // Standing on the right, they look into the card.
                                mirror: personas::mirror_for(
                                    facing,
                                    cap_project::TitleCardSubjectSide::Right,
                                ),
                                persona: Some(reference),
                            },
                        );
                        this.sidebar.title_cards.layers.adding_person = None;
                        this.push_cover_layer(&card_id, layer, window, cx);
                    }
                    Err(error) => this.title_card_error(error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Puts another pose of the same person in a layer's place, standing
    /// where the old one stood.
    fn swap_cover_pose(
        &mut self,
        index: usize,
        layer: usize,
        persona: Persona,
        file: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pose) = persona
            .manifest
            .poses
            .iter()
            .find(|pose| pose.file == file)
            .cloned()
        else {
            return;
        };
        if self.sidebar.title_cards.layers.busy {
            return;
        }
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        let Some(layer_id) = self.cover_layer(index, layer).map(|item| item.id.clone()) else {
            return;
        };
        let project_path = self.project_path.clone();
        let reference = CoverPersonaRef {
            persona: persona.id.clone(),
            file,
        };
        self.sidebar.title_cards.layers.busy = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let placed = cx
                .background_executor()
                .spawn(async move { personas::place_in_project(&project_path, &persona, &pose) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.layers.busy = false;
                match placed {
                    Ok((record, size)) => {
                        this.remember_project_asset(record.clone(), cx);
                        let Some(index) = this.card_index_by_id(&card_id) else {
                            return;
                        };
                        let output = this.cover_output();
                        this.update_title_card(index, window, cx, move |segment| {
                            let Some(item) = segment
                                .title_card
                                .as_mut()
                                .unwrap()
                                .layers
                                .iter_mut()
                                .find(|item| item.id == layer_id && !item.locked)
                            else {
                                return;
                            };
                            if let CoverLayerKind::Image { path, persona, .. } = &mut item.kind {
                                *path = record.path;
                                *persona = Some(reference);
                                item.pose = item.display_pose(size, output);
                            }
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

    pub(crate) fn edit_cover_layer(
        &mut self,
        index: usize,
        layer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Vec<CoverLayer>, usize) + 'static,
    ) {
        self.update_title_card(index, window, cx, move |segment| {
            let layers = &mut segment.title_card.as_mut().unwrap().layers;
            if layer < layers.len() {
                change(layers, layer);
            }
        });
        cx.notify();
    }

    pub(crate) fn commit_cover_layer_text(
        &mut self,
        index: usize,
        layer: usize,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit_cover_layer(index, layer, window, cx, move |layers, layer| {
            if let CoverLayerKind::Text { content, .. } = &mut layers[layer].kind {
                *content = text;
            }
        });
    }

    /// Opens a text layer for typing on the canvas. Returns false for a
    /// picture, which has nothing to type.
    pub(crate) fn begin_cover_text_edit(
        &mut self,
        index: usize,
        layer: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(segment) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.text_segments.get(index))
        else {
            return false;
        };
        let Some(item) = segment
            .title_card
            .as_ref()
            .and_then(|card| card.layers.get(layer))
        else {
            return false;
        };
        let title = matches!(item.kind, CoverLayerKind::Title { .. });
        let before = match &item.kind {
            CoverLayerKind::Title { .. } => segment.content.clone(),
            CoverLayerKind::Text { content, .. } => content.clone(),
            CoverLayerKind::Image { .. } => return false,
        };
        self.stop_canvas_text_edit(cx);
        self.end_field_edit(cx);
        let input = cx.new(|cx| crate::ui::TextInputState::multi_line(window, cx));
        input.update(cx, |input, cx| input.set_text(before.clone(), cx));
        let write = move |this: &mut Self,
                          text: String,
                          window: &mut Window,
                          cx: &mut Context<Self>| {
            if title {
                this.edit_text_segment("cover-title-content", index, window, cx, move |segment| {
                    if segment.content == text {
                        return false;
                    }
                    segment.content = text;
                    true
                });
            } else if let Some(CoverLayerKind::Text { content, .. }) = this
                .project
                .timeline
                .as_mut()
                .and_then(|timeline| timeline.text_segments.get_mut(index))
                .and_then(|segment| segment.title_card.as_mut())
                .and_then(|card| card.layers.get_mut(layer))
                .map(|item| &mut item.kind)
                && *content != text
            {
                *content = text;
                this.project_changed_live(cx);
                this.schedule_save(window, cx);
            }
        };
        let subscription =
            cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                if this
                    .canvas_text_edit
                    .as_ref()
                    .is_none_or(|edit| edit.index != index || edit.layer != Some(layer))
                {
                    return;
                }
                match event {
                    crate::ui::TextInputEvent::Changed => {
                        let mut text = input.read(cx).text().to_owned();
                        if title && text.trim().is_empty() {
                            text = this.canvas_text_edit.as_ref().unwrap().before.clone();
                        }
                        write(this, text, window, cx);
                    }
                    crate::ui::TextInputEvent::Cancelled => {
                        let before = this.canvas_text_edit.as_ref().unwrap().before.clone();
                        write(this, before, window, cx);
                        this.stop_canvas_text_edit(cx);
                        this.focus_root(window, cx);
                    }
                    crate::ui::TextInputEvent::Blurred | crate::ui::TextInputEvent::Confirmed => {
                        this.stop_canvas_text_edit(cx);
                    }
                }
            });
        self.history.pause();
        self.canvas_text_edit = Some(crate::editor_canvas::CanvasTextEdit {
            index,
            layer: Some(layer),
            before,
            input: input.clone(),
            _subscription: subscription,
        });
        input.update(cx, |input, cx| input.focus_and_select_all(window, cx));
        self.publish_project();
        cx.notify();
        true
    }

    /// The typing box over a text layer, sized like the words under it.
    pub(crate) fn render_cover_text_input(
        &self,
        element: CanvasSelection,
        rect: crate::editor_canvas::NormRect,
        canvas: (f32, f32),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(edit) = self.canvas_text_edit.as_ref() else {
            return div().into_any_element();
        };
        let CanvasSelection::CoverLayer(index, layer) = element else {
            return div().into_any_element();
        };
        let item = self.cover_layer(index, layer);
        let style = item.and_then(|item| item.kind.text_style());
        let lines = edit.input.read(cx).text().lines().count().max(1) as f32;
        let height = rect.h as f32 * canvas.1;
        let font_size = item
            .and_then(|item| item.font_size)
            .map_or(height / lines / 1.15 * 0.86, |size| {
                size * canvas.1 / 1080.0
            })
            .min(height / lines / 1.15)
            .max(10.0);
        let color = style
            .as_ref()
            .and_then(|style| u32::from_str_radix(style.color.trim_start_matches('#'), 16).ok())
            .map(|value| Hsla::from(rgb(value)))
            .unwrap_or_else(gpui::white);
        let band = style
            .as_ref()
            .and_then(|style| style.band.as_ref())
            .and_then(|band| u32::from_str_radix(band.trim_start_matches('#'), 16).ok())
            .map(|value| Hsla::from(rgb(value)))
            .unwrap_or_else(|| gpui::hsla(0., 0., 0., 0.55));
        let family = style
            .and_then(|style| style.font)
            .unwrap_or_else(|| "Noto Sans SC".to_owned());
        let align = match item.and_then(|item| item.align) {
            Some(TextAlign::Left) => gpui::TextAlign::Left,
            Some(TextAlign::Right) => gpui::TextAlign::Right,
            _ => gpui::TextAlign::Center,
        };
        let weight = match item.and_then(|item| item.font_weight).unwrap_or(900.0) {
            w if w >= 850.0 => gpui::FontWeight::BLACK,
            w if w >= 750.0 => gpui::FontWeight::EXTRA_BOLD,
            w if w >= 550.0 => gpui::FontWeight::SEMIBOLD,
            _ => gpui::FontWeight::NORMAL,
        };
        div()
            .id("cover-text-editor")
            .absolute()
            .left(px(rect.x as f32 * canvas.0))
            .top(px(rect.y as f32 * canvas.1))
            .w(px(rect.w as f32 * canvas.0))
            .h(px(height.max(font_size * 1.3)))
            .occlude()
            .rounded(px(4.))
            .bg(band)
            .border_1()
            .border_color(Hsla::from(self.theme.blue_9))
            .font_family(gpui::SharedString::from(family))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter"
                    && event.keystroke.modifiers.platform
                    && !crate::ui::text_input::text_input_is_composing(window, cx)
                {
                    this.stop_canvas_text_edit(cx);
                    this.focus_root(window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(
                crate::ui::TextInput::bare(&self.theme, "cover-text-inline-input", &edit.input)
                    .height(px(height.max(font_size * 1.3)))
                    .padding_x(px(0.))
                    .padding_y(px(0.))
                    .text_size(px(font_size))
                    .line_height(px(font_size * 1.15))
                    .font_weight(weight)
                    .align(align)
                    .text_color(color)
                    .caret_color(color)
                    .selection_color(gpui::hsla(0.58, 0.9, 0.6, 0.35)),
            )
            .into_any_element()
    }

    /// Deletes the cover element selected on the canvas. Returns whether one
    /// was selected.
    pub(crate) fn delete_cover_selection(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.canvas_selection {
            Some(element @ CanvasSelection::CoverLayer(index, layer)) => {
                if self.cover_element_locked(element) {
                    return true;
                }
                self.canvas_selection = None;
                self.update_title_card(index, window, cx, move |segment| {
                    let card = segment.title_card.as_mut().unwrap();
                    if layer < card.layers.len() {
                        let removed = card.layers.remove(layer);
                        // Deleting the title layer must not resurrect the legacy
                        // non-layered TitleCard text box as an orphan canvas item.
                        if matches!(removed.kind, CoverLayerKind::Title { .. }) {
                            card.hide_title = true;
                        }
                    }
                });
                cx.notify();
                true
            }
            Some(CanvasSelection::CoverSubject(index)) => {
                self.canvas_selection = None;
                self.update_title_card(index, window, cx, |segment| {
                    segment.title_card.as_mut().unwrap().subject = None;
                });
                true
            }
            _ => false,
        }
    }

    /// The text currently in a text layer, for its field.
    pub(crate) fn cover_layer_text(&self, index: usize, layer: usize) -> Option<&str> {
        let card = self
            .project
            .timeline
            .as_ref()?
            .text_segments
            .get(index)?
            .title_card
            .as_ref()?;
        match &card.layers.get(layer)?.kind {
            CoverLayerKind::Text { content, .. } => Some(content),
            _ => None,
        }
    }

    pub(crate) fn render_cover_add_elements(
        &self,
        index: usize,
        card: &cap_project::TitleCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let busy = self.sidebar.title_cards.layers.busy || self.asset_import_busy();
        let full = card.layers.len() >= cap_project::MAX_COVER_LAYERS;
        let button = |id: &'static str, icon: &'static str, label: &'static str| {
            ui::EditorButton::plain(&theme, id)
                .outlined(&theme)
                .grow()
                .height(px(28.))
                .text_size(px(11.))
                .left_icon(icon)
                .icon_size(px(12.))
                .label(label)
                .disabled(busy || full)
        };
        let adding_person = self.sidebar.title_cards.layers.adding_person.clone();
        let add_grid = div()
            .grid()
            .grid_cols(4)
            .gap(px(4.))
            .child(
                button(
                    "cover-add-text",
                    "icons/type.svg",
                    tr::editor::title_cards::add_text(),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_cover_text(index, window, cx);
                    this.sidebar.title_cards.panel_tab =
                        crate::editor_title_cards::CoverPanelTab::Layers;
                })),
            )
            .child(
                button(
                    "cover-add-person",
                    "icons/user-round.svg",
                    tr::editor::title_cards::add_person(),
                )
                .pressed(adding_person.is_some())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let state = &mut this.sidebar.title_cards.layers;
                    state.adding_person = if state.adding_person.is_some() {
                        None
                    } else {
                        this.sidebar
                            .title_cards
                            .subject
                            .persona_ids()
                            .into_iter()
                            .next()
                            .or(Some(String::new()))
                    };
                    cx.notify();
                })),
            )
            .child(
                button(
                    "cover-add-sticker",
                    "icons/smile.svg",
                    tr::editor::title_cards::add_sticker(),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(card_id) = this.card_id_at(index) {
                        this.open_cover_sticker_picker(card_id, window, cx);
                    }
                })),
            )
            .child(
                button(
                    "cover-add-image",
                    "icons/image.svg",
                    tr::editor::title_cards::add_image(),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_cover_picture(index, window, cx)
                })),
            );

        let person_grid = adding_person.map(|browsing| {
            let personas = self.sidebar.title_cards.subject.persona_list();
            let chips =
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children(personas.iter().map(|persona| {
                        let id = persona.id.clone();
                        let name = if persona.builtin {
                            persona.display_name().to_owned()
                        } else {
                            tr::editor::title_cards::subject_mine().to_string()
                        };
                        ui::EditorButton::plain(
                            &theme,
                            gpui::ElementId::Name(format!("cover-persona-{id}").into()),
                        )
                        .choice(&theme)
                        .height(px(28.))
                        .text_size(px(12.))
                        .label(name)
                        .pressed(browsing == id)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.sidebar.title_cards.layers.adding_person = Some(id.clone());
                            cx.notify();
                        }))
                    }))
                    .child(
                        ui::EditorButton::plain(&theme, "cover-persona-upload")
                            .outlined(&theme)
                            .height(px(28.))
                            .text_size(px(12.))
                            .left_icon("icons/image.svg")
                            .icon_size(px(12.))
                            .label(if self.sidebar.title_cards.subject.busy {
                                tr::editor::title_cards::subject_busy()
                            } else {
                                tr::editor::title_cards::subject_upload()
                            })
                            .disabled(busy || self.sidebar.title_cards.subject.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.import_persona_photo(window, cx)
                            })),
                    );
            let grid = personas
                .iter()
                .find(|persona| persona.id == browsing)
                .or_else(|| personas.first())
                .map(|persona| {
                    div().grid().grid_cols(5).gap(px(4.)).children(
                        persona.manifest.poses.iter().filter_map(|pose| {
                            let path = persona.pose_path(pose)?;
                            let chosen = persona.clone();
                            let file = pose.file.clone();
                            Some(
                                div()
                                    .id(gpui::ElementId::Name(
                                        format!("cover-pose-{}-{file}", persona.id).into(),
                                    ))
                                    .h(px(54.))
                                    .rounded(px(6.))
                                    .overflow_hidden()
                                    .bg(Hsla::from(theme.editor.card))
                                    .border_1()
                                    .border_color(Hsla::from(theme.editor.line))
                                    .when(!busy, |this| {
                                        this.cursor_pointer().hover(|this| {
                                            this.border_color(Hsla::from(theme.editor.accent))
                                        })
                                    })
                                    .child(
                                        img(path).size_full().object_fit(gpui::ObjectFit::Contain),
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.add_cover_person(
                                            index,
                                            chosen.clone(),
                                            file.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                        }),
                    )
                });
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(8.))
                .rounded(px(8.))
                .bg(Hsla::from(theme.editor.ctl))
                .child(chips)
                .children(grid)
        });

        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(add_grid)
            .children(person_grid)
            .into_any_element()
    }

    pub(crate) fn render_cover_layer_stack_and_inspector(
        &self,
        index: usize,
        card: &cap_project::TitleCard,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let selected = match self.canvas_selection {
            Some(CanvasSelection::CoverLayer(card_index, layer)) if card_index == index => {
                card.layers.get(layer).map(|item| (layer, item.clone()))
            }
            _ => None,
        };
        let selected_index = selected.as_ref().map(|(layer, _)| *layer);
        let layer_count = card.layers.len();

        let stack = if card.layers.is_empty() {
            div()
                .p(px(12.))
                .rounded(px(8.))
                .bg(Hsla::from(theme.editor.ctl))
                .text_size(px(12.))
                .text_color(Hsla::from(theme.editor.text_2))
                .child(tr::editor::cover_templates::no_layers())
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap(px(4.))
                .children(card.layers.iter().enumerate().rev().map(|(layer, item)| {
                    let is_selected = selected_index == Some(layer);
                    let icon = match &item.kind {
                        CoverLayerKind::Title { .. } | CoverLayerKind::Text { .. } => {
                            "icons/type.svg"
                        }
                        CoverLayerKind::Image {
                            persona: Some(_), ..
                        } => "icons/user-round.svg",
                        CoverLayerKind::Image { .. } => "icons/image.svg",
                    };
                    let fallback = match &item.kind {
                        CoverLayerKind::Title { .. } | CoverLayerKind::Text { .. } => {
                            tr::editor::title_cards::add_text()
                        }
                        CoverLayerKind::Image {
                            persona: Some(_), ..
                        } => tr::editor::title_cards::add_person(),
                        CoverLayerKind::Image { .. } => tr::editor::title_cards::add_image(),
                    };
                    let text = match &item.kind {
                        CoverLayerKind::Title { .. } => self
                            .cover_card(index)
                            .map(|segment| segment.content.as_str()),
                        CoverLayerKind::Text { content, .. } => Some(content.as_str()),
                        _ => None,
                    };
                    let label = text
                        .and_then(|text| text.trim().lines().next())
                        .filter(|text| !text.is_empty())
                        .unwrap_or(fallback);
                    let mut short = label.chars().take(16).collect::<String>();
                    if short.len() < label.len() {
                        short.push('…');
                    }
                    let icon_btn = |id: SharedString,
                                    path: &'static str,
                                    disabled: bool,
                                    tip: &'static str| {
                        ui::EditorButton::plain(&theme, id)
                            .left_icon(path)
                            .icon_size(px(12.))
                            .height(px(22.))
                            .text_size(px(11.))
                            .disabled(disabled)
                            .tooltip(&theme, tip)
                    };
                    div()
                        .id(("cover-layer-row", layer))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(px(34.))
                        .px(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(if is_selected {
                            Hsla::from(theme.editor.accent)
                        } else {
                            Hsla::from(theme.editor.line)
                        })
                        .bg(if is_selected {
                            Hsla::from(theme.editor.accent).opacity(0.10)
                        } else {
                            Hsla::from(theme.editor.card)
                        })
                        .when(item.hidden, |row| row.opacity(0.5))
                        .cursor_pointer()
                        .hover(|row| {
                            if is_selected {
                                row
                            } else {
                                row.bg(Hsla::from(theme.editor.ctl))
                            }
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.stop_canvas_text_edit(cx);
                            this.end_field_edit(cx);
                            this.show_cover_on_canvas(index, cx);
                            this.canvas_selection = Some(CanvasSelection::CoverLayer(index, layer));
                            this.focus_root(window, cx);
                            cx.notify();
                        }))
                        .child(
                            gpui::svg()
                                .path(icon)
                                .size(px(13.))
                                .flex_none()
                                .text_color(Hsla::from(theme.editor.text_2)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(Hsla::from(theme.editor.text_1))
                                .child(short),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .items_center()
                                .gap(px(1.))
                                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation()
                                })
                                .child(
                                    icon_btn(
                                        SharedString::from(format!("layer-vis-{layer}")),
                                        if item.hidden {
                                            "icons/eye-off.svg"
                                        } else {
                                            "icons/eye.svg"
                                        },
                                        false,
                                        if item.hidden {
                                            tr::editor::cover_controls::show()
                                        } else {
                                            tr::editor::cover_controls::hide()
                                        },
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.toggle_cover_layer_visibility(
                                                index, layer, window, cx,
                                            )
                                        },
                                    )),
                                )
                                .when(is_selected, |acts| {
                                    acts.child(
                                        icon_btn(
                                            SharedString::from(format!("layer-lock-{layer}")),
                                            if item.locked {
                                                "icons/lock.svg"
                                            } else {
                                                "icons/lock-open.svg"
                                            },
                                            false,
                                            if item.locked {
                                                tr::editor::cover_controls::unlock()
                                            } else {
                                                tr::editor::cover_controls::lock()
                                            },
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.edit_cover_layer(
                                                    index,
                                                    layer,
                                                    window,
                                                    cx,
                                                    |layers, l| {
                                                        layers[l].locked = !layers[l].locked;
                                                    },
                                                );
                                                if this.cover_element_locked(
                                                    CanvasSelection::CoverLayer(index, layer),
                                                ) && this.canvas_selection
                                                    == Some(CanvasSelection::CoverLayer(
                                                        index, layer,
                                                    ))
                                                {
                                                    this.canvas_selection = None;
                                                }
                                            }),
                                        ),
                                    )
                                    .child(
                                        icon_btn(
                                            SharedString::from(format!("layer-up-{layer}")),
                                            "icons/chevron-up.svg",
                                            layer + 1 >= layer_count,
                                            tr::editor::cover_controls::move_up(),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.move_cover_layer_step(
                                                    index, layer, 1, window, cx,
                                                )
                                            }),
                                        ),
                                    )
                                    .child(
                                        icon_btn(
                                            SharedString::from(format!("layer-down-{layer}")),
                                            "icons/chevron-down.svg",
                                            layer == 0,
                                            tr::editor::cover_controls::move_down(),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.move_cover_layer_step(
                                                    index, layer, -1, window, cx,
                                                )
                                            }),
                                        ),
                                    )
                                    .child(
                                        icon_btn(
                                            SharedString::from(format!("layer-dup-{layer}")),
                                            "icons/copy.svg",
                                            layer_count >= cap_project::MAX_COVER_LAYERS,
                                            tr::editor::cover_controls::duplicate(),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.duplicate_cover_layer(index, layer, window, cx)
                                            }),
                                        ),
                                    )
                                })
                                .child(
                                    icon_btn(
                                        SharedString::from(format!("layer-del-{layer}")),
                                        "icons/trash.svg",
                                        item.locked,
                                        tr::editor::title_cards::layer_delete(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.canvas_selection =
                                                Some(CanvasSelection::CoverLayer(index, layer));
                                            this.delete_cover_selection(window, cx);
                                        },
                                    )),
                                ),
                        )
                }))
                .into_any_element()
        };

        let inspector = match selected {
            Some((layer, item)) => self.render_cover_layer_editor(index, layer, &item, cx),
            None => div()
                .p(px(12.))
                .rounded(px(8.))
                .bg(Hsla::from(theme.editor.ctl))
                .text_size(px(12.))
                .text_color(Hsla::from(theme.editor.text_2))
                .child(tr::editor::cover_templates::select_layer_hint())
                .into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.render_cover_add_elements(index, card, cx))
            .child(stack)
            .child(inspector)
            .into_any_element()
    }

    pub(crate) fn render_cover_safe_zone_toggle(
        &self,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let zone = crate::cover_templates::CoverSafeZone::load();
        let on = zone.is_enabled();
        ui::EditorButton::plain(&theme, "tb-cover-safe-zone")
            .choice(&theme)
            .left_icon("icons/layout.svg")
            .icon_size(px(13.))
            .height(px(26.))
            .text_size(px(11.))
            .pressed(on)
            .when(!narrow, |b| {
                b.label(if on {
                    zone.label()
                } else {
                    tr::editor::cover_templates::safe_zone()
                })
            })
            .tooltip(
                &theme,
                format!(
                    "{} · {}",
                    tr::editor::cover_templates::safe_zone(),
                    zone.label()
                ),
            )
            .on_click(cx.listener(|_, _, window, cx| {
                crate::cover_templates::CoverSafeZone::toggle();
                cx.notify();
                window.refresh();
            }))
            .into_any_element()
    }

    pub(crate) fn render_cover_canvas_toolbar(
        &self,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let Some((index, _)) = self.selected_title_card() else {
            return div()
                .text_size(px(12.))
                .text_color(Hsla::from(theme.editor.text_2))
                .child(tr::editor::cover_templates::canvas_hint())
                .into_any_element();
        };
        let sep = || {
            div()
                .w(px(1.))
                .h(px(16.))
                .mx(px(4.))
                .bg(Hsla::from(theme.editor.line))
        };
        let tb_btn = |id: &'static str, icon: &'static str, tip: &'static str| {
            ui::EditorButton::plain(&theme, id)
                .text(&theme)
                .left_icon(icon)
                .icon_size(px(14.))
                .height(px(26.))
                .tooltip(&theme, tip)
        };
        if let Some(element @ CanvasSelection::CoverLayer(card_index, layer)) =
            self.canvas_selection
            && card_index == index
            && let Some(item) = self.cover_layer(card_index, layer)
        {
            if item.locked {
                return div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(
                        tb_btn(
                            "tb-cover-unlock",
                            "icons/lock-open.svg",
                            tr::editor::cover_controls::unlock(),
                        )
                        .when(!narrow, |b| b.label(tr::editor::cover_controls::unlock()))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, l| {
                                    layers[l].locked = false;
                                });
                            },
                        )),
                    )
                    .into_any_element();
            }
            let mut bar = div().flex().items_center().gap(px(2.));
            if let Some(style) = item.kind.text_style() {
                let current_font = style.font.as_deref().unwrap_or("Noto Sans SC");
                let align = item.align.unwrap_or(TextAlign::Center);
                let content = match &item.kind {
                    CoverLayerKind::Title { .. } => self
                        .cover_card(index)
                        .map(|seg| seg.content.clone())
                        .unwrap_or_default(),
                    CoverLayerKind::Text { content, .. } => content.clone(),
                    CoverLayerKind::Image { .. } => String::new(),
                };
                let current_size = effective_cover_font_size(item, &content);
                let is_dark_text = crate::cover_templates::hex_is_dark(&style.color);
                let swatch_rgb =
                    rgb(u32::from_str_radix(style.color.trim_start_matches('#'), 16).unwrap_or(0));
                let has_shadow = item.shadow.unwrap_or(0.0) > 0.05;
                let band_style = item.background_style.unwrap_or(TextBackgroundStyle::Box);
                bar = bar
                    .child(
                        ui::EditorButton::plain(&theme, "tb-cover-font")
                            .text(&theme)
                            .height(px(26.))
                            .text_size(px(12.))
                            .label(crate::editor_panels::font_family_label(current_font))
                            .on_open(cx.listener(
                                move |this, bounds: &gpui::Bounds<Pixels>, window, cx| {
                                    this.open_sidebar_menu(
                                        crate::editor_tabs::SidebarMenu::CoverFontFamily(
                                            index, layer,
                                        ),
                                        *bounds,
                                        window,
                                        cx,
                                    );
                                },
                            )),
                    )
                    .child(
                        tb_btn(
                            "tb-cover-size-down",
                            "icons/minus.svg",
                            tr::editor::cover_controls::font_size(),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let content = this
                                    .cover_layer(index, layer)
                                    .map(|item| match &item.kind {
                                        CoverLayerKind::Title { .. } => this
                                            .cover_card(index)
                                            .map(|seg| seg.content.clone())
                                            .unwrap_or_default(),
                                        CoverLayerKind::Text { content, .. } => content.clone(),
                                        CoverLayerKind::Image { .. } => String::new(),
                                    })
                                    .unwrap_or_default();
                                let next = (current_size - 10.0).clamp(12.0, 360.0);
                                this.edit_cover_layer(
                                    index,
                                    layer,
                                    window,
                                    cx,
                                    move |layers, l| {
                                        set_cover_font_size_and_fit(&mut layers[l], &content, next);
                                    },
                                );
                            },
                        )),
                    )
                    .child(
                        div()
                            .min_w(px(30.))
                            .flex()
                            .justify_center()
                            .text_size(px(11.))
                            .text_color(Hsla::from(theme.editor.text_2))
                            .child(format!("{}", current_size.round() as u32)),
                    )
                    .child(
                        tb_btn(
                            "tb-cover-size-up",
                            "icons/plus.svg",
                            tr::editor::cover_controls::font_size(),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let content = this
                                    .cover_layer(index, layer)
                                    .map(|item| match &item.kind {
                                        CoverLayerKind::Title { .. } => this
                                            .cover_card(index)
                                            .map(|seg| seg.content.clone())
                                            .unwrap_or_default(),
                                        CoverLayerKind::Text { content, .. } => content.clone(),
                                        CoverLayerKind::Image { .. } => String::new(),
                                    })
                                    .unwrap_or_default();
                                let next = (current_size + 10.0).clamp(12.0, 360.0);
                                this.edit_cover_layer(
                                    index,
                                    layer,
                                    window,
                                    cx,
                                    move |layers, l| {
                                        set_cover_font_size_and_fit(&mut layers[l], &content, next);
                                    },
                                );
                            },
                        )),
                    )
                    .child(
                        div()
                            .id("tb-cover-color")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(|el| el.bg(Hsla::from(theme.editor.ctl_hover)))
                            .tooltip(move |_, cx| {
                                ui::Tooltip::new(&theme, tr::editor::cover_controls::text_color())
                                    .view(cx)
                            })
                            .on_click(cx.listener(
                                move |this, event: &gpui::ClickEvent, window, cx| {
                                    this.open_color_panel_for(
                                        ColorTarget::CoverText(index, layer),
                                        event.position(),
                                        window,
                                        cx,
                                    );
                                },
                            ))
                            .child(
                                div()
                                    .w(px(16.))
                                    .h(px(16.))
                                    .rounded(px(4.))
                                    .bg(swatch_rgb)
                                    .border_1()
                                    .border_color(Hsla::from(theme.editor.line)),
                            ),
                    )
                    .child(
                        div()
                            .id("tb-cover-contrast")
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(26.))
                            .h(px(26.))
                            .rounded(px(6.))
                            .cursor_pointer()
                            .hover(|el| el.bg(Hsla::from(theme.editor.ctl_hover)))
                            .tooltip(move |_, cx| {
                                ui::Tooltip::new(
                                    &theme,
                                    tr::editor::cover_templates::invert_contrast(),
                                )
                                .view(cx)
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_cover_appearance(
                                    index,
                                    layer,
                                    window,
                                    cx,
                                    move |item, s| {
                                        if is_dark_text {
                                            s.color = "#FFFFFF".into();
                                            item.shadow =
                                                Some(item.shadow.unwrap_or(0.55).max(0.45));
                                        } else {
                                            s.color = "#111318".into();
                                            item.gradient_color = None;
                                            item.glow = None;
                                            item.shadow = None;
                                        }
                                    },
                                );
                            }))
                            .child(
                                div()
                                    .w(px(14.))
                                    .h(px(14.))
                                    .rounded_full()
                                    .overflow_hidden()
                                    .border_1()
                                    .border_color(Hsla::from(theme.editor.line))
                                    .bg(gpui::linear_gradient(
                                        90.0,
                                        gpui::linear_color_stop(rgb(0x111318), 0.5),
                                        gpui::linear_color_stop(rgb(0xFFFFFF), 0.5),
                                    )),
                            ),
                    )
                    .child(sep())
                    .child(
                        tb_btn(
                            "tb-cover-align-l",
                            "icons/align-left.svg",
                            tr::editor::cover_controls::align_left(),
                        )
                        .pressed(align == TextAlign::Left)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, l| {
                                    layers[l].align = Some(TextAlign::Left);
                                });
                            },
                        )),
                    )
                    .child(
                        tb_btn(
                            "tb-cover-align-c",
                            "icons/align-center.svg",
                            tr::editor::cover_controls::align_center(),
                        )
                        .pressed(align == TextAlign::Center)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, l| {
                                    layers[l].align = Some(TextAlign::Center);
                                });
                            },
                        )),
                    )
                    .child(
                        tb_btn(
                            "tb-cover-align-r",
                            "icons/align-right.svg",
                            tr::editor::cover_controls::align_right(),
                        )
                        .pressed(align == TextAlign::Right)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, l| {
                                    layers[l].align = Some(TextAlign::Right);
                                });
                            },
                        )),
                    )
                    .when(!narrow, |bar| {
                        bar.child(sep())
                            .child(
                                tb_btn(
                                    "tb-cover-shadow",
                                    "icons/shadow.svg",
                                    tr::editor::cover_controls::shadow(),
                                )
                                .pressed(has_shadow)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.edit_cover_layer(
                                            index,
                                            layer,
                                            window,
                                            cx,
                                            move |layers, l| {
                                                layers[l].shadow =
                                                    if has_shadow { None } else { Some(0.55) };
                                            },
                                        );
                                    },
                                )),
                            )
                            .child(
                                tb_btn(
                                    "tb-cover-pill",
                                    "icons/highlighter.svg",
                                    tr::editor::cover_controls::band_style(),
                                )
                                .pressed(style.band.is_some())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.edit_cover_appearance(
                                            index,
                                            layer,
                                            window,
                                            cx,
                                            move |item, s| {
                                                if s.band.is_none() {
                                                    s.band = Some("#FACC15".into());
                                                    item.band_opacity = Some(0.95);
                                                    item.background_style =
                                                        Some(TextBackgroundStyle::Pill);
                                                } else if band_style == TextBackgroundStyle::Pill {
                                                    item.background_style =
                                                        Some(TextBackgroundStyle::Highlight);
                                                } else {
                                                    s.band = None;
                                                }
                                            },
                                        );
                                    },
                                )),
                            )
                    });
            } else {
                bar = bar
                    .child(
                        tb_btn("tb-cover-crop", "icons/crop.svg", tr::editor::crop::title())
                            .when(!narrow, |b| b.label(tr::editor::crop::title()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_cover_image_crop(element, window, cx)
                            })),
                    )
                    .child(
                        tb_btn(
                            "tb-cover-flip",
                            "icons/flip-horizontal-2.svg",
                            tr::editor::title_cards::layer_flip(),
                        )
                        .when(!narrow, |b| b.label(tr::editor::title_cards::layer_flip()))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, l| {
                                    if let CoverLayerKind::Image { mirror, .. } =
                                        &mut layers[l].kind
                                    {
                                        *mirror = !*mirror;
                                    }
                                });
                            },
                        )),
                    );
            }
            return bar
                .child(sep())
                .child(
                    tb_btn(
                        "tb-cover-up",
                        "icons/chevron-up.svg",
                        tr::editor::cover_controls::move_up(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.move_cover_layer_step(index, layer, 1, window, cx)
                    })),
                )
                .child(
                    tb_btn(
                        "tb-cover-down",
                        "icons/chevron-down.svg",
                        tr::editor::cover_controls::move_down(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.move_cover_layer_step(index, layer, -1, window, cx)
                    })),
                )
                .child(
                    tb_btn(
                        "tb-cover-dup",
                        "icons/copy.svg",
                        tr::editor::cover_controls::duplicate(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.duplicate_cover_layer(index, layer, window, cx)
                    })),
                )
                .child(
                    tb_btn(
                        "tb-cover-del",
                        "icons/trash.svg",
                        tr::editor::title_cards::layer_delete(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.delete_cover_selection(window, cx);
                    })),
                )
                .when(
                    self.sidebar.title_cards.panel_tab
                        != crate::editor_title_cards::CoverPanelTab::Layers,
                    |bar| {
                        bar.child(sep()).child(
                            tb_btn(
                                "tb-cover-style-tab",
                                "icons/sliders-horizontal.svg",
                                tr::editor::cover_templates::tab_layers(),
                            )
                            .when(!narrow, |b| {
                                b.label(tr::editor::cover_templates::tab_layers())
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar.title_cards.panel_tab =
                                    crate::editor_title_cards::CoverPanelTab::Layers;
                                cx.notify();
                            })),
                        )
                    },
                )
                .into_any_element();
        }
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(
                tb_btn(
                    "tb-add-text",
                    "icons/type.svg",
                    tr::editor::title_cards::add_text(),
                )
                .when(!narrow, |b| b.label(tr::editor::title_cards::add_text()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.add_cover_text(index, window, cx);
                    this.sidebar.title_cards.panel_tab =
                        crate::editor_title_cards::CoverPanelTab::Layers;
                })),
            )
            .child(
                tb_btn(
                    "tb-add-image",
                    "icons/image.svg",
                    tr::editor::title_cards::add_image(),
                )
                .when(!narrow, |b| b.label(tr::editor::title_cards::add_image()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.pick_cover_picture(index, window, cx)
                })),
            )
            .child(sep())
            .child(
                tb_btn(
                    "tb-capture-frame",
                    "icons/screenshot.svg",
                    tr::editor::cover_templates::capture_frame(),
                )
                .when(!narrow, |b| {
                    b.label(tr::editor::cover_templates::capture_frame())
                })
                .disabled(self.sidebar.title_cards.capturing_frame)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.capture_video_frame_as_cover(index, None, window, cx)
                })),
            )
            .into_any_element()
    }

    fn render_cover_layer_editor(
        &self,
        index: usize,
        layer: usize,
        item: &CoverLayer,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(10.))
            .rounded(px(8.))
            .border_1()
            .border_color(Hsla::from(theme.editor.line))
            .bg(Hsla::from(theme.editor.ctl));
        let element = CanvasSelection::CoverLayer(index, layer);
        if item.locked {
            return body
                .child(
                    ui::EditorButton::plain(&theme, "cover-unlock")
                        .outlined(&theme)
                        .left_icon("icons/lock-open.svg")
                        .label(tr::editor::cover_controls::unlock())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_cover_layer(index, layer, window, cx, |layers, l| {
                                layers[l].locked = false;
                            });
                        })),
                )
                .into_any_element();
        }
        let small = |id: SharedString, label: &'static str, pressed: bool| {
            ui::EditorButton::plain(&theme, id)
                .choice(&theme)
                .grow()
                .height(px(26.))
                .text_size(px(11.))
                .label(label)
                .pressed(pressed)
        };
        if let Some(style) = item.kind.text_style() {
            let field = if matches!(item.kind, CoverLayerKind::Title { .. }) {
                FieldKey::TextContent(index)
            } else {
                FieldKey::CoverLayerText(index, layer)
            };
            let hex = |value: &str| {
                rgb(u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or(0))
            };
            let word_art = div().grid().grid_cols(4).gap(px(5.)).children(
                WORD_ART_PRESETS.iter().enumerate().map(|(slot, preset)| {
                    let active = style.color == preset.color
                        && style.band.as_deref() == preset.band
                        && item.gradient_color.as_deref() == preset.gradient_color
                        && item.background_style == preset.background_style;
                    let bg = preset
                        .band
                        .map_or(gpui::hsla(0., 0., 0.24, 1.), |b| hex(b).into());
                    let fg = preset.color;
                    let preset = *preset;
                    div()
                        .id(("cover-wa-preset", slot))
                        .h(px(34.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .bg(bg)
                        .border_1()
                        .border_color(if active {
                            Hsla::from(theme.editor.accent)
                        } else {
                            Hsla::from(theme.editor.line)
                        })
                        .cursor_pointer()
                        .hover(|d| d.opacity(0.9))
                        .tooltip(move |_, cx| ui::Tooltip::new(&theme, (preset.label)()).view(cx))
                        .child(
                            div()
                                .text_size(px(12.))
                                .font_weight(gpui::FontWeight::BLACK)
                                .text_color(hex(fg))
                                .child(tr::editor::title_cards::layer_style_sample()),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_word_art_preset(index, layer, preset, window, cx)
                        }))
                }),
            );

            let current_font = style.font.as_deref().unwrap_or("Noto Sans SC");
            let font_dropdown = self.menu_select_owned(
                crate::editor_tabs::SidebarMenu::CoverFontFamily(index, layer),
                "cover-inline-font".into(),
                crate::editor_panels::font_family_label(current_font).into(),
                cx,
            );
            let align = item.align.unwrap_or(TextAlign::Center);
            let weight = item.font_weight.unwrap_or(900.0);
            let shadow = item.shadow.unwrap_or(0.0);
            let glow = item.glow.unwrap_or(0.0);
            let spacing = item.letter_spacing.unwrap_or(0.0);
            let line_h = item.line_height.unwrap_or(1.15);
            let band_mode = if style.band.is_none() {
                None
            } else {
                Some(item.background_style.unwrap_or(TextBackgroundStyle::Box))
            };
            let adv_open = self.sidebar.title_cards.layers.advanced_style_open;
            let active_fx_count = usize::from(item.gradient_color.is_some())
                + usize::from(style.stroke.is_some() && item.stroke_width.unwrap_or(0.0) > 0.0)
                + usize::from(shadow > 0.05)
                + usize::from(glow > 0.05)
                + usize::from(style.band.is_some());
            let adv_header = div()
                .id("cover-adv-style-toggle")
                .flex()
                .items_center()
                .justify_between()
                .h(px(28.))
                .px(px(8.))
                .rounded(px(6.))
                .bg(Hsla::from(theme.editor.card))
                .border_1()
                .border_color(Hsla::from(theme.editor.line))
                .cursor_pointer()
                .hover(|el| el.bg(Hsla::from(theme.editor.ctl_hover)))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.sidebar.title_cards.layers.advanced_style_open =
                        !this.sidebar.title_cards.layers.advanced_style_open;
                    cx.notify();
                }))
                .child(
                    div()
                        .text_size(px(11.))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(Hsla::from(theme.editor.text_1))
                        .child(tr::editor::cover_templates::advanced_style()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .children((active_fx_count > 0).then(|| {
                            div()
                                .text_size(px(10.))
                                .text_color(Hsla::from(theme.editor.text_2))
                                .child(format!("{active_fx_count}"))
                        }))
                        .child(
                            gpui::svg()
                                .path(if adv_open {
                                    "icons/chevron-up.svg"
                                } else {
                                    "icons/chevron-down.svg"
                                })
                                .size(px(12.))
                                .text_color(Hsla::from(theme.editor.text_2)),
                        ),
                );
            body = body
                .child(self.render_field_input(field, Some(48.)))
                .child(word_art)
                .child(
                    ui::Field::stacked(&theme, tr::editor::cover_controls::font())
                        .child(font_dropdown),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            div().flex_1().min_w_0().child(
                                ui::Field::stacked(&theme, tr::editor::cover_controls::font_size())
                                    .child(self.render_number_field(
                                        FieldKey::CoverTextSize(index, layer),
                                        "px",
                                        64.,
                                    )),
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                ui::Field::stacked(&theme, tr::editor::cover_controls::align())
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(4.))
                                            .child(
                                                ui::EditorButton::plain(&theme, "cover-align-l")
                                                    .choice(&theme)
                                                    .grow()
                                                    .height(px(28.))
                                                    .left_icon("icons/align-left.svg")
                                                    .icon_size(px(13.))
                                                    .pressed(align == TextAlign::Left)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.edit_cover_layer(
                                                                index,
                                                                layer,
                                                                window,
                                                                cx,
                                                                |layers, l| {
                                                                    layers[l].align =
                                                                        Some(TextAlign::Left);
                                                                },
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                ui::EditorButton::plain(&theme, "cover-align-c")
                                                    .choice(&theme)
                                                    .grow()
                                                    .height(px(28.))
                                                    .left_icon("icons/align-center.svg")
                                                    .icon_size(px(13.))
                                                    .pressed(align == TextAlign::Center)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.edit_cover_layer(
                                                                index,
                                                                layer,
                                                                window,
                                                                cx,
                                                                |layers, l| {
                                                                    layers[l].align =
                                                                        Some(TextAlign::Center);
                                                                },
                                                            );
                                                        },
                                                    )),
                                            )
                                            .child(
                                                ui::EditorButton::plain(&theme, "cover-align-r")
                                                    .choice(&theme)
                                                    .grow()
                                                    .height(px(28.))
                                                    .left_icon("icons/align-right.svg")
                                                    .icon_size(px(13.))
                                                    .pressed(align == TextAlign::Right)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.edit_cover_layer(
                                                                index,
                                                                layer,
                                                                window,
                                                                cx,
                                                                |layers, l| {
                                                                    layers[l].align =
                                                                        Some(TextAlign::Right);
                                                                },
                                                            );
                                                        },
                                                    )),
                                            ),
                                    ),
                            ),
                        ),
                )
                .child(
                    ui::Field::stacked(&theme, tr::editor::cover_controls::text_color()).child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(div().flex().gap(px(4.)).children(
                                QUICK_TEXT_COLORS.iter().enumerate().map(|(ci, color_hex)| {
                                    let active = style.color.eq_ignore_ascii_case(color_hex);
                                    let color_hex = *color_hex;
                                    div()
                                        .id(SharedString::from(format!("cover-txt-swatch-{ci}")))
                                        .flex_1()
                                        .h(px(20.))
                                        .rounded(px(4.))
                                        .bg(hex(color_hex))
                                        .border_1()
                                        .border_color(if active {
                                            Hsla::from(theme.editor.accent)
                                        } else {
                                            Hsla::from(theme.editor.line)
                                        })
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.edit_cover_appearance(
                                                index,
                                                layer,
                                                window,
                                                cx,
                                                move |item, s| {
                                                    s.color = color_hex.into();
                                                    item.gradient_color = None;
                                                    if crate::cover_templates::hex_is_dark(
                                                        color_hex,
                                                    ) {
                                                        item.shadow = None;
                                                    }
                                                },
                                            );
                                        }))
                                }),
                            ))
                            .child(self.render_color_input(
                                ColorTarget::CoverText(index, layer),
                                &style.color,
                                cx,
                            )),
                    ),
                )
                .child(adv_header)
                .when(adv_open, |body| {
                    body.child(
                        div()
                            .flex()
                            .gap(px(4.))
                            .children(
                                [
                                    (400.0_f32, "400"),
                                    (600.0, "600"),
                                    (800.0, "800"),
                                    (900.0, "900"),
                                ]
                                .into_iter()
                                .map(|(w, lbl)| {
                                    small(
                                        SharedString::from(format!("cover-wt-{lbl}")),
                                        lbl,
                                        (weight - w).abs() < 25.0,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.edit_cover_layer(
                                                index,
                                                layer,
                                                window,
                                                cx,
                                                move |layers, l| {
                                                    layers[l].font_weight = Some(w);
                                                },
                                            );
                                        },
                                    ))
                                }),
                            )
                            .child(small("cover-italic".into(), "I", item.italic).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.edit_cover_layer(index, layer, window, cx, |layers, l| {
                                        layers[l].italic = !layers[l].italic;
                                    });
                                }),
                            )),
                    )
                    .child(
                        ui::Field::stacked(&theme, tr::editor::cover_controls::text_grad()).child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.))
                                .child(
                                    ui::Toggle::plain(
                                        &theme,
                                        "cover-text-grad-toggle",
                                        item.gradient_color.is_some(),
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.edit_cover_layer(
                                                index,
                                                layer,
                                                window,
                                                cx,
                                                |layers, l| {
                                                    layers[l].gradient_color =
                                                        if layers[l].gradient_color.is_some() {
                                                            None
                                                        } else {
                                                            Some("#F5C518".into())
                                                        };
                                                },
                                            );
                                        },
                                    )),
                                )
                                .children(item.gradient_color.as_deref().map(|g| {
                                    div().flex_1().min_w_0().child(self.render_color_input(
                                        ColorTarget::CoverTextGradient(index, layer),
                                        g,
                                        cx,
                                    ))
                                })),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                div().flex_1().min_w_0().child(
                                    ui::Field::stacked(
                                        &theme,
                                        tr::editor::cover_controls::stroke_color(),
                                    )
                                    .child(
                                        self.render_color_input(
                                            ColorTarget::CoverStroke(index, layer),
                                            style.stroke.as_deref().unwrap_or("#111111"),
                                            cx,
                                        ),
                                    ),
                                ),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    ui::Field::stacked(
                                        &theme,
                                        tr::editor::cover_controls::stroke_width(),
                                    )
                                    .child(
                                        self.render_number_field(
                                            FieldKey::CoverStrokeWidth(index, layer),
                                            "px",
                                            64.,
                                        ),
                                    ),
                                ),
                            ),
                    )
                    .child(
                        ui::Field::stacked(&theme, tr::editor::cover_controls::shadow()).child(
                            div().flex().gap(px(4.)).children(
                                [
                                    (0.0_f32, tr::editor::cover_controls::level_off()),
                                    (0.35, tr::editor::cover_controls::level_soft()),
                                    (0.6, tr::editor::cover_controls::level_mid()),
                                    (0.9, tr::editor::cover_controls::level_strong()),
                                ]
                                .into_iter()
                                .map(|(v, lbl)| {
                                    small(
                                        SharedString::from(format!(
                                            "cover-sh-{}",
                                            (v * 100.) as u32
                                        )),
                                        lbl,
                                        (shadow - v).abs() < 0.12,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.edit_cover_layer(
                                                index,
                                                layer,
                                                window,
                                                cx,
                                                move |layers, l| {
                                                    layers[l].shadow = (v > 0.01).then_some(v);
                                                },
                                            );
                                        },
                                    ))
                                }),
                            ),
                        ),
                    )
                    .child(
                        ui::Field::stacked(&theme, tr::editor::cover_controls::glow()).child(
                            div().flex().gap(px(4.)).children(
                                [
                                    (0.0_f32, tr::editor::cover_controls::level_off()),
                                    (0.35, tr::editor::cover_controls::level_soft()),
                                    (0.7, tr::editor::cover_controls::level_strong()),
                                ]
                                .into_iter()
                                .map(|(v, lbl)| {
                                    small(
                                        SharedString::from(format!(
                                            "cover-gl-{}",
                                            (v * 100.) as u32
                                        )),
                                        lbl,
                                        (glow - v).abs() < 0.12,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.edit_cover_layer(
                                                index,
                                                layer,
                                                window,
                                                cx,
                                                move |layers, l| {
                                                    layers[l].glow = (v > 0.01).then_some(v);
                                                },
                                            );
                                        },
                                    ))
                                }),
                            ),
                        ),
                    )
                    .child(
                        ui::Field::stacked(&theme, tr::editor::cover_controls::background()).child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(
                                    div().flex().gap(px(4.)).children(
                                        [
                                            (None, tr::editor::cover_controls::level_off()),
                                            (
                                                Some(TextBackgroundStyle::Box),
                                                tr::editor::cover_controls::band_box(),
                                            ),
                                            (
                                                Some(TextBackgroundStyle::Pill),
                                                tr::editor::cover_controls::band_pill(),
                                            ),
                                            (
                                                Some(TextBackgroundStyle::Highlight),
                                                tr::editor::cover_controls::band_highlight(),
                                            ),
                                        ]
                                        .into_iter()
                                        .map(
                                            |(mode, lbl)| {
                                                small(
                                                    SharedString::from(format!(
                                                        "cover-band-{mode:?}"
                                                    )),
                                                    lbl,
                                                    band_mode == mode,
                                                )
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.edit_cover_appearance(
                                                            index,
                                                            layer,
                                                            window,
                                                            cx,
                                                            move |item, s| match mode {
                                                                None => {
                                                                    s.band = None;
                                                                    item.background_style = None;
                                                                }
                                                                Some(bg_style) => {
                                                                    if s.band.is_none() {
                                                                        s.band =
                                                                            Some("#FACC15".into());
                                                                    }
                                                                    if item.band_opacity.is_none() {
                                                                        item.band_opacity =
                                                                            Some(0.95);
                                                                    }
                                                                    item.background_style =
                                                                        Some(bg_style);
                                                                }
                                                            },
                                                        );
                                                    },
                                                ))
                                            },
                                        ),
                                    ),
                                )
                                .children(style.band.as_deref().map(|band| {
                                    div()
                                        .flex()
                                        .gap(px(8.))
                                        .child(div().flex_1().min_w_0().child(
                                            self.render_color_input(
                                                ColorTarget::CoverBackground(index, layer),
                                                band,
                                                cx,
                                            ),
                                        ))
                                        .child(div().flex_none().child(self.render_number_field(
                                            FieldKey::CoverBackgroundOpacity(index, layer),
                                            "%",
                                            60.,
                                        )))
                                })),
                        ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                div().flex_1().min_w_0().child(
                                    ui::Field::stacked(
                                        &theme,
                                        tr::editor::cover_controls::letter_spacing(),
                                    )
                                    .child(
                                        div().flex().gap(px(4.)).children(
                                            [
                                                (-1.0_f32, tr::editor::cover_controls::tight()),
                                                (0.0, tr::editor::cover_controls::normal()),
                                                (3.0, tr::editor::cover_controls::wide()),
                                            ]
                                            .into_iter()
                                            .map(
                                                |(v, lbl)| {
                                                    small(
                                                        SharedString::from(format!(
                                                            "cover-ls-{lbl}"
                                                        )),
                                                        lbl,
                                                        (spacing - v).abs() < 0.6,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.edit_cover_layer(
                                                                index,
                                                                layer,
                                                                window,
                                                                cx,
                                                                move |layers, l| {
                                                                    layers[l].letter_spacing =
                                                                        (v.abs() > 0.01)
                                                                            .then_some(v);
                                                                },
                                                            );
                                                        },
                                                    ))
                                                },
                                            ),
                                        ),
                                    ),
                                ),
                            )
                            .child(
                                div().flex_1().min_w_0().child(
                                    ui::Field::stacked(
                                        &theme,
                                        tr::editor::cover_controls::line_height(),
                                    )
                                    .child(
                                        div().flex().gap(px(4.)).children(
                                            [
                                                (1.05_f32, tr::editor::cover_controls::tight()),
                                                (1.18, tr::editor::cover_controls::normal()),
                                                (1.38, tr::editor::cover_controls::wide()),
                                            ]
                                            .into_iter()
                                            .map(
                                                |(v, lbl)| {
                                                    small(
                                                        SharedString::from(format!(
                                                            "cover-lh-{lbl}"
                                                        )),
                                                        lbl,
                                                        (line_h - v).abs() < 0.06,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.edit_cover_layer(
                                                                index,
                                                                layer,
                                                                window,
                                                                cx,
                                                                move |layers, l| {
                                                                    layers[l].line_height = Some(v);
                                                                },
                                                            );
                                                        },
                                                    ))
                                                },
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                    )
                });
        }
        if let CoverLayerKind::Image {
            persona: Some(reference),
            ..
        } = &item.kind
            && let Some(persona) = self
                .sidebar
                .title_cards
                .subject
                .persona_list()
                .into_iter()
                .find(|persona| persona.id == reference.persona)
        {
            let busy = self.sidebar.title_cards.layers.busy;
            let outfit = persona
                .manifest
                .poses
                .iter()
                .find(|pose| pose.file == reference.file)
                .map(|pose| pose.outfit.clone());
            let grid = div().grid().grid_cols(5).gap(px(4.)).children(
                persona
                    .manifest
                    .poses
                    .iter()
                    .filter(|pose| outfit.as_ref().is_none_or(|outfit| &pose.outfit == outfit))
                    .filter_map(|pose| {
                        let path = persona.pose_path(pose)?;
                        let chosen = persona.clone();
                        let file = pose.file.clone();
                        let current = file == reference.file;
                        Some(
                            div()
                                .id(gpui::ElementId::Name(format!("cover-swap-{file}").into()))
                                .h(px(52.))
                                .rounded(px(6.))
                                .overflow_hidden()
                                .bg(Hsla::from(theme.editor.card))
                                .border_1()
                                .border_color(if current {
                                    Hsla::from(theme.editor.accent)
                                } else {
                                    Hsla::from(theme.editor.line)
                                })
                                .when(!busy && !current, |this| this.cursor_pointer())
                                .child(img(path).size_full().object_fit(gpui::ObjectFit::Contain))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if !current {
                                        this.swap_cover_pose(
                                            index,
                                            layer,
                                            chosen.clone(),
                                            file.clone(),
                                            window,
                                            cx,
                                        );
                                    }
                                })),
                        )
                    }),
            );
            body = body.child(
                ui::Field::stacked(&theme, tr::editor::cover_templates::change_pose()).child(grid),
            );
        }
        if matches!(item.kind, CoverLayerKind::Image { .. }) {
            body = body.child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        ui::EditorButton::plain(&theme, "cover-layer-crop")
                            .outlined(&theme)
                            .grow()
                            .height(px(28.))
                            .text_size(px(12.))
                            .left_icon("icons/crop.svg")
                            .icon_size(px(12.))
                            .label(tr::editor::crop::title())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_cover_image_crop(element, window, cx)
                            })),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "cover-layer-flip")
                            .outlined(&theme)
                            .grow()
                            .height(px(28.))
                            .text_size(px(12.))
                            .left_icon("icons/flip-horizontal-2.svg")
                            .icon_size(px(12.))
                            .label(tr::editor::title_cards::layer_flip())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, layer| {
                                    if let CoverLayerKind::Image { mirror, .. } =
                                        &mut layers[layer].kind
                                    {
                                        *mirror = !*mirror;
                                    }
                                });
                            })),
                    ),
            );
        }
        let opacity = item.pose.opacity;
        body = body
            .child(
                ui::Field::stacked(&theme, tr::editor::cover_controls::layer_opacity()).child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .children([1.0_f32, 0.85, 0.7, 0.5].into_iter().map(|v| {
                            let pct = (v * 100.0).round() as u32;
                            small(
                                SharedString::from(format!("cover-op-{pct}")),
                                match pct {
                                    100 => "100%",
                                    85 => "85%",
                                    70 => "70%",
                                    _ => "50%",
                                },
                                (opacity - v).abs() < 0.05,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.edit_cover_layer(
                                        index,
                                        layer,
                                        window,
                                        cx,
                                        move |layers, l| {
                                            layers[l].pose.opacity = v;
                                        },
                                    );
                                },
                            ))
                        })),
                ),
            )
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .child(
                        ui::EditorButton::plain(&theme, "cover-layer-center-h")
                            .outlined(&theme)
                            .grow()
                            .height(px(26.))
                            .text_size(px(11.))
                            .label(tr::editor::cover_templates::center_h())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, layer| {
                                    layers[layer].pose.center.x = 0.5;
                                });
                            })),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "cover-layer-center-v")
                            .outlined(&theme)
                            .grow()
                            .height(px(26.))
                            .text_size(px(11.))
                            .label(tr::editor::cover_templates::center_v())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.edit_cover_layer(index, layer, window, cx, |layers, layer| {
                                    layers[layer].pose.center.y = 0.5;
                                });
                            })),
                    ),
            );
        body.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_and_fits_the_card() {
        let pose = picture_pose((0.5, 0.5), 0.4, (1000, 500), (1920, 1080));
        let pixels = (pose.size.x * 1920., pose.size.y * 1080.);
        assert!((pixels.0 / pixels.1 - 2.0).abs() < 1e-9);
        let wide = picture_pose((0.5, 0.5), 0.8, (4000, 500), (1080, 1920));
        assert!(wide.size.x <= 0.9 + 1e-9);
        assert!(((wide.size.x * 1080.) / (wide.size.y * 1920.) - 8.0).abs() < 1e-9);
    }
}
