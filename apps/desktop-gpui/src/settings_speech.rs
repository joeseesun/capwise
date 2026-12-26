use std::{
    collections::HashMap,
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use cap_utils::speech::VoiceLanguage;
use gpui::{
    AppContext as _, Context, Entity, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder as _, px,
};

use crate::{
    ai_store::{self, Kind},
    i18n::tr,
    settings_ai::{Tone, monogram},
    settings_window::{MenuKind, SettingsWindow},
    tts_providers::{self, KeySource, TtsConfig, TtsProviderSpec},
    ui,
};

#[derive(Clone, PartialEq)]
enum ProviderCheck {
    Previewing,
    Passed(u128, KeySource),
    Failed(String),
}

pub(crate) struct SpeechSettings {
    key: Entity<ui::TextInputState>,
    base_url: Entity<ui::TextInputState>,
    model: Entity<ui::TextInputState>,
    voice: Entity<ui::TextInputState>,
    editing_provider: Option<&'static str>,
    custom_voice_open: bool,
    advanced_open: bool,
    busy: bool,
    preview_provider: Option<String>,
    preview_cancel: Option<Arc<AtomicBool>>,
    checks: HashMap<&'static str, ProviderCheck>,
    probed: HashMap<&'static str, Option<KeySource>>,
    notice: Option<Result<String, String>>,
}

impl SpeechSettings {
    pub(crate) fn new(window: &mut Window, cx: &mut Context<SettingsWindow>) -> Self {
        Self {
            key: cx.new(|cx| {
                let mut input = ui::TextInputState::single_line(window, cx);
                input.set_secret(true, cx);
                input.set_placeholder(tr::settings::ai::key_placeholder());
                input
            }),
            base_url: cx.new(|cx| ui::TextInputState::single_line(window, cx)),
            model: cx.new(|cx| ui::TextInputState::single_line(window, cx)),
            voice: cx.new(|cx| ui::TextInputState::single_line(window, cx)),
            editing_provider: None,
            custom_voice_open: false,
            advanced_open: false,
            busy: false,
            preview_provider: None,
            preview_cancel: None,
            checks: HashMap::new(),
            probed: HashMap::new(),
            notice: None,
        }
    }

    fn stop_preview(&mut self) -> Option<String> {
        if let Some(cancel) = self.preview_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.preview_provider.take()
    }

    fn draft_config(&self, provider_id: &'static str, cx: &gpui::App) -> TtsConfig {
        let spec = tts_providers::provider(provider_id).unwrap_or(&tts_providers::PROVIDERS[0]);
        let base_url = self.base_url.read(cx).text().trim().to_string();
        let model = self.model.read(cx).text().trim().to_string();
        let speaker = self.voice.read(cx).text().trim().to_string();
        TtsConfig {
            provider_id: spec.id.to_string(),
            base_url: if base_url.is_empty() {
                spec.base_url.to_string()
            } else {
                base_url
            },
            model: if model.is_empty() {
                spec.default_model().to_string()
            } else {
                model
            },
            speaker: if speaker.is_empty() {
                spec.default_voice().to_string()
            } else {
                speaker
            },
        }
    }
}

impl Drop for SpeechSettings {
    fn drop(&mut self) {
        self.stop_preview();
    }
}

fn source_label(source: KeySource) -> &'static str {
    match source {
        KeySource::Dedicated => tr::settings::speech::source_dedicated(),
        KeySource::Env => tr::settings::speech::source_env(),
        KeySource::SharedRecognition => tr::settings::speech::source_recognition(),
        KeySource::SharedLlm => tr::settings::speech::source_llm(),
        KeySource::KeylessLocal => tr::settings::speech::source_local(),
    }
}

fn sample_text_for(provider_id: &str, speaker: &str) -> &'static str {
    let english = tts_providers::provider(provider_id)
        .and_then(|spec| spec.voice(speaker))
        .is_some_and(|voice| voice.language == VoiceLanguage::English);
    if english {
        "Let's record a clear product demo. Start with the screen, then add your own narration."
    } else {
        "今天用一分钟演示如何录制一段清晰的产品视频。先选好录制区域，再加上自己的讲解。"
    }
}

