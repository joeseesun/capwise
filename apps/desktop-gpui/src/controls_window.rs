//! The in-progress recording bar -- `in-progress-recording.tsx`, natively.
//!
//! A 320x150 transparent panel whose visible content is a 40px card hugging the
//! bottom: stop button with the elapsed timer on the left, mic indicator and
//! action buttons on the right, a drag handle on the trailing edge. The window
//! itself is a non-activating panel at the maximum window level (see
//! `app_windows`), so the buttons work without pulling focus from whatever is
//! being recorded.

use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;

use gpui::{
    AppContext as _, Bounds, Context, CursorStyle, Entity, FontWeight, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px, svg,
};
use serde_json::Value;

use crate::i18n::tr;
use crate::theme::LocaleFont as _;
use crate::{
    app_windows::{CONTROLS_BAR_HEIGHT, CONTROLS_HEIGHT},
    feeds::Feeds,
    recording::RecordingMode,
    session::{Phase, RecordingSession},
    store,
    theme::Theme,
    ui,
};

pub struct ControlsWindow {
    session: Entity<RecordingSession>,
    theme: Theme,
    has_microphone: bool,
    #[cfg(target_os = "linux")]
    confirmation_pending: bool,
    /// Repaints the timer. An inactive window is repainted lazily by the
    /// platform, so the tick both notifies and asks for a frame explicitly.
    _tick: gpui::Task<()>,
    ticking_live: bool,
    level_bar: Entity<ui::MicrophoneLevel>,
    issue_room: bool,
    /// Repaints the marker button once its acknowledgement has played out.
    _marker_settle: gpui::Task<()>,
    marker_seen: Option<std::time::Instant>,
    last_saved_position: Option<(f32, f32)>,
    position_save_generation: Arc<AtomicU64>,
}

const POSITION_KEY: &str = "controlsWindowPosition";
const POSITIONS_BY_MONITOR_KEY: &str = "controlsWindowPositionsByMonitorName";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredWindowPosition {
    x: f64,
    y: f64,
    #[serde(default)]
    display_id: Option<scap_targets::DisplayId>,
}

/// Normalize window bounds to the bar's own top-left origin so upward growth
/// for an issue card keeps the saved position unchanged.
fn bar_origin(bounds: Bounds<Pixels>) -> (f32, f32) {
    let extra_height = (f32::from(bounds.size.height) - CONTROLS_BAR_HEIGHT).max(0.);
    (
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y) + extra_height,
    )
}

fn window_space(
    bounds: scap_targets::bounds::LogicalBounds,
    capture_scale: f64,
) -> scap_targets::bounds::LogicalBounds {
    use scap_targets::bounds::{LogicalBounds, LogicalPosition, LogicalSize};
    LogicalBounds::new(
        LogicalPosition::new(
            bounds.position().x() / capture_scale,
            bounds.position().y() / capture_scale,
        ),
        LogicalSize::new(
            bounds.size().width() / capture_scale,
            bounds.size().height() / capture_scale,
        ),
    )
}

fn display_contains(display: &scap_targets::Display, x: f64, y: f64, capture_scale: f64) -> bool {
    display.raw_handle().logical_bounds().is_some_and(|bounds| {
        window_space(bounds, capture_scale)
            .contains_point(scap_targets::bounds::LogicalPosition::new(x, y))
    })
}

fn display_for_point(x: f64, y: f64, capture_scale: f64) -> Option<scap_targets::Display> {
    scap_targets::Display::list()
        .into_iter()
        .find(|display| display_contains(display, x, y, capture_scale))
}

fn position_on_monitor_name(name: &str, x: f64, y: f64, capture_scale: f64) -> bool {
    scap_targets::Display::list().into_iter().any(|display| {
        display.name().as_deref() == Some(name) && display_contains(&display, x, y, capture_scale)
    })
}

fn any_display_contains(x: f64, y: f64, capture_scale: f64) -> bool {
    scap_targets::Display::list()
        .into_iter()
        .any(|display| display_contains(&display, x, y, capture_scale))
}

pub(crate) fn saved_position(
    preferred: Option<&scap_targets::Display>,
    capture_scale: f64,
) -> Option<(f64, f64)> {
    let settings = store::store_section(store::GENERAL_SETTINGS);
    resolve_saved_position(&settings, preferred, capture_scale)
}

