use std::path::{Path, PathBuf};

use cap_recording::avatar::{AvatarKind, RigPackSummary};
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, ObjectFit, ParentElement, SharedString, Styled,
    StyledImage, div, img, prelude::FluentBuilder, px,
};

#[cfg(any(target_os = "macos", windows))]
use crate::feeds::Feeds;
use crate::{i18n::tr, settings_window::SettingsWindow, store, ui};

#[derive(Default)]
pub(crate) struct AvatarSettingsState {
    pub notice: Option<(String, bool)>,
    pub importing: bool,
    pub show_prompt: bool,
    pub confirm_delete: Option<PathBuf>,
}

const BUILTIN_AVATARS: [AvatarKind; 11] = [
    AvatarKind::Camera,
    AvatarKind::SilverPresenter,
    AvatarKind::StudioLive,
    AvatarKind::CyberNeko,
    AvatarKind::SakuraLive,
    AvatarKind::KaitoLive,
    AvatarKind::HaruLive,
    AvatarKind::RenLive,
    AvatarKind::RetroRobot,
    AvatarKind::Raven,
    AvatarKind::Cat,
];

fn builtin_label(kind: AvatarKind) -> &'static str {
    match kind {
        AvatarKind::Camera => tr::camera::avatar::camera(),
        AvatarKind::SilverPresenter => tr::camera::avatar::silver_presenter(),
        AvatarKind::StudioLive | AvatarKind::CustomRig => tr::camera::avatar::studio_live(),
        AvatarKind::CyberNeko => tr::camera::avatar::cyber_neko(),
        AvatarKind::SakuraLive => tr::camera::avatar::sakura_live(),
        AvatarKind::KaitoLive => tr::camera::avatar::kaito_live(),
        AvatarKind::HaruLive => tr::camera::avatar::haru_live(),
        AvatarKind::RenLive => tr::camera::avatar::ren_live(),
        AvatarKind::RetroRobot => tr::camera::avatar::retro_robot(),
        AvatarKind::Raven => tr::camera::avatar::raven(),
        AvatarKind::Cat => tr::camera::avatar::cat(),
        AvatarKind::Bear => tr::camera::avatar::bear(),
        AvatarKind::Fox => tr::camera::avatar::fox(),
    }
}

