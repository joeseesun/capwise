use std::{f32::consts::PI, io::Cursor, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use cap_utils::speech::{self, SynthesisOptions, VoiceGender, VoiceLanguage};
use rodio::Source as _;
use serde_json::json;

use crate::{
    ai_store::{self, Endpoint, Kind},
    store,
};

pub const VOICES_STORE_KEY: &str = "ttsVoices";
pub const SAMPLE_RATE: u32 = speech::SAMPLE_RATE;
const MAX_ERROR_BODY_BYTES: usize = 4_096;
const MAX_PCM_BYTES: usize = SAMPLE_RATE as usize * 2 * 600;
const WSOLA_WINDOW: usize = 720;
const WSOLA_HOP: usize = 360;
const WSOLA_SEARCH: isize = 192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TtsProtocol {
    DoubaoStream,
    MiMoChatAudio,
    OpenAiSpeech { prefix_model_on_preset_voice: bool },
    MiniMaxT2aV2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TtsVoice {
    pub id: &'static str,
    pub name: &'static str,
    pub gender: VoiceGender,
    pub language: VoiceLanguage,
}

pub struct TtsProviderSpec {
    pub id: &'static str,
    pub display_name: &'static str,
    pub protocol: TtsProtocol,
    pub base_url: &'static str,
    pub models: &'static [&'static str],
    pub key_url: Option<&'static str>,
    pub allow_local_keyless: bool,
    pub voices: &'static [TtsVoice],
}

impl TtsProviderSpec {
    pub fn default_model(&self) -> &'static str {
        self.models.first().copied().unwrap_or_default()
    }

    pub fn default_voice(&self) -> &'static str {
        self.voices.first().map_or("", |voice| voice.id)
    }

    pub fn voice(&self, id: &str) -> Option<&'static TtsVoice> {
        self.voices.iter().find(|voice| voice.id == id)
    }
}

