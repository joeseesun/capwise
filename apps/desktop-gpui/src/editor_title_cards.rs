use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use cap_project::{
    ProjectConfiguration, TextSegment, TitleCardBackground, TitleCardError, TitleCardImageFit,
    TitleCardRole, XY,
};
use gpui::{
    AnyElement, AppContext as _, AsyncWindowContext, Context, Entity, Hsla, InteractiveElement,
    IntoElement, ParentElement, RenderImage, SharedString, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, prelude::FluentBuilder, px, rgb,
};

use crate::{
    asset_library::{self, AssetKind, AssetRecord},
    editor_edits::{self, Selection},
    editor_panels::FieldKey,
    editor_sidebar::ColorTarget,
    editor_timeline::TrackKind,
    editor_window::EditorWindow,
    i18n::tr,
    ui,
};

const TITLE_CARD_HOLD_PRESETS: [f64; 4] = [1., 2., 3., 5.];

fn same_hold(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.005
}

fn hold_label(seconds: f64) -> String {
    format!(
        "{} {}",
        ui::format_number((seconds * 100.).round() / 100.),
        tr::editor::title_cards::seconds()
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverPanelTab {
    #[default]
    Templates,
    Background,
    Layers,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverBgMode {
    #[default]
    Backdrop,
    Photos,
    VideoFrame,
    Custom,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum CoverPhotoSource {
    #[default]
    Online,
    Wallpaper,
}

const COVER_STOCK_PRESETS: &[(&str, &str)] = &[
    ("暗调演播室", "dark studio lighting minimal"),
    ("苹果风桌面", "minimal desk setup apple"),
    ("极简建筑", "minimalist concrete architecture"),
    ("科技硬件", "modern tech hardware dark"),
    ("城市夜景", "city night bokeh dark"),
    ("咖啡书桌", "minimal workspace coffee warm"),
    ("商业财经", "modern skyscraper finance"),
    ("干净纸纹", "clean cream paper texture"),
];

const COVER_AI_BRIEFS: &[(&str, &str)] = &[
    (
        "苹果极简光影",
        "Minimalist Apple keynote studio backdrop, smooth matte charcoal to deep obsidian radial studio light, subtle soft key light from top left, generous negative space for bold headline typography, zero purple, no text.",
    ),
    (
        "暗调科技氛围",
        "MKBHD inspired matte black studio background with subtle slate texture and crisp warm orange rim light accent along one edge, ultra clean, high contrast, cinematic depth of field, no text.",
    ),
    (
        "温润书房胶片",
        "Johnny Harris inspired documentary paper and warm beige parchment backdrop, subtle analog film grain, faint editorial grid and soft afternoon window shadow, authentic journalism aesthetic, no text.",
    ),
    (
        "影视工业大片",
        "Dark industrial cinema studio backdrop, deep charcoal concrete with restrained cool slate spotlight beam, high production value, dramatic contrast for crisp white typography, zero neon rainbow, no text.",
    ),
];

pub(crate) struct CoverUnsplashState {
    input: Option<Entity<ui::TextInputState>>,
    provider: crate::stock_media::Provider,
    results: Vec<crate::stock_media::Asset>,
    thumbs: HashMap<String, Arc<RenderImage>>,
    thumb_loading: HashSet<String>,
    searching: bool,
    downloading: Option<String>,
    error: Option<String>,
    searched: bool,
    generation: u64,
    search_task: Option<gpui::Task<()>>,
    download_task: Option<gpui::Task<()>>,
}

impl Default for CoverUnsplashState {
    fn default() -> Self {
        Self {
            input: None,
            provider: crate::stock_media::Provider::Unsplash,
            results: Vec::new(),
            thumbs: HashMap::new(),
            thumb_loading: HashSet::new(),
            searching: false,
            downloading: None,
            error: None,
            searched: false,
            generation: 0,
            search_task: None,
            download_task: None,
        }
    }
}

pub(crate) struct TitleCardUi {
    pub(crate) cover: crate::editor_cover::CoverUi,
    pub(crate) library: crate::editor_title_card_presets::TitleCardLibraryUi,
    pub(crate) subject: crate::editor_title_card_subject::SubjectUi,
    pub(crate) layers: crate::editor_cover_layers::CoverLayerUi,
    pub(crate) error: Option<String>,
    pub(crate) picking_image: bool,
    pub(crate) applying: bool,
    pub(crate) empty_role: Option<TitleCardRole>,
    pub(crate) last_role: Option<TitleCardRole>,
    pub(crate) panel_tab: CoverPanelTab,
    pub(crate) template_category: crate::cover_templates::CoverTemplateCategory,
    pub(crate) keep_background: bool,
    pub(crate) bg_mode: CoverBgMode,
    pub(crate) photos_source: CoverPhotoSource,
    pub(crate) wallpaper_theme: usize,
    pub(crate) unsplash: CoverUnsplashState,
    pub(crate) lib_photos: Vec<crate::global_library::LibraryItem>,
    pub(crate) lib_thumbs: HashMap<String, Arc<RenderImage>>,
    pub(crate) lib_loaded: bool,
    pub(crate) lib_loading: bool,
    pub(crate) lib_applying: Option<String>,
    pub(crate) lib_task: Option<gpui::Task<()>>,
    pub(crate) more_open: bool,
    pub(crate) capturing_frame: bool,
    frame_strip: Vec<(f64, Arc<RenderImage>)>,
    frame_strip_key: Option<(PathBuf, u64)>,
    frame_strip_loading: bool,
    frame_strip_task: Option<gpui::Task<()>>,
    export_request: Option<Arc<()>>,
    export_task: Option<gpui::Task<()>>,
    exported: Option<String>,
}

impl Default for TitleCardUi {
    fn default() -> Self {
        Self {
            cover: Default::default(),
            library: Default::default(),
            subject: Default::default(),
            layers: Default::default(),
            error: None,
            picking_image: false,
            applying: false,
            empty_role: None,
            last_role: None,
            panel_tab: Default::default(),
            template_category: Default::default(),
            keep_background: false,
            bg_mode: Default::default(),
            photos_source: Default::default(),
            wallpaper_theme: 1,
            unsplash: Default::default(),
            lib_photos: Vec::new(),
            lib_thumbs: HashMap::new(),
            lib_loaded: false,
            lib_loading: false,
            lib_applying: None,
            lib_task: None,
            more_open: false,
            capturing_frame: false,
            frame_strip: Vec::new(),
            frame_strip_key: None,
            frame_strip_loading: false,
            frame_strip_task: None,
            export_request: None,
            export_task: None,
            exported: None,
        }
    }
}

impl TitleCardUi {
    fn exports(&self, request: &Arc<()>) -> bool {
        self.export_request
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, request))
    }

    fn cancel_export(&mut self) {
        self.export_request = None;
        self.export_task = None;
    }
}

fn card_export_time(segment: &TextSegment) -> Option<f64> {
    if !segment.enabled
        || !segment.start.is_finite()
        || !segment.end.is_finite()
        || segment.start < 0.0
        || segment.end <= segment.start
    {
        return None;
    }
    let frame = ((segment.start + (segment.end - segment.start) * 0.5) * 30.0).floor();
    if frame > f64::from(u32::MAX) {
        return None;
    }
    let time = (frame + 0.25) / 30.0;
    let rendered_time = (time * 30.0).floor() / 30.0;
    (time >= segment.start
        && time < segment.end
        && rendered_time >= segment.start
        && rendered_time < segment.end)
        .then_some(time)
}

pub(crate) fn title_card_lane(project: &ProjectConfiguration) -> u32 {
    let Some(timeline) = project.timeline.as_ref() else {
        return 0;
    };
    timeline
        .text_segments
        .iter()
        .find(|segment| {
            segment.title_card.is_some()
                && timeline.overlay_spans().all(|(kind, index, layer, _, _)| {
                    layer != segment.track
                        || (kind == cap_project::OverlayTrackKind::Text
                            && timeline.text_segments[index].title_card.is_some())
                })
        })
        .map_or_else(|| timeline.overlay_layer_count(), |segment| segment.track)
}

fn protected_image_paths(project: &Path, values: &[serde_json::Value]) -> Vec<PathBuf> {
    fn collect(root: &Path, value: &serde_json::Value, paths: &mut Vec<PathBuf>) {
        match value {
            serde_json::Value::Array(values) => {
                for value in values {
                    collect(root, value, paths);
                }
            }
            serde_json::Value::Object(object) => {
                for (key, value) in object {
                    if key == "path"
                        && let Some(path) = value.as_str()
                        && let Ok(path) = root.join(path).canonicalize()
                    {
                        paths.push(path);
                    } else {
                        collect(root, value, paths);
                    }
                }
            }
            _ => {}
        }
    }
    let mut paths = Vec::new();
    for value in values {
        collect(project, value, &mut paths);
    }
    paths
}

#[derive(Debug, PartialEq)]
struct PngFileVersion {
    length: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
}

fn png_file_version(path: &Path) -> Result<Option<PngFileVersion>, String> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            #[cfg(unix)]
            use std::os::unix::fs::MetadataExt as _;
            Ok(Some(PngFileVersion {
                length: metadata.len(),
                modified: metadata.modified().ok(),
                created: metadata.created().ok(),
                #[cfg(unix)]
                identity: (metadata.dev(), metadata.ino()),
            }))
        }
        Ok(_) => Err(tr::editor::title_cards::export_invalid_path().into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

struct PngDestination {
    path: PathBuf,
    project_root: PathBuf,
    previous: Option<PngFileVersion>,
}

impl PngDestination {
    fn capture(path: &Path, project: &Path, protected: &[PathBuf]) -> Result<Self, String> {
        if !path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
        {
            return Err(tr::editor::title_cards::export_invalid_path().into());
        }
        let parent = path
            .parent()
            .ok_or_else(|| tr::editor::title_cards::export_invalid_path().to_string())?
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let name = path
            .file_name()
            .ok_or_else(|| tr::editor::title_cards::export_invalid_path().to_string())?;
        let mut path = parent.join(name);
        let project_root = project.canonicalize().map_err(|error| error.to_string())?;
        let previous = png_file_version(&path)?;
        if previous.is_some() {
            path = path.canonicalize().map_err(|error| error.to_string())?;
        }
        let destination = Self {
            path,
            project_root,
            previous,
        };
        destination.ensure_unprotected(protected)?;
        Ok(destination)
    }

    fn ensure_unprotected(&self, protected: &[PathBuf]) -> Result<(), String> {
        if protected.contains(&self.path)
            || (self.previous.is_some() && self.path.starts_with(self.project_root.join("content")))
        {
            return Err(tr::editor::title_cards::export_protected().into());
        }
        Ok(())
    }

    fn publish(&self, staged: &StagedPng, protected: &[PathBuf]) -> Result<(), String> {
        self.ensure_unprotected(protected)?;
        if png_file_version(&self.path)? != self.previous {
            return Err(tr::editor::title_cards::export_target_changed().into());
        }
        if self.previous.is_some() {
            fs::rename(&staged.path, &self.path).map_err(|error| error.to_string())
        } else {
            fs::hard_link(&staged.path, &self.path).map_err(|error| error.to_string())
        }
    }
}

struct StagedPng {
    path: PathBuf,
}

impl StagedPng {
    fn write(destination: &PngDestination, bytes: &[u8]) -> Result<Self, String> {
        let path = destination
            .path
            .with_file_name(format!(".capwise-cover-{}.tmp", uuid::Uuid::new_v4()));
        let mut file = fs::File::create_new(&path).map_err(|error| error.to_string())?;
        let staged = Self { path };
        let result = file
            .write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|error| error.to_string());
        drop(file);
        result?;
        Ok(staged)
    }
}

impl Drop for StagedPng {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug)]
pub(crate) enum CardEditError {
    DedicatedControl,
    Invalid(TitleCardError),
}

pub(crate) fn normalize_edit(
    project: &mut ProjectConfiguration,
    previous: &ProjectConfiguration,
    explicit: bool,
) -> Result<(), CardEditError> {
    let result = (|| {
        if !explicit {
            for role in [TitleCardRole::Intro, TitleCardRole::Outro] {
                if let Some(before) = previous.title_card(role) {
                    let Some(after) = project.title_card(role) else {
                        return Err(CardEditError::DedicatedControl);
                    };
                    let before_card = before.title_card.as_ref().unwrap();
                    let after_card = after.title_card.as_ref().unwrap();
                    if before_card.id != after_card.id
                        || before.enabled != after.enabled
                        || ((before.end - before.start) - (after.end - after.start)).abs() > 1e-8
                        || (role == TitleCardRole::Intro && after.start != 0.0)
                    {
                        return Err(CardEditError::DedicatedControl);
                    }
                }
            }
        }
        let moved_outro = !explicit
            && previous
                .title_card(TitleCardRole::Outro)
                .zip(project.title_card(TitleCardRole::Outro))
                .is_some_and(|(before, after)| (before.start - after.start).abs() > 1e-8);
        project
            .normalize_title_cards()
            .map_err(CardEditError::Invalid)?;
        if moved_outro
            && previous
                .title_card(TitleCardRole::Outro)
                .zip(project.title_card(TitleCardRole::Outro))
                .is_some_and(|(before, after)| (before.start - after.start).abs() <= 1e-8)
        {
            return Err(CardEditError::DedicatedControl);
        }
        Ok(())
    })();
    if result.is_err() {
        *project = previous.clone();
    }
    result
}

pub(crate) fn edit_error_message(error: &CardEditError) -> String {
    match error {
        CardEditError::DedicatedControl => tr::editor::title_cards::dedicated_controls().into(),
        CardEditError::Invalid(error) => card_error_message(error),
    }
}

pub(crate) fn card_preview_time(segment: &TextSegment, fps: u32) -> Option<f64> {
    if fps == 0
        || !segment.start.is_finite()
        || !segment.end.is_finite()
        || segment.start < 0.0
        || segment.end <= segment.start
    {
        return None;
    }
    let frame = (segment.start * f64::from(fps)).ceil();
    if frame > f64::from(u32::MAX) {
        return None;
    }
    let time = frame / f64::from(fps);
    (time >= segment.start && time < segment.end).then_some(time)
}