fn custom_pack_thumbnail(pack_dir: &Path) -> Option<PathBuf> {
    let parts = pack_dir.join("parts");
    for candidate in ["face_base.png", "face_base.webp"] {
        let path = parts.join(candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

impl SettingsWindow {
    fn current_avatar_state(&self, cx: &gpui::App) -> (AvatarKind, Option<PathBuf>) {
        #[cfg(any(target_os = "macos", windows))]
        {
            Feeds::global(cx).read(cx).avatar_state()
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = cx;
            let saved = store::load();
            (saved.camera_avatar, saved.camera_avatar_pack)
        }
    }

    fn activate_avatar(
        &mut self,
        kind: AvatarKind,
        pack_dir: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.avatars.confirm_delete = None;
        #[cfg(any(target_os = "macos", windows))]
        {
            Feeds::global(cx).update(cx, |feeds, cx| {
                feeds.set_avatar_pack(kind, pack_dir, cx);
            });
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            store::update(|state| {
                state.camera_avatar = kind;
                state.camera_avatar_pack = pack_dir;
            });
        }
        cx.notify();
    }

    fn copy_ai_avatar_prompt(&mut self, cx: &mut Context<Self>) {
        let is_zh = crate::i18n::current().code().starts_with("zh");
        let prompt = cap_recording::avatar::ai_avatar_prompt(is_zh);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(prompt.to_string()));
        self.avatars.notice = Some((tr::camera::avatar::prompt_copied().to_string(), false));
        cx.notify();
    }

    fn import_ai_avatar_from_settings(&mut self, cx: &mut Context<Self>) {
        if self.avatars.importing {
            return;
        }
        let paths = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: true,
            multiple: false,
            prompt: Some(tr::camera::avatar::import_dialog_prompt().into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = paths
                .await
                .ok()
                .and_then(|res| res.ok())
                .flatten()
                .and_then(|list| list.into_iter().next());
            let Some(source_path) = selected else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.avatars.importing = true;
                this.avatars.notice = Some((tr::camera::avatar::importing().to_string(), false));
                cx.notify();
            });
            let avatars_dir = store::avatars_dir();
            let result = cx
                .background_executor()
                .spawn(async move {
                    cap_recording::avatar::import_avatar_from_path(&source_path, &avatars_dir)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.avatars.importing = false;
                match result {
                    Ok(pack) => {
                        let msg = format!("{} {}", tr::camera::avatar::imported(), pack.name);
                        this.avatars.notice = Some((msg, false));
                        this.activate_avatar(AvatarKind::CustomRig, Some(pack.dir), cx);
                    }
                    Err(error) => {
                        tracing::warn!("Settings AI avatar import failed: {error:#}");
                        this.avatars.notice = Some((
                            format!("{}: {error}", tr::camera::avatar::import_failed()),
                            true,
                        ));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn delete_custom_avatar(&mut self, pack: &RigPackSummary, cx: &mut Context<Self>) {
        let (active_kind, active_pack) = self.current_avatar_state(cx);
        let removing_active = active_kind == AvatarKind::CustomRig
            && active_pack.as_deref() == Some(pack.dir.as_path());
        match std::fs::remove_dir_all(&pack.dir) {
            Ok(()) => {
                self.avatars.confirm_delete = None;
                self.avatars.notice = Some((
                    format!("{} {}", tr::settings::avatars::deleted(), pack.name),
                    false,
                ));
                if removing_active {
                    self.activate_avatar(AvatarKind::StudioLive, None, cx);
                } else {
                    cx.notify();
                }
            }
            Err(error) => {
                self.avatars.confirm_delete = None;
                self.avatars.notice = Some((
                    format!("{}: {error}", tr::settings::avatars::delete_failed()),
                    true,
                ));
                cx.notify();
            }
        }
    }

    pub(crate) fn render_avatars_settings(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let theme = self.theme;
        let (active_kind, active_pack) = self.current_avatar_state(cx);
        let is_zh = crate::i18n::current().code().starts_with("zh");
        let custom_packs = cap_recording::avatar::discover_custom_packs(&store::avatars_dir());

        let studio_actions = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(14.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(self.button(
                        "settings-avatar-import",
                        (ui::ButtonVariant::Blue, Some("icons/upload-arrow.svg")),
                        if self.avatars.importing {
                            tr::camera::avatar::importing()
                        } else {
                            tr::camera::avatar::import_image()
                        },
                        self.avatars.importing,
                        cx,
                        |this, _, cx| this.import_ai_avatar_from_settings(cx),
                    ))
                    .child(self.button(
                        "settings-avatar-copy-prompt",
                        (ui::ButtonVariant::Gray, Some("icons/copy.svg")),
                        tr::camera::avatar::copy_prompt(),
                        false,
                        cx,
                        |this, _, cx| this.copy_ai_avatar_prompt(cx),
                    ))
                    .child(self.button(
                        "settings-avatar-open-folder",
                        (ui::ButtonVariant::Gray, Some("icons/folder-open.svg")),
                        tr::camera::avatar::open_folder(),
                        false,
                        cx,
                        |_, _, cx| {
                            let dir = store::avatars_dir();
                            let _ = std::fs::create_dir_all(&dir);
                            crate::library::reveal_path(&dir, cx);
                        },
                    ))
                    .child(self.button(
                        "settings-avatar-toggle-prompt",
                        (ui::ButtonVariant::Ghost, None),
                        if self.avatars.show_prompt {
                            tr::settings::avatars::hide_prompt()
                        } else {
                            tr::settings::avatars::show_prompt()
                        },
                        false,
                        cx,
                        |this, _, cx| {
                            this.avatars.show_prompt = !this.avatars.show_prompt;
                            cx.notify();
                        },
                    )),
            )
            .when_some(self.avatars.notice.clone(), |card, (text, is_error)| {
                card.child(
                    div()
                        .px(px(10.))
                        .py(px(7.))
                        .rounded(px(8.))
                        .bg(if is_error {
                            gpui::hsla(0., 0.72, 0.50, 0.12)
                        } else {
                            gpui::hsla(0.39, 0.65, 0.44, 0.12)
                        })
                        .text_size(px(12.))
                        .text_color(if is_error {
                            gpui::rgb(0xef4444).into()
                        } else {
                            theme.settings_text()
                        })
                        .child(text),
                )
            })
            .when(self.avatars.show_prompt, |card| {
                let prompt = cap_recording::avatar::ai_avatar_prompt(is_zh);
                card.child(
                    div()
                        .p(px(12.))
                        .rounded(px(8.))
                        .bg(theme.gray_2)
                        .border_1()
                        .border_color(theme.gray_4)
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(theme.settings_muted())
                        .child(prompt),
                )
            });

        let custom_rows: Vec<AnyElement> = if custom_packs.is_empty() {
            vec![
                div()
                    .p(px(14.))
                    .text_size(px(12.))
                    .text_color(theme.settings_muted())
                    .child(tr::settings::avatars::custom_empty())
                    .into_any_element(),
            ]
        } else {
            custom_packs
                .into_iter()
                .map(|pack| {
                    let is_active = active_kind == AvatarKind::CustomRig
                        && active_pack.as_deref() == Some(pack.dir.as_path());
                    let is_confirming =
                        self.avatars.confirm_delete.as_deref() == Some(pack.dir.as_path());
                    let label = if is_zh {
                        pack.name_zh.clone().unwrap_or_else(|| pack.name.clone())
                    } else {
                        pack.name.clone()
                    };
                    let thumb = custom_pack_thumbnail(&pack.dir);
                    let pack_id = pack.id.clone();
                    let pack_dir = pack.dir.clone();
                    let pack_for_delete = pack.clone();

                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .p(px(12.))
                        .child(
                            div()
                                .size(px(40.))
                                .flex_shrink_0()
                                .rounded_full()
                                .overflow_hidden()
                                .bg(theme.gray_3)
                                .border_1()
                                .border_color(if is_active {
                                    gpui::rgb(0x22c55e).into()
                                } else {
                                    theme.gray_5
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when_some(thumb, |slot, path| {
                                    slot.child(img(path).size(px(40.)).object_fit(ObjectFit::Cover))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_size(px(13.))
                                        .text_color(theme.settings_text())
                                        .truncate()
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(theme.settings_muted())
                                        .truncate()
                                        .child(pack_id.clone()),
                                ),
                        )
                        .when(is_active, |row| row.child(self.active_avatar_badge()))
                        .when(!is_active, |row| {
                            let use_dir = pack_dir.clone();
                            row.child(self.button(
                                SharedString::from(format!("avatar-use-{pack_id}")),
                                (ui::ButtonVariant::Gray, None),
                                tr::settings::avatars::use_avatar(),
                                false,
                                cx,
                                move |this, _, cx| {
                                    this.activate_avatar(
                                        AvatarKind::CustomRig,
                                        Some(use_dir.clone()),
                                        cx,
                                    );
                                },
                            ))
                        })
                        .when(is_confirming, |row| {
                            let del_pack = pack_for_delete.clone();
                            row.child(self.button(
                                SharedString::from(format!("avatar-confirm-del-{pack_id}")),
                                (ui::ButtonVariant::Destructive, None),
                                tr::settings::avatars::confirm_delete(),
                                false,
                                cx,
                                move |this, _, cx| this.delete_custom_avatar(&del_pack, cx),
                            ))
                            .child(self.button(
                                SharedString::from(format!("avatar-cancel-del-{pack_id}")),
                                (ui::ButtonVariant::Gray, None),
                                tr::settings::avatars::cancel(),
                                false,
                                cx,
                                |this, _, cx| {
                                    this.avatars.confirm_delete = None;
                                    cx.notify();
                                },
                            ))
                        })
                        .when(!is_confirming, |row| {
                            let target_dir = pack_dir.clone();
                            row.child(self.button(
                                SharedString::from(format!("avatar-del-{pack_id}")),
                                (ui::ButtonVariant::Ghost, Some("icons/trash.svg")),
                                tr::settings::avatars::delete(),
                                false,
                                cx,
                                move |this, _, cx| {
                                    this.avatars.confirm_delete = Some(target_dir.clone());
                                    cx.notify();
                                },
                            ))
                        })
                        .into_any_element()
                })
                .collect()
        };

        let builtin_rows: Vec<AnyElement> = BUILTIN_AVATARS
            .into_iter()
            .map(|kind| {
                let is_active = active_kind == kind;
                let id_suffix = format!("{kind:?}").to_lowercase();
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .px(px(14.))
                    .py(px(11.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(13.))
                            .text_color(theme.settings_text())
                            .child(builtin_label(kind)),
                    )
                    .when(is_active, |row| row.child(self.active_avatar_badge()))
                    .when(!is_active, |row| {
                        row.child(self.button(
                            SharedString::from(format!("avatar-builtin-{id_suffix}")),
                            (ui::ButtonVariant::Gray, None),
                            tr::settings::avatars::use_avatar(),
                            false,
                            cx,
                            move |this, _, cx| this.activate_avatar(kind, None, cx),
                        ))
                    })
                    .into_any_element()
            })
            .collect();

        vec![
            self.section(
                tr::settings::avatars::studio_title(),
                Some(tr::settings::avatars::studio_description()),
                None,
                vec![
                    self.rows(vec![studio_actions.into_any_element()])
                        .into_any_element(),
                ],
            )
            .into_any_element(),
            self.section(
                tr::settings::avatars::custom_title(),
                Some(tr::settings::avatars::custom_description()),
                None,
                vec![self.rows(custom_rows).into_any_element()],
            )
            .into_any_element(),
            self.section(
                tr::settings::avatars::builtin_title(),
                Some(tr::settings::avatars::builtin_description()),
                None,
                vec![self.rows(builtin_rows).into_any_element()],
            )
            .into_any_element(),
        ]
    }

    fn active_avatar_badge(&self) -> AnyElement {
        let theme = self.theme;
        div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(6.))
            .px(px(9.))
            .py(px(4.))
            .rounded_full()
            .bg(gpui::hsla(0.39, 0.65, 0.44, 0.14))
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.settings_text())
            .child(div().size(px(6.)).rounded_full().bg(gpui::rgb(0x22c55e)))
            .child(tr::settings::avatars::active())
            .into_any_element()
    }
}
