use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, AppContext as _, Context, Hsla, IntoElement, ParentElement, Pixels, Styled, div,
    px,
};

use crate::{
    app_windows,
    i18n::tr,
    llm::{self, ContentModel},
    settings_window::{MenuKind, Page, SettingsWindow},
    store::{self, TeleprompterState},
    ui,
};
use tr::settings::teleprompter as copy;

const MODEL: &str = "scriptModel";
const VOICE_FOLLOW: &str = "defaultVoiceFollow";
const AUTO_START: &str = "startWithRecording";
const NARRATION_SPEED: &str = "narrationSpeed";
const SPEEDS: &[u32] = &[60, 90, 120, 150, 180, 210, 240, 270, 300, 350];

/// One step of the opacity slider, in percent.
const OPACITY_STEP: f32 = 1.;

pub(crate) struct TeleprompterSettings {
    models: Vec<ContentModel>,
    save_failed: bool,
    /// The opacity slider's track rect, captured during prepaint: the row
    /// sits in a resizable pane, so the width is not known at build time.
    opacity_track: ui::SliderTrack,
    /// Set while the pointer is held, so a drag that leaves the track keeps
    /// updating through the window-wide drag layer.
    opacity_dragging: bool,
    #[cfg(target_os = "macos")]
    reading: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    #[cfg(target_os = "macos")]
    read_failed: bool,
}

impl Default for TeleprompterSettings {
    fn default() -> Self {
        Self {
            models: Vec::new(),
            save_failed: false,
            opacity_track: Rc::new(Cell::new(None)),
            opacity_dragging: false,
            #[cfg(target_os = "macos")]
            reading: None,
            #[cfg(target_os = "macos")]
            read_failed: false,
        }
    }
}