fn play_preview(wav: Vec<u8>, cancel: Option<&AtomicBool>) -> Result<(), String> {
    let stopped = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
    if stopped() {
        return Ok(());
    }
    let play = || -> anyhow::Result<()> {
        let (_stream, handle) = rodio::OutputStream::try_default()?;
        let sink = rodio::Sink::try_new(&handle)?;
        sink.set_volume(0.8);
        sink.append(rodio::Decoder::new(Cursor::new(wav))?);
        while !sink.empty() && !stopped() {
            std::thread::sleep(Duration::from_millis(25));
        }
        sink.stop();
        Ok(())
    };
    play().map_err(|_| tr::settings::speech::play_failed().into())
}

impl SettingsWindow {
    pub(crate) fn speech_default_provider_items(&self) -> Vec<ui::MenuItem> {
        let active = tts_providers::active_provider_id();
        tts_providers::PROVIDERS
            .iter()
            .map(|spec| ui::MenuItem::new(spec.display_name, spec.id == active))
            .collect()
    }

    pub(crate) fn choose_speech_default_provider(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(spec) = tts_providers::PROVIDERS.get(index) {
            let _ = ai_store::set_tts_default(spec.id);
            self.pages.speech.notice =
                Some(Ok(tr::settings::speech::default_updated(spec.display_name)));
            cx.notify();
        }
    }

    pub(crate) fn speech_voice_items(&self, cx: &gpui::App) -> Vec<ui::MenuItem> {
        let Some(provider_id) = self.pages.speech.editing_provider else {
            return Vec::new();
        };
        let Some(spec) = tts_providers::provider(provider_id) else {
            return Vec::new();
        };
        let selected = self.pages.speech.voice.read(cx).text().trim().to_string();
        let matched = spec.voices.iter().any(|voice| voice.id == selected);
        spec.voices
            .iter()
            .map(|voice| {
                ui::MenuItem::new(
                    voice.name,
                    !self.pages.speech.custom_voice_open && voice.id == selected,
                )
            })
            .chain([ui::MenuItem::new(
                tr::settings::speech::custom_voice(),
                self.pages.speech.custom_voice_open || !matched,
            )])
            .collect()
    }

    pub(crate) fn choose_speech_voice(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(provider_id) = self.pages.speech.editing_provider else {
            return;
        };
        let Some(spec) = tts_providers::provider(provider_id) else {
            return;
        };
        self.pages.speech.stop_preview();
        if let Some(voice) = spec.voices.get(index) {
            self.pages
                .speech
                .voice
                .update(cx, |input, cx| input.set_text(voice.id, cx));
            self.pages.speech.custom_voice_open = false;
        } else {
            self.pages.speech.custom_voice_open = true;
        }
        cx.notify();
    }

    pub(crate) fn check_speech_credential(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.spawn_tokio(
            window,
            cx,
            async {
                tokio::task::spawn_blocking(|| {
                    tts_providers::PROVIDERS
                        .iter()
                        .map(|spec| (spec.id, tts_providers::probe_provider_ready(spec.id)))
                        .collect::<Vec<_>>()
                })
                .await
                .unwrap_or_default()
            },
            |this, probed, _, cx| {
                this.pages.speech.probed = probed.into_iter().collect();
                cx.notify();
            },
        );
    }

    fn open_speech_editor(
        &mut self,
        provider_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = tts_providers::provider_config(provider_id);
        let spec = config.spec();
        let state = &mut self.pages.speech;
        state.stop_preview();
        state.editing_provider = Some(provider_id);
        state.custom_voice_open = spec.voice(&config.speaker).is_none();
        state.advanced_open = provider_id == "custom" || config.base_url.trim() != spec.base_url;
        state.notice = None;
        state.key.update(cx, |input, cx| {
            input.set_text("", cx);
        });
        state
            .base_url
            .update(cx, |input, cx| input.set_text(config.base_url, cx));
        state
            .model
            .update(cx, |input, cx| input.set_text(config.model, cx));
        state
            .voice
            .update(cx, |input, cx| input.set_text(config.speaker, cx));
        window.focus(&state.key.read(cx).focus_handle(), cx);
        cx.notify();
    }