fn resolve_saved_position(
    settings: &serde_json::Map<String, Value>,
    preferred: Option<&scap_targets::Display>,
    capture_scale: f64,
) -> Option<(f64, f64)> {
    let parse = |value: &Value| serde_json::from_value::<StoredWindowPosition>(value.clone()).ok();
    let global = settings.get(POSITION_KEY).and_then(parse);

    let position = match preferred
        .and_then(|display| display.name())
        .filter(|name| !name.trim().is_empty())
    {
        Some(name) => settings
            .get(POSITIONS_BY_MONITOR_KEY)
            .and_then(Value::as_object)
            .and_then(|map| map.get(&name))
            .and_then(parse)
            .filter(|pos| position_on_monitor_name(&name, pos.x, pos.y, capture_scale))
            .or_else(|| {
                global.filter(|pos| position_on_monitor_name(&name, pos.x, pos.y, capture_scale))
            }),
        None => global.filter(|pos| match &pos.display_id {
            Some(id) => scap_targets::Display::from_id(id)
                .is_some_and(|display| display_contains(&display, pos.x, pos.y, capture_scale)),
            None => any_display_contains(pos.x, pos.y, capture_scale),
        }),
    };
    position.map(|pos| (pos.x, pos.y))
}

fn persist_controls_position(x: f64, y: f64, capture_scale: f64) {
    let display = display_for_point(x, y, capture_scale);
    let position = StoredWindowPosition {
        x,
        y,
        display_id: display.as_ref().map(|display| display.id()),
    };
    let Ok(value) = serde_json::to_value(&position) else {
        return;
    };
    store::set_store_setting(store::GENERAL_SETTINGS, POSITION_KEY, value.clone());

    let monitor_name = display
        .as_ref()
        .and_then(|display| display.name())
        .filter(|name| !name.trim().is_empty());
    if let Some(name) = monitor_name {
        let mut map = store::store_section(store::GENERAL_SETTINGS)
            .remove(POSITIONS_BY_MONITOR_KEY)
            .and_then(|value| match value {
                Value::Object(map) => Some(map),
                _ => None,
            })
            .unwrap_or_default();
        map.insert(name, value);
        store::set_store_setting(
            store::GENERAL_SETTINGS,
            POSITIONS_BY_MONITOR_KEY,
            Value::Object(map),
        );
    }
}

pub(crate) fn initial_window_y(bar_y: f64, window_height: f32) -> f64 {
    bar_y - f64::from((window_height - CONTROLS_BAR_HEIGHT).max(0.))
}

fn block_window_drag(this: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    this.cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
}

/// How long the marker button stays lit after a marker goes in.
const MARKER_ACKNOWLEDGEMENT: Duration = Duration::from_millis(900);

#[derive(Clone, Copy)]
enum DestructiveAction {
    Restart,
    Delete,
}

#[cfg(target_os = "linux")]
fn controls_owner_is_current(owner: gpui::WindowId, window: &Window, cx: &gpui::App) -> bool {
    window.window_handle().window_id() == owner
        && cx
            .try_global::<crate::app_windows::AppWindows>()
            .and_then(|windows| windows.controls)
            .is_some_and(|controls| controls.window_id() == owner)
}

impl ControlsWindow {
    pub fn new(
        session: Entity<RecordingSession>,
        has_microphone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::theme::bind_window(window, cx);
        let theme = Theme::for_window(window, cx, false);
        cx.observe_in(&session, window, |this, _, window, cx| {
            this.fit_to_issue(window, cx);
            this.settle_marker_acknowledgement(window, cx);
            let live = this.timer_is_live(cx);
            if live != this.ticking_live {
                this.ticking_live = live;
                this._tick = Self::spawn_tick(window, cx);
            }
            cx.notify();
        })
        .detach();
        let mic_level = Feeds::global(cx).read(cx).mic_level().clone();
        let level_bar = cx.new(|cx| {
            ui::MicrophoneLevel::new(
                ui::MicrophoneLevelKind::RecordingBar,
                &mic_level,
                window,
                cx,
            )
        });

        cx.observe_window_bounds(window, |this, window, cx| {
            this.queue_position_save(window, cx);
        })
        .detach();

        let mut this = Self {
            session,
            theme,
            has_microphone,
            #[cfg(target_os = "linux")]
            confirmation_pending: false,
            _tick: gpui::Task::ready(()),
            ticking_live: false,
            level_bar,
            issue_room: false,
            _marker_settle: gpui::Task::ready(()),
            marker_seen: None,
            last_saved_position: Some(bar_origin(window.bounds())),
            position_save_generation: Arc::new(AtomicU64::new(0)),
        };
        this.ticking_live = this.timer_is_live(cx);
        this._tick = Self::spawn_tick(window, cx);
        // Once the platform window is finished: an issue may already be up.
        cx.defer_in(window, |this, window, cx| this.fit_to_issue(window, cx));
        this
    }

