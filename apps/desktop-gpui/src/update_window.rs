use gpui::{
    Context, FocusHandle, FontWeight, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, img,
    prelude::FluentBuilder as _, px, relative, rgb,
};

use crate::{
    i18n::{Locale, tr},
    theme::{LocaleFont as _, Theme},
    ui::{Button, ButtonSize, ButtonVariant},
    updates::{self, UpdateStatus},
};

pub const UPDATE_WINDOW_WIDTH: f32 = 520.;
pub const UPDATE_WINDOW_HEIGHT: f32 = 470.;

const MONO_FONT: &str = "Menlo";

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReleaseNoteItem {
    pub(crate) lead: Option<String>,
    pub(crate) body: String,
}

fn header_matches_locale(header: &str, locale: Locale) -> bool {
    let lower = header.to_ascii_lowercase();
    match locale {
        Locale::ZhCn => header.contains("中文") || lower.contains("chinese"),
        _ => lower.contains("english"),
    }
}

fn split_bold_lead(line: &str) -> ReleaseNoteItem {
    let trimmed = line.trim();
    let content = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .unwrap_or(trimmed)
        .trim();

    if let Some(after_open) = content.strip_prefix("**")
        && let Some((lead, rest)) = after_open.split_once("**")
    {
        let body = rest
            .trim_start()
            .strip_prefix('：')
            .or_else(|| rest.trim_start().strip_prefix(':'))
            .unwrap_or(rest)
            .trim()
            .to_string();
        if !lead.trim().is_empty() && !body.is_empty() {
            return ReleaseNoteItem {
                lead: Some(lead.trim().to_string()),
                body,
            };
        }
        return ReleaseNoteItem {
            lead: None,
            body: format!("{lead}{rest}").trim().to_string(),
        };
    }

    ReleaseNoteItem {
        lead: None,
        body: content.replace("`", ""),
    }
}

pub(crate) fn parse_release_notes(raw: &str, locale: Locale) -> Vec<ReleaseNoteItem> {
    let mut sections: Vec<(String, Vec<&str>)> = Vec::new();
    let mut current_header = String::new();
    let mut current_lines = Vec::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(header) = trimmed.strip_prefix("### ") {
            if !current_lines.is_empty() || !current_header.is_empty() {
                sections.push((
                    std::mem::take(&mut current_header),
                    std::mem::take(&mut current_lines),
                ));
            }
            current_header = header.trim().to_string();
        } else if !trimmed.is_empty() {
            current_lines.push(trimmed);
        }
    }
    if !current_lines.is_empty() || !current_header.is_empty() {
        sections.push((current_header, current_lines));
    }

    let selected = sections
        .iter()
        .find(|(header, lines)| !lines.is_empty() && header_matches_locale(header, locale))
        .map(|(_, lines)| lines.as_slice());

    let lines: Vec<&str> = match selected {
        Some(lines) => lines.to_vec(),
        None => raw
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .collect(),
    };

    lines
        .into_iter()
        .map(split_bold_lead)
        .filter(|item| !item.body.is_empty())
        .collect()
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const MIB: f64 = 1024. * 1024.;
    const KIB: f64 = 1024.;
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub struct UpdateWindow {
    theme: Theme,
    focus: FocusHandle,
}

impl UpdateWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.on_window_should_close(cx, |_window, cx| {
            cx.defer(crate::app_windows::update_window_closed);
            true
        });
        crate::theme::bind_window(window, cx);
        Self {
            theme: Theme::for_window(window, cx, false),
            focus: cx.focus_handle(),
        }
    }

    pub fn focus_root(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    fn close(window: &mut Window, cx: &mut Context<Self>) {
        cx.defer(crate::app_windows::update_window_closed);
        window.remove_window();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            Self::close(window, cx);
        }
    }
}