const DOUBAO_VOICES: &[TtsVoice] = &[
    TtsVoice {
        id: speech::VOICE,
        name: "Vivi 2.0",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_male_shenyeboke_uranus_bigtts",
        name: "深夜播客 2.0",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_female_cancan_uranus_bigtts",
        name: "知性灿灿 2.0",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_male_liufei_uranus_bigtts",
        name: "刘飞 2.0",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_female_shuangkuaisisi_uranus_bigtts",
        name: "爽快思思 2.0",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_male_m191_uranus_bigtts",
        name: "云舟 2.0",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_female_xiaohe_uranus_bigtts",
        name: "小何 2.0",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_male_taocheng_uranus_bigtts",
        name: "小天 2.0",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "zh_male_youyoujunzi_uranus_bigtts",
        name: "悠悠君子 2.0",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "en_male_tim_uranus_bigtts",
        name: "Tim",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "en_female_dacey_uranus_bigtts",
        name: "Dacey",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
];

const MIMO_VOICES: &[TtsVoice] = &[
    TtsVoice {
        id: "mimo_default",
        name: "MiMo 默认",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "冰糖",
        name: "冰糖",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "茉莉",
        name: "茉莉",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "苏打",
        name: "苏打",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "白桦",
        name: "白桦",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "default_zh",
        name: "中文标准",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "Mia",
        name: "Mia",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "Chloe",
        name: "Chloe",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "Milo",
        name: "Milo",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "Dean",
        name: "Dean",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
];

const SILICONFLOW_VOICES: &[TtsVoice] = &[
    TtsVoice {
        id: "anna",
        name: "Anna",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "claire",
        name: "Claire",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "bella",
        name: "Bella",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "diana",
        name: "Diana",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "alex",
        name: "Alex",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "charles",
        name: "Charles",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "benjamin",
        name: "Benjamin",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "david",
        name: "David",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
];

const MINIMAX_VOICES: &[TtsVoice] = &[
    TtsVoice {
        id: "female-shaonv",
        name: "清甜女声",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "female-yujie",
        name: "知性女声",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "female-chengshu",
        name: "温婉女声",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "presenter_female",
        name: "新闻女主播",
        gender: VoiceGender::Female,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "male-qn-qingse",
        name: "清朗青年",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "male-qn-jingying",
        name: "精英男声",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "presenter_male",
        name: "沉稳男主播",
        gender: VoiceGender::Male,
        language: VoiceLanguage::Chinese,
    },
    TtsVoice {
        id: "English_expressive_narrator",
        name: "Expressive Narrator",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
];

const OPENAI_VOICES: &[TtsVoice] = &[
    TtsVoice {
        id: "coral",
        name: "Coral",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "nova",
        name: "Nova",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "sage",
        name: "Sage",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "shimmer",
        name: "Shimmer",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "alloy",
        name: "Alloy",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "ash",
        name: "Ash",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "onyx",
        name: "Onyx",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "echo",
        name: "Echo",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
];

const CUSTOM_VOICES: &[TtsVoice] = &[
    TtsVoice {
        id: "alloy",
        name: "Alloy",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "nova",
        name: "Nova",
        gender: VoiceGender::Female,
        language: VoiceLanguage::English,
    },
    TtsVoice {
        id: "echo",
        name: "Echo",
        gender: VoiceGender::Male,
        language: VoiceLanguage::English,
    },
];

pub static PROVIDERS: &[TtsProviderSpec] = &[
    TtsProviderSpec {
        id: "doubao",
        display_name: "豆包语音",
        protocol: TtsProtocol::DoubaoStream,
        base_url: speech::RECOGNITION_ENDPOINT,
        models: &[speech::MODEL, "seed-icl-2.0"],
        key_url: Some(speech::API_KEY_URL),
        allow_local_keyless: false,
        voices: DOUBAO_VOICES,
    },
    TtsProviderSpec {
        id: "mimo",
        display_name: "小米 MiMo",
        protocol: TtsProtocol::MiMoChatAudio,
        base_url: "https://api.xiaomimimo.com/v1",
        models: &["mimo-v2.5-tts", "mimo-v2-tts"],
        key_url: Some("https://platform.xiaomimimo.com/"),
        allow_local_keyless: false,
        voices: MIMO_VOICES,
    },
    TtsProviderSpec {
        id: "siliconflow",
        display_name: "硅基流动",
        protocol: TtsProtocol::OpenAiSpeech {
            prefix_model_on_preset_voice: true,
        },
        base_url: "https://api.siliconflow.cn/v1",
        models: &["FunAudioLLM/CosyVoice2-0.5B"],
        key_url: Some("https://cloud.siliconflow.cn/account/ak"),
        allow_local_keyless: false,
        voices: SILICONFLOW_VOICES,
    },
    TtsProviderSpec {
        id: "minimax-cn",
        display_name: "MiniMax",
        protocol: TtsProtocol::MiniMaxT2aV2,
        base_url: "https://api.minimaxi.com/v1",
        models: &["speech-2.8-hd", "speech-02-hd", "speech-02-turbo"],
        key_url: Some("https://platform.minimaxi.com/user-center/basic-information/interface-key"),
        allow_local_keyless: false,
        voices: MINIMAX_VOICES,
    },
    TtsProviderSpec {
        id: "openai",
        display_name: "OpenAI",
        protocol: TtsProtocol::OpenAiSpeech {
            prefix_model_on_preset_voice: false,
        },
        base_url: "https://api.openai.com/v1",
        models: &["gpt-4o-mini-tts", "tts-1", "tts-1-hd"],
        key_url: Some("https://platform.openai.com/api-keys"),
        allow_local_keyless: false,
        voices: OPENAI_VOICES,
    },
    TtsProviderSpec {
        id: "custom",
        display_name: "自定义兼容服务",
        protocol: TtsProtocol::OpenAiSpeech {
            prefix_model_on_preset_voice: false,
        },
        base_url: "http://127.0.0.1:8880/v1",
        models: &["tts-1"],
        key_url: None,
        allow_local_keyless: true,
        voices: CUSTOM_VOICES,
    },
];

pub fn provider(id: &str) -> Option<&'static TtsProviderSpec> {
    PROVIDERS.iter().find(|spec| spec.id == id)
}

pub fn active_provider_id() -> &'static str {
    ai_store::tts_default()
        .as_deref()
        .and_then(provider)
        .map_or("doubao", |spec| spec.id)
}

pub fn provider_label(id: &str) -> &'static str {
    provider(id).map_or("豆包语音", |spec| spec.display_name)
}

pub fn voice_display_name(provider_id: &str, speaker: &str) -> String {
    provider(provider_id)
        .and_then(|spec| spec.voice(speaker))
        .map_or_else(|| speaker.to_string(), |voice| voice.name.to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySource {
    Dedicated,
    Env,
    SharedRecognition,
    SharedLlm,
    KeylessLocal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TtsConfig {
    pub provider_id: String,
    pub base_url: String,
    pub model: String,
    pub speaker: String,
}

impl TtsConfig {
    pub fn spec(&self) -> &'static TtsProviderSpec {
        provider(&self.provider_id).unwrap_or(&PROVIDERS[0])
    }
}

pub struct TtsAudio {
    pub pcm: Vec<u8>,
    pub wav: Vec<u8>,
    pub used_source: KeySource,
}

pub fn load_saved_voice(provider_id: &str) -> Option<String> {
    store::with_store_section(speech::SETTINGS_SECTION, |section| {
        section?
            .get(VOICES_STORE_KEY)?
            .get(provider_id)?
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string)
    })
}

pub fn save_voice(provider_id: &str, speaker: &str) -> bool {
    let speaker = speaker.trim();
    if speaker.is_empty() {
        return false;
    }
    store::update_store_section(speech::SETTINGS_SECTION, |section| {
        let map = section
            .entry(VOICES_STORE_KEY.to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !map.is_object() {
            *map = serde_json::Value::Object(serde_json::Map::new());
        }
        if let Some(obj) = map.as_object_mut() {
            obj.insert(
                provider_id.to_string(),
                serde_json::Value::String(speaker.to_string()),
            );
        }
        true
    })
}

fn load_doubao_legacy_settings() -> Option<speech::Settings> {
    store::store_section(speech::SETTINGS_SECTION)
        .remove(speech::SETTINGS_KEY)
        .and_then(|value| serde_json::from_value(value).ok())
        .filter(|settings: &speech::Settings| settings.validate().is_ok())
}

pub fn provider_config(provider_id: &str) -> TtsConfig {
    let spec = provider(provider_id).unwrap_or(&PROVIDERS[0]);
    let endpoint = ai_store::endpoint(Kind::Tts, spec.id);
    let legacy_doubao = if spec.id == "doubao" {
        load_doubao_legacy_settings()
    } else {
        None
    };
    let base_url = endpoint
        .as_ref()
        .map(|ep| ep.base_url.trim())
        .filter(|url| !url.is_empty())
        .unwrap_or(spec.base_url)
        .to_string();
    let model = endpoint
        .as_ref()
        .map(|ep| ep.model.trim())
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| legacy_doubao.as_ref().map(|s| s.resource_id.clone()))
        .unwrap_or_else(|| spec.default_model().to_string());
    let speaker = load_saved_voice(spec.id)
        .or_else(|| legacy_doubao.as_ref().map(|s| s.speaker.clone()))
        .unwrap_or_else(|| spec.default_voice().to_string());
    TtsConfig {
        provider_id: spec.id.to_string(),
        base_url,
        model,
        speaker,
    }
}

pub fn save_provider_config(config: &TtsConfig, new_key: Option<&str>) -> Result<(), String> {
    let spec = config.spec();
    let base_url = config.base_url.trim();
    if !ai_store::address_allowed(base_url) {
        return Err("Enter a valid HTTPS URL (or localhost HTTP URL).".into());
    }
    let model = config.model.trim();
    if model.is_empty() {
        return Err("Model ID cannot be empty.".into());
    }
    let speaker = config.speaker.trim();
    if speaker.is_empty() {
        return Err("Voice ID cannot be empty.".into());
    }
    if spec.id == "doubao" {
        let doubao = speech::Settings {
            resource_id: model.to_string(),
            speaker: speaker.to_string(),
        };
        doubao.validate().map_err(str::to_string)?;
    }
    if let Some(key) = new_key.map(str::trim).filter(|key| !key.is_empty()) {
        ai_store::set_key(Kind::Tts, spec.id, key)?;
    }
    let saved_ep = ai_store::set_endpoint(
        Kind::Tts,
        spec.id,
        &Endpoint {
            base_url: base_url.to_string(),
            model: model.to_string(),
        },
    );
    let saved_voice = save_voice(spec.id, speaker);
    if spec.id == "doubao"
        && let Ok(value) = serde_json::to_value(speech::Settings {
            resource_id: model.to_string(),
            speaker: speaker.to_string(),
        })
    {
        let _ = store::set_store_setting(speech::SETTINGS_SECTION, speech::SETTINGS_KEY, value);
    }
    if saved_ep && saved_voice {
        Ok(())
    } else {
        Err("Could not save speech settings.".into())
    }
}

pub fn is_localhost_url(base_url: &str) -> bool {
    reqwest::Url::parse(base_url.trim()).is_ok_and(|url| {
        matches!(
            url.host_str(),
            Some("localhost" | "127.0.0.1" | "[::1]" | "::1")
        )
    })
}

pub fn key_candidates(provider_id: &str, base_url: &str) -> Vec<(KeySource, String)> {
    let spec = provider(provider_id).unwrap_or(&PROVIDERS[0]);
    let mut result: Vec<(KeySource, String)> = Vec::new();
    let mut push = |source: KeySource, candidate: Option<String>| {
        if let Some(key) = candidate
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            && !result.iter().any(|(_, existing)| existing == &key)
        {
            result.push((source, key));
        }
    };
    push(KeySource::Dedicated, ai_store::key(Kind::Tts, spec.id));
    match spec.id {
        "doubao" => {
            push(
                KeySource::Env,
                std::env::var("CAPWISE_DOUBAO_TTS_API_KEY").ok(),
            );
            if speech::can_reuse_recognition_key(&store::store_section(speech::SETTINGS_SECTION)) {
                push(
                    KeySource::SharedRecognition,
                    ai_store::key(Kind::Asr, "doubao"),
                );
            }
        }
        "mimo" => {
            push(
                KeySource::SharedRecognition,
                ai_store::key(Kind::Asr, "mimo"),
            );
            push(KeySource::SharedLlm, ai_store::key(Kind::Llm, "mimo"));
        }
        "siliconflow" => {
            push(
                KeySource::SharedRecognition,
                ai_store::key(Kind::Asr, "siliconflow"),
            );
            push(
                KeySource::SharedLlm,
                ai_store::key(Kind::Llm, "siliconflow"),
            );
        }
        "minimax-cn" => {
            push(KeySource::SharedLlm, ai_store::key(Kind::Llm, "minimax-cn"));
        }
        "openai" => {
            push(
                KeySource::SharedRecognition,
                ai_store::key(Kind::Asr, "openai"),
            );
            push(KeySource::SharedLlm, ai_store::key(Kind::Llm, "openai"));
        }
        _ => {}
    }
    if result.is_empty() && spec.allow_local_keyless && is_localhost_url(base_url) {
        result.push((KeySource::KeylessLocal, String::new()));
    }
    result
}

pub fn cached_key_source(provider_id: &str, base_url: &str) -> Option<KeySource> {
    let spec = provider(provider_id).unwrap_or(&PROVIDERS[0]);
    if ai_store::key_available_cached(Kind::Tts, spec.id) == Some(true) {
        return Some(KeySource::Dedicated);
    }
    match spec.id {
        "doubao" => {
            if std::env::var("CAPWISE_DOUBAO_TTS_API_KEY")
                .ok()
                .is_some_and(|v| !v.trim().is_empty())
            {
                return Some(KeySource::Env);
            }
            if ai_store::key_available_cached(Kind::Asr, "doubao") == Some(true)
                && speech::can_reuse_recognition_key(&store::store_section(
                    speech::SETTINGS_SECTION,
                ))
            {
                return Some(KeySource::SharedRecognition);
            }
        }
        "mimo" | "siliconflow" | "openai" => {
            if ai_store::key_available_cached(Kind::Asr, spec.id) == Some(true) {
                return Some(KeySource::SharedRecognition);
            }
            if ai_store::key_available_cached(Kind::Llm, spec.id) == Some(true) {
                return Some(KeySource::SharedLlm);
            }
        }
        "minimax-cn" if ai_store::key_available_cached(Kind::Llm, "minimax-cn") == Some(true) => {
            return Some(KeySource::SharedLlm);
        }
        _ => {}
    }
    if spec.allow_local_keyless && is_localhost_url(base_url) {
        return Some(KeySource::KeylessLocal);
    }
    None
}

pub fn is_provider_ready(provider_id: &str) -> bool {
    let config = provider_config(provider_id);
    if !ai_store::address_allowed(&config.base_url) {
        return false;
    }
    if let Some(source) = cached_key_source(provider_id, &config.base_url) {
        return matches!(
            source,
            KeySource::Dedicated
                | KeySource::Env
                | KeySource::SharedRecognition
                | KeySource::SharedLlm
                | KeySource::KeylessLocal
        );
    }
    false
}

pub fn probe_provider_ready(provider_id: &str) -> Option<KeySource> {
    let config = provider_config(provider_id);
    if !ai_store::address_allowed(&config.base_url) {
        return None;
    }
    key_candidates(provider_id, &config.base_url)
        .into_iter()
        .next()
        .map(|(source, _)| source)
}

pub fn speech_rate_to_speed(speech_rate: i32) -> f64 {
    (1.0 + f64::from(speech_rate) / 100.0).clamp(0.75, 1.50)
}

pub fn pcm_bytes_to_f32(pcm: &[u8]) -> Vec<f32> {
    pcm.as_chunks::<2>()
        .0
        .iter()
        .map(|&bytes| i16::from_le_bytes(bytes) as f32 / 32_768.0)
        .collect()
}

pub fn f32_to_pcm_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let quantized = (clamped * 32_767.0).round() as i16;
        bytes.extend_from_slice(&quantized.to_le_bytes());
    }
    bytes
}

pub fn wsola_stretch_mono_24k(samples: &[f32], speed: f64) -> Vec<f32> {
    if !speed.is_finite() || (speed - 1.0).abs() <= 0.01 || samples.len() < WSOLA_WINDOW * 2 {
        return samples.to_vec();
    }
    let speed = speed.clamp(0.75, 1.50);
    let target_len = ((samples.len() as f64) / speed).round() as usize;
    if target_len < WSOLA_WINDOW {
        return samples[..target_len.min(samples.len())].to_vec();
    }

    let hann: Vec<f32> = (0..WSOLA_WINDOW)
        .map(|i| 0.5 * (1.0 - (2.0 * PI * i as f32 / WSOLA_WINDOW as f32).cos()))
        .collect();
    let max_in_pos = samples.len() - WSOLA_WINDOW;

    let mut output = vec![0.0_f32; target_len];
    let mut weight_sum = vec![0.0_f32; target_len];

    for i in 0..WSOLA_WINDOW.min(target_len) {
        let w = if i < WSOLA_HOP { 1.0 } else { hann[i] };
        output[i] += samples[i] * w;
        weight_sum[i] += w;
    }

    let mut prev_in_pos = 0usize;
    let mut out_pos = WSOLA_HOP;

    while out_pos < target_len {
        let nominal = ((out_pos as f64) * speed).round() as isize;
        let ref_pos = (prev_in_pos + WSOLA_HOP).min(max_in_pos);
        let ref_end = (ref_pos + WSOLA_HOP).min(samples.len());
        let ref_slice = &samples[ref_pos..ref_end];
        let corr_len = ref_slice.len();

        let search_lo = (nominal - WSOLA_SEARCH).max(0) as usize;
        let search_hi = ((nominal + WSOLA_SEARCH).max(0) as usize).min(max_in_pos);

        let mut best_pos = nominal.clamp(0, max_in_pos as isize) as usize;
        let mut best_score = f32::NEG_INFINITY;

        if corr_len > 0 {
            let mut ref_energy = 0.0_f32;
            for &sample in ref_slice {
                ref_energy += sample * sample;
            }
            for candidate in (search_lo..=search_hi).step_by(2) {
                let mut dot = 0.0_f32;
                let mut cand_energy = 0.0_f32;
                for i in 0..corr_len {
                    let r = ref_slice[i];
                    let c = samples[candidate + i];
                    dot += r * c;
                    cand_energy += c * c;
                }
                let denom = (ref_energy * cand_energy).sqrt();
                let score = if denom > 1e-6 { dot / denom } else { 0.0 };
                if score > best_score {
                    best_score = score;
                    best_pos = candidate;
                }
            }
        }

        let copy_len = WSOLA_WINDOW.min(target_len - out_pos);
        for i in 0..copy_len {
            let w = hann[i];
            output[out_pos + i] += samples[best_pos + i] * w;
            weight_sum[out_pos + i] += w;
        }
        prev_in_pos = best_pos;
        out_pos += WSOLA_HOP;
    }

    for (sample, &w) in output.iter_mut().zip(&weight_sum) {
        if w > 1e-4 {
            *sample /= w;
        }
    }
    output
}

fn resample_linear(mono: &[f32], src_rate: u32, dst_rate: u32) -> Vec<f32> {
    if mono.is_empty() || src_rate == 0 || src_rate == dst_rate {
        return mono.to_vec();
    }
    let ratio = f64::from(src_rate) / f64::from(dst_rate);
    let out_len = ((mono.len() as f64) / ratio).round().max(1.0) as usize;
    let mut out = Vec::with_capacity(out_len);
    let last = mono.len() - 1;
    for i in 0..out_len {
        let src_pos = (i as f64) * ratio;
        let idx = src_pos.floor() as usize;
        if idx >= last {
            out.push(mono[last]);
        } else {
            let frac = (src_pos - idx as f64) as f32;
            out.push(mono[idx] + (mono[idx + 1] - mono[idx]) * frac);
        }
    }
    out
}

pub fn decode_encoded_audio_to_24k_mono_pcm(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.is_empty() {
        return Err("Provider returned empty audio data.".into());
    }
    let decoder = rodio::Decoder::new(Cursor::new(bytes.to_vec()))
        .map_err(|error| format!("Could not decode synthesized audio: {error}"))?;
    let channels = usize::from(decoder.channels().max(1));
    let src_rate = decoder.sample_rate().max(1);
    let mut mono = Vec::new();
    let max_input_samples = (MAX_PCM_BYTES / 2)
        .saturating_mul(channels)
        .saturating_mul(4);
    let mut acc = 0.0_f32;
    let mut ch = 0usize;
    let mut count = 0usize;
    for sample in decoder.convert_samples::<f32>() {
        count += 1;
        if count > max_input_samples {
            return Err("Synthesized audio response is too large.".into());
        }
        acc += sample;
        ch += 1;
        if ch == channels {
            mono.push(acc / channels as f32);
            acc = 0.0;
            ch = 0;
        }
    }
    if mono.is_empty() {
        return Err("Provider returned no usable audio samples.".into());
    }
    let resampled = resample_linear(&mono, src_rate, SAMPLE_RATE);
    let pcm = f32_to_pcm_bytes(&resampled);
    if pcm.is_empty() || pcm.len() > MAX_PCM_BYTES {
        return Err("Synthesized audio duration is outside supported limits.".into());
    }
    Ok(pcm)
}

fn format_provider_error(provider_name: &str, status: reqwest::StatusCode, body: &[u8]) -> String {
    let limit = body.len().min(MAX_ERROR_BODY_BYTES);
    let text = String::from_utf8_lossy(&body[..limit]);
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(text.trim()) {
        let code = value
            .get("header")
            .and_then(|h| h.get("code"))
            .or_else(|| value.get("base_resp").and_then(|b| b.get("status_code")))
            .or_else(|| value.get("error").and_then(|e| e.get("code")))
            .or_else(|| value.get("code"))
            .and_then(|v| {
                v.as_i64()
                    .map(|n| n.to_string())
                    .or_else(|| v.as_str().map(str::to_string))
            });
        let message = value
            .get("header")
            .and_then(|h| h.get("message"))
            .or_else(|| value.get("base_resp").and_then(|b| b.get("status_msg")))
            .or_else(|| value.get("error").and_then(|e| e.get("message")))
            .or_else(|| value.get("error"))
            .or_else(|| value.get("message"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match (code, message) {
            (Some(code), Some(message)) => {
                return format!("{provider_name} returned HTTP {status} (code {code}): {message}");
            }
            (Some(code), None) => {
                return format!("{provider_name} returned HTTP {status} (code {code}).");
            }
            (None, Some(message)) => {
                return format!("{provider_name} returned HTTP {status}: {message}");
            }
            (None, None) => {}
        }
    }
    let snippet: String = text.trim().chars().take(240).collect();
    if snippet.is_empty() {
        format!("{provider_name} returned HTTP {status}.")
    } else {
        format!("{provider_name} returned HTTP {status}: {snippet}")
    }
}

async fn read_bounded_body(response: &mut reqwest::Response) -> Vec<u8> {
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = response.chunk().await {
        let remaining = MAX_ERROR_BODY_BYTES.saturating_sub(body.len());
        if remaining == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
    }
    body
}

fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|_| "Could not initialize speech HTTP client.".into())
}

fn normalize_base_url(base_url: &str, strip_suffixes: &[&str]) -> String {
    let mut trimmed = base_url.trim().trim_end_matches('/');
    for suffix in strip_suffixes {
        if let Some(stripped) = trimmed.strip_suffix(suffix) {
            trimmed = stripped.trim_end_matches('/');
        }
    }
    trimmed.to_string()
}

fn decode_hex_bytes(hex: &str) -> Result<Vec<u8>, String> {
    let trimmed = hex.trim();
    if trimmed.is_empty() || !trimmed.len().is_multiple_of(2) {
        return Err("MiniMax returned invalid hex audio data.".into());
    }
    let mut out = Vec::with_capacity(trimmed.len() / 2);
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let pair = std::str::from_utf8(&bytes[i..i + 2])
            .map_err(|_| "MiniMax returned invalid hex audio data.")?;
        let byte =
            u8::from_str_radix(pair, 16).map_err(|_| "MiniMax returned invalid hex audio data.")?;
        out.push(byte);
        i += 2;
    }
    Ok(out)
}