    fn queue_position_save(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (x, y) = bar_origin(window.bounds());
        let capture_scale = f64::from(crate::target_overlay::capture_scale_factor(window));
        if self
            .last_saved_position
            .is_some_and(|(sx, sy)| (sx - x).abs() < 1. && (sy - y).abs() < 1.)
        {
            return;
        }
        self.last_saved_position = Some((x, y));
        let generation = self.position_save_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let generations = self.position_save_generation.clone();
        let executor = cx.background_executor().clone();
        cx.background_executor()
            .spawn(async move {
                executor.timer(Duration::from_millis(200)).await;
                if generations.load(Ordering::Acquire) == generation {
                    persist_controls_position(f64::from(x), f64::from(y), capture_scale);
                }
            })
            .detach();
    }

    fn issue(&self, cx: &gpui::App) -> Option<String> {
        let session = self.session.read(cx);
        session
            .error
            .clone()
            .or_else(|| {
                (session.paused_for_sleep && session.is_paused())
                    .then(|| tr::controls::paused_for_sleep().to_owned())
            })
            .or_else(|| {
                session
                    .storage_warning
                    .then(|| tr::controls::low_storage().to_owned())
            })
    }

    fn fit_to_issue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let issue = self.issue(cx).is_some();
        if issue == self.issue_room {
            return;
        }
        self.issue_room = issue;
        let Some(native) = crate::platform::native_window(window) else {
            return;
        };
        let scale = window.scale_factor();
        cx.spawn(async move |_, _| {
            crate::app_windows::fit_controls_to_issue(&native, issue, scale);
        })
        .detach();
    }

    fn timer_is_live(&self, cx: &gpui::App) -> bool {
        matches!(
            self.session.read(cx).phase,
            Phase::Recording { paused: false }
        )
    }

    /// The timer shows whole seconds, so wake just after each one ticks over;
    /// `refresh` (not just `notify`) because this window is usually not the
    /// active one while a recording runs. Respawned whenever the timer starts
    /// or stops running, so a resume lines up with the next second.
    fn spawn_tick(window: &mut Window, cx: &mut Context<Self>) -> gpui::Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(delay) = this.update_in(cx, |this, _, cx| {
                    let session = this.session.read(cx);
                    tick_delay(this.timer_is_live(cx), session.elapsed())
                }) else {
                    return;
                };
                cx.background_executor().timer(delay).await;
                if this
                    .update_in(cx, |_, window, cx| {
                        cx.notify();
                        window.refresh();
                    })
                    .is_err()
                {
                    return;
                }
            }
        })
    }

    /// `formatTime`, through the editor clock's formatter, so a recording past
    /// an hour reads `H:MM:SS` where the source folds the hours into minutes.
    fn format_elapsed(elapsed: Duration) -> String {
        crate::editor_timeline::format_time(elapsed.as_secs_f64())
    }

    fn action_button(
        &self,
        id: &'static str,
        icon: &'static str,
        disabled: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        div()
            .id(id)
            .w(px(28.))
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .when(!disabled, |this| {
                block_window_drag(this)
                    .hover(|style| style.bg(Theme::with_alpha(theme.gray_12, 0.06)))
                    .active(|style| style.bg(Theme::with_alpha(theme.gray_12, 0.10)))
            })
            .child(svg().path(icon).size(px(20.)).text_color(if disabled {
                Theme::with_alpha(theme.gray_11, 0.5)
            } else {
                theme.gray_11.into()
            }))
    }

    fn settle_marker_acknowledgement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let added = self.session.read(cx).marker_added_at();
        if added.is_none() || added == self.marker_seen {
            return;
        }
        self.marker_seen = added;
        self._marker_settle = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(MARKER_ACKNOWLEDGEMENT).await;
            this.update_in(cx, |_, window, cx| {
                cx.notify();
                window.refresh();
            })
            .ok();
        });
    }

    /// Studio only: Instant recordings have no editor timeline to mark. The
    /// flag fills and turns blue for a moment after each marker, and the
    /// running count sits on its corner.
    fn render_marker(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let session = self.session.read(cx);
        let available = session.markers_available();
        let count = session.marker_count();
        let lit = session
            .marker_added_at()
            .is_some_and(|added| added.elapsed() < MARKER_ACKNOWLEDGEMENT);
        let shortcut: Vec<String> = crate::store::hotkeys_raw()
            .get(crate::store::RECORDING_MARKER_HOTKEY)
            .and_then(crate::store::hotkey_from_value)
            .map(|hotkey| {
                crate::settings_pages::hotkey_display_keys(&hotkey)
                    .iter()
                    .map(|key| crate::settings_pages::hotkey_key_text(key).to_string())
                    .collect()
            })
            .unwrap_or_default();

        let icon_color: gpui::Hsla = if !available {
            Theme::with_alpha(theme.gray_11, 0.5)
        } else if lit {
            theme.blue_9.into()
        } else {
            theme.gray_11.into()
        };
        div()
            .id("marker")
            .relative()
            .w(px(28.))
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .when(lit, |this| this.bg(theme.blue_3))
            .when(available && !lit, |this| {
                this.hover(|style| style.bg(Theme::with_alpha(theme.gray_12, 0.06)))
            })
            .child(
                svg()
                    .path(if lit {
                        "icons/flag-filled.svg"
                    } else {
                        "icons/flag.svg"
                    })
                    .size(px(20.))
                    .text_color(icon_color),
            )
            .when(count > 0, |this| {
                this.child(
                    div()
                        .absolute()
                        .top(px(1.))
                        .right(px(0.))
                        .min_w(px(13.))
                        .h(px(13.))
                        .px(px(3.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(if lit { theme.blue_9 } else { theme.gray_11 })
                        .text_size(px(9.))
                        .line_height(px(13.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.gray_1)
                        .child(SharedString::from(if count > 99 {
                            "99+".to_string()
                        } else {
                            count.to_string()
                        })),
                )
            })
            .tooltip(move |_, cx| {
                ui::Tooltip::new(&theme, tr::controls::marker::add())
                    .keys(shortcut.clone())
                    .view(cx)
            })
            .when(available, |this| {
                block_window_drag(this)
                    .active(|style| style.bg(theme.blue_4))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let at = std::time::Instant::now();
                        this.session
                            .update(cx, |session, cx| session.add_marker(at, cx));
                    }))
            })
            .into_any_element()
    }

    fn render_stop(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let session = self.session.read(cx);
        let starting = session.phase == Phase::Starting;
        let stopping = session.phase == Phase::Stopping;
        let countdown = session.countdown_remaining();
        let can_stop = (!starting && !stopping) || countdown.is_some();
        let label: SharedString = if let Some(countdown) = countdown.filter(|value| *value > 0) {
            countdown.to_string().into()
        } else if starting {
            tr::controls::stop::starting().into()
        } else if stopping {
            tr::controls::stop::saving().into()
        } else if session.pause_pending() {
            if session.is_paused() {
                tr::controls::stop::resuming()
            } else {
                tr::controls::stop::pausing()
            }
            .into()
        } else if session.is_paused() {
            tr::controls::stop::paused().into()
        } else if session.error.is_some() {
            tr::controls::stop::error().into()
        } else {
            Self::format_elapsed(session.elapsed()).into()
        };

        div()
            .id("stop")
            .min_w_0()
            .flex_1()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .rounded(px(8.))
            .py(px(4.))
            .px(px(6.))
            .text_color(theme.red_300)
            .when(can_stop, |this| {
                block_window_drag(this)
                    .hover(|style| style.bg(Theme::with_alpha(theme.red_300, 0.08)))
                    .active(|style| style.bg(Theme::with_alpha(theme.red_300, 0.12)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session.update(cx, |session, cx| session.stop(cx));
                    }))
            })
            .when(!can_stop, |this| this.opacity(0.6))
            .child(
                svg()
                    .path("icons/stop-circle.svg")
                    .size(px(20.))
                    .flex_shrink_0()
                    .text_color(theme.red_300),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(14.))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(label),
            )
    }

    fn render_microphone(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let session = self.session.read(cx);
        let muted = session.mic_muted;
        let can_mute = session.mode() == Some(RecordingMode::Instant)
            && session.has_microphone()
            && matches!(session.phase, Phase::Recording { .. });
        let meter_active = session.has_microphone()
            && !muted
            && matches!(session.phase, Phase::Recording { paused: false });
        let mic_tooltip = if !self.has_microphone {
            tr::main::device::no_microphone()
        } else if meter_active {
            tr::editor::voiceover::input_level()
        } else {
            tr::main::device::microphone()
        };
        self.level_bar.update(cx, |bar, cx| {
            bar.configure(
                meter_active,
                theme.gray_12.into(),
                if meter_active {
                    theme.gray_6
                } else {
                    theme.gray_4
                }
                .into(),
                cx,
            );
        });

        let icon = if !self.has_microphone || muted {
            "icons/mic-off.svg"
        } else {
            "icons/microphone.svg"
        };
        let icon_color: gpui::Hsla = if muted {
            theme.red_9.into()
        } else if self.has_microphone {
            theme.gray_12.into()
        } else {
            // `IconLucideMicOff text-gray-7`.
            Theme::with_alpha(theme.gray_12, 0.35)
        };

        div()
            .id("microphone")
            .w(px(if self.has_microphone { 60. } else { 28. }))
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .tooltip(move |_, cx| ui::Tooltip::new(&theme, mic_tooltip).view(cx))
            .when(can_mute, |this| {
                block_window_drag(this)
                    .rounded(px(8.))
                    .hover(|style| style.bg(Theme::with_alpha(theme.gray_12, 0.06)))
                    .active(|style| style.bg(Theme::with_alpha(theme.gray_12, 0.10)))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.session
                            .update(cx, |session, cx| session.toggle_mic_mute(cx));
                    }))
            })
            .child(svg().path(icon).size(px(20.)).text_color(icon_color))
            .when(self.has_microphone, |this| {
                this.child(self.level_bar.clone())
            })
    }

    fn confirm_action(
        &mut self,
        action: DestructiveAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, message, accept) = match action {
            DestructiveAction::Restart => (
                tr::controls::confirm::restart_title(),
                tr::controls::confirm::restart_message(),
                tr::controls::confirm::restart(),
            ),
            DestructiveAction::Delete => (
                tr::controls::confirm::delete_title(),
                tr::controls::confirm::delete_message(),
                tr::controls::confirm::delete(),
            ),
        };

        #[cfg(target_os = "linux")]
        {
            let owner = window.window_handle().window_id();
            if self.confirmation_pending
                || window.has_active_prompt()
                || !controls_owner_is_current(owner, window, cx)
            {
                return;
            }
            let session_id = self.session.entity_id();
            let Some(ticket) = self.session.read(cx).confirmation_ticket() else {
                return;
            };
            self.confirmation_pending = true;
            let response = crate::editor_modal::confirm_action(
                title,
                message,
                accept,
                tr::common::cancel(),
                window,
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                let confirmed = response.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    this.confirmation_pending = false;
                    if !confirmed
                        || !controls_owner_is_current(owner, window, cx)
                        || this.session.entity_id() != session_id
                    {
                        return;
                    }
                    this.session.update(cx, |session, cx| {
                        if !session.confirmation_is_current(&ticket) {
                            return;
                        }
                        match action {
                            DestructiveAction::Restart => session.restart(cx),
                            DestructiveAction::Delete => session.delete(cx),
                        }
                    });
                });
            })
            .detach();
        }

        #[cfg(not(target_os = "linux"))]
        cx.spawn_in(window, async move |this, cx| {
            if !crate::platform::confirm_dialog(title, message, accept, tr::common::cancel(), true)
            {
                return;
            }

            this.update_in(cx, |this, _, cx| {
                this.session.update(cx, |session, cx| match action {
                    DestructiveAction::Restart => session.restart(cx),
                    DestructiveAction::Delete => session.delete(cx),
                });
            })
            .ok();
        })
        .detach();
    }

    fn render_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let session = self.session.read(cx);
        let studio = session.mode() == Some(RecordingMode::Studio);
        let paused = session.is_paused();
        let busy = !matches!(session.phase, Phase::Recording { .. }) || session.pause_unavailable();
        let pause_pending = session.pause_pending();
        let pause_tooltip = if session.pause_uncertain() {
            tr::controls::pause::unconfirmed()
        } else if pause_pending {
            if paused {
                tr::controls::pause::resuming()
            } else {
                tr::controls::pause::pausing()
            }
        } else if paused {
            tr::controls::pause::resume()
        } else {
            tr::controls::pause::pause()
        };

        div()
            .id("controls-bar")
            .h(px(40.))
            .flex_shrink_0()
            .w_full()
            .flex()
            .flex_row()
            .items_stretch()
            .overflow_hidden()
            .rounded(px(16.))
            .bg(theme.gray_1)
            .border_1()
            .border_color(theme.gray_5)
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move();
            })
            .when(paused, |this| this.border_color(theme.amber_6))
            .shadow(vec![gpui::BoxShadow {
                color: gpui::hsla(0., 0., 0., 0.1),
                offset: gpui::point(px(0.), px(1.)),
                blur_radius: px(3.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(4.))
                    .p(px(4.))
                    .child(self.render_stop(cx))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(2.))
                            .flex_shrink_0()
                            .child(self.render_microphone(cx))
                            .child(
                                self.action_button(
                                    "pause",
                                    if paused {
                                        "icons/play-circle.svg"
                                    } else {
                                        "icons/pause-circle.svg"
                                    },
                                    busy,
                                )
                                .when(paused, |this| {
                                    this.bg(theme.amber_3)
                                        .border_1()
                                        .border_color(theme.amber_6)
                                })
                                .when(pause_pending, |this| this.opacity(0.5))
                                .tooltip(move |_, cx| {
                                    ui::Tooltip::new(&theme, pause_tooltip).view(cx)
                                })
                                .when(!busy, |this| {
                                    this.active(|style| style.bg(theme.amber_6)).on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.session
                                                .update(cx, |session, cx| session.toggle_pause(cx));
                                        }),
                                    )
                                }),
                            )
                            .child(
                                self.action_button("restart", "icons/restart.svg", busy)
                                    .when(!busy, |this| {
                                        this.on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_action(
                                                DestructiveAction::Restart,
                                                window,
                                                cx,
                                            );
                                        }))
                                    }),
                            )
                            .child(self.action_button("delete", "icons/trash.svg", busy).when(
                                !busy,
                                |this| {
                                    this.on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_action(DestructiveAction::Delete, window, cx);
                                    }))
                                },
                            ))
                            // Studio's marker button takes the slot of the
                            // settings menu, which has no popover yet.
                            .child(if studio {
                                self.render_marker(cx)
                            } else {
                                self.action_button("settings", "icons/settings.svg", true)
                                    .into_any_element()
                            }),
                    ),
            )
            .child(
                div()
                    .id("drag")
                    .w(px(24.))
                    .flex_shrink_0()
                    .cursor(CursorStyle::OpenHand)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_r(px(15.))
                    .p(px(4.))
                    .hover(|style| style.bg(Theme::with_alpha(theme.gray_12, 0.06)))
                    .active(|style| style.bg(Theme::with_alpha(theme.gray_12, 0.10)))
                    .tooltip(move |_, cx| {
                        ui::Tooltip::new(&theme, tr::controls::drag_to_move()).view(cx)
                    })
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        cx.stop_propagation();
                        window.start_window_move();
                    })
                    .child(
                        svg()
                            .path("icons/grip-vertical.svg")
                            .size(px(14.))
                            .text_color(theme.gray_9),
                    ),
            )
    }
}