impl Render for UpdateWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.theme = Theme::for_window(window, cx, false);
        let theme = self.theme;
        let snapshot = updates::snapshot(cx);
        let locale = crate::i18n::current();
        let current_version = env!("CARGO_PKG_VERSION");

        let target_version = match &snapshot.status {
            UpdateStatus::Available { version }
            | UpdateStatus::Downloading { version, .. }
            | UpdateStatus::Ready { version }
            | UpdateStatus::Installing { version } => Some(version.to_string()),
            #[cfg(any(not(target_os = "macos"), test))]
            UpdateStatus::Installed { version, .. } => Some(version.to_string()),
            UpdateStatus::Idle | UpdateStatus::Checking => {
                snapshot.release.as_ref().map(|r| r.version.to_string())
            }
        }
        .unwrap_or_else(|| current_version.to_string());

        let (title, subtitle) = match &snapshot.status {
            UpdateStatus::Downloading { .. } => (
                tr::update_window::downloading_title(),
                tr::update_window::downloading_subtitle(),
            ),
            UpdateStatus::Ready { .. } => (
                tr::update_window::ready_title(),
                tr::update_window::ready_subtitle(),
            ),
            #[cfg(any(not(target_os = "macos"), test))]
            UpdateStatus::Installed { .. } => (
                tr::update_window::ready_title(),
                tr::update_window::ready_subtitle(),
            ),
            UpdateStatus::Installing { .. } => (
                tr::update_window::installing_title(),
                tr::update_window::installing_subtitle(),
            ),
            _ => (
                tr::update_window::available_title(),
                tr::update_window::available_subtitle(),
            ),
        };

        let notes = snapshot
            .release
            .as_ref()
            .and_then(|release| release.notes.as_deref())
            .map(|raw| parse_release_notes(raw, locale))
            .unwrap_or_default();

        let accent: Hsla = rgb(Theme::SETTINGS_ACCENT).into();
        let verified_bg =
            Hsla::from(rgb(0x16a34a)).opacity(if theme.is_dark() { 0.2 } else { 0.12 });
        let verified_fg: Hsla = if theme.is_dark() {
            rgb(0x86efac).into()
        } else {
            rgb(0x15803d).into()
        };
        let error_bg = Hsla::from(theme.red_9).opacity(if theme.is_dark() { 0.18 } else { 0.1 });
        let error_fg: Hsla = if theme.is_dark() {
            rgb(0xfca5a5).into()
        } else {
            rgb(0xb91c1c).into()
        };

        let progress_block = match &snapshot.status {
            UpdateStatus::Downloading { fraction, .. } => {
                let pct = fraction.map(|value| (value.clamp(0., 1.) * 100.).round() as u32);
                let fill_ratio = fraction.unwrap_or(0.18).clamp(0.03, 1.);
                let label = match (snapshot.total_bytes, pct) {
                    (Some(total), Some(percent)) if total > 0 => format!(
                        "{} / {} · {percent}%",
                        format_bytes(snapshot.downloaded_bytes),
                        format_bytes(total)
                    ),
                    _ if snapshot.downloaded_bytes > 0 => format_bytes(snapshot.downloaded_bytes),
                    _ => tr::update_window::preparing_download().to_string(),
                };
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded_full()
                                .bg(theme.gray_4)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(relative(fill_ratio))
                                        .rounded_full()
                                        .bg(accent),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(px(11.5))
                                .text_color(theme.settings_muted())
                                .child(label),
                        )
                        .into_any_element(),
                )
            }
            UpdateStatus::Ready { .. } => Some(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(verified_bg)
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(verified_fg)
                    .child(tr::update_window::ready_badge())
                    .into_any_element(),
            ),
            #[cfg(any(not(target_os = "macos"), test))]
            UpdateStatus::Installed { .. } => Some(
                div()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(verified_bg)
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(verified_fg)
                    .child(tr::update_window::ready_badge())
                    .into_any_element(),
            ),
            UpdateStatus::Installing { .. } => Some(
                div()
                    .w_full()
                    .h(px(6.))
                    .rounded_full()
                    .bg(theme.gray_4)
                    .overflow_hidden()
                    .child(div().h_full().w_full().rounded_full().bg(accent))
                    .into_any_element(),
            ),
            _ => None,
        };

        let is_ready = match &snapshot.status {
            UpdateStatus::Ready { .. } => true,
            #[cfg(any(not(target_os = "macos"), test))]
            UpdateStatus::Installed { .. } => true,
            _ => false,
        };
        let is_downloading = matches!(snapshot.status, UpdateStatus::Downloading { .. });
        let is_installing = matches!(snapshot.status, UpdateStatus::Installing { .. });
        let has_error = snapshot.last_error.is_some();

        let footer_left: gpui::AnyElement = if is_downloading {
            div()
                .text_size(px(11.5))
                .text_color(theme.settings_muted())
                .child(tr::update_window::background_hint())
                .into_any_element()
        } else if is_ready {
            #[cfg(not(target_os = "linux"))]
            {
                let label = if snapshot.install_on_quit {
                    tr::update_window::install_on_quit_active()
                } else {
                    tr::update_window::install_on_quit()
                };
                Button::settings(
                    &theme,
                    "update-install-on-quit",
                    if snapshot.install_on_quit {
                        ButtonVariant::Gray
                    } else {
                        ButtonVariant::Ghost
                    },
                    ButtonSize::Sm,
                )
                .label(label)
                .on_click(|_, _, cx| updates::toggle_install_on_quit(cx))
                .into_any_element()
            }
            #[cfg(target_os = "linux")]
            {
                div().into_any_element()
            }
        } else if is_installing {
            div().into_any_element()
        } else {
            div()
                .id("update-skip-version")
                .px(px(8.))
                .py(px(5.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(theme.settings_muted())
                .hover(move |style| {
                    style
                        .bg(theme.settings_hover())
                        .text_color(theme.settings_text())
                })
                .child(tr::update_window::skip_version())
                .on_click(|_, _, cx| updates::skip_available_version(cx))
                .into_any_element()
        };

        let footer_right: gpui::AnyElement = if is_downloading {
            Button::settings(
                &theme,
                "update-background",
                ButtonVariant::Gray,
                ButtonSize::Sm,
            )
            .label(tr::update_window::background_download())
            .on_click(cx.listener(|_, _, window, cx| Self::close(window, cx)))
            .into_any_element()
        } else if is_ready {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::settings(&theme, "update-later", ButtonVariant::Gray, ButtonSize::Sm)
                        .label(tr::update_window::later())
                        .on_click(cx.listener(|_, _, window, cx| Self::close(window, cx))),
                )
                .child(
                    Button::settings(
                        &theme,
                        "update-restart-now",
                        ButtonVariant::Blue,
                        ButtonSize::Sm,
                    )
                    .label(tr::update_window::install_now())
                    .on_click(|_, _, cx| updates::install_and_relaunch(cx)),
                )
                .into_any_element()
        } else if is_installing {
            Button::settings(
                &theme,
                "update-installing",
                ButtonVariant::Blue,
                ButtonSize::Sm,
            )
            .label(tr::update_window::installing())
            .disabled_settings(&theme, true)
            .into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    Button::settings(
                        &theme,
                        "update-not-now",
                        ButtonVariant::Gray,
                        ButtonSize::Sm,
                    )
                    .label(tr::update_window::later())
                    .on_click(cx.listener(|_, _, window, cx| Self::close(window, cx))),
                )
                .child(
                    Button::settings(
                        &theme,
                        "update-download-now",
                        ButtonVariant::Blue,
                        ButtonSize::Sm,
                    )
                    .label(if has_error {
                        tr::update_window::retry_download()
                    } else {
                        tr::update_window::update_now()
                    })
                    .on_click(|_, _, cx| updates::accept_available_update(cx)),
                )
                .into_any_element()
        };

        div()
            .id("update-window-root")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.settings_content_bg())
            .font_family(crate::theme::UI_FONT)
            .locale_font()
            .text_color(theme.settings_text())
            .px(px(22.))
            .pt(px(24.))
            .pb(px(18.))
            .gap(px(14.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(14.))
                    .child(img(crate::app_icon::active_image_asset(cx)).size(px(50.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .text_size(px(17.))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(theme.settings_text())
                                            .child(title),
                                    )
                                    .child(
                                        div()
                                            .px(px(7.))
                                            .py(px(2.))
                                            .rounded(px(6.))
                                            .bg(theme.settings_fill())
                                            .font_family(MONO_FONT)
                                            .text_size(px(11.))
                                            .text_color(theme.settings_muted())
                                            .child(format!(
                                                "v{current_version} → v{target_version}"
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(12.5))
                                    .text_color(theme.settings_muted())
                                    .child(subtitle),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(theme.settings_border())
                    .bg(theme.settings_card_bg())
                    .overflow_hidden()
                    .child(
                        div()
                            .px(px(14.))
                            .py(px(9.))
                            .border_b_1()
                            .border_color(theme.settings_divider())
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.settings_text())
                            .child(tr::update_window::notes_title()),
                    )
                    .child(
                        div()
                            .id("update-notes-scroll")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(14.))
                            .py(px(12.))
                            .gap(px(9.))
                            .when(notes.is_empty(), |list| {
                                list.child(
                                    div()
                                        .text_size(px(12.5))
                                        .line_height(px(19.))
                                        .text_color(theme.settings_muted())
                                        .child(tr::update_window::notes_empty()),
                                )
                            })
                            .children(notes.into_iter().map(|item| {
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .mt(px(7.))
                                            .size(px(4.))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(theme.settings_muted()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_size(px(12.5))
                                            .line_height(px(19.))
                                            .text_color(theme.settings_text())
                                            .when_some(item.lead, |row, lead| {
                                                row.child(SharedString::from(format!("{lead} — ")))
                                            })
                                            .child(item.body),
                                    )
                            })),
                    ),
            )
            .when_some(progress_block, |root, block| root.child(block))
            .when_some(snapshot.last_error, |root, error| {
                root.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .px(px(12.))
                        .py(px(9.))
                        .rounded(px(10.))
                        .bg(error_bg)
                        .child(
                            div()
                                .text_size(px(12.))
                                .line_height(px(17.))
                                .text_color(error_fg)
                                .child(error),
                        )
                        .child(
                            div()
                                .id("update-open-releases")
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(error_fg)
                                .child(tr::update_window::open_releases())
                                .on_click(|_, _, cx| {
                                    cx.open_url(crate::installer::RELEASES_PAGE_URL)
                                }),
                        ),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(px(2.))
                    .child(footer_left)
                    .child(footer_right),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chinese_section_and_strips_markdown_markers() {
        let raw = "### 简体中文\n\n- **封面工作台重构**：支持 12 款质感背景。\n- **字幕流畅**: 输入不再卡顿。\n\n### English\n\n- **Cover Studio**: 12 backdrops.\n";
        let zh = parse_release_notes(raw, Locale::ZhCn);
        assert_eq!(zh.len(), 2);
        assert_eq!(
            zh[0],
            ReleaseNoteItem {
                lead: Some("封面工作台重构".into()),
                body: "支持 12 款质感背景。".into(),
            }
        );
        assert_eq!(
            zh[1],
            ReleaseNoteItem {
                lead: Some("字幕流畅".into()),
                body: "输入不再卡顿。".into(),
            }
        );

        let en = parse_release_notes(raw, Locale::En);
        assert_eq!(en.len(), 1);
        assert_eq!(
            en[0],
            ReleaseNoteItem {
                lead: Some("Cover Studio".into()),
                body: "12 backdrops.".into(),
            }
        );
    }

    #[test]
    fn falls_back_to_plain_lines_when_no_locale_heading_matches() {
        let raw = "- Faster exports\n- Fixed `audio` sync\n";
        let items = parse_release_notes(raw, Locale::Ja);
        assert_eq!(
            items,
            vec![
                ReleaseNoteItem {
                    lead: None,
                    body: "Faster exports".into(),
                },
                ReleaseNoteItem {
                    lead: None,
                    body: "Fixed audio sync".into(),
                },
            ]
        );
        assert!(parse_release_notes("", Locale::En).is_empty());
    }

    #[test]
    fn formats_download_sizes_cleanly() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(10 * 1024 * 1024 + 512 * 1024), "10.5 MB");
    }
}