pub(crate) fn card_error_message(error: &TitleCardError) -> String {
    match error {
        TitleCardError::ContentBeforeIntro => tr::editor::title_cards::content_before_intro(),
        TitleCardError::MissingTimeline | TitleCardError::MissingFootage => {
            tr::editor::title_cards::missing_footage()
        }
        TitleCardError::MissingCard => tr::editor::title_cards::changed(),
        TitleCardError::InvalidDuration => tr::editor::title_cards::invalid_duration(),
        TitleCardError::DuplicateRole | TitleCardError::DuplicateId => {
            tr::editor::title_cards::duplicate_card()
        }
        TitleCardError::UnanchoredIntro => tr::editor::title_cards::dedicated_controls(),
        TitleCardError::InvalidTimeline => tr::editor::title_cards::invalid_timeline(),
        TitleCardError::UnsupportedTemplateVersion => {
            tr::editor::title_cards::unsupported_template()
        }
        TitleCardError::InvalidMetadata(_) => tr::editor::title_cards::invalid_content(),
    }
    .into()
}

fn image_target(
    project: &ProjectConfiguration,
    original: &cap_project::TitleCard,
) -> Option<usize> {
    project
        .timeline
        .as_ref()?
        .text_segments
        .iter()
        .position(|segment| {
            segment.title_card.as_ref().is_some_and(|current| {
                current.id == original.id && current.background == original.background
            })
        })
}

impl EditorWindow {
    fn title_card_export_current(
        &self,
        request: &Arc<()>,
        project_path: &Path,
        instance: &std::sync::Weak<cap_editor::EditorInstance>,
    ) -> bool {
        self.sidebar.title_cards.exports(request)
            && self.project_path == project_path
            && self
                .instance
                .as_ref()
                .is_some_and(|current| std::sync::Weak::ptr_eq(&Arc::downgrade(current), instance))
    }