impl Render for ControlsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme.refresh(window, cx, false);
        let issue = self.issue(cx);

        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_end()
            .p(px(12.))
            .font_family(crate::theme::UI_FONT)
            .locale_font()
            // `body { font-weight: 500 }` (`ui-solid/src/main.css:189-192`).
            .font_weight(FontWeight::MEDIUM)
            .when_some(issue, |this, issue| {
                this.child(
                    div()
                        .min_h_0()
                        .w_full()
                        .flex()
                        .items_start()
                        .gap(px(8.))
                        .mb(px(8.))
                        .rounded(px(12.))
                        .border_1()
                        .border_color(Theme::with_alpha(self.theme.red_9, 0.4))
                        .bg(self.theme.gray_1)
                        .p(px(8.))
                        .text_size(px(12.))
                        .text_color(self.theme.red_11)
                        .child(
                            svg()
                                .path("icons/triangle-alert.svg")
                                .size(px(20.))
                                .flex_shrink_0()
                                .text_color(self.theme.red_9),
                        )
                        .child(recording_issue_text(issue)),
                )
            })
            .child(self.render_bar(cx))
    }
}

fn recording_issue_text(error: String) -> impl IntoElement + Styled {
    div()
        .id("recording-issue-text")
        .min_w_0()
        .min_h_0()
        .flex_1()
        .max_h(px(56.))
        .overflow_x_scroll()
        .overflow_y_scroll()
        .child(
            if error.contains("Insufficient disk space")
                && error.contains("Your recording is still paused")
            {
                tr::controls::disk_full_resume().to_owned()
            } else {
                crate::i18n::messages::localize(&error)
            },
        )
}