async fn synthesize_once_with_key(
    config: &TtsConfig,
    key: &str,
    text: &str,
    speech_rate: i32,
) -> Result<(Vec<u8>, Vec<u8>, f64), String> {
    let spec = config.spec();
    if !ai_store::address_allowed(&config.base_url) {
        return Err("Invalid speech service URL. Use HTTPS or a local HTTP address.".into());
    }
    speech::validate_text(text).map_err(str::to_string)?;
    let trimmed_text = text.trim();

    match spec.protocol {
        TtsProtocol::DoubaoStream => {
            let settings = speech::Settings {
                resource_id: config.model.clone(),
                speaker: config.speaker.clone(),
            };
            let audio = speech::synthesize_with_endpoint(
                &config.base_url,
                &settings,
                key,
                trimmed_text,
                SynthesisOptions {
                    captions: false,
                    speech_rate,
                },
            )
            .await?;
            Ok((audio.pcm, audio.wav, audio.seconds))
        }
        TtsProtocol::MiMoChatAudio => {
            let base = normalize_base_url(&config.base_url, &["/chat/completions"]);
            let url = format!("{base}/chat/completions");
            let client = build_http_client()?;
            let mut request = client.post(url).json(&json!({
                "model": config.model,
                "messages": [{ "role": "assistant", "content": trimmed_text }],
                "audio": { "format": "wav", "voice": config.speaker },
                "stream": false
            }));
            if !key.is_empty() {
                request = request.bearer_auth(key);
            }
            let mut response = request
                .send()
                .await
                .map_err(|_| format!("Could not reach {}.", spec.display_name))?;
            if !response.status().is_success() {
                let status = response.status();
                let body = read_bounded_body(&mut response).await;
                return Err(format_provider_error(spec.display_name, status, &body));
            }
            let json: serde_json::Value = response
                .json()
                .await
                .map_err(|_| format!("{} returned an invalid JSON response.", spec.display_name))?;
            let audio_b64 = json
                .get("choices")
                .and_then(serde_json::Value::as_array)
                .and_then(|choices| choices.first())
                .and_then(|choice| choice.get("message"))
                .and_then(|message| message.get("audio"))
                .and_then(|audio| audio.get("data"))
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("{} returned no audio payload.", spec.display_name))?;
            let raw_audio = STANDARD
                .decode(audio_b64.trim())
                .map_err(|_| format!("{} returned invalid Base64 audio.", spec.display_name))?;
            let mut pcm = decode_encoded_audio_to_24k_mono_pcm(&raw_audio)?;
            let speed = speech_rate_to_speed(speech_rate);
            if (speed - 1.0).abs() > 0.01 {
                let stretched = wsola_stretch_mono_24k(&pcm_bytes_to_f32(&pcm), speed);
                pcm = f32_to_pcm_bytes(&stretched);
            }
            let (wav, seconds) = speech::pcm_bytes_to_wav(&pcm)?;
            Ok((pcm, wav, seconds))
        }
        TtsProtocol::OpenAiSpeech {
            prefix_model_on_preset_voice,
        } => {
            let base = normalize_base_url(&config.base_url, &["/audio/speech"]);
            let url = format!("{base}/audio/speech");
            let voice = if prefix_model_on_preset_voice && !config.speaker.contains(':') {
                format!("{}:{}", config.model, config.speaker)
            } else {
                config.speaker.clone()
            };
            let speed = speech_rate_to_speed(speech_rate);
            let client = build_http_client()?;
            let mut request = client.post(url).json(&json!({
                "model": config.model,
                "input": trimmed_text,
                "voice": voice,
                "response_format": "wav",
                "speed": speed
            }));
            if !key.is_empty() {
                request = request.bearer_auth(key);
            }
            let mut response = request
                .send()
                .await
                .map_err(|_| format!("Could not reach {}.", spec.display_name))?;
            if !response.status().is_success() {
                let status = response.status();
                let body = read_bounded_body(&mut response).await;
                return Err(format_provider_error(spec.display_name, status, &body));
            }
            let raw_audio = response
                .bytes()
                .await
                .map_err(|_| format!("{} audio stream was interrupted.", spec.display_name))?;
            let pcm = decode_encoded_audio_to_24k_mono_pcm(&raw_audio)?;
            let (wav, seconds) = speech::pcm_bytes_to_wav(&pcm)?;
            Ok((pcm, wav, seconds))
        }
        TtsProtocol::MiniMaxT2aV2 => {
            let base = normalize_base_url(&config.base_url, &["/t2a_v2"]);
            let url = format!("{base}/t2a_v2");
            let speed = speech_rate_to_speed(speech_rate);
            let client = build_http_client()?;
            let mut request = client.post(url).json(&json!({
                "model": config.model,
                "text": trimmed_text,
                "stream": false,
                "voice_setting": {
                    "voice_id": config.speaker,
                    "speed": speed,
                    "vol": 1.0,
                    "pitch": 0
                },
                "audio_setting": {
                    "sample_rate": SAMPLE_RATE,
                    "format": "wav",
                    "channel": 1
                }
            }));
            if !key.is_empty() {
                request = request.bearer_auth(key);
            }
            let mut response = request
                .send()
                .await
                .map_err(|_| format!("Could not reach {}.", spec.display_name))?;
            if !response.status().is_success() {
                let status = response.status();
                let body = read_bounded_body(&mut response).await;
                return Err(format_provider_error(spec.display_name, status, &body));
            }
            let json: serde_json::Value = response
                .json()
                .await
                .map_err(|_| format!("{} returned an invalid JSON response.", spec.display_name))?;
            if let Some(status_code) = json
                .get("base_resp")
                .and_then(|b| b.get("status_code"))
                .and_then(serde_json::Value::as_i64)
                && status_code != 0
            {
                let msg = json
                    .get("base_resp")
                    .and_then(|b| b.get("status_msg"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("request failed");
                return Err(format!(
                    "{} rejected synthesis (code {status_code}): {msg}",
                    spec.display_name
                ));
            }
            let encoded = json
                .get("data")
                .and_then(|d| d.get("audio"))
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| format!("{} returned no audio payload.", spec.display_name))?;
            let raw_audio = decode_hex_bytes(encoded)
                .or_else(|_| STANDARD.decode(encoded.trim()).map_err(|e| e.to_string()))
                .map_err(|_| format!("{} returned invalid audio payload.", spec.display_name))?;
            let pcm = decode_encoded_audio_to_24k_mono_pcm(&raw_audio)?;
            let (wav, seconds) = speech::pcm_bytes_to_wav(&pcm)?;
            Ok((pcm, wav, seconds))
        }
    }
}