    fn save_speech_editor(
        &mut self,
        set_default: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(provider_id) = self.pages.speech.editing_provider else {
            return;
        };
        if self.pages.speech.busy {
            return;
        }
        let config = self.pages.speech.draft_config(provider_id, cx);
        let typed_key = self.pages.speech.key.read(cx).text().trim().to_string();
        self.pages.speech.busy = true;
        self.pages.speech.notice = None;
        cx.notify();
        self.spawn_tokio(
            window,
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    let key_opt = (!typed_key.is_empty()).then_some(typed_key.as_str());
                    tts_providers::save_provider_config(&config, key_opt)?;
                    if set_default {
                        ai_store::set_tts_default(provider_id);
                    }
                    let probed = tts_providers::probe_provider_ready(provider_id);
                    Ok::<_, String>((provider_id, config.spec().display_name, probed))
                })
                .await
                .map_err(|error| error.to_string())?
            },
            move |this, result, _, cx| {
                let state = &mut this.pages.speech;
                state.busy = false;
                match result {
                    Ok((id, name, probed)) => {
                        state.probed.insert(id, probed);
                        state.editing_provider = None;
                        state.key.update(cx, |input, cx| input.set_text("", cx));
                        state.notice = Some(Ok(if set_default {
                            tr::settings::speech::default_updated(name)
                        } else {
                            tr::settings::speech::saved().to_string()
                        }));
                    }
                    Err(error) => {
                        state.notice = Some(Err(error));
                    }
                }
                cx.notify();
            },
        );
    }

    fn remove_speech_provider(
        &mut self,
        provider_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pages.speech.busy {
            return;
        }
        self.pages.speech.busy = true;
        self.pages.speech.stop_preview();
        self.spawn_tokio(
            window,
            cx,
            async move {
                tokio::task::spawn_blocking(move || {
                    ai_store::remove_checked(Kind::Tts, provider_id)?;
                    Ok::<_, String>(tts_providers::probe_provider_ready(provider_id))
                })
                .await
                .map_err(|error| error.to_string())?
            },
            move |this, result, _, cx| {
                let state = &mut this.pages.speech;
                state.busy = false;
                match result {
                    Ok(probed) => {
                        state.probed.insert(provider_id, probed);
                        state.checks.remove(provider_id);
                        state.editing_provider = None;
                        state.key.update(cx, |input, cx| input.set_text("", cx));
                        state.notice = Some(Ok(tr::settings::speech::removed_provider().into()));
                    }
                    Err(error) => state.notice = Some(Err(error)),
                }
                cx.notify();
            },
        );
        cx.notify();
    }

    fn toggle_speech_preview(
        &mut self,
        provider_id: &'static str,
        config: TtsConfig,
        draft_key: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_same = self.pages.speech.preview_provider.as_deref() == Some(provider_id);
        if let Some(prev) = self.pages.speech.stop_preview()
            && prev == provider_id
            && was_same
        {
            if let Some(entry) = self.pages.speech.checks.get_mut(provider_id)
                && *entry == ProviderCheck::Previewing
            {
                self.pages.speech.checks.remove(provider_id);
            }
            cx.notify();
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        self.pages.speech.preview_provider = Some(provider_id.to_string());
        self.pages.speech.preview_cancel = Some(cancel.clone());
        self.pages
            .speech
            .checks
            .insert(provider_id, ProviderCheck::Previewing);
        self.pages.speech.notice = None;
        let text = sample_text_for(provider_id, &config.speaker);
        cx.notify();

        self.spawn_tokio(
            window,
            cx,
            async move {
                let started = Instant::now();
                let key_opt = draft_key.as_deref().filter(|k| !k.trim().is_empty());
                let audio = tts_providers::synthesize_tts(&config, text, 0, key_opt).await?;
                let elapsed_ms = started.elapsed().as_millis();
                let used_source = audio.used_source;
                tokio::task::spawn_blocking(move || play_preview(audio.wav, Some(&cancel_worker)))
                    .await
                    .map_err(|error| error.to_string())??;
                Ok::<_, String>((elapsed_ms, used_source))
            },
            move |this, result, _, cx| {
                let state = &mut this.pages.speech;
                let still_active = state
                    .preview_cancel
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &cancel));
                if !still_active {
                    return;
                }
                state.preview_cancel = None;
                state.preview_provider = None;
                match result {
                    Ok((ms, source)) => {
                        state
                            .checks
                            .insert(provider_id, ProviderCheck::Passed(ms, source));
                    }
                    Err(error) => {
                        state
                            .checks
                            .insert(provider_id, ProviderCheck::Failed(error));
                    }
                }
                cx.notify();
            },
        );
    }

    fn provider_status_source(&self, provider_id: &'static str) -> Option<KeySource> {
        if let Some(probed) = self.pages.speech.probed.get(provider_id) {
            return *probed;
        }
        let config = tts_providers::provider_config(provider_id);
        tts_providers::cached_key_source(provider_id, &config.base_url)
    }

    fn render_speech_provider_editor(
        &self,
        spec: &'static TtsProviderSpec,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme;
        let state = &self.pages.speech;
        let saved_tail = ai_store::cached_key_tail(Kind::Tts, spec.id);
        let source = self.provider_status_source(spec.id);
        let key_placeholder: SharedString = match (&saved_tail, source) {
            (Some(Some(tail)), _) => tr::settings::ai::key_saved(tail).into(),
            (_, Some(KeySource::SharedRecognition)) => {
                tr::settings::speech::source_recognition().into()
            }
            (_, Some(KeySource::SharedLlm)) => tr::settings::speech::source_llm().into(),
            (_, Some(KeySource::KeylessLocal)) => tr::settings::ai::key_optional().into(),
            _ => tr::settings::ai::key_placeholder().into(),
        };
        state
            .key
            .update(cx, |input, _| input.set_placeholder(key_placeholder));
        state
            .base_url
            .update(cx, |input, _| input.set_placeholder(spec.base_url));
        state
            .model
            .update(cx, |input, _| input.set_placeholder(spec.default_model()));
        state
            .voice
            .update(cx, |input, _| input.set_placeholder(spec.default_voice()));
        for input in [&state.key, &state.base_url, &state.model, &state.voice] {
            input.update(cx, |input, cx| input.set_disabled(state.busy, cx));
        }

        let current_voice_id = state.voice.read(cx).text().trim().to_string();
        let voice_label = if state.custom_voice_open {
            tr::settings::speech::custom_voice().to_string()
        } else {
            spec.voice(&current_voice_id).map_or_else(
                || tr::settings::speech::custom_voice().to_string(),
                |voice| voice.name.to_string(),
            )
        };
        let show_address = state.advanced_open || spec.id == "custom";
        let current_model = state.model.read(cx).text().trim().to_string();
        let previewing = state.preview_provider.as_deref() == Some(spec.id);
        let has_saved_dedicated = ai_store::endpoint(Kind::Tts, spec.id).is_some()
            || ai_store::key_available_cached(Kind::Tts, spec.id) == Some(true);
        let draft_config = state.draft_config(spec.id, cx);
        let draft_key = state.key.read(cx).text().trim().to_string();
        let provider_id = spec.id;
        let check_feedback = state.checks.get(spec.id).and_then(|check| match check {
            ProviderCheck::Passed(ms, used_source) => Some((
                true,
                format!(
                    "{} · {} ms · {}",
                    tr::settings::speech::preview_done(),
                    ms,
                    source_label(*used_source)
                ),
            )),
            ProviderCheck::Failed(err) => Some((false, err.clone())),
            ProviderCheck::Previewing => None,
        });

        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .mx(px(14.))
            .mb(px(12.))
            .p(px(12.))
            .rounded(px(8.))
            .bg(theme.settings_fill())
            .child(
                self.ai_field(
                    tr::settings::ai::field_key(),
                    self.pages_input("tts-editor-key", &state.key)
                        .into_any_element(),
                ),
            )
            .child(
                self.ai_field(
                    tr::settings::speech::voice_label(),
                    self.select(
                        "tts-editor-voice-preset",
                        voice_label,
                        MenuKind::SpeechVoice,
                        cx,
                    )
                    .stretch_label()
                    .disabled(state.busy)
                    .into_any_element(),
                ),
            )
            .when(state.custom_voice_open || spec.id == "custom", |editor| {
                editor.child(
                    self.ai_field(
                        tr::settings::speech::voice(),
                        self.pages_input("tts-editor-voice", &state.voice)
                            .into_any_element(),
                    ),
                )
            })
            .child(
                self.ai_field(
                    tr::settings::ai::field_model(),
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(self.pages_input("tts-editor-model", &state.model))
                        .when(spec.models.len() > 1, |col| {
                            col.child(div().flex().flex_wrap().gap(px(6.)).children(
                                spec.models.iter().map(|&model_name| {
                                    let selected = current_model == model_name;
                                    ui::Button::plain(
                                        &theme,
                                        SharedString::from(format!(
                                            "tts-model-chip-{}-{model_name}",
                                            spec.id
                                        )),
                                        if selected {
                                            ui::ButtonVariant::Primary
                                        } else {
                                            ui::ButtonVariant::Gray
                                        },
                                        ui::ButtonSize::Sm,
                                    )
                                    .label(model_name)
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.pages.speech.model.update(cx, |input, cx| {
                                                input.set_text(model_name, cx)
                                            });
                                            cx.notify();
                                        },
                                    ))
                                }),
                            ))
                        })
                        .into_any_element(),
                ),
            )
            .when(show_address, |editor| {
                editor.child(
                    self.ai_field(
                        tr::settings::ai::field_address(),
                        self.pages_input("tts-editor-base-url", &state.base_url)
                            .into_any_element(),
                    ),
                )
            })
            .when(spec.id != "custom", |editor| {
                editor.child(
                    div()
                        .id("tts-editor-advanced")
                        .cursor_pointer()
                        .text_size(px(12.))
                        .text_color(theme.settings_muted())
                        .hover(move |style| style.text_color(theme.settings_text()))
                        .child(if state.advanced_open {
                            format!("▾ {}", tr::settings::speech::advanced())
                        } else {
                            format!("▸ {}", tr::settings::speech::advanced())
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pages.speech.advanced_open = !this.pages.speech.advanced_open;
                            cx.notify();
                        })),
                )
            })
            .when_some(check_feedback, |editor, (ok, text)| {
                editor.child(self.ai_feedback(ok, text.into()))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(self.button(
                        "tts-editor-save",
                        (ui::ButtonVariant::Primary, None),
                        tr::common::save(),
                        state.busy,
                        cx,
                        |this, window, cx| this.save_speech_editor(false, window, cx),
                    ))
                    .child(self.button(
                        "tts-editor-save-default",
                        (ui::ButtonVariant::Gray, None),
                        tr::settings::speech::save_and_default(),
                        state.busy,
                        cx,
                        |this, window, cx| this.save_speech_editor(true, window, cx),
                    ))
                    .child(self.button(
                        "tts-editor-preview",
                        (
                            ui::ButtonVariant::Gray,
                            Some(if previewing {
                                "icons/square.svg"
                            } else {
                                "icons/play.svg"
                            }),
                        ),
                        if previewing {
                            tr::settings::speech::stop_preview()
                        } else {
                            tr::settings::speech::preview()
                        },
                        state.busy,
                        cx,
                        move |this, window, cx| {
                            this.toggle_speech_preview(
                                provider_id,
                                draft_config.clone(),
                                Some(draft_key.clone()),
                                window,
                                cx,
                            );
                        },
                    ))
                    .child(self.button(
                        "tts-editor-cancel",
                        (ui::ButtonVariant::Gray, None),
                        tr::common::cancel(),
                        state.busy,
                        cx,
                        |this, _, cx| {
                            this.pages.speech.stop_preview();
                            this.pages.speech.editing_provider = None;
                            this.pages
                                .speech
                                .key
                                .update(cx, |input, cx| input.set_text("", cx));
                            cx.notify();
                        },
                    ))
                    .child(div().flex_1())
                    .when(has_saved_dedicated, |row| {
                        row.child(self.button(
                            "tts-editor-remove",
                            (ui::ButtonVariant::Gray, None),
                            tr::settings::ai::remove(),
                            state.busy,
                            cx,
                            move |this, window, cx| {
                                this.remove_speech_provider(provider_id, window, cx);
                            },
                        ))
                    })
                    .children(spec.key_url.map(|url| {
                        self.button(
                            "tts-editor-get-key",
                            (ui::ButtonVariant::Gray, Some("icons/arrow-up-right.svg")),
                            tr::settings::ai::get_key(),
                            false,
                            cx,
                            move |_, _, cx| cx.open_url(url),
                        )
                    })),
            )
            .into_any_element()
    }

    pub(crate) fn render_speech_settings(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let state = &self.pages.speech;
        let active_id = tts_providers::active_provider_id();
        let active_config = tts_providers::provider_config(active_id);
        let active_spec = active_config.spec();
        let active_source = self.provider_status_source(active_id);
        let active_voice_name =
            tts_providers::voice_display_name(active_id, &active_config.speaker);
        let active_previewing = state.preview_provider.as_deref() == Some(active_id);

        let default_status = match active_source {
            Some(source) => self.ai_status(
                Tone::Ready,
                format!(
                    "{} · {} · {} ({})",
                    active_spec.display_name,
                    active_config.model,
                    active_voice_name,
                    source_label(source)
                )
                .into(),
            ),
            None => self.ai_status(Tone::Idle, tr::settings::speech::disconnected().into()),
        };

        let active_preview_cfg = active_config.clone();
        let default_section = self.section(
            tr::settings::speech::default_title(),
            Some(tr::settings::speech::description()),
            None,
            vec![
                self.rows(vec![
                    self.setting_row(
                        tr::settings::ai::default_label(),
                        None,
                        self.select(
                            "tts-default-provider",
                            active_spec.display_name,
                            MenuKind::SpeechDefaultProvider,
                            cx,
                        )
                        .into_any_element(),
                    ),
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(10.))
                        .px(px(14.))
                        .py(px(11.))
                        .child(div().flex_1().min_w_0().child(default_status))
                        .child(self.button(
                            "tts-default-preview",
                            (
                                ui::ButtonVariant::Gray,
                                Some(if active_previewing {
                                    "icons/square.svg"
                                } else {
                                    "icons/play.svg"
                                }),
                            ),
                            if active_previewing {
                                tr::settings::speech::stop_preview()
                            } else {
                                tr::settings::speech::preview()
                            },
                            active_source.is_none(),
                            cx,
                            move |this, window, cx| {
                                this.toggle_speech_preview(
                                    active_id,
                                    active_preview_cfg.clone(),
                                    None,
                                    window,
                                    cx,
                                );
                            },
                        ))
                        .into_any_element(),
                ])
                .into_any_element(),
            ],
        );

        let provider_rows: Vec<gpui::AnyElement> = tts_providers::PROVIDERS
            .iter()
            .map(|spec| {
                let is_default = spec.id == active_id;
                let config = tts_providers::provider_config(spec.id);
                let voice_name = tts_providers::voice_display_name(spec.id, &config.speaker);
                let source = self.provider_status_source(spec.id);
                let open = state.editing_provider == Some(spec.id);
                let previewing = state.preview_provider.as_deref() == Some(spec.id);
                let check = state.checks.get(spec.id);

                let (tone, status_text): (Tone, SharedString) = match check {
                    Some(ProviderCheck::Previewing) => {
                        (Tone::Idle, tr::settings::speech::working().into())
                    }
                    Some(ProviderCheck::Passed(ms, _)) => {
                        (Tone::Ready, tr::settings::ai::ready_ms(*ms).into())
                    }
                    Some(ProviderCheck::Failed(_)) => {
                        (Tone::Error, tr::settings::ai::test_failed().into())
                    }
                    None => match source {
                        Some(src) => (Tone::Ready, source_label(src).into()),
                        None => (Tone::Idle, tr::settings::ai::not_set().into()),
                    },
                };

                let mut tags = Vec::new();
                if is_default {
                    tags.push(tr::settings::ai::default_tag());
                }
                if spec.id == "doubao" {
                    tags.push(tr::settings::ai::recommended());
                }

                let preview_cfg = config.clone();
                let provider_id = spec.id;
                let right = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(div().mr(px(4.)).child(self.ai_status(tone, status_text)))
                    .when(!open && source.is_some() && !is_default, |row| {
                        row.child(self.button(
                            SharedString::from(format!("tts-set-default-{}", spec.id)),
                            (ui::ButtonVariant::Gray, None),
                            tr::settings::speech::set_default(),
                            false,
                            cx,
                            move |this, _, cx| {
                                let _ = ai_store::set_tts_default(provider_id);
                                this.pages.speech.notice = Some(Ok(
                                    tr::settings::speech::default_updated(spec.display_name),
                                ));
                                cx.notify();
                            },
                        ))
                    })
                    .when(!open && source.is_some(), |row| {
                        row.child(self.button(
                            SharedString::from(format!("tts-preview-{}", spec.id)),
                            (
                                ui::ButtonVariant::Gray,
                                Some(if previewing {
                                    "icons/square.svg"
                                } else {
                                    "icons/play.svg"
                                }),
                            ),
                            if previewing {
                                tr::settings::speech::stop_preview()
                            } else {
                                tr::settings::speech::preview()
                            },
                            false,
                            cx,
                            move |this, window, cx| {
                                this.toggle_speech_preview(
                                    provider_id,
                                    preview_cfg.clone(),
                                    None,
                                    window,
                                    cx,
                                );
                            },
                        ))
                    })
                    .when(!open, |row| {
                        row.child(self.button(
                            SharedString::from(format!("tts-open-{}", spec.id)),
                            (ui::ButtonVariant::Gray, None),
                            if source.is_some() {
                                tr::settings::ai::edit()
                            } else {
                                tr::settings::ai::configure()
                            },
                            false,
                            cx,
                            move |this, window, cx| {
                                this.open_speech_editor(provider_id, window, cx);
                            },
                        ))
                    })
                    .into_any_element();

                let row = self.ai_row(
                    monogram(spec.display_name),
                    spec.display_name.into(),
                    tags,
                    format!("{} · {voice_name}", config.model).into(),
                    right,
                );
                let row_failure = match check {
                    Some(ProviderCheck::Failed(err)) if !open => Some(err.clone()),
                    _ => None,
                };
                div()
                    .flex()
                    .flex_col()
                    .child(row)
                    .when_some(row_failure, |col, err| {
                        col.child(
                            div()
                                .mx(px(14.))
                                .mb(px(12.))
                                .child(self.ai_feedback(false, err.into())),
                        )
                    })
                    .when(open, |col| {
                        col.child(self.render_speech_provider_editor(spec, cx))
                    })
                    .into_any_element()
            })
            .collect();

        let mut providers_children = vec![self.rows(provider_rows).into_any_element()];
        if let Some(notice) = &state.notice {
            let (ok, text) = match notice {
                Ok(msg) => (true, msg.clone()),
                Err(msg) => (false, msg.clone()),
            };
            providers_children.push(self.ai_feedback(ok, text.into()).into_any_element());
        }

        let providers_section = self.section(
            tr::settings::speech::providers_title(),
            Some(tr::settings::speech::providers_description()),
            None,
            providers_children,
        );

        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(default_section)
            .child(providers_section)
            .into_any_element()
    }
}