fn tick_delay(live: bool, elapsed: Duration) -> Duration {
    if live {
        until_next_second(elapsed)
    } else {
        Duration::from_secs(1)
    }
}

fn until_next_second(elapsed: Duration) -> Duration {
    Duration::from_secs(1)
        .saturating_sub(Duration::from_nanos(u64::from(elapsed.subsec_nanos())))
        .max(Duration::from_millis(20))
}

#[cfg(test)]
mod repaint_tests {
    use super::*;

    #[test]
    fn the_timer_wakes_once_per_displayed_second() {
        assert_eq!(
            until_next_second(Duration::from_millis(3_250)),
            Duration::from_millis(750)
        );
        assert_eq!(
            until_next_second(Duration::from_millis(3_995)),
            Duration::from_millis(20)
        );
        assert_eq!(until_next_second(Duration::ZERO), Duration::from_secs(1));
    }

    #[test]
    fn the_timer_shows_hours_from_an_hour_on() {
        let label = |seconds| ControlsWindow::format_elapsed(Duration::from_secs_f64(seconds));
        assert_eq!(label(0.), "0:00");
        assert_eq!(label(95.7), "1:35");
        assert_eq!(label(3_599.9), "59:59");
        assert_eq!(label(3_600.), "1:00:00");
        assert_eq!(label(3_905.), "1:05:05");
    }