pub async fn synthesize_tts_with_candidates(
    config: &TtsConfig,
    candidates: &[(KeySource, String)],
    text: &str,
    speech_rate: i32,
) -> Result<(TtsAudio, String), String> {
    if candidates.is_empty() {
        return Err(format!("请先配置{} API Key。", config.spec().display_name));
    }
    let mut last_error = String::new();
    for (index, (source, key)) in candidates.iter().enumerate() {
        match synthesize_once_with_key(config, key, text, speech_rate).await {
            Ok((pcm, wav, _)) => {
                return Ok((
                    TtsAudio {
                        pcm,
                        wav,
                        used_source: *source,
                    },
                    key.clone(),
                ));
            }
            Err(error) => {
                let has_next = index + 1 < candidates.len();
                if has_next && speech::is_auth_or_permission_error(&error) {
                    last_error = error;
                    continue;
                }
                return Err(error);
            }
        }
    }
    Err(last_error)
}

pub async fn synthesize_tts(
    config: &TtsConfig,
    text: &str,
    speech_rate: i32,
    key_override: Option<&str>,
) -> Result<TtsAudio, String> {
    if let Some(key) = key_override.map(str::trim).filter(|k| !k.is_empty()) {
        let (pcm, wav, _) = synthesize_once_with_key(config, key, text, speech_rate).await?;
        return Ok(TtsAudio {
            pcm,
            wav,
            used_source: KeySource::Dedicated,
        });
    }
    let provider_id = config.provider_id.clone();
    let base_url = config.base_url.clone();
    let candidates = tokio::task::spawn_blocking(move || key_candidates(&provider_id, &base_url))
        .await
        .map_err(|error| error.to_string())?;
    let (audio, _) = synthesize_tts_with_candidates(config, &candidates, text, speech_rate).await?;
    Ok(audio)
}