    fn export_title_card_image(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.title_cards.export_request.is_some() || !self.project_ready() {
            return;
        }
        self.stop_canvas_text_edit(cx);
        self.end_field_edit(cx);
        self.close_color_picker(cx);
        let Some(segment) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.text_segments.get(index))
        else {
            return;
        };
        let Some(card) = &segment.title_card else {
            return;
        };
        let Some(time) = card_export_time(segment) else {
            self.title_card_error(
                tr::editor::title_cards::export_invalid_card().into(),
                window,
                cx,
            );
            return;
        };
        let filename = match card.role {
            TitleCardRole::Intro => "cover.png",
            TitleCardRole::Outro => "outro.png",
        };
        let instance = self.instance.as_ref().unwrap();
        let metadata = instance.meta().clone();
        let instance = Arc::downgrade(instance);
        let project_path = self.project_path.clone();
        let snapshot = self.project.clone();
        let force = cfg!(target_os = "windows")
            || crate::store::load()
                .export
                .is_some_and(|prefs| prefs.force_ffmpeg_decoder);
        self.stop_playback(cx);
        let request = Arc::new(());
        self.sidebar.title_cards.error = None;
        self.sidebar.title_cards.exported = None;
        self.sidebar.title_cards.export_request = Some(request.clone());
        self.sidebar.title_cards.export_task = Some(cx.spawn_in(
            window,
            async move |this, cx: &mut AsyncWindowContext| {
                let result: Result<Option<(PngDestination, StagedPng, u32, u32)>, String> = async {
                    if !this
                        .update_in(cx, |this, _, _| {
                            this.title_card_export_current(&request, &project_path, &instance)
                        })
                        .unwrap_or(false)
                    {
                        return Ok(None);
                    }
                    #[cfg(target_os = "macos")]
                    let chosen = crate::platform::try_save_file_panel(filename, &["png"])?;
                    #[cfg(not(target_os = "macos"))]
                    let chosen =
                        crate::platform::save_file_panel_async(filename, &["png"], cx).await;
                    let Some(chosen) = chosen else {
                        return Ok(None);
                    };
                    let destination = PngDestination::capture(&chosen, &project_path, &[])?;
                    if !this
                        .update_in(cx, |this, _, _| {
                            this.title_card_export_current(&request, &project_path, &instance)
                        })
                        .unwrap_or(false)
                    {
                        return Ok(None);
                    }
                    let root = project_path.clone();
                    let (destination, snapshot) = cx
                        .background_executor()
                        .spawn(async move {
                            let protected_values = [
                                serde_json::to_value(&snapshot)
                                    .map_err(|error| error.to_string())?,
                                serde_json::to_value(&metadata)
                                    .map_err(|error| error.to_string())?,
                            ];
                            let protected = protected_image_paths(&root, &protected_values);
                            destination.ensure_unprotected(&protected)?;
                            Ok::<_, String>((destination, snapshot))
                        })
                        .await?;
                    let root = project_path.clone();
                    let image = gpui_tokio::Tokio::spawn(cx, async move {
                        cap_export::preview::render_still_with_config(
                            root,
                            snapshot,
                            time,
                            XY::new(1920, 1920),
                            force,
                        )
                        .await
                    })
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| error.to_string())?;
                    if !this
                        .update_in(cx, |this, _, _| {
                            this.title_card_export_current(&request, &project_path, &instance)
                        })
                        .unwrap_or(false)
                    {
                        return Ok(None);
                    }
                    cx.background_executor()
                        .spawn(async move {
                            let staged = StagedPng::write(&destination, &image.png)?;
                            Ok(Some((destination, staged, image.width, image.height)))
                        })
                        .await
                }
                .await;
                this.update_in(cx, |this, window, cx| {
                    if !this.title_card_export_current(&request, &project_path, &instance) {
                        if this.sidebar.title_cards.exports(&request) {
                            this.sidebar.title_cards.cancel_export();
                            cx.notify();
                        }
                        return;
                    }
                    this.sidebar.title_cards.cancel_export();
                    let saved = result.and_then(|result| {
                        let Some((destination, staged, width, height)) = result else {
                            return Ok(None);
                        };
                        let values = [serde_json::to_value(&this.project)
                            .map_err(|error| error.to_string())?];
                        let protected = protected_image_paths(&project_path, &values);
                        destination.publish(&staged, &protected)?;
                        Ok(Some(tr::editor::title_cards::export_saved(
                            format!("{width} × {height}"),
                            destination.path.display(),
                        )))
                    });
                    match saved {
                        Ok(Some(message)) => {
                            this.sidebar.title_cards.exported = Some(message.clone());
                            this.show_notice(message, window, cx);
                        }
                        Ok(None) => cx.notify(),
                        Err(error) => this.title_card_error(error, window, cx),
                    }
                    cx.notify();
                })
                .ok();
            },
        ));
        cx.notify();
    }

    pub(crate) fn title_card_edit(
        &mut self,
        reason: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut ProjectConfiguration) -> Result<bool, TitleCardError>,
    ) -> bool {
        if !self.project_ready() || self.voiceover.is_busy() {
            return false;
        }
        let mut next = self.project.clone();
        let changed = match change(&mut next) {
            Ok(changed) => changed,
            Err(error) => {
                self.title_card_error(card_error_message(&error), window, cx);
                return false;
            }
        };
        if !changed {
            return false;
        }
        self.sidebar.title_cards.error = None;
        self.sidebar.title_cards.applying = true;
        self.edit_project_global(reason, window, cx, move |project| {
            *project = next;
            true
        });
        self.sidebar.title_cards.applying = false;
        true
    }

    pub(crate) fn title_card_error(
        &mut self,
        message: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sidebar.title_cards.error = Some(message.clone());
        self.show_notice(message, window, cx);
    }

    pub(crate) fn selected_title_card(&self) -> Option<(usize, TitleCardRole)> {
        let selection = self.sidebar_selection()?;
        let [index] = selection.indices.as_slice() else {
            return None;
        };
        if selection.track != TrackKind::Text {
            return None;
        }
        let segment = self.project.timeline.as_ref()?.text_segments.get(*index)?;
        Some((*index, segment.title_card.as_ref()?.role))
    }

    pub(crate) fn title_card_workspace_open(&self) -> bool {
        !self.clips.open
            && !self.assistant.open
            && (self.sidebar.title_cards.empty_role.is_some()
                || self.selected_title_card().is_some())
    }

    pub(crate) fn close_title_card_workspace(&mut self, cx: &mut Context<Self>) {
        self.sidebar.title_cards.empty_role = None;
        self.sidebar.title_cards.layers.close_person_picker();
        self.stop_canvas_text_edit(cx);
        self.set_selection(None, cx);
        cx.notify();
    }

    pub(crate) fn open_title_card_workspace(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let role = self.sidebar.title_cards.last_role.unwrap_or_else(|| {
            if self.project.title_card(TitleCardRole::Intro).is_none()
                && self.project.title_card(TitleCardRole::Outro).is_some()
            {
                TitleCardRole::Outro
            } else {
                TitleCardRole::Intro
            }
        });
        self.browse_title_card(role, window, cx);
        self.focus_root(window, cx);
    }

    pub(crate) fn browse_title_card(
        &mut self,
        role: TitleCardRole,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_canvas_text_edit(cx);
        self.dismiss_sidebar_panels(cx);
        self.arm_shape_tool(None, cx);
        self.clear_redaction_tool();
        self.sidebar.title_cards.error = None;
        self.sidebar.title_cards.last_role = Some(role);
        self.sidebar.title_cards.layers.close_person_picker();
        if self.clips.open {
            self.close_clips(window, cx);
        }
        self.assistant.open = false;
        self.assistant.model_menu = false;
        self.assistant.skill_menu = false;
        if self.sidebar.tab == crate::editor_sidebar::SidebarTab::Assistant {
            self.sidebar.tab = crate::editor_sidebar::SidebarTab::Captions;
        }
        if self.project.title_card(role).is_some() {
            self.focus_title_card(role, cx);
        } else {
            self.set_selection(None, cx);
            self.sidebar.title_cards.empty_role = Some(role);
            self.sidebar.scroll.set_offset(gpui::point(px(0.), px(0.)));
            cx.notify();
        }
    }

    pub(crate) fn open_title_card(
        &mut self,
        role: TitleCardRole,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::app_icon::record_feature(crate::app_icon::CreatorFeature::TitleCard, cx);
        self.end_field_edit(cx);
        self.close_color_picker(cx);
        self.sidebar.title_cards.error = None;
        if self.project.title_card(role).is_none() {
            let title = match role {
                TitleCardRole::Intro => tr::editor::title_cards::default_intro(),
                TitleCardRole::Outro => tr::editor::title_cards::default_outro(),
            };
            let mut segment = TextSegment::new_title_card(role, title);
            segment.track = title_card_lane(&self.project);
            let card = segment.title_card.as_mut().unwrap();
            card.background = TitleCardBackground::Silk {
                config: crate::cover_templates::silk_preset("studio_obsidian").to_config(),
            };
            card.layers = crate::cover_templates::starting_layers(self.cover_output());
            if !self.title_card_edit("title-card-create", window, cx, move |project| {
                project
                    .upsert_title_card(segment)
                    .map(|change| change.changed)
            }) {
                return;
            }
        }
        self.focus_title_card(role, cx);
        if let Some((index, _)) = self.selected_title_card()
            && self.cover_layer(index, 0).is_some()
        {
            self.canvas_selection =
                Some(crate::editor_canvas::CanvasSelection::CoverLayer(index, 0));
        }
    }

    pub(crate) fn focus_title_card(&mut self, role: TitleCardRole, cx: &mut Context<Self>) {
        let Some((index, time, end, lane)) = self.project.timeline.as_ref().and_then(|timeline| {
            timeline
                .text_segments
                .iter()
                .enumerate()
                .find_map(|(index, segment)| {
                    segment
                        .title_card
                        .as_ref()
                        .filter(|card| card.role == role)
                        .and_then(|_| {
                            card_preview_time(segment, crate::editor_window::EDITOR_PREVIEW_FPS)
                                .map(|time| (index, time, segment.end, segment.track))
                        })
                })
        }) else {
            return;
        };
        self.clips.open = false;
        self.sidebar.title_cards.empty_role = None;
        self.sidebar.title_cards.last_role = Some(role);
        self.set_selection(Some(Selection::single(TrackKind::Text, index)), cx);
        if self.canvas_selection == Some(crate::editor_canvas::CanvasSelection::Text(index)) {
            self.canvas_selection = None;
        }
        self.show_cover_on_canvas(index, cx);
        self.reveal_timeline_range(time, end, cx);
        self.reveal_timeline_row(TrackKind::Text, lane, cx);
    }

    pub(crate) fn update_title_card(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut TextSegment),
    ) {
        self.title_card_edit("title-card-update", window, cx, move |project| {
            let Some(mut segment) = project
                .timeline
                .as_ref()
                .and_then(|timeline| timeline.text_segments.get(index))
                .cloned()
            else {
                return Err(TitleCardError::MissingCard);
            };
            if segment.title_card.is_none() {
                return Err(TitleCardError::MissingCard);
            }
            change(&mut segment);
            project
                .upsert_title_card(segment)
                .map(|change| change.changed)
        });
    }

    pub(crate) fn commit_title_card_field(
        &mut self,
        index: usize,
        key: FieldKey,
        text: String,
        final_commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(key, FieldKey::TitleCardDuration(_)) && !final_commit {
            return;
        }
        if matches!(key, FieldKey::TitleCardDuration(_)) {
            let Some(duration) = ui::parse_number(&text).filter(|value| value.is_finite()) else {
                self.title_card_error(
                    tr::editor::title_cards::invalid_duration().into(),
                    window,
                    cx,
                );
                return;
            };
            self.set_title_card_hold(index, duration, window, cx);
            return;
        }
        self.update_title_card(index, window, cx, move |segment| {
            let Some(card) = segment.title_card.as_mut() else {
                return;
            };
            match key {
                FieldKey::TitleCardSubtitle(_) => card.subtitle = text,
                FieldKey::TitleCardKicker(_) => card.kicker = text,
                _ => {}
            }
        });
    }

    pub(crate) fn set_title_card_hold(
        &mut self,
        index: usize,
        seconds: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_title_card(index, window, cx, move |segment| {
            segment.end = segment.start + seconds;
        });
    }

    pub(crate) fn delete_title_card_selection(
        &mut self,
        selection: &Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if selection.track != TrackKind::Text {
            return None;
        }
        let timeline = self.project.timeline.as_ref()?;
        let roles: Vec<_> = selection
            .indices
            .iter()
            .filter_map(|&index| {
                timeline
                    .text_segments
                    .get(index)?
                    .title_card
                    .as_ref()
                    .map(|card| card.role)
            })
            .collect();
        if roles.is_empty() {
            return None;
        }
        let indices = selection.indices.clone();
        Some(
            self.title_card_edit("title-card-delete", window, cx, move |project| {
                let timeline = project
                    .timeline
                    .as_mut()
                    .ok_or(TitleCardError::MissingTimeline)?;
                let ordinary: Vec<_> = indices
                    .into_iter()
                    .filter(|&index| {
                        timeline
                            .text_segments
                            .get(index)
                            .is_some_and(|segment| segment.title_card.is_none())
                    })
                    .collect();
                editor_edits::delete_segments(timeline, TrackKind::Text, &ordinary);
                for role in roles {
                    project.remove_title_card(role)?;
                }
                Ok(true)
            }),
        )
    }

    fn pick_title_card_image(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.asset_import_busy() {
            self.show_notice(tr::editor::assets::busy(), window, cx);
            return;
        }
        let Some(card) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.text_segments.get(index))
            .and_then(|segment| segment.title_card.clone())
        else {
            return;
        };
        self.end_field_edit(cx);
        self.close_color_picker(cx);
        self.sidebar.title_cards.error = None;
        self.sidebar.title_cards.picking_image = true;
        let project_path = self.project_path.clone();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            #[cfg(target_os = "linux")]
            let source = crate::platform::open_file_panel_async(
                &[(
                    tr::editor::window::image::filter(),
                    crate::import::OVERLAY_IMAGE_EXTENSIONS,
                )],
                None,
                cx,
            )
            .await;
            #[cfg(not(target_os = "linux"))]
            let source = crate::import::pick_import_file(
                &[(
                    tr::editor::window::image::filter(),
                    crate::import::OVERLAY_IMAGE_EXTENSIONS,
                )],
                cx,
            )
            .await;
            if this.update_in(cx, |_, _, _| ()).is_err() {
                return;
            }
            let imported = match source {
                Some(source) => Some(
                    cx.background_executor()
                        .spawn(async move {
                            let is_dark = fs::read(&source).map_or(true, |bytes| {
                                crate::cover_templates::image_bytes_is_dark(&bytes, 0.18, 0.42)
                            });
                            let imported =
                                crate::import::import_editor_image(&project_path, &source)?;
                            let record = asset_library::ensure_record(
                                &project_path,
                                &AssetRecord {
                                    path: imported.path,
                                    name: imported.name,
                                    kind: AssetKind::Photo,
                                    source: None,
                                    rendition: None,
                                },
                            )?;
                            Ok::<_, String>((record, is_dark))
                        })
                        .await,
                ),
                None => None,
            };
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.picking_image = false;
                match imported {
                    Some(Ok((record, is_dark))) => {
                        this.remember_project_asset(record.clone(), cx);
                        let current = image_target(&this.project, &card);
                        if let Some(index) = current {
                            this.update_title_card(index, window, cx, move |segment| {
                                let card = segment.title_card.as_mut().unwrap();
                                card.background = TitleCardBackground::ProjectImage {
                                    path: record.path,
                                    fit: TitleCardImageFit::Cover,
                                    focus: XY::new(0.5, 0.5),
                                    dim: 0.18,
                                    scrim: 0.42,
                                    scrim_angle: 180.0,
                                };
                                crate::cover_templates::adapt_cover_text_contrast(card, is_dark);
                            });
                        } else {
                            this.title_card_error(
                                tr::editor::title_cards::changed().into(),
                                window,
                                cx,
                            );
                        }
                    }
                    Some(Err(error)) => this.title_card_error(error, window, cx),
                    None => cx.notify(),
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn render_title_card_entries(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div().flex().gap(px(6.)).children(
                    [
                        (
                            TitleCardRole::Intro,
                            "create-intro",
                            tr::editor::title_cards::intro(),
                        ),
                        (
                            TitleCardRole::Outro,
                            "create-outro",
                            tr::editor::title_cards::outro(),
                        ),
                    ]
                    .into_iter()
                    .map(|(role, id, label)| {
                        div().flex_1().min_w_0().child(
                            ui::Button::plain(
                                &theme,
                                id,
                                ui::ButtonVariant::Gray,
                                ui::ButtonSize::Sm,
                            )
                            .label(label)
                            .icon("icons/plus.svg")
                            .full_width()
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.browse_title_card(role, window, cx);
                                },
                            )),
                        )
                    }),
                ),
            )
            .children(self.sidebar.title_cards.error.as_ref().map(|error| {
                div()
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .child(error.clone())
            }))
            .child(self.render_title_card_library(None, cx))
            .into_any_element()
    }

    fn render_title_card_hold(
        &self,
        index: usize,
        current: f64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let chip = |id: SharedString, seconds: f64, pressed: bool| {
            ui::EditorButton::plain(&theme, id)
                .choice(&theme)
                .grow()
                .height(px(32.))
                .text_size(px(12.))
                .label(hold_label(seconds))
                .pressed(pressed)
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .gap(px(6.))
                    .children(TITLE_CARD_HOLD_PRESETS.iter().map(|&seconds| {
                        chip(
                            SharedString::from(format!("title-card-hold-{seconds}")),
                            seconds,
                            same_hold(seconds, current),
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.set_title_card_hold(index, seconds, window, cx)
                            },
                        ))
                    })),
            )
            .child(self.render_number_field(
                FieldKey::TitleCardDuration(index),
                tr::editor::title_cards::seconds(),
                64.,
            ))
            .into_any_element()
    }

    fn render_title_card_roles(&self, role: TitleCardRole, cx: &mut Context<Self>) -> AnyElement {
        let roles = [TitleCardRole::Intro, TitleCardRole::Outro];
        ui::SegmentedControl::editor(
            &self.theme,
            "cover-role",
            roles
                .into_iter()
                .map(|value| {
                    let label = match value {
                        TitleCardRole::Intro => tr::editor::cover_templates::cover(),
                        TitleCardRole::Outro => tr::editor::cover_templates::outro(),
                    };
                    ui::SegmentOption::new(label, value == role)
                })
                .collect(),
        )
        .stretch()
        .on_select(cx.listener(move |this, selected: &usize, window, cx| {
            let next = roles[*selected];
            if next != role {
                this.browse_title_card(next, window, cx);
            }
        }))
        .into_any_element()
    }

    pub(crate) fn render_empty_title_card(
        &self,
        role: TitleCardRole,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let (label, hint, action) = match role {
            TitleCardRole::Intro => (
                tr::editor::title_cards::intro(),
                tr::editor::cover_templates::intro_hint(),
                tr::editor::cover_templates::create_cover(),
            ),
            TitleCardRole::Outro => (
                tr::editor::title_cards::outro(),
                tr::editor::cover_templates::outro_hint(),
                tr::editor::cover_templates::create_outro(),
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(16.))
            .child(
                ui::SelectionHeader::plain(&theme, "empty-title-card", label)
                    .on_done(cx.listener(|this, _, _, cx| this.close_title_card_workspace(cx))),
            )
            .child(self.render_title_card_roles(role, cx))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .child(hint),
            )
            .child(
                ui::EditorButton::plain(&theme, "create-title-card")
                    .outlined(&theme)
                    .left_icon("icons/plus.svg")
                    .label(action)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_title_card(role, window, cx);
                    })),
            )
            .children(self.sidebar.title_cards.error.as_ref().map(|error| {
                div()
                    .text_size(px(12.))
                    .text_color(gpui::rgb(0xdc2626))
                    .child(error.clone())
            }))
            .into_any_element()
    }

    pub(crate) fn video_content_range(&self) -> Option<(f64, f64)> {
        let total = self.total_duration();
        if !total.is_finite() || total <= 0.1 {
            return None;
        }
        let start = self
            .project
            .title_card(TitleCardRole::Intro)
            .filter(|s| s.enabled)
            .map_or(0.0, |s| s.end);
        let end = self
            .project
            .title_card(TitleCardRole::Outro)
            .filter(|s| s.enabled)
            .map_or(total, |s| s.start.min(total));
        (end > start + 0.1).then_some((start, end))
    }

    fn decode_render_thumb(bytes: &[u8]) -> Option<Arc<RenderImage>> {
        let mut rgba = image::load_from_memory(bytes)
            .ok()?
            .thumbnail(320, 180)
            .to_rgba8();
        for pixel in rgba.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        Some(Arc::new(RenderImage::new(smallvec::smallvec![
            image::Frame::new(rgba)
        ])))
    }

    pub(crate) fn ensure_cover_frame_strip(
        &mut self,
        force_refresh: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project_ready() || self.sidebar.title_cards.frame_strip_loading {
            return;
        }
        let Some((start, end)) = self.video_content_range() else {
            return;
        };
        let duration_key = ((end - start) * 10.0).round() as u64;
        let key = (self.project_path.clone(), duration_key);
        if !force_refresh && self.sidebar.title_cards.frame_strip_key.as_ref() == Some(&key) {
            return;
        }
        let root = self.project_path.clone();
        let snapshot = self.project.clone();
        let force_ffmpeg = cfg!(target_os = "windows")
            || crate::store::load()
                .export
                .is_some_and(|prefs| prefs.force_ffmpeg_decoder);
        let span = end - start;
        let timestamps: Vec<f64> = [0.05_f64, 0.25, 0.50, 0.75, 0.92]
            .into_iter()
            .map(|frac| start + span * frac)
            .collect();
        self.sidebar.title_cards.frame_strip.clear();
        self.sidebar.title_cards.frame_strip_key = Some(key.clone());
        self.sidebar.title_cards.frame_strip_loading = true;
        self.sidebar.title_cards.frame_strip_task = Some(cx.spawn_in(
            window,
            async move |this, cx: &mut AsyncWindowContext| {
                for ts in timestamps {
                    let root_c = root.clone();
                    let snap_c = snapshot.clone();
                    let rendered = gpui_tokio::Tokio::spawn(cx, async move {
                        cap_export::preview::render_still_with_config(
                            root_c,
                            snap_c,
                            ts,
                            XY::new(320, 180),
                            force_ffmpeg,
                        )
                        .await
                    })
                    .await;
                    let Ok(Ok(image)) = rendered else {
                        continue;
                    };
                    let thumb = cx
                        .background_executor()
                        .spawn(async move { Self::decode_render_thumb(&image.png) })
                        .await;
                    let keep_going = this
                        .update(cx, |this, cx| {
                            if this.sidebar.title_cards.frame_strip_key.as_ref() != Some(&key) {
                                return false;
                            }
                            if let Some(thumb) = thumb {
                                this.sidebar.title_cards.frame_strip.push((ts, thumb));
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !keep_going {
                        return;
                    }
                }
                this.update(cx, |this, cx| {
                    if this.sidebar.title_cards.frame_strip_key.as_ref() == Some(&key) {
                        this.sidebar.title_cards.frame_strip_loading = false;
                        cx.notify();
                    }
                })
                .ok();
            },
        ));
        cx.notify();
    }

    pub(crate) fn capture_video_frame_as_cover(
        &mut self,
        index: usize,
        timestamp: Option<f64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.title_cards.capturing_frame || !self.project_ready() {
            return;
        }
        let Some((start, end)) = self.video_content_range() else {
            self.title_card_error(
                tr::editor::title_cards::missing_footage().into(),
                window,
                cx,
            );
            return;
        };
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        let playhead = self.playhead_time();
        let ts = timestamp.unwrap_or_else(|| {
            if playhead >= start && playhead < end {
                playhead
            } else {
                start + (end - start) * 0.1
            }
        });
        let root = self.project_path.clone();
        let snapshot = self.project.clone();
        let force_ffmpeg = cfg!(target_os = "windows")
            || crate::store::load()
                .export
                .is_some_and(|prefs| prefs.force_ffmpeg_decoder);
        self.sidebar.title_cards.capturing_frame = true;
        self.sidebar.title_cards.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let root_render = root.clone();
            let result: Result<(AssetRecord, bool), String> = async {
                let image = gpui_tokio::Tokio::spawn(cx, async move {
                    cap_export::preview::render_still_with_config(
                        root_render,
                        snapshot,
                        ts,
                        XY::new(1920, 1920),
                        force_ffmpeg,
                    )
                    .await
                })
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())?;
                let saved = cx
                    .background_executor()
                    .spawn(async move {
                        let is_dark =
                            crate::cover_templates::image_bytes_is_dark(&image.png, 0.15, 0.45);
                        let (record, _) = crate::personas::save_layer_image(
                            &root,
                            image.png,
                            format!("cover-frame-{ts:.1}s"),
                        )?;
                        Ok::<_, String>((record, is_dark))
                    })
                    .await?;
                Ok(saved)
            }
            .await;
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.capturing_frame = false;
                match result {
                    Ok((record, is_dark)) => {
                        this.remember_project_asset(record.clone(), cx);
                        if let Some(target_index) = this.card_index_by_id(&card_id) {
                            this.update_title_card(target_index, window, cx, move |segment| {
                                let card = segment.title_card.as_mut().unwrap();
                                card.background = TitleCardBackground::ProjectImage {
                                    path: record.path,
                                    fit: TitleCardImageFit::Cover,
                                    focus: XY::new(0.5, 0.5),
                                    dim: 0.15,
                                    scrim: 0.45,
                                    scrim_angle: 180.0,
                                };
                                crate::cover_templates::adapt_cover_text_contrast(card, is_dark);
                                if card.has_title_layer() {
                                    card.hide_title = false;
                                }
                            });
                            this.show_cover_on_canvas(target_index, cx);
                        }
                    }
                    Err(error) => this.title_card_error(error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn apply_cover_wallpaper(
        &mut self,
        index: usize,
        id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(source) = crate::editor_sidebar::wallpaper_path(id) else {
            return;
        };
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        let project_path = self.project_path.clone();
        self.sidebar.title_cards.error = None;
        self.sidebar.title_cards.picking_image = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let is_dark = fs::read(&source).map_or(true, |bytes| {
                        crate::cover_templates::image_bytes_is_dark(&bytes, 0.12, 0.45)
                    });
                    let imported = crate::import::import_editor_image(&project_path, &source)?;
                    let record = asset_library::ensure_record(
                        &project_path,
                        &AssetRecord {
                            path: imported.path,
                            name: imported.name,
                            kind: AssetKind::Photo,
                            source: None,
                            rendition: None,
                        },
                    )?;
                    Ok::<_, String>((record, is_dark))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.picking_image = false;
                match result {
                    Ok((record, is_dark)) => {
                        this.remember_project_asset(record.clone(), cx);
                        if let Some(target) = this.card_index_by_id(&card_id) {
                            this.update_title_card(target, window, cx, move |segment| {
                                let card = segment.title_card.as_mut().unwrap();
                                card.background = TitleCardBackground::ProjectImage {
                                    path: record.path,
                                    fit: TitleCardImageFit::Cover,
                                    focus: XY::new(0.5, 0.5),
                                    dim: 0.12,
                                    scrim: 0.45,
                                    scrim_angle: 180.0,
                                };
                                crate::cover_templates::adapt_cover_text_contrast(card, is_dark);
                            });
                        }
                    }
                    Err(error) => this.title_card_error(error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn ensure_cover_unsplash_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.title_cards.unsplash.input.is_some() {
            return;
        }
        let input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
        input.update(cx, |input, _| {
            input.set_placeholder(tr::editor::cover_templates::unsplash_placeholder());
        });
        let subscription =
            cx.subscribe_in(&input, window, |this: &mut Self, _, event, window, cx| {
                if matches!(event, ui::TextInputEvent::Confirmed) {
                    this.search_cover_unsplash(None, window, cx);
                }
            });
        self.observe_sidebar_input(&input, cx);
        self.push_text_subscription(subscription);
        if crate::editor_assets::cached_credentials(crate::stock_media::Provider::Unsplash)
            == Some(false)
            && crate::editor_assets::cached_credentials(crate::stock_media::Provider::Pixabay)
                == Some(true)
        {
            self.sidebar.title_cards.unsplash.provider = crate::stock_media::Provider::Pixabay;
        }
        self.sidebar.title_cards.unsplash.input = Some(input);
    }

    fn search_cover_unsplash(
        &mut self,
        override_query: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ensure_cover_unsplash_input(window, cx);
        if let Some(query) = override_query
            && let Some(input) = self.sidebar.title_cards.unsplash.input.clone()
        {
            input.update(cx, |input, cx| input.set_text(query, cx));
        }
        let query = self
            .sidebar
            .title_cards
            .unsplash
            .input
            .as_ref()
            .map(|input| input.read(cx).text().trim().to_owned())
            .unwrap_or_default();
        if query.is_empty() {
            return;
        }
        let provider =
            if crate::editor_assets::cached_credentials(crate::stock_media::Provider::Unsplash)
                == Some(false)
                && crate::editor_assets::cached_credentials(crate::stock_media::Provider::Pixabay)
                    == Some(true)
            {
                crate::stock_media::Provider::Pixabay
            } else {
                crate::stock_media::Provider::Unsplash
            };
        let client = match self.stock_client() {
            Ok(client) => client,
            Err(error) => {
                self.sidebar.title_cards.unsplash.error =
                    Some(crate::editor_assets::stock_error(&error));
                cx.notify();
                return;
            }
        };
        let output = self.cover_output();
        let orientation = if output.1 > output.0 {
            crate::stock_media::Orientation::Portrait
        } else {
            crate::stock_media::Orientation::Landscape
        };
        let ui = &mut self.sidebar.title_cards.unsplash;
        ui.provider = provider;
        ui.generation = ui.generation.wrapping_add(1);
        let generation = ui.generation;
        ui.searching = true;
        ui.error = None;
        ui.searched = true;
        ui.results.clear();
        ui.thumbs.clear();
        ui.thumb_loading.clear();
        let request = crate::stock_media::SearchRequest {
            provider,
            kind: crate::stock_media::MediaKind::Photo,
            query,
            page: 1,
            per_page: 12,
            orientation,
        };
        ui.search_task = Some(cx.spawn_in(window, async move |this, cx| {
            let client_req = client.clone();
            let result = gpui_tokio::Tokio::spawn(cx, async move {
                let key = crate::editor_assets::stock_key(provider).await?;
                let creds = crate::editor_assets::credentials_for(provider, &key);
                client_req.search(&creds, request).await
            })
            .await;
            let result = match result {
                Ok(inner) => inner,
                Err(_) => Err(crate::stock_media::StockError::Network),
            };
            this.update_in(cx, |this, window, cx| {
                if this.sidebar.title_cards.unsplash.generation != generation {
                    return;
                }
                this.sidebar.title_cards.unsplash.searching = false;
                match result {
                    Ok(page) => {
                        let assets = page.assets;
                        this.sidebar.title_cards.unsplash.results = assets.clone();
                        for asset in assets {
                            this.load_cover_unsplash_thumb(
                                asset,
                                client.clone(),
                                generation,
                                window,
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        this.sidebar.title_cards.unsplash.error =
                            Some(crate::editor_assets::stock_error(&error));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn load_cover_unsplash_thumb(
        &mut self,
        asset: crate::stock_media::Asset,
        client: Arc<crate::stock_media::StockMediaClient>,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = asset.id.clone();
        if !self
            .sidebar
            .title_cards
            .unsplash
            .thumb_loading
            .insert(id.clone())
        {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let bytes =
                gpui_tokio::Tokio::spawn(cx, async move { client.thumbnail_bytes(&asset).await })
                    .await;
            let Ok(Ok(bytes)) = bytes else {
                this.update(cx, |this, _| {
                    if this.sidebar.title_cards.unsplash.generation == generation {
                        this.sidebar.title_cards.unsplash.thumb_loading.remove(&id);
                    }
                })
                .ok();
                return;
            };
            let decoded = cx
                .background_executor()
                .spawn(async move { Self::decode_render_thumb(&bytes) })
                .await;
            this.update(cx, |this, cx| {
                if this.sidebar.title_cards.unsplash.generation != generation {
                    return;
                }
                this.sidebar.title_cards.unsplash.thumb_loading.remove(&id);
                if let Some(image) = decoded {
                    this.sidebar.title_cards.unsplash.thumbs.insert(id, image);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply_cover_unsplash_asset(
        &mut self,
        index: usize,
        asset: crate::stock_media::Asset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.title_cards.unsplash.downloading.is_some() {
            return;
        }
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        let client = match self.stock_client() {
            Ok(client) => client,
            Err(error) => {
                self.sidebar.title_cards.unsplash.error =
                    Some(crate::editor_assets::stock_error(&error));
                cx.notify();
                return;
            }
        };
        let rendition = asset
            .renditions
            .iter()
            .position(|r| r.label == "regular")
            .or_else(|| {
                asset
                    .renditions
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.width.unwrap_or(0) <= 2400)
                    .max_by_key(|(_, r)| r.width.unwrap_or(0))
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        let asset_id = asset.id.clone();
        let provider = asset.provider;
        let project_path = self.project_path.clone();
        let title = if asset.description.trim().is_empty() {
            format!("cover-{asset_id}")
        } else {
            asset.description.chars().take(40).collect()
        };
        self.sidebar.title_cards.unsplash.downloading = Some(asset_id);
        self.sidebar.title_cards.unsplash.error = None;
        self.sidebar.title_cards.unsplash.download_task = Some(cx.spawn_in(
            window,
            async move |this, cx: &mut AsyncWindowContext| {
                let result: Result<(AssetRecord, bool), String> = async {
                    let outcome = gpui_tokio::Tokio::spawn(cx, async move {
                        let key = if provider == crate::stock_media::Provider::Unsplash {
                            Some(crate::editor_assets::stock_key(provider).await?)
                        } else {
                            crate::editor_assets::stock_key(provider).await.ok()
                        };
                        let creds = match key.as_deref() {
                            Some(key) => crate::editor_assets::credentials_for(provider, key),
                            None => crate::stock_media::Credentials::default(),
                        };
                        client
                            .download_with_progress(
                                &creds,
                                &asset,
                                rendition,
                                20 * 1024 * 1024,
                                |_, _| {},
                            )
                            .await
                    })
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| crate::editor_assets::stock_error(&error))?;
                    let bytes = match outcome {
                        crate::stock_media::DownloadOutcome::Ready(media) => media.bytes,
                        crate::stock_media::DownloadOutcome::NeedsTracking { media, .. } => {
                            media.bytes
                        }
                    };
                    let saved = cx
                        .background_executor()
                        .spawn(async move {
                            let is_dark =
                                crate::cover_templates::image_bytes_is_dark(&bytes, 0.15, 0.48);
                            let (record, _) =
                                crate::personas::save_layer_image(&project_path, bytes, title)?;
                            Ok::<_, String>((record, is_dark))
                        })
                        .await?;
                    Ok(saved)
                }
                .await;
                this.update_in(cx, |this, window, cx| {
                    this.sidebar.title_cards.unsplash.downloading = None;
                    match result {
                        Ok((record, is_dark)) => {
                            this.remember_project_asset(record.clone(), cx);
                            if let Some(target) = this.card_index_by_id(&card_id) {
                                this.update_title_card(target, window, cx, move |segment| {
                                    let card = segment.title_card.as_mut().unwrap();
                                    card.background = TitleCardBackground::ProjectImage {
                                        path: record.path,
                                        fit: TitleCardImageFit::Cover,
                                        focus: XY::new(0.5, 0.5),
                                        dim: 0.15,
                                        scrim: 0.48,
                                        scrim_angle: 180.0,
                                    };
                                    crate::cover_templates::adapt_cover_text_contrast(
                                        card, is_dark,
                                    );
                                });
                            }
                        }
                        Err(error) => {
                            this.sidebar.title_cards.unsplash.error = Some(error);
                        }
                    }
                    cx.notify();
                })
                .ok();
            },
        ));
        cx.notify();
    }

    fn ensure_cover_library_photos(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.title_cards.lib_loading || (!force && self.sidebar.title_cards.lib_loaded) {
            return;
        }
        self.sidebar.title_cards.lib_loading = true;
        self.sidebar.title_cards.lib_task = Some(cx.spawn_in(window, async move |this, cx| {
            let photos: Vec<crate::global_library::LibraryItem> = cx
                .background_executor()
                .spawn(async move {
                    crate::global_library::items()
                        .into_iter()
                        .filter(|item| item.kind == AssetKind::Photo)
                        .take(16)
                        .collect()
                })
                .await;
            let loaded_ids: Vec<(String, PathBuf)> = photos
                .iter()
                .map(|item| (item.id.clone(), crate::global_library::path_of(item)))
                .collect();
            this.update(cx, |this, cx| {
                this.sidebar.title_cards.lib_photos = photos;
                this.sidebar.title_cards.lib_loaded = true;
                this.sidebar.title_cards.lib_loading = false;
                cx.notify();
            })
            .ok();
            for (id, path) in loaded_ids {
                let thumb = cx
                    .background_executor()
                    .spawn(async move {
                        let bytes = fs::read(&path).ok()?;
                        Self::decode_render_thumb(&bytes)
                    })
                    .await;
                if let Some(thumb) = thumb {
                    let keep = this
                        .update(cx, |this, cx| {
                            this.sidebar.title_cards.lib_thumbs.insert(id, thumb);
                            cx.notify();
                        })
                        .is_ok();
                    if !keep {
                        return;
                    }
                }
            }
        }));
        cx.notify();
    }

    fn apply_cover_library_photo(
        &mut self,
        index: usize,
        item: crate::global_library::LibraryItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.title_cards.lib_applying.is_some() {
            return;
        }
        let Some(card_id) = self.card_id_at(index) else {
            return;
        };
        let source = crate::global_library::path_of(&item);
        let project_path = self.project_path.clone();
        self.sidebar.title_cards.lib_applying = Some(item.id);
        self.sidebar.title_cards.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx: &mut AsyncWindowContext| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let is_dark = fs::read(&source).map_or(true, |bytes| {
                        crate::cover_templates::image_bytes_is_dark(&bytes, 0.12, 0.42)
                    });
                    let imported = crate::import::import_editor_image(&project_path, &source)?;
                    let record = asset_library::ensure_record(
                        &project_path,
                        &AssetRecord {
                            path: imported.path,
                            name: imported.name,
                            kind: AssetKind::Photo,
                            source: None,
                            rendition: None,
                        },
                    )?;
                    Ok::<_, String>((record, is_dark))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.sidebar.title_cards.lib_applying = None;
                match result {
                    Ok((record, is_dark)) => {
                        this.remember_project_asset(record.clone(), cx);
                        if let Some(target) = this.card_index_by_id(&card_id) {
                            this.update_title_card(target, window, cx, move |segment| {
                                let card = segment.title_card.as_mut().unwrap();
                                card.background = TitleCardBackground::ProjectImage {
                                    path: record.path,
                                    fit: TitleCardImageFit::Cover,
                                    focus: XY::new(0.5, 0.5),
                                    dim: 0.12,
                                    scrim: 0.42,
                                    scrim_angle: 180.0,
                                };
                                crate::cover_templates::adapt_cover_text_contrast(card, is_dark);
                            });
                        }
                    }
                    Err(error) => this.title_card_error(error, window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_mood_palette_bar(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let hex =
            |value: &str| rgb(u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or(0));
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .flex_none()
                    .child(tr::editor::cover_templates::mood_palette()),
            )
            .child(div().flex().items_center().gap(px(5.)).children(
                crate::cover_templates::MOOD_PALETTES.iter().map(|palette| {
                    let palette = *palette;
                    div()
                        .id(SharedString::from(format!("cover-mood-{}", palette.id)))
                        .w(px(20.))
                        .h(px(20.))
                        .rounded_full()
                        .flex_shrink_0()
                        .border_1()
                        .border_color(Hsla::from(theme.editor.line))
                        .cursor_pointer()
                        .hover(|el| el.border_color(Hsla::from(theme.editor.accent)))
                        .tooltip(move |_, cx| ui::Tooltip::new(&theme, palette.label()).view(cx))
                        .bg(gpui::linear_gradient(
                            135.0,
                            gpui::linear_color_stop(hex(palette.swatch_a), 0.0),
                            gpui::linear_color_stop(hex(palette.swatch_b), 1.0),
                        ))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.apply_cover_mood_palette(index, palette, window, cx)
                        }))
                }),
            ))
            .into_any_element()
    }

    fn render_template_preview_card(
        &self,
        index: usize,
        template: &'static crate::cover_templates::CoverTemplate,
        keep_background: bool,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let output = self.cover_output();
        let tall = output.1 as f64 > output.0 as f64 * 1.15;
        let card_h = if tall { 128. } else { 96. };
        let hex =
            |value: &str| rgb(u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or(0));
        let (c0, c1, c2) = crate::cover_templates::silk_preset(template.bg.silk_id).preview_hex();
        let items = template.preview_items(tall);
        let id = template.id;
        div()
            .id(SharedString::from(format!("cover-template-{id}")))
            .flex()
            .flex_col()
            .gap(px(4.))
            .cursor_pointer()
            .when(busy, |el| el.opacity(0.6))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.apply_cover_template(index, id, keep_background, window, cx)
            }))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(card_h))
                    .rounded(px(8.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(Hsla::from(theme.editor.line))
                    .hover(|el| el.border_color(Hsla::from(theme.editor.accent)))
                    .bg(gpui::linear_gradient(
                        135.0,
                        gpui::linear_color_stop(rgb(c0), 0.0),
                        gpui::linear_color_stop(rgb(c2), 1.0),
                    ))
                    .child(div().absolute().inset_0().bg(gpui::linear_gradient(
                        42.0,
                        gpui::linear_color_stop(Hsla::from(rgb(c1)).opacity(0.55), 0.0),
                        gpui::linear_color_stop(Hsla::from(rgb(c0)).opacity(0.0), 0.8),
                    )))
                    .children(items.into_iter().map(|item| {
                        let left = ((item.x - item.w * 0.5).clamp(0.0, 0.95)) * 100.0;
                        let top = ((item.y - item.h * 0.5).clamp(0.0, 0.95)) * 100.0;
                        let width = (item.w.clamp(0.08, 0.96)) * 100.0;
                        let height = (item.h.clamp(0.08, 0.92)) * 100.0;
                        if item.is_person {
                            return div()
                                .absolute()
                                .left(gpui::relative(left / 100.0))
                                .top(gpui::relative(top / 100.0))
                                .w(gpui::relative(width / 100.0))
                                .h(gpui::relative(height / 100.0))
                                .rounded_t(px(14.))
                                .bg(Hsla::from(hex(item.fill)).opacity(0.55))
                                .border_1()
                                .border_color(gpui::hsla(0., 0., 1., 0.25))
                                .into_any_element();
                        }
                        div()
                            .absolute()
                            .left(gpui::relative(left / 100.0))
                            .top(gpui::relative(top / 100.0))
                            .w(gpui::relative(width / 100.0))
                            .h(gpui::relative(height / 100.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .overflow_hidden()
                            .when(item.is_pill, |pill| pill.rounded(px(4.)).bg(hex(item.fill)))
                            .children(item.sample.map(|sample| {
                                div()
                                    .truncate()
                                    .text_size(px(if item.is_title { 12. } else { 8. }))
                                    .font_weight(if item.is_title {
                                        gpui::FontWeight::BLACK
                                    } else {
                                        gpui::FontWeight::SEMIBOLD
                                    })
                                    .text_color(hex(item.text_color))
                                    .child(sample)
                            }))
                            .into_any_element()
                    })),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .child(template.name()),
            )
            .into_any_element()
    }

    pub(crate) fn render_title_card_panel(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let Some(segment) = self
            .project
            .timeline
            .as_ref()
            .and_then(|timeline| timeline.text_segments.get(index))
        else {
            return div().into_any_element();
        };
        let Some(card) = segment.title_card.as_ref() else {
            return div().into_any_element();
        };
        let role = card.role;
        let exporting = self.sidebar.title_cards.export_request.is_some();
        let dimensions = self.instance.as_ref().map(|instance| {
            cap_rendering::ProjectUniforms::get_output_size(
                &instance.render_constants.options,
                &self.project,
                XY::new(1920, 1920),
            )
        });
        let busy = self.sidebar.title_cards.layers_busy();
        let active_tab = self.sidebar.title_cards.panel_tab;
        let hex =
            |value: &str| rgb(u32::from_str_radix(value.trim_start_matches('#'), 16).unwrap_or(0));

        let header = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.render_title_card_roles(role, cx)),
            )
            .child(
                ui::EditorButton::plain(&theme, "title-card-export-png")
                    .outlined(&theme)
                    .left_icon("icons/download.svg")
                    .icon_size(px(13.))
                    .text_size(px(12.))
                    .height(px(30.))
                    .label(if exporting {
                        tr::editor::title_cards::exporting()
                    } else {
                        match role {
                            TitleCardRole::Intro => tr::editor::title_cards::export_cover(),
                            TitleCardRole::Outro => tr::editor::title_cards::export_image(),
                        }
                    })
                    .when_some(dimensions, |button, (width, height)| {
                        button.tooltip(
                            &theme,
                            tr::editor::title_cards::export_size(format!("{width} × {height}")),
                        )
                    })
                    .disabled(
                        exporting
                            || self.sidebar.title_cards.picking_image
                            || !self.project_ready(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.export_title_card_image(index, window, cx)
                    })),
            )
            .child(
                ui::EditorButton::plain(&theme, "title-card-remove")
                    .danger(&theme)
                    .left_icon("icons/trash.svg")
                    .icon_size(px(13.))
                    .height(px(30.))
                    .tooltip(&theme, tr::editor::title_cards::remove())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.end_field_edit(cx);
                        if this.title_card_edit("title-card-remove", window, cx, |project| {
                            project.remove_title_card(role)
                        }) {
                            this.browse_title_card(role, window, cx);
                        }
                    })),
            );

        let tabs_order = [
            CoverPanelTab::Templates,
            CoverPanelTab::Background,
            CoverPanelTab::Layers,
        ];
        let tab_bar = ui::SegmentedControl::editor(
            &theme,
            "cover-studio-tabs",
            tabs_order
                .into_iter()
                .map(|tab| {
                    let label = match tab {
                        CoverPanelTab::Templates => tr::editor::cover_templates::tab_templates(),
                        CoverPanelTab::Background => tr::editor::cover_templates::tab_background(),
                        CoverPanelTab::Layers => tr::editor::cover_templates::tab_layers(),
                    };
                    ui::SegmentOption::new(label, tab == active_tab)
                })
                .collect(),
        )
        .stretch()
        .on_select(cx.listener(move |this, selected: &usize, window, cx| {
            let next = tabs_order[*selected];
            this.sidebar.title_cards.panel_tab = next;
            if next == CoverPanelTab::Background {
                match this.sidebar.title_cards.bg_mode {
                    CoverBgMode::VideoFrame => this.ensure_cover_frame_strip(false, window, cx),
                    CoverBgMode::Photos => match this.sidebar.title_cards.photos_source {
                        CoverPhotoSource::Online => this.ensure_cover_unsplash_input(window, cx),
                        CoverPhotoSource::Wallpaper => this.ensure_wallpapers_for_theme(
                            this.sidebar.title_cards.wallpaper_theme,
                            window,
                            cx,
                        ),
                    },
                    CoverBgMode::Custom => this.ensure_cover_library_photos(false, window, cx),
                    CoverBgMode::Backdrop => {}
                }
            } else if next == CoverPanelTab::Layers {
                let already = matches!(
                    this.canvas_selection,
                    Some(crate::editor_canvas::CanvasSelection::CoverLayer(ci, _)) if ci == index
                );
                if !already
                    && let Some(layers) = this
                        .cover_card(index)
                        .and_then(|s| s.title_card.as_ref())
                        .map(|c| &c.layers)
                    && !layers.is_empty()
                {
                    let pick = layers
                        .iter()
                        .position(|l| matches!(l.kind, cap_project::CoverLayerKind::Title { .. }))
                        .unwrap_or(0);
                    this.canvas_selection = Some(
                        crate::editor_canvas::CanvasSelection::CoverLayer(index, pick),
                    );
                }
            }
            cx.notify();
        }));

        let tab_body: AnyElement = match active_tab {
            CoverPanelTab::Templates => {
                let category = self.sidebar.title_cards.template_category;
                let keep_bg = self.sidebar.title_cards.keep_background;
                let cats = div().flex().flex_wrap().gap(px(4.)).children(
                    crate::cover_templates::CoverTemplateCategory::ALL
                        .into_iter()
                        .map(|cat| {
                            ui::EditorButton::plain(
                                &theme,
                                SharedString::from(format!("cover-cat-{cat:?}")),
                            )
                            .choice(&theme)
                            .height(px(26.))
                            .text_size(px(11.))
                            .label(cat.label())
                            .pressed(category == cat)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.sidebar.title_cards.template_category = cat;
                                    if cat == crate::cover_templates::CoverTemplateCategory::Mine
                                        && !this.title_card_library_open()
                                    {
                                        this.toggle_my_templates(window, cx);
                                    }
                                    cx.notify();
                                },
                            ))
                        }),
                );
                let content = if category == crate::cover_templates::CoverTemplateCategory::Mine {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            ui::EditorButton::plain(&theme, "cover-save-template")
                                .outlined(&theme)
                                .left_icon("icons/save.svg")
                                .icon_size(px(13.))
                                .text_size(px(12.))
                                .height(px(30.))
                                .label(tr::editor::cover_templates::save_template())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.save_title_card_template(role, window, cx)
                                })),
                        )
                        .child(self.render_title_card_library(Some(role), cx))
                        .into_any_element()
                } else {
                    let matching: Vec<_> = crate::cover_templates::TEMPLATES
                        .iter()
                        .filter(|tpl| {
                            category == crate::cover_templates::CoverTemplateCategory::All
                                || tpl.category == category
                        })
                        .collect();
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(Hsla::from(theme.editor.text_2))
                                        .child(tr::editor::cover_templates::keep_background()),
                                )
                                .child(
                                    ui::Toggle::plain(&theme, "cover-keep-bg", keep_bg).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.sidebar.title_cards.keep_background =
                                                !this.sidebar.title_cards.keep_background;
                                            cx.notify();
                                        }),
                                    ),
                                ),
                        )
                        .child(div().grid().grid_cols(2).gap(px(8.)).children(
                            matching.into_iter().map(|tpl| {
                                self.render_template_preview_card(index, tpl, keep_bg, busy, cx)
                            }),
                        ))
                        .into_any_element()
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(cats)
                    .child(content)
                    .into_any_element()
            }
            CoverPanelTab::Background => {
                let bg_mode = self.sidebar.title_cards.bg_mode;
                let modes = [
                    (
                        CoverBgMode::Backdrop,
                        tr::editor::cover_templates::bg_backdrop(),
                    ),
                    (
                        CoverBgMode::Photos,
                        tr::editor::cover_templates::bg_photos(),
                    ),
                    (
                        CoverBgMode::VideoFrame,
                        tr::editor::cover_templates::bg_frame(),
                    ),
                    (CoverBgMode::Custom, tr::editor::cover_templates::bg_ai()),
                ];
                let mode_bar = ui::SegmentedControl::editor(
                    &theme,
                    "cover-bg-mode",
                    modes
                        .into_iter()
                        .map(|(mode, label)| ui::SegmentOption::new(label, mode == bg_mode))
                        .collect(),
                )
                .stretch()
                .on_select(cx.listener(
                    move |this, selected: &usize, window, cx| {
                        let (mode, _) = modes[*selected];
                        this.sidebar.title_cards.bg_mode = mode;
                        match mode {
                            CoverBgMode::VideoFrame => {
                                this.ensure_cover_frame_strip(false, window, cx)
                            }
                            CoverBgMode::Photos => match this.sidebar.title_cards.photos_source {
                                CoverPhotoSource::Online => {
                                    this.ensure_cover_unsplash_input(window, cx)
                                }
                                CoverPhotoSource::Wallpaper => this.ensure_wallpapers_for_theme(
                                    this.sidebar.title_cards.wallpaper_theme,
                                    window,
                                    cx,
                                ),
                            },
                            CoverBgMode::Custom => {
                                this.ensure_cover_library_photos(false, window, cx)
                            }
                            CoverBgMode::Backdrop => {}
                        }
                        cx.notify();
                    },
                ));

                let ai_busy = self.assistant_cover_busy() || self.assistant.busy;
                let mode_content: AnyElement = match bg_mode {
                    CoverBgMode::Backdrop => {
                        let is_silk = matches!(card.background, TitleCardBackground::Silk { .. });
                        let is_solid = matches!(card.background, TitleCardBackground::Solid { .. });
                        let cur_grain = match &card.background {
                            TitleCardBackground::Silk { config } => config.grain_amount,
                            _ => 0.0,
                        };
                        let cur_stops = match &card.background {
                            TitleCardBackground::Silk { config } => (
                                config.color_stops.first().map(|s| s.color),
                                config.color_stops.last().map(|s| s.color),
                            ),
                            _ => (None, None),
                        };
                        let cur_solid = match &card.background {
                            TitleCardBackground::Solid { color } => color.clone(),
                            _ => "#111214".into(),
                        };
                        let hex_to_rgb = |h: u32| {
                            [
                                ((h >> 16) & 0xFF) as u16,
                                ((h >> 8) & 0xFF) as u16,
                                (h & 0xFF) as u16,
                            ]
                        };
                        let swatches = div().grid().grid_cols(4).gap(px(6.)).children(
                            crate::cover_templates::SILK_PRESETS.iter().map(|preset| {
                                let p = *preset;
                                let (c0, c1, c2) = p.preview_hex();
                                let active = is_silk
                                    && cur_stops.0 == Some(hex_to_rgb(p.stops[0]))
                                    && cur_stops.1 == Some(hex_to_rgb(p.stops[4]));
                                div()
                                    .id(SharedString::from(format!("cover-silk-{}", p.id)))
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.update_title_card(index, window, cx, move |segment| {
                                            let card = segment.title_card.as_mut().unwrap();
                                            card.background = TitleCardBackground::Silk {
                                                config: p.to_config(),
                                            };
                                            crate::cover_templates::adapt_cover_text_contrast(
                                                card, p.is_dark,
                                            );
                                        });
                                    }))
                                    .child(
                                        div()
                                            .relative()
                                            .h(px(34.))
                                            .rounded(px(6.))
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(if active {
                                                Hsla::from(theme.editor.accent)
                                            } else {
                                                Hsla::from(theme.editor.line)
                                            })
                                            .hover(|el| {
                                                el.border_color(Hsla::from(theme.editor.accent))
                                            })
                                            .bg(gpui::linear_gradient(
                                                p.direction,
                                                gpui::linear_color_stop(rgb(c0), 0.0),
                                                gpui::linear_color_stop(rgb(c2), 1.0),
                                            ))
                                            .child(div().absolute().inset_0().bg(
                                                gpui::linear_gradient(
                                                    (p.direction + 95.0) % 360.0,
                                                    gpui::linear_color_stop(
                                                        Hsla::from(rgb(c1)).opacity(0.6),
                                                        0.0,
                                                    ),
                                                    gpui::linear_color_stop(
                                                        Hsla::from(rgb(c0)).opacity(0.0),
                                                        0.85,
                                                    ),
                                                ),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(10.))
                                            .text_color(if active {
                                                Hsla::from(theme.editor.text_1)
                                            } else {
                                                Hsla::from(theme.editor.text_2)
                                            })
                                            .child(p.label()),
                                    )
                            }),
                        );
                        let solid_row = div().grid().grid_cols(8).gap(px(5.)).children(
                            crate::cover_templates::SOLID_SWATCHES.iter().map(|c| {
                                let c = *c;
                                div()
                                    .id(SharedString::from(format!("cover-solid-{c}")))
                                    .h(px(22.))
                                    .rounded(px(5.))
                                    .border_1()
                                    .border_color(if cur_solid == c && is_solid {
                                        Hsla::from(theme.editor.accent)
                                    } else {
                                        Hsla::from(theme.editor.line)
                                    })
                                    .bg(hex(c))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.update_title_card(index, window, cx, move |seg| {
                                            let card = seg.title_card.as_mut().unwrap();
                                            card.background = TitleCardBackground::Solid {
                                                color: c.to_owned(),
                                            };
                                            crate::cover_templates::adapt_cover_text_contrast(
                                                card,
                                                crate::cover_templates::hex_is_dark(c),
                                            );
                                        });
                                    }))
                            }),
                        );
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(self.render_mood_palette_bar(index, cx))
                            .child(swatches)
                            .when(is_silk, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            ui::EditorButton::plain(&theme, "cover-silk-shuffle")
                                                .outlined(&theme)
                                                .height(px(26.))
                                                .text_size(px(11.))
                                                .left_icon("icons/shuffle.svg")
                                                .icon_size(px(12.))
                                                .label(tr::editor::cover_templates::shuffle_silk())
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.update_title_card(
                                                            index,
                                                            window,
                                                            cx,
                                                            |seg| {
                                                                if let TitleCardBackground::Silk {
                                                                    config,
                                                                } = &mut seg
                                                                    .title_card
                                                                    .as_mut()
                                                                    .unwrap()
                                                                    .background
                                                                {
                                                                    config.seed = config
                                                                        .seed
                                                                        .wrapping_add(1);
                                                                    config.direction =
                                                                        (config.direction + 37.0)
                                                                            % 360.0;
                                                                }
                                                            },
                                                        );
                                                    },
                                                )),
                                        )
                                        .child(
                                            div().flex_1().flex().gap(px(4.)).children(
                                                [
                                                    (
                                                        0.0_f32,
                                                        tr::editor::cover_controls::level_off(),
                                                    ),
                                                    (
                                                        6.0,
                                                        tr::editor::cover_controls::level_soft(),
                                                    ),
                                                ]
                                                .into_iter()
                                                .map(|(n, lbl)| {
                                                    ui::EditorButton::plain(
                                                        &theme,
                                                        SharedString::from(format!(
                                                            "cover-silk-grain-{}",
                                                            n as u32
                                                        )),
                                                    )
                                                    .choice(&theme)
                                                    .grow()
                                                    .height(px(26.))
                                                    .text_size(px(11.))
                                                    .label(lbl)
                                                    .pressed((cur_grain - n).abs() < 3.0)
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.update_title_card(
                                                                index,
                                                                window,
                                                                cx,
                                                                move |seg| {
                                                                    if let TitleCardBackground::Silk {
                                                                        config,
                                                                    } = &mut seg
                                                                        .title_card
                                                                        .as_mut()
                                                                        .unwrap()
                                                                        .background
                                                                    {
                                                                        config.grain_amount = n;
                                                                    }
                                                                },
                                                            );
                                                        },
                                                    ))
                                                }),
                                            ),
                                        ),
                                )
                            })
                            .child(solid_row)
                            .when(is_solid, |el| {
                                el.child(self.render_color_input(
                                    ColorTarget::TitleCardBackground(index),
                                    &cur_solid,
                                    cx,
                                ))
                            })
                            .into_any_element()
                    }
                    CoverBgMode::Photos => {
                        let source = self.sidebar.title_cards.photos_source;
                        let source_switch = ui::SegmentedControl::editor(
                            &theme,
                            "cover-photo-source",
                            vec![
                                ui::SegmentOption::new(
                                    tr::editor::cover_templates::photos_online(),
                                    source == CoverPhotoSource::Online,
                                ),
                                ui::SegmentOption::new(
                                    tr::editor::cover_templates::photos_wallpaper(),
                                    source == CoverPhotoSource::Wallpaper,
                                ),
                            ],
                        )
                        .stretch()
                        .on_select(cx.listener(
                            move |this, selected: &usize, window, cx| {
                                let next = if *selected == 1 {
                                    CoverPhotoSource::Wallpaper
                                } else {
                                    CoverPhotoSource::Online
                                };
                                this.sidebar.title_cards.photos_source = next;
                                match next {
                                    CoverPhotoSource::Online => {
                                        this.ensure_cover_unsplash_input(window, cx)
                                    }
                                    CoverPhotoSource::Wallpaper => this
                                        .ensure_wallpapers_for_theme(
                                            this.sidebar.title_cards.wallpaper_theme,
                                            window,
                                            cx,
                                        ),
                                }
                                cx.notify();
                            },
                        ));
                        let inner: AnyElement = match source {
                            CoverPhotoSource::Wallpaper => {
                                let selected_theme = self
                                    .sidebar
                                    .title_cards
                                    .wallpaper_theme
                                    .min(crate::editor_sidebar::BACKGROUND_THEMES.len() - 1);
                                let ids = crate::editor_sidebar::wallpapers_for_theme(
                                    crate::editor_sidebar::BACKGROUND_THEMES[selected_theme].0,
                                );
                                let theme_bar = div().flex().flex_wrap().gap(px(4.)).children(
                                    crate::editor_sidebar::BACKGROUND_THEMES
                                        .iter()
                                        .enumerate()
                                        .map(|(ti, (tid, _))| {
                                            ui::EditorButton::plain(
                                                &theme,
                                                SharedString::from(format!("cover-wp-theme-{ti}")),
                                            )
                                            .choice(&theme)
                                            .height(px(24.))
                                            .text_size(px(11.))
                                            .label(crate::editor_sidebar::background_theme_label(
                                                tid,
                                            ))
                                            .pressed(ti == selected_theme)
                                            .on_click(
                                                cx.listener(move |this, _, window, cx| {
                                                    this.sidebar.title_cards.wallpaper_theme = ti;
                                                    this.ensure_wallpapers_for_theme(
                                                        ti, window, cx,
                                                    );
                                                    cx.notify();
                                                }),
                                            )
                                        }),
                                );
                                let grid = div().grid().grid_cols(3).gap(px(6.)).children(
                                    ids.into_iter().take(12).map(|wp_id| {
                                        let thumb = self.sidebar.wallpapers.get(wp_id).cloned();
                                        div()
                                            .id(SharedString::from(format!("cover-wp-{wp_id}")))
                                            .h(px(52.))
                                            .rounded(px(6.))
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(Hsla::from(theme.editor.line))
                                            .bg(Hsla::from(theme.editor.ctl))
                                            .cursor_pointer()
                                            .hover(|el| {
                                                el.border_color(Hsla::from(theme.editor.accent))
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.apply_cover_wallpaper(index, wp_id, window, cx)
                                            }))
                                            .children(thumb.map(|image| {
                                                img(image)
                                                    .size_full()
                                                    .object_fit(gpui::ObjectFit::Cover)
                                            }))
                                    }),
                                );
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .child(theme_bar)
                                    .child(grid)
                                    .into_any_element()
                            }
                            CoverPhotoSource::Online => {
                                let unsplash = &self.sidebar.title_cards.unsplash;
                                let missing_both = crate::editor_assets::cached_credentials(
                                    crate::stock_media::Provider::Unsplash,
                                ) == Some(false)
                                    && crate::editor_assets::cached_credentials(
                                        crate::stock_media::Provider::Pixabay,
                                    ) == Some(false);
                                if missing_both {
                                    div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .p(px(10.))
                                .rounded(px(8.))
                                .bg(Hsla::from(theme.editor.ctl))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(Hsla::from(theme.editor.text_2))
                                        .child(tr::editor::cover_templates::unsplash_missing_key()),
                                )
                                .child(
                                    ui::EditorButton::plain(&theme, "cover-unsplash-setup")
                                        .outlined(&theme)
                                        .left_icon("icons/settings.svg")
                                        .icon_size(px(13.))
                                        .height(px(30.))
                                        .label(tr::editor::cover_templates::unsplash_open_settings())
                                        .on_click(|_, _, cx| {
                                            crate::app_windows::open_settings(
                                                crate::settings_window::Page::Assets,
                                                cx,
                                            )
                                        }),
                                )
                                .into_any_element()
                                } else {
                                    let search_row = if let Some(input) = &unsplash.input {
                                        div()
                                    .flex()
                                    .gap(px(6.))
                                    .child(ui::TextInput::search(
                                        &theme,
                                        "cover-unsplash-query",
                                        input,
                                    ))
                                    .child(
                                        ui::EditorButton::plain(&theme, "cover-unsplash-search")
                                            .outlined(&theme)
                                            .height(px(30.))
                                            .text_size(px(11.))
                                            .left_icon("icons/search.svg")
                                            .icon_size(px(12.))
                                            .label(if unsplash.searching {
                                                tr::editor::cover_templates::unsplash_searching()
                                            } else {
                                                tr::editor::assets::search()
                                            })
                                            .disabled(unsplash.searching)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.search_cover_unsplash(None, window, cx)
                                            })),
                                    )
                                    .child(
                                        ui::EditorButton::plain(&theme, "cover-unsplash-cfg")
                                            .outlined(&theme)
                                            .left_icon("icons/settings.svg")
                                            .icon_size(px(12.))
                                            .height(px(30.))
                                            .tooltip(
                                                &theme,
                                                tr::editor::cover_templates::unsplash_open_settings(
                                                ),
                                            )
                                            .on_click(|_, _, cx| {
                                                crate::app_windows::open_settings(
                                                    crate::settings_window::Page::Assets,
                                                    cx,
                                                )
                                            }),
                                    )
                                    .into_any_element()
                                    } else {
                                        ui::EditorButton::plain(&theme, "cover-unsplash-init")
                                            .outlined(&theme)
                                            .left_icon("icons/search.svg")
                                            .height(px(30.))
                                            .label(tr::editor::assets::search())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.ensure_cover_unsplash_input(window, cx);
                                                cx.notify();
                                            }))
                                            .into_any_element()
                                    };
                                    let chips = div().flex().flex_wrap().gap(px(4.)).children(
                                        COVER_STOCK_PRESETS.iter().enumerate().map(
                                            |(ci, (zh_label, query))| {
                                                let label = if crate::i18n::current()
                                                    == crate::i18n::Locale::ZhCn
                                                {
                                                    *zh_label
                                                } else {
                                                    *query
                                                };
                                                let query = *query;
                                                ui::EditorButton::plain(
                                                    &theme,
                                                    SharedString::from(format!(
                                                        "cover-us-chip-{ci}"
                                                    )),
                                                )
                                                .choice(&theme)
                                                .height(px(24.))
                                                .text_size(px(10.))
                                                .label(label)
                                                .disabled(unsplash.searching)
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.search_cover_unsplash(
                                                            Some(query),
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                ))
                                            },
                                        ),
                                    );
                                    let results_grid = if unsplash.searching {
                                        div()
                                    .h(px(64.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.))
                                    .rounded(px(8.))
                                    .bg(Hsla::from(theme.editor.ctl))
                                    .text_size(px(11.))
                                    .text_color(Hsla::from(theme.editor.text_2))
                                    .child(
                                        ui::CircularProgress::new(
                                            px(14.),
                                            px(1.5),
                                            Hsla::from(theme.editor.line),
                                            Hsla::from(theme.editor.text_2),
                                        )
                                        .indeterminate(),
                                    )
                                    .child(tr::editor::cover_templates::unsplash_searching())
                                    .into_any_element()
                                    } else if unsplash.results.is_empty() && unsplash.searched {
                                        div()
                                            .py(px(12.))
                                            .text_size(px(11.))
                                            .text_color(Hsla::from(theme.editor.text_2))
                                            .child(tr::editor::cover_templates::unsplash_empty())
                                            .into_any_element()
                                    } else {
                                        div()
                                            .grid()
                                            .grid_cols(3)
                                            .gap(px(6.))
                                            .children(unsplash.results.iter().enumerate().map(
                                                |(ri, asset)| {
                                                    let thumb =
                                                        unsplash.thumbs.get(&asset.id).cloned();
                                                    let is_dl = unsplash.downloading.as_deref()
                                                        == Some(asset.id.as_str());
                                                    let asset_clone = asset.clone();
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "cover-us-res-{ri}"
                                                        )))
                                                        .relative()
                                                        .h(px(54.))
                                                        .rounded(px(6.))
                                                        .overflow_hidden()
                                                        .border_1()
                                                        .border_color(if is_dl {
                                                            Hsla::from(theme.editor.accent)
                                                        } else {
                                                            Hsla::from(theme.editor.line)
                                                        })
                                                        .bg(Hsla::from(theme.editor.ctl))
                                                        .cursor_pointer()
                                                        .hover(|el| {
                                                            el.border_color(Hsla::from(
                                                                theme.editor.accent,
                                                            ))
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.apply_cover_unsplash_asset(
                                                                    index,
                                                                    asset_clone.clone(),
                                                                    window,
                                                                    cx,
                                                                )
                                                            },
                                                        ))
                                                        .children(thumb.map(|image| {
                                                            img(image)
                                                                .size_full()
                                                                .object_fit(gpui::ObjectFit::Cover)
                                                        }))
                                                        .when(is_dl, |el| {
                                                            el.child(
                                                                div()
                                                                    .absolute()
                                                                    .inset_0()
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .bg(gpui::hsla(
                                                                        0., 0., 0., 0.45,
                                                                    ))
                                                                    .child(
                                                                        ui::CircularProgress::new(
                                                                            px(16.),
                                                                            px(2.),
                                                                            gpui::hsla(
                                                                                0., 0., 1., 0.3,
                                                                            ),
                                                                            gpui::white(),
                                                                        )
                                                                        .indeterminate(),
                                                                    ),
                                                            )
                                                        })
                                                },
                                            ))
                                            .into_any_element()
                                    };
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(8.))
                                        .child(search_row)
                                        .child(chips)
                                        .children(unsplash.error.as_ref().map(|err| {
                                            div()
                                                .text_size(px(11.))
                                                .text_color(gpui::rgb(0xdc2626))
                                                .child(err.clone())
                                        }))
                                        .child(results_grid)
                                        .into_any_element()
                                }
                            }
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(source_switch)
                            .child(inner)
                            .into_any_element()
                    }
                    CoverBgMode::Custom => {
                        let lib_photos = &self.sidebar.title_cards.lib_photos;
                        let lib_thumbs = &self.sidebar.title_cards.lib_thumbs;
                        let applying_id = self.sidebar.title_cards.lib_applying.as_deref();
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.))
                                    .child(
                                        ui::EditorButton::plain(&theme, "title-card-image")
                                            .outlined(&theme)
                                            .grow()
                                            .height(px(32.))
                                            .text_size(px(12.))
                                            .left_icon("icons/image.svg")
                                            .icon_size(px(13.))
                                            .label(tr::editor::title_cards::image())
                                            .disabled(self.asset_import_busy())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.pick_title_card_image(index, window, cx)
                                            })),
                                    )
                                    .child(
                                        ui::EditorButton::plain(&theme, "cover-ai-open")
                                            .outlined(&theme)
                                            .grow()
                                            .height(px(32.))
                                            .text_size(px(12.))
                                            .left_icon("icons/palette.svg")
                                            .icon_size(px(13.))
                                            .label(if ai_busy {
                                                tr::editor::cover::generating()
                                            } else {
                                                tr::editor::cover::open()
                                            })
                                            .disabled(ai_busy || !self.project_ready())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.request_assistant_cover(window, cx)
                                            })),
                                    ),
                            )
                            .child(
                                ui::Field::stacked(
                                    &theme,
                                    tr::editor::cover_templates::ai_quick_styles(),
                                )
                                .child(
                                    div().grid().grid_cols(2).gap(px(4.)).children(
                                        [
                                            tr::editor::cover_templates::ai_style_apple(),
                                            tr::editor::cover_templates::ai_style_dark_tech(),
                                            tr::editor::cover_templates::ai_style_warm_film(),
                                            tr::editor::cover_templates::ai_style_fluid_glass(),
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        .map(
                                            |(bi, label)| {
                                                let brief = COVER_AI_BRIEFS[bi].1;
                                                ui::EditorButton::plain(
                                                    &theme,
                                                    SharedString::from(format!(
                                                        "cover-ai-brief-{bi}"
                                                    )),
                                                )
                                                .choice(&theme)
                                                .grow()
                                                .height(px(26.))
                                                .text_size(px(11.))
                                                .label(label)
                                                .disabled(ai_busy || !self.project_ready())
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        if role == TitleCardRole::Intro {
                                                            this.open_assistant_cover(
                                                                brief.to_owned(),
                                                                window,
                                                                cx,
                                                            );
                                                        } else {
                                                            this.request_assistant_cover(
                                                                window, cx,
                                                            );
                                                        }
                                                    },
                                                ))
                                            },
                                        ),
                                    ),
                                ),
                            )
                            .when(!lib_photos.is_empty(), |el| {
                                el.child(
                                    ui::Field::stacked(
                                        &theme,
                                        tr::editor::cover_templates::ai_history(),
                                    )
                                    .child(
                                        div().grid().grid_cols(4).gap(px(4.)).children(
                                            lib_photos.iter().enumerate().map(|(li, item)| {
                                                let thumb = lib_thumbs.get(&item.id).cloned();
                                                let is_app = applying_id == Some(item.id.as_str());
                                                let item_clone = item.clone();
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "cover-lib-photo-{li}"
                                                    )))
                                                    .relative()
                                                    .h(px(42.))
                                                    .rounded(px(5.))
                                                    .overflow_hidden()
                                                    .border_1()
                                                    .border_color(if is_app {
                                                        Hsla::from(theme.editor.accent)
                                                    } else {
                                                        Hsla::from(theme.editor.line)
                                                    })
                                                    .bg(Hsla::from(theme.editor.ctl))
                                                    .cursor_pointer()
                                                    .hover(|h| {
                                                        h.border_color(Hsla::from(
                                                            theme.editor.accent,
                                                        ))
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.apply_cover_library_photo(
                                                                index,
                                                                item_clone.clone(),
                                                                window,
                                                                cx,
                                                            )
                                                        },
                                                    ))
                                                    .children(thumb.map(|image| {
                                                        img(image)
                                                            .size_full()
                                                            .object_fit(gpui::ObjectFit::Cover)
                                                    }))
                                            }),
                                        ),
                                    ),
                                )
                            })
                            .into_any_element()
                    }
                    CoverBgMode::VideoFrame => {
                        let capturing = self.sidebar.title_cards.capturing_frame;
                        let loading_strip = self.sidebar.title_cards.frame_strip_loading;
                        let strip = &self.sidebar.title_cards.frame_strip;
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .gap(px(6.))
                                    .child(
                                        ui::EditorButton::plain(&theme, "cover-capture-current")
                                            .outlined(&theme)
                                            .grow()
                                            .height(px(32.))
                                            .text_size(px(12.))
                                            .left_icon("icons/screenshot.svg")
                                            .icon_size(px(13.))
                                            .label(if capturing {
                                                tr::editor::cover_templates::capturing_frame()
                                            } else {
                                                tr::editor::cover_templates::capture_frame()
                                            })
                                            .disabled(capturing || !self.project_ready())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.capture_video_frame_as_cover(
                                                    index, None, window, cx,
                                                )
                                            })),
                                    )
                                    .child(
                                        ui::EditorButton::plain(&theme, "cover-refresh-strip")
                                            .outlined(&theme)
                                            .left_icon("icons/refresh-cw.svg")
                                            .icon_size(px(13.))
                                            .height(px(32.))
                                            .disabled(loading_strip)
                                            .tooltip(
                                                &theme,
                                                tr::editor::cover_templates::refresh_frames(),
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.ensure_cover_frame_strip(true, window, cx)
                                            })),
                                    ),
                            )
                            .child(if strip.is_empty() && loading_strip {
                                div()
                                    .h(px(46.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(6.))
                                    .rounded(px(6.))
                                    .bg(Hsla::from(theme.editor.ctl))
                                    .text_size(px(11.))
                                    .text_color(Hsla::from(theme.editor.text_2))
                                    .child(
                                        ui::CircularProgress::new(
                                            px(14.),
                                            px(1.5),
                                            Hsla::from(theme.editor.line),
                                            Hsla::from(theme.editor.text_2),
                                        )
                                        .indeterminate(),
                                    )
                                    .child(tr::editor::cover_templates::loading_frames())
                                    .into_any_element()
                            } else {
                                div()
                                    .grid()
                                    .grid_cols(5)
                                    .gap(px(4.))
                                    .children(strip.iter().enumerate().map(
                                        |(slot, (ts, thumb))| {
                                            let ts = *ts;
                                            div()
                                                .id(("cover-frame-thumb", slot))
                                                .h(px(46.))
                                                .rounded(px(6.))
                                                .overflow_hidden()
                                                .border_1()
                                                .border_color(Hsla::from(theme.editor.line))
                                                .cursor_pointer()
                                                .hover(|el| {
                                                    el.border_color(Hsla::from(theme.editor.accent))
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.capture_video_frame_as_cover(
                                                            index,
                                                            Some(ts),
                                                            window,
                                                            cx,
                                                        )
                                                    },
                                                ))
                                                .child(
                                                    img(thumb.clone())
                                                        .size_full()
                                                        .object_fit(gpui::ObjectFit::Cover),
                                                )
                                        },
                                    ))
                                    .into_any_element()
                            })
                            .into_any_element()
                    }
                };

                let image_controls = match &card.background {
                    TitleCardBackground::ProjectImage {
                        dim,
                        scrim,
                        scrim_angle,
                        ..
                    } => {
                        let (cur_dim, cur_scrim, cur_angle) = (*dim, *scrim, *scrim_angle);
                        Some(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.))
                                .p(px(8.))
                                .rounded(px(8.))
                                .bg(Hsla::from(theme.editor.ctl))
                                .child(
                                    ui::Field::stacked(&theme, tr::editor::cover_templates::bg_dim())
                                        .child(div().flex().gap(px(4.)).children(
                                            [0.0_f32, 0.2, 0.4, 0.6].into_iter().map(|level| {
                                                let pct = (level * 100.0).round() as u32;
                                                ui::EditorButton::plain(
                                                    &theme,
                                                    SharedString::from(format!("cover-bg-dim-{pct}")),
                                                )
                                                .choice(&theme)
                                                .grow()
                                                .height(px(24.))
                                                .text_size(px(11.))
                                                .label(format!("{pct}%"))
                                                .pressed((cur_dim - level).abs() < 0.05)
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.update_title_card(index, window, cx, move |seg| {
                                                        if let TitleCardBackground::ProjectImage { dim, .. } =
                                                            &mut seg.title_card.as_mut().unwrap().background
                                                        {
                                                            *dim = level;
                                                        }
                                                    });
                                                }))
                                            }),
                                        )),
                                )
                                .child(
                                    ui::Field::stacked(&theme, tr::editor::cover_templates::scrim())
                                        .child(div().flex().gap(px(4.)).children(
                                            [
                                                (0.0_f32, 180.0_f32, tr::editor::cover_controls::level_off()),
                                                (0.48, 180.0, tr::editor::cover_templates::scrim_bottom()),
                                                (0.48, 270.0, tr::editor::cover_templates::scrim_left()),
                                                (0.48, 90.0, tr::editor::cover_templates::scrim_right()),
                                                (0.48, 0.0, tr::editor::cover_templates::scrim_top()),
                                            ]
                                            .into_iter()
                                            .map(|(strength, ang, lbl)| {
                                                let active = if strength == 0.0 {
                                                    cur_scrim < 0.05
                                                } else {
                                                    cur_scrim >= 0.05 && (cur_angle - ang).abs() < 15.0
                                                };
                                                ui::EditorButton::plain(
                                                    &theme,
                                                    SharedString::from(format!("cover-scrim-{lbl}")),
                                                )
                                                .choice(&theme)
                                                .grow()
                                                .height(px(24.))
                                                .text_size(px(11.))
                                                .label(lbl)
                                                .pressed(active)
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.update_title_card(index, window, cx, move |seg| {
                                                        if let TitleCardBackground::ProjectImage { scrim, scrim_angle, .. } =
                                                            &mut seg.title_card.as_mut().unwrap().background
                                                        {
                                                            *scrim = strength;
                                                            *scrim_angle = ang;
                                                        }
                                                    });
                                                }))
                                            }),
                                        )),
                                ),
                        )
                    }
                    _ => None,
                };

                let more_open = self.sidebar.title_cards.more_open;
                let summary = hold_label(segment.end - segment.start);
                let more_disclosure = div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        div()
                            .id("cover-more-toggle")
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(px(30.))
                            .px(px(8.))
                            .rounded(px(8.))
                            .bg(Hsla::from(theme.editor.ctl))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar.title_cards.more_open =
                                    !this.sidebar.title_cards.more_open;
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(Hsla::from(theme.editor.text_1))
                                    .child(tr::editor::cover_templates::more_settings()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_size(px(11.))
                                    .text_color(Hsla::from(theme.editor.text_2))
                                    .child(summary)
                                    .child(
                                        gpui::svg()
                                            .path(if more_open {
                                                "icons/chevron-up.svg"
                                            } else {
                                                "icons/chevron-down.svg"
                                            })
                                            .size(px(12.))
                                            .text_color(Hsla::from(theme.editor.text_2)),
                                    ),
                            ),
                    )
                    .when(more_open, |el| {
                        el.child(
                            ui::Field::stacked(&theme, tr::editor::title_cards::duration()).child(
                                self.render_title_card_hold(index, segment.end - segment.start, cx),
                            ),
                        )
                        .child(
                            ui::EditorButton::plain(&theme, "cover-save-template-bg")
                                .outlined(&theme)
                                .left_icon("icons/save.svg")
                                .icon_size(px(13.))
                                .text_size(px(12.))
                                .height(px(28.))
                                .label(tr::editor::cover_templates::save_template())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.save_title_card_template(role, window, cx)
                                })),
                        )
                    });

                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(mode_bar)
                    .child(mode_content)
                    .children(image_controls)
                    .child(more_disclosure)
                    .into_any_element()
            }
            CoverPanelTab::Layers => self.render_cover_layer_stack_and_inspector(index, card, cx),
        };

        let active_zone = crate::cover_templates::CoverSafeZone::load();
        let zone_on = active_zone.is_enabled();
        let safe_zone_bar = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .px(px(8.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(Hsla::from(theme.editor.ctl))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .min_w_0()
                            .child(
                                gpui::svg()
                                    .path("icons/layout.svg")
                                    .size(px(13.))
                                    .flex_none()
                                    .text_color(if zone_on {
                                        Hsla::from(theme.editor.accent)
                                    } else {
                                        Hsla::from(theme.editor.text_2)
                                    }),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(Hsla::from(theme.editor.text_1))
                                    .child(tr::editor::cover_templates::safe_zone()),
                            ),
                    )
                    .child(
                        ui::Toggle::plain(&theme, "cover-safe-zone-toggle", zone_on).on_click(
                            cx.listener(|_, _, window, cx| {
                                crate::cover_templates::CoverSafeZone::toggle();
                                cx.notify();
                                window.refresh();
                            }),
                        ),
                    ),
            )
            .when(zone_on, |el| {
                el.child(
                    div().flex().flex_wrap().gap(px(4.)).children(
                        crate::cover_templates::CoverSafeZone::platforms()
                            .into_iter()
                            .map(|zone| {
                                ui::EditorButton::plain(
                                    &theme,
                                    SharedString::from(format!("cover-safe-zone-{zone:?}")),
                                )
                                .choice(&theme)
                                .height(px(24.))
                                .text_size(px(11.))
                                .label(zone.label())
                                .pressed(active_zone == zone)
                                .on_click(cx.listener(
                                    move |_, _, window, cx| {
                                        zone.save();
                                        cx.notify();
                                        window.refresh();
                                    },
                                ))
                            }),
                    ),
                )
                .children(active_zone.hint().map(|hint| {
                    div()
                        .text_size(px(11.))
                        .text_color(Hsla::from(theme.editor.text_2))
                        .child(hint)
                }))
            });

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(header)
            .when(!self.title_card_at_playhead(index), |panel| {
                panel.child(
                    ui::EditorButton::plain(&theme, "preview-title-card")
                        .outlined(&theme)
                        .left_icon("icons/image.svg")
                        .label(tr::editor::cover_templates::preview_card())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.show_cover_on_canvas(index, cx);
                        })),
                )
            })
            .child(tab_bar)
            .child(safe_zone_bar)
            .child(tab_body)
            .children(exporting.then(|| {
                ui::EditorButton::plain(&theme, "title-card-cancel-png")
                    .outlined(&theme)
                    .text_size(px(12.))
                    .height(px(28.))
                    .label(tr::editor::title_cards::export_cancel())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar.title_cards.cancel_export();
                        cx.notify();
                    }))
            }))
            .children(self.sidebar.title_cards.error.as_ref().map(|error| {
                div()
                    .text_size(px(12.))
                    .text_color(gpui::rgb(0xdc2626))
                    .child(error.clone())
            }))
            .children(self.sidebar.title_cards.exported.as_ref().map(|message| {
                div()
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .child(message.clone())
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor_edits::ProjectHistory;

    #[test]
    fn hold_chips_read_without_trailing_zeros() {
        assert_eq!(hold_label(2.), "2 sec");
        assert_eq!(hold_label(1.5), "1.5 sec");
        assert_eq!(hold_label(1.234_999), "1.23 sec");
        assert!(same_hold(3., 3.000_000_1));
        assert!(!same_hold(3., 3.5));
    }

    fn fixture() -> ProjectConfiguration {
        serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{ "recordingSegment": 0, "timescale": 1.0, "start": 0.0, "end": 10.0 }],
                "zoomSegments": [{ "start": 1.0, "end": 3.0, "amount": 1.5, "mode": "auto" }]
            }
        })).unwrap()
    }

    fn cards() -> ProjectConfiguration {
        let mut project = fixture();
        let mut intro = TextSegment::new_title_card(TitleCardRole::Intro, "开场");
        intro.end = 2.0;
        project.upsert_title_card(intro).unwrap();
        project
            .upsert_title_card(TextSegment::new_title_card(TitleCardRole::Outro, "结束"))
            .unwrap();
        project
    }

    fn assert_same(left: &ProjectConfiguration, right: &ProjectConfiguration) {
        assert_eq!(
            serde_json::to_value(left).unwrap(),
            serde_json::to_value(right).unwrap()
        );
    }

    #[test]
    fn new_cards_share_a_dedicated_lane_but_leave_regular_text_lanes_alone() {
        let mut project = cards();
        assert_eq!(title_card_lane(&project), 0);
        let mut regular = project.timeline.as_ref().unwrap().text_segments[0].clone();
        regular.title_card = None;
        project
            .timeline
            .as_mut()
            .unwrap()
            .text_segments
            .push(regular);
        assert_eq!(title_card_lane(&project), 1);
        project.timeline.as_mut().unwrap().text_segments[1].track = 2;
        assert_eq!(title_card_lane(&project), 2);
    }

    #[test]
    fn card_preview_focus_uses_the_first_frame_inside_fractional_and_short_cards() {
        let fps = crate::editor_window::EDITOR_PREVIEW_FPS;
        for (start, duration, expected_frame) in [
            (0.0, 0.1, 0),
            (2.0, 2.0, 120),
            (15.44, 0.1, 927),
            (15.45, 0.1, 927),
        ] {
            let mut segment = TextSegment::new_title_card(TitleCardRole::Outro, "结束");
            segment.start = start;
            segment.end = start + duration;
            let time = card_preview_time(&segment, fps).unwrap();
            let actual_frame = (time * f64::from(fps)).round() as u32;
            assert_eq!(actual_frame, expected_frame);
            let rendered = f64::from(actual_frame) / f64::from(fps);
            assert!(rendered >= segment.start && rendered < segment.end);
            if actual_frame > 0 {
                assert!(f64::from(actual_frame - 1) / f64::from(fps) < segment.start);
            }
        }
    }

    #[test]
    fn card_preview_focus_rejects_invalid_or_unrepresentable_ranges() {
        let mut segment = TextSegment::new_title_card(TitleCardRole::Outro, "结束");
        for (start, end) in [
            (f64::NAN, 2.0),
            (0.0, f64::INFINITY),
            (-1.0, 1.0),
            (2.0, 2.0),
            (0.001, 0.002),
            (f64::from(u32::MAX), f64::from(u32::MAX) + 2.0),
        ] {
            segment.start = start;
            segment.end = end;
            assert!(card_preview_time(&segment, 60).is_none());
        }
        assert!(
            card_preview_time(
                &TextSegment::new_title_card(TitleCardRole::Intro, "开场"),
                0
            )
            .is_none()
        );
    }

    #[test]
    fn body_speed_and_outro_are_one_undo_transaction() {
        let previous = cards();
        let mut history = ProjectHistory::new(previous.clone());
        let mut edited = previous.clone();
        assert!(editor_edits::set_clip_segment_timescale(
            edited.timeline.as_mut().unwrap(),
            0,
            2.0
        ));
        normalize_edit(&mut edited, &previous, false).unwrap();
        assert_eq!(edited.title_card(TitleCardRole::Intro).unwrap().end, 2.0);
        assert_eq!(edited.title_card(TitleCardRole::Outro).unwrap().start, 7.0);
        assert_eq!(edited.title_card(TitleCardRole::Outro).unwrap().end, 9.0);
        history.record(&edited);
        assert_same(history.undo().unwrap(), &previous);
        assert_same(history.redo().unwrap(), &edited);
    }

    #[test]
    fn cut_body_reanchors_outro_without_trimming_card_duration() {
        let previous = cards();
        let mut edited = previous.clone();
        assert_eq!(
            editor_edits::cut_clip_range(edited.timeline.as_mut().unwrap(), 0, 3.0, 5.0),
            editor_edits::RangeCut::Applied
        );
        normalize_edit(&mut edited, &previous, false).unwrap();
        let outro = edited.title_card(TitleCardRole::Outro).unwrap();
        assert_eq!((outro.start, outro.end), (10.0, 12.0));
        assert_eq!(edited.title_card(TitleCardRole::Intro).unwrap().end, 2.0);
    }

    #[test]
    fn explicit_intro_duration_shifts_body_once_and_undo_restores_both() {
        let previous = cards();
        let mut edited = previous.clone();
        let mut history = ProjectHistory::new(previous.clone());
        edited
            .set_title_card_duration(TitleCardRole::Intro, 4.0)
            .unwrap();
        normalize_edit(&mut edited, &previous, true).unwrap();
        assert_eq!(
            edited.timeline.as_ref().unwrap().zoom_segments[0].start,
            5.0
        );
        assert_eq!(edited.title_card(TitleCardRole::Outro).unwrap().start, 14.0);
        history.record(&edited);
        assert_same(history.undo().unwrap(), &previous);
    }

    #[test]
    fn generic_trim_disable_and_delete_are_rejected_without_losing_layers() {
        let previous = cards();
        for operation in 0..4 {
            let mut edited = previous.clone();
            let segments = &mut edited.timeline.as_mut().unwrap().text_segments;
            match operation {
                0 => segments[0].end = 3.0,
                1 => segments[0].enabled = false,
                2 => {
                    segments.remove(0);
                }
                _ => {
                    segments[1].start += 1.0;
                    segments[1].end += 1.0;
                }
            }
            assert!(matches!(
                normalize_edit(&mut edited, &previous, false),
                Err(CardEditError::DedicatedControl)
            ));
            assert_same(&edited, &previous);
        }
    }

    #[test]
    fn duplicated_title_card_is_rejected_and_previous_live_edit_survives() {
        let initial = cards();
        let mut history = ProjectHistory::new(initial.clone());
        history.pause();
        let mut published = initial.clone();
        published.timeline.as_mut().unwrap().text_segments[0].content = "已编辑的标题".into();
        history.record(&published);
        let mut attempted = published.clone();
        let duplicate = attempted.timeline.as_ref().unwrap().text_segments[0].clone();
        attempted
            .timeline
            .as_mut()
            .unwrap()
            .text_segments
            .push(duplicate);
        assert!(matches!(
            normalize_edit(&mut attempted, &published, false),
            Err(CardEditError::Invalid(TitleCardError::DuplicateRole))
        ));
        assert_same(&attempted, &published);
        history.resume(&attempted);
        assert_same(history.undo().unwrap(), &initial);
        assert_same(history.redo().unwrap(), &published);
    }

    #[test]
    fn explicit_remove_intro_retimes_overlays_and_keeps_outro() {
        let previous = cards();
        let mut edited = previous.clone();
        assert!(edited.remove_title_card(TitleCardRole::Intro).unwrap());
        normalize_edit(&mut edited, &previous, true).unwrap();
        assert_eq!(
            edited.timeline.as_ref().unwrap().zoom_segments[0].start,
            1.0
        );
        assert_eq!(edited.title_card(TitleCardRole::Outro).unwrap().start, 10.0);
    }

    #[test]
    fn old_projects_are_not_given_cards_or_retimed() {
        let previous = fixture();
        let mut edited = previous.clone();
        edited.timeline.as_mut().unwrap().segments[0].end = 8.0;
        let expected = edited.clone();
        normalize_edit(&mut edited, &previous, false).unwrap();
        assert_same(&edited, &expected);
        assert!(edited.title_card(TitleCardRole::Intro).is_none());
    }

    #[test]
    fn image_picker_preserves_later_title_edits_but_refuses_replaced_background_or_card() {
        let mut project = cards();
        let original = project
            .title_card(TitleCardRole::Intro)
            .unwrap()
            .title_card
            .clone()
            .unwrap();
        project.timeline.as_mut().unwrap().text_segments[0].content = "新标题".into();
        assert_eq!(image_target(&project, &original), Some(0));
        project.timeline.as_mut().unwrap().text_segments[0]
            .title_card
            .as_mut()
            .unwrap()
            .background = TitleCardBackground::Solid {
            color: "#FFFFFF".into(),
        };
        assert_eq!(image_target(&project, &original), None);
        project.remove_title_card(TitleCardRole::Intro).unwrap();
        assert_eq!(image_target(&project, &original), None);
    }

    #[test]
    fn title_card_png_time_stays_inside_non_frame_aligned_cards_after_renderer_quantization() {
        let mut card = TextSegment::new_title_card(TitleCardRole::Outro, "Ending");
        for (start, duration) in [(15.44, 2.), (0., 0.1), (0.023, 0.1), (123.499999, 0.1)] {
            card.start = start;
            card.end = start + duration;
            let time = card_export_time(&card).unwrap();
            let rendered = (time * 30.).floor() / 30.;
            assert!((card.start..card.end).contains(&time));
            assert!((card.start..card.end).contains(&rendered));
        }
        card.enabled = false;
        assert!(card_export_time(&card).is_none());
        card.enabled = true;
        card.end = f64::NAN;
        assert!(card_export_time(&card).is_none());
    }

    #[test]
    fn title_card_png_publication_is_atomic_and_cancel_removes_only_staging() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project.cap");
        fs::create_dir(&project).unwrap();
        let output = root.path().join("cover.png");
        let destination = PngDestination::capture(&output, &project, &[]).unwrap();
        let staged = StagedPng::write(&destination, b"complete image").unwrap();
        let temporary = staged.path.clone();
        assert!(!output.exists());
        drop(staged);
        assert!(!temporary.exists());
        assert!(!output.exists());
        let staged = StagedPng::write(&destination, b"complete image").unwrap();
        destination.publish(&staged, &[]).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"complete image");
        drop(staged);
        let replacement = PngDestination::capture(&output, &project, &[]).unwrap();
        let staged = StagedPng::write(&replacement, b"replacement image").unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"complete image");
        replacement.publish(&staged, &[]).unwrap();
        assert_eq!(fs::read(&output).unwrap(), b"replacement image");
    }

    #[test]
    fn title_card_png_rejects_new_or_changed_targets_after_save_confirmation() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project.cap");
        fs::create_dir(&project).unwrap();
        let output = root.path().join("cover.png");
        let new = PngDestination::capture(&output, &project, &[]).unwrap();
        let staged = StagedPng::write(&new, b"new export").unwrap();
        fs::write(&output, b"created elsewhere").unwrap();
        assert!(new.publish(&staged, &[]).is_err());
        let previous = PngDestination::capture(&output, &project, &[]).unwrap();
        fs::write(&output, b"edited after confirmation").unwrap();
        assert!(previous.publish(&staged, &[]).is_err());
        assert_eq!(fs::read(&output).unwrap(), b"edited after confirmation");
    }

    #[test]
    fn title_card_png_protects_internal_and_external_project_assets() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project.cap");
        fs::create_dir_all(project.join("content/images")).unwrap();
        let internal = project.join("content/images/source.png");
        fs::write(&internal, b"source pixels").unwrap();
        assert!(PngDestination::capture(&internal, &project, &[]).is_err());
        let external = root.path().join("background.png");
        fs::write(&external, b"background pixels").unwrap();
        let protected = protected_image_paths(
            &project,
            &[serde_json::json!({
                "background": {"source": {"type": "image", "path": external}}
            })],
        );
        assert!(PngDestination::capture(&external, &project, &protected).is_err());
        assert_eq!(fs::read(internal).unwrap(), b"source pixels");
        assert_eq!(fs::read(external).unwrap(), b"background pixels");
    }

    #[test]
    fn title_card_png_cancel_invalidates_old_request_before_a_new_export() {
        let first = Arc::new(());
        let mut state = TitleCardUi {
            export_request: Some(first.clone()),
            ..Default::default()
        };
        assert!(state.exports(&first));
        state.cancel_export();
        assert!(!state.exports(&first));
        let next = Arc::new(());
        state.export_request = Some(next.clone());
        assert!(!state.exports(&first));
        assert!(state.exports(&next));
    }
}