impl TeleprompterSettings {
    pub(crate) fn stop_preview(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(reading) = self.reading.take() {
            reading.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
}

impl Drop for TeleprompterSettings {
    fn drop(&mut self) {
        self.stop_preview();
    }
}

fn preference(key: &str) -> Option<serde_json::Value> {
    store::store_section(store::TELEPROMPTER).remove(key)
}

fn model_id() -> Option<String> {
    preference(MODEL).and_then(|value| value.as_str().map(str::to_owned))
}

pub(crate) fn has_explicit_model() -> bool {
    model_id().is_some()
}

fn configured_models() -> impl Iterator<Item = ContentModel> {
    llm::configured()
        .into_iter()
        .filter(|provider| provider.ready())
        .map(ContentModel::Provider)
        .chain(llm::agent_content_models())
}

pub(crate) fn script_model() -> Option<ContentModel> {
    match model_id() {
        Some(id) => configured_models().find(|model| model.id() == id),
        None => llm::default_content_model(),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn default_voice_follow(script: &str) -> bool {
    preference(VOICE_FOLLOW)
        .and_then(|value| value.as_bool())
        .unwrap_or_else(|| crate::teleprompter_window::supports_local_follow(script))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn default_voice_follow(_: &str) -> bool {
    false
}

pub(crate) fn auto_start() -> bool {
    preference(AUTO_START)
        .and_then(|value| value.as_bool())
        .unwrap_or(true)
}

fn window_opacity() -> u32 {
    TeleprompterState::load().window_opacity_percent
}

fn narration_speed() -> u32 {
    preference(NARRATION_SPEED)
        .and_then(|value| value.as_u64())
        .and_then(|value| u32::try_from(value).ok())
        .filter(|value| SPEEDS.contains(value))
        .unwrap_or(150)
}

fn label(model: &ContentModel) -> String {
    format!("{} · {}", model.provider_name(), model.model_name())
}

pub(crate) fn mode_label(voice: bool) -> &'static str {
    if voice {
        tr::dialog::teleprompter::follow::title()
    } else {
        copy::steady()
    }
}

impl SettingsWindow {
    pub(crate) fn prepare_prompter_models(&mut self) {
        self.teleprompter.models = configured_models().collect();
    }

    pub(crate) fn prompter_menu_items(&self, kind: MenuKind) -> Vec<ui::MenuItem> {
        match kind {
            MenuKind::PrompterModel => {
                let selected = model_id();
                std::iter::once(ui::MenuItem::new(
                    copy::use_content_model(),
                    selected.is_none(),
                ))
                .chain(self.teleprompter.models.iter().map(|model| {
                    ui::MenuItem::new(
                        label(model),
                        selected.as_ref().is_some_and(|id| model.id() == *id),
                    )
                }))
                .collect()
            }
            MenuKind::PrompterMode => {
                let selected = default_voice_follow(&TeleprompterState::load().script);
                [false, true]
                    .into_iter()
                    .filter(|voice| !*voice || cfg!(target_os = "macos"))
                    .map(|voice| ui::MenuItem::new(mode_label(voice), voice == selected))
                    .collect()
            }
            MenuKind::PrompterSpeed | MenuKind::PrompterNarrationSpeed => {
                let current = if kind == MenuKind::PrompterSpeed {
                    TeleprompterState::load().words_per_minute
                } else {
                    narration_speed()
                };
                SPEEDS
                    .iter()
                    .map(|&speed| {
                        ui::MenuItem::new(
                            tr::dialog::teleprompter::words_per_minute(speed),
                            speed == current,
                        )
                    })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    fn save_prompter_option(
        &mut self,
        key: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) -> bool {
        let saved = store::set_store_setting(store::TELEPROMPTER, key, value);
        self.teleprompter.save_failed = !saved;
        cx.notify();
        saved
    }

    pub(crate) fn choose_prompter_option(
        &mut self,
        kind: MenuKind,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        match kind {
            MenuKind::PrompterModel => {
                let value = if index == 0 {
                    serde_json::Value::Null
                } else if let Some(model) = self.teleprompter.models.get(index - 1) {
                    model.id().into()
                } else {
                    return;
                };
                self.save_prompter_option(MODEL, value, cx);
            }
            MenuKind::PrompterMode if index == 0 || (index == 1 && cfg!(target_os = "macos")) => {
                self.save_prompter_option(VOICE_FOLLOW, (index == 1).into(), cx);
            }
            MenuKind::PrompterSpeed | MenuKind::PrompterNarrationSpeed => {
                let Some(&speed) = SPEEDS.get(index) else {
                    return;
                };
                if kind == MenuKind::PrompterSpeed {
                    if self.save_prompter_option(
                        TeleprompterState::WORDS_PER_MINUTE,
                        speed.into(),
                        cx,
                    ) {
                        cx.defer(move |cx| app_windows::apply_teleprompter_speed(speed, cx));
                    }
                } else {
                    self.teleprompter.stop_preview();
                    self.save_prompter_option(NARRATION_SPEED, speed.into(), cx);
                }
            }
            _ => {}
        }
    }

    pub(crate) fn render_teleprompter_settings(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let current_model = model_id();
        let model_label = if current_model.is_some() {
            script_model()
                .as_ref()
                .map_or_else(|| copy::model_unavailable_short().into(), label)
        } else {
            copy::use_content_model().into()
        };
        let model_control = self
            .select(
                "prompter-script-model",
                model_label,
                MenuKind::PrompterModel,
                cx,
            )
            .into_any_element();
        let manage_models = self
            .button(
                "prompter-manage-models",
                (ui::ButtonVariant::Gray, None),
                tr::settings::nav::transcription(),
                false,
                cx,
                |this, window, cx| this.set_page(Page::Transcription, window, cx),
            )
            .into_any_element();
        let writing = self.rows(vec![self.setting_row(copy::model(), None, model_control)]);
        let state = TeleprompterState::load();
        let speed_control = self
            .select(
                "prompter-speed",
                tr::dialog::teleprompter::words_per_minute(state.words_per_minute),
                MenuKind::PrompterSpeed,
                cx,
            )
            .into_any_element();
        let mut rows = Vec::new();
        if cfg!(target_os = "macos") {
            let mode = self
                .select(
                    "prompter-mode",
                    mode_label(default_voice_follow(&state.script)),
                    MenuKind::PrompterMode,
                    cx,
                )
                .into_any_element();
            rows.push(self.setting_row(copy::mode(), Some(copy::mode_help()), mode));
        }
        rows.push(self.setting_row(copy::speed(), Some(copy::speed_help()), speed_control));
        let opacity = window_opacity();
        rows.push(self.setting_row(
            copy::opacity(),
            Some(copy::opacity_help()),
            self.render_prompter_opacity(opacity, cx).into_any_element(),
        ));
        let auto_start = self
            .toggle(
                "prompter-auto-start",
                copy::auto_start(),
                auto_start(),
                cx,
                |this, cx| {
                    this.save_prompter_option(
                        AUTO_START,
                        (!crate::settings_teleprompter::auto_start()).into(),
                        cx,
                    );
                },
            )
            .into_any_element();
        rows.push(self.setting_row(
            copy::auto_start(),
            Some(copy::auto_start_help()),
            auto_start,
        ));
        let scrolling = self.rows(rows);
        let mut sections = vec![
            self.section(
                copy::scrolling(),
                None,
                None,
                vec![scrolling.into_any_element()],
            )
            .into_any_element(),
            self.section(
                copy::writing(),
                Some(copy::writing_help()),
                Some(manage_models),
                vec![writing.into_any_element()],
            )
            .into_any_element(),
        ];
        #[cfg(target_os = "macos")]
        sections.push(self.render_prompter_narration(cx));
        if self.teleprompter.save_failed {
            sections.push(
                div()
                    .text_size(px(12.))
                    .child(copy::save_failed())
                    .into_any_element(),
            );
        }
        sections
    }

    /// The window opacity, as a percent next to a slider. Each step is saved
    /// and applied to the open teleprompter straight away.
    fn render_prompter_opacity(&self, opacity: u32, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let (minimum, maximum) = (
            store::TELEPROMPTER_OPACITY_MIN as f32,
            store::TELEPROMPTER_OPACITY_MAX as f32,
        );
        let fraction = ((opacity as f32 - minimum) / (maximum - minimum)).clamp(0., 1.);
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .child(
                ui::Slider::new(
                    "prompter-opacity",
                    fraction,
                    self.teleprompter.opacity_track.clone(),
                )
                .row_width(px(148.))
                .track(px(5.), theme.settings_fill())
                .fill(Hsla::from(theme.blue_9))
                .thumb(
                    px(16.),
                    if theme.is_dark() {
                        Hsla::from(theme.gray_12)
                    } else {
                        Hsla::from(theme.gray_1)
                    },
                    Some(theme.settings_border()),
                )
                .thumb_top(px(-6.))
                .on_drag_start(cx.listener(|this, event: &gpui::MouseDownEvent, _, cx| {
                    this.teleprompter.opacity_dragging = true;
                    this.set_prompter_opacity_from(event.position, cx);
                })),
            )
            .child(
                div()
                    .min_w(px(36.))
                    .text_size(px(12.))
                    .child(copy::opacity_value(opacity as usize)),
            )
    }

    /// The drag layer for the opacity slider, painted last so a drag that
    /// leaves the track keeps tracking. `None` while nothing is being dragged.
    pub(crate) fn render_prompter_opacity_drag(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.teleprompter.opacity_dragging {
            return None;
        }
        Some(
            ui::Slider::drag_layer(
                "prompter-opacity-drag",
                cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                    this.set_prompter_opacity_from(event.position, cx);
                }),
                cx.listener(|this, _, _, cx| {
                    this.teleprompter.opacity_dragging = false;
                    cx.notify();
                }),
            )
            .into_any_element(),
        )
    }

    fn set_prompter_opacity_from(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let Some(value) = ui::slider_value_at(
            &self.teleprompter.opacity_track,
            position,
            store::TELEPROMPTER_OPACITY_MIN as f32,
            store::TELEPROMPTER_OPACITY_MAX as f32,
            OPACITY_STEP,
        ) else {
            return;
        };
        let opacity = value.round() as u32;
        if window_opacity() == opacity {
            return;
        }
        if self.save_prompter_option(
            TeleprompterState::WINDOW_OPACITY_PERCENT,
            opacity.into(),
            cx,
        ) {
            cx.defer(move |cx| app_windows::apply_teleprompter_opacity(opacity, cx));
        }
    }

    #[cfg(target_os = "macos")]
    fn render_prompter_narration(&self, cx: &mut Context<Self>) -> AnyElement {
        let recording = crate::session::RecordingSession::global(cx).read(cx).phase
            != crate::session::Phase::Idle;
        let reading = self.teleprompter.reading.is_some();
        let speed = self
            .select(
                "prompter-narration-speed",
                tr::dialog::teleprompter::words_per_minute(narration_speed()),
                MenuKind::PrompterNarrationSpeed,
                cx,
            )
            .into_any_element();
        let preview = self
            .button(
                "prompter-narration-preview",
                (
                    ui::ButtonVariant::Gray,
                    Some(if reading {
                        "icons/square.svg"
                    } else {
                        "icons/play.svg"
                    }),
                ),
                if reading {
                    copy::stop_reading()
                } else {
                    copy::read_sample()
                },
                recording,
                cx,
                |this, window, cx| this.preview_prompter_narration(window, cx),
            )
            .into_any_element();
        let rows = self.rows(vec![self.setting_row(copy::narration_speed(), None, speed)]);
        let mut children = vec![rows.into_any_element()];
        if self.teleprompter.read_failed {
            children.push(
                div()
                    .text_size(px(12.))
                    .child(copy::read_failed())
                    .into_any_element(),
            );
        }
        self.section(
            copy::narration(),
            Some(copy::narration_help()),
            Some(preview),
            children,
        )
        .into_any_element()
    }

    #[cfg(target_os = "macos")]
    fn preview_prompter_narration(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        use std::sync::{Arc, atomic::AtomicBool};
        if self.teleprompter.reading.is_some() {
            self.teleprompter.stop_preview();
            cx.notify();
            return;
        }
        if crate::session::RecordingSession::global(cx).read(cx).phase
            != crate::session::Phase::Idle
        {
            return;
        }
        let state = TeleprompterState::load();
        let script = if state.script.trim().is_empty() {
            tr::settings::speech::sample()
        } else {
            state.script.trim()
        };
        let text = script
            .chars()
            .take(160)
            .collect::<String>()
            .replace("[[", "[ [");
        let speed = narration_speed();
        let active = Arc::new(AtomicBool::new(false));
        self.teleprompter.reading = Some(active.clone());
        self.teleprompter.read_failed = false;
        let cancel = active.clone();
        self.spawn_tokio(
            window,
            cx,
            async move {
                tokio::task::spawn_blocking(move || play_system_voice(&text, speed, &cancel))
                    .await
                    .is_ok_and(|result| result.is_ok())
            },
            move |this, ok, _, _| {
                if this
                    .teleprompter
                    .reading
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &active))
                {
                    this.teleprompter.reading = None;
                    this.teleprompter.read_failed = !ok;
                }
            },
        );
        cx.notify();
    }
}

#[cfg(target_os = "macos")]
fn play_system_voice(
    text: &str,
    speed: u32,
    cancel: &std::sync::atomic::AtomicBool,
) -> std::io::Result<()> {
    use std::{
        io::Write,
        process::{Command, Stdio},
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };

    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let mut child = Command::new("/usr/bin/say")
        .args(["-r", &speed.to_string(), "-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let result = (|| {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes())?;
        }
        let start = Instant::now();
        while !cancel.load(Ordering::Relaxed) {
            if start.elapsed() >= Duration::from_secs(50) {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "speech timed out",
                ));
            }
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(std::io::Error::other(status.to_string()))
                };
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        Ok(())
    })();
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}