    #[test]
    fn bar_origin_stays_constant_when_issue_card_expands_upward() {
        let compact = Bounds {
            origin: gpui::point(px(420.), px(700.)),
            size: gpui::size(px(320.), px(CONTROLS_BAR_HEIGHT)),
        };
        let expanded = Bounds {
            origin: gpui::point(px(420.), px(700. - (CONTROLS_HEIGHT - CONTROLS_BAR_HEIGHT))),
            size: gpui::size(px(320.), px(CONTROLS_HEIGHT)),
        };
        assert_eq!(bar_origin(compact), (420., 700.));
        assert_eq!(bar_origin(expanded), (420., 700.));
        assert_eq!(initial_window_y(700., CONTROLS_BAR_HEIGHT), 700.);
        assert_eq!(
            initial_window_y(700., CONTROLS_HEIGHT),
            700. - f64::from(CONTROLS_HEIGHT - CONTROLS_BAR_HEIGHT)
        );
    }

    #[test]
    fn saved_position_restores_valid_entry_and_rejects_offscreen_coordinates() {
        let display = scap_targets::Display::primary();
        let Some(bounds) = display.raw_handle().logical_bounds() else {
            return;
        };
        let valid_x = bounds.position().x() + 120.;
        let valid_y = bounds.position().y() + 140.;
        let mut settings = serde_json::Map::new();
        settings.insert(
            POSITION_KEY.into(),
            serde_json::json!({ "x": valid_x, "y": valid_y, "displayId": display.id() }),
        );
        assert_eq!(
            resolve_saved_position(&settings, Some(&display), 1.0),
            Some((valid_x, valid_y))
        );

        let offscreen_x = bounds.position().x() + bounds.size().width() + 5000.;
        let offscreen_y = bounds.position().y() + bounds.size().height() + 5000.;
        settings.insert(
            POSITION_KEY.into(),
            serde_json::json!({ "x": offscreen_x, "y": offscreen_y, "displayId": display.id() }),
        );
        assert_eq!(resolve_saved_position(&settings, Some(&display), 1.0), None);
    }

    #[test]
    fn a_resumed_timer_wakes_at_the_next_second_and_a_paused_one_idles() {
        assert_eq!(
            tick_delay(true, Duration::from_millis(3_900)),
            Duration::from_millis(100)
        );
        assert_eq!(
            tick_delay(false, Duration::from_millis(3_900)),
            Duration::from_secs(1)
        );
    }
}