pub async fn synthesize_with_known_key(
    config: &TtsConfig,
    key: &str,
    text: &str,
    speech_rate: i32,
) -> Result<TtsAudio, String> {
    let (pcm, wav, _) = synthesize_once_with_key(config, key, text, speech_rate).await?;
    Ok(TtsAudio {
        pcm,
        wav,
        used_source: KeySource::Dedicated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    fn make_wav(sample_rate: u32, channels: u16, seconds: f64, freq_hz: f64) -> Vec<u8> {
        let frames = (seconds * f64::from(sample_rate)).round() as usize;
        let mut pcm = Vec::with_capacity(frames * usize::from(channels) * 2);
        for i in 0..frames {
            let t = i as f64 / f64::from(sample_rate);
            let sample =
                ((2.0 * std::f64::consts::PI * freq_hz * t).sin() * 0.35 * 32_767.0).round() as i16;
            for _ in 0..channels {
                pcm.extend_from_slice(&sample.to_le_bytes());
            }
        }
        let data_len = pcm.len() as u32;
        let mut wav = Vec::with_capacity(pcm.len() + 44);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(data_len + 36).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        let byte_rate = sample_rate * u32::from(channels) * 2;
        wav.extend_from_slice(&byte_rate.to_le_bytes());
        let block_align = channels * 2;
        wav.extend_from_slice(&block_align.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        wav.extend_from_slice(&pcm);
        wav
    }

    async fn read_http_request(
        stream: &mut tokio::net::TcpStream,
    ) -> (String, std::collections::HashMap<String, String>, Vec<u8>) {
        let mut reader = BufReader::new(stream);
        let mut request_line = String::new();
        reader.read_line(&mut request_line).await.unwrap();
        let mut headers = std::collections::HashMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
            }
        }
        let content_len = headers
            .get("content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = vec![0u8; content_len];
        reader.read_exact(&mut body).await.unwrap();
        (request_line, headers, body)
    }

    #[tokio::test]
    async fn doubao_403_automatically_falls_back_to_secondary_key() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/api/v3", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream1, _) = listener.accept().await.unwrap();
            let (_, headers1, _) = read_http_request(&mut stream1).await;
            assert_eq!(headers1["x-api-key"], "bad-key");
            let err_body = r#"{"header":{"code":45000030,"message":"[resource_id=volc.seedtts.default] requested resource not granted"}}"#;
            let resp1 = format!(
                "HTTP/1.1 403 Forbidden\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{err_body}",
                err_body.len()
            );
            stream1.write_all(resp1.as_bytes()).await.unwrap();

            let (mut stream2, _) = listener.accept().await.unwrap();
            let (_, headers2, _) = read_http_request(&mut stream2).await;
            assert_eq!(headers2["x-api-key"], "good-key");
            let ok_body = concat!(
                "{\"code\":0,\"data\":\"AQACAA==\"}\n",
                "{\"code\":20000000,\"data\":null}"
            );
            let resp2 = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok_body}",
                ok_body.len()
            );
            stream2.write_all(resp2.as_bytes()).await.unwrap();
        });

        let config = TtsConfig {
            provider_id: "doubao".into(),
            base_url,
            model: speech::MODEL.into(),
            speaker: speech::VOICE.into(),
        };
        let candidates = vec![
            (KeySource::Dedicated, "bad-key".into()),
            (KeySource::SharedRecognition, "good-key".into()),
        ];
        let (audio, used_key) = synthesize_tts_with_candidates(&config, &candidates, "你好", 0)
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(audio.used_source, KeySource::SharedRecognition);
        assert_eq!(used_key, "good-key");
        assert_eq!(&audio.wav[..4], b"RIFF");
    }

    #[tokio::test]
    async fn mimo_chat_audio_decodes_stereo_44k_wav_to_mono_24k() {
        let wav_44k = make_wav(44_100, 2, 0.25, 440.0);
        let b64 = STANDARD.encode(&wav_44k);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!(
            "http://{}/v1/chat/completions",
            listener.local_addr().unwrap()
        );
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (req_line, headers, body) = read_http_request(&mut stream).await;
            assert!(req_line.starts_with("POST /v1/chat/completions "));
            assert_eq!(headers["authorization"], "Bearer mimo-key");
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(json["model"], "mimo-v2.5-tts");
            assert_eq!(json["messages"][0]["role"], "assistant");
            assert_eq!(json["messages"][0]["content"], "你好小米");
            assert_eq!(json["audio"]["voice"], "冰糖");
            let payload = serde_json::json!({
                "choices": [{
                    "message": { "audio": { "data": b64 } }
                }]
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            stream.write_all(resp.as_bytes()).await.unwrap();
        });

        let config = TtsConfig {
            provider_id: "mimo".into(),
            base_url,
            model: "mimo-v2.5-tts".into(),
            speaker: "冰糖".into(),
        };
        let audio = synthesize_tts(&config, "你好小米", 0, Some("mimo-key"))
            .await
            .unwrap();
        server.await.unwrap();
        let seconds = audio.pcm.len() as f64 / f64::from(SAMPLE_RATE * 2);
        assert!((seconds - 0.25).abs() < 0.02);
        assert_eq!(&audio.wav[..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(audio.wav[24..28].try_into().unwrap()),
            24_000
        );
        assert_eq!(u16::from_le_bytes(audio.wav[22..24].try_into().unwrap()), 1);
    }

    #[tokio::test]
    async fn siliconflow_prefixes_model_only_for_preset_voices() {
        let wav_bytes = make_wav(24_000, 1, 0.2, 330.0);
        let wav_copy = wav_bytes.clone();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut s1, _) = listener.accept().await.unwrap();
            let (_, _, b1) = read_http_request(&mut s1).await;
            let j1: serde_json::Value = serde_json::from_slice(&b1).unwrap();
            assert_eq!(j1["voice"], "FunAudioLLM/CosyVoice2-0.5B:anna");
            let r1 = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                wav_bytes.len()
            );
            s1.write_all(r1.as_bytes()).await.unwrap();
            s1.write_all(&wav_bytes).await.unwrap();

            let (mut s2, _) = listener.accept().await.unwrap();
            let (_, _, b2) = read_http_request(&mut s2).await;
            let j2: serde_json::Value = serde_json::from_slice(&b2).unwrap();
            assert_eq!(j2["voice"], "speech:custom:123");
            let r2 = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                wav_copy.len()
            );
            s2.write_all(r2.as_bytes()).await.unwrap();
            s2.write_all(&wav_copy).await.unwrap();
        });

        let preset = TtsConfig {
            provider_id: "siliconflow".into(),
            base_url: base_url.clone(),
            model: "FunAudioLLM/CosyVoice2-0.5B".into(),
            speaker: "anna".into(),
        };
        synthesize_tts(&preset, "你好", 0, Some("sf-key"))
            .await
            .unwrap();

        let custom = TtsConfig {
            speaker: "speech:custom:123".into(),
            ..preset
        };
        synthesize_tts(&custom, "你好", 0, Some("sf-key"))
            .await
            .unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn minimax_decodes_hex_audio_payload() {
        let wav_bytes = make_wav(24_000, 1, 0.2, 260.0);
        let hex: String = wav_bytes.iter().map(|b| format!("{b:02x}")).collect();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (req_line, headers, body) = read_http_request(&mut stream).await;
            assert!(req_line.starts_with("POST /v1/t2a_v2 "));
            assert_eq!(headers["authorization"], "Bearer mm-key");
            let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(json["voice_setting"]["voice_id"], "female-shaonv");
            let payload = serde_json::json!({
                "base_resp": { "status_code": 0, "status_msg": "success" },
                "data": { "audio": hex }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            stream.write_all(resp.as_bytes()).await.unwrap();
        });

        let config = TtsConfig {
            provider_id: "minimax-cn".into(),
            base_url,
            model: "speech-2.8-hd".into(),
            speaker: "female-shaonv".into(),
        };
        let audio = synthesize_tts(&config, "测试", 0, Some("mm-key"))
            .await
            .unwrap();
        server.await.unwrap();
        let seconds = audio.pcm.len() as f64 / f64::from(SAMPLE_RATE * 2);
        assert!((seconds - 0.2).abs() < 0.02);
    }

    #[test]
    fn wsola_stretch_supports_slower_and_faster_speeds() {
        let wav = make_wav(24_000, 1, 1.0, 220.0);
        let raw = pcm_bytes_to_f32(&wav[44..]);
        let faster = wsola_stretch_mono_24k(&raw, 1.25);
        let slower = wsola_stretch_mono_24k(&raw, 0.8);
        let expected_faster = (raw.len() as f64 / 1.25).round() as usize;
        let expected_slower = (raw.len() as f64 / 0.8).round() as usize;
        assert!((faster.len() as isize - expected_faster as isize).abs() <= 4);
        assert!((slower.len() as isize - expected_slower as isize).abs() <= 4);
        assert!(faster.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(slower.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }
}
