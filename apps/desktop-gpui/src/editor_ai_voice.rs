//! [INPUT]: 字幕时间轴、配音设置与豆包语音合成结果。
//! [OUTPUT]: 生成对齐字幕的音轨，支持试听和恢复原声。
//! [POS]: 编辑器通过工程编辑事务写入音轨和麦克风音量。
//! [PROTOCOL]: Update this header on change, then check AGENTS.md

use std::{
    collections::HashMap,
    f32::consts::PI,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use cap_project::{
    AudioTrackSegment, CaptionSettings, CaptionTrackSegment, ProjectConfiguration,
    TimelineConfiguration,
};
use cap_utils::speech::{self, SynthesisOptions, VoiceGender, VoiceLanguage, VoicePreset};
use futures_util::{StreamExt, stream::FuturesUnordered};
use gpui::{
    AppContext as _, Context, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative, svg,
};
use sha2::{Digest, Sha256};

use crate::{
    ai_store::{self, Kind},
    editor_sidebar::SidebarTab,
    editor_timeline::TrackKind,
    editor_window::EditorWindow,
    editor_workbench::workbench_time,
    i18n::tr,
    store, transcription, ui,
};

pub(crate) const AI_VOICE_PATH_PREFIX: &str = "content/ai-voice/";
const CACHE_DIR_NAME: &str = ".cache";
const MAX_GROUP_CHARS: usize = 260;
const MAX_UTTERANCE_CHARS: usize = 850;
const MAX_MERGE_GAP_SECS: f64 = 0.42;
const SENTENCE_STOP_MERGE_GAP_SECS: f64 = 0.14;
const PUNCT_JOIN_GAP_SECS: f64 = 0.18;
const INTER_UTTERANCE_GAP_SECS: f64 = 0.02;
const AUTO_FIT_GUARD_SECS: f64 = 0.04;
const MIN_SLOT_BUDGET_SECS: f64 = 0.12;
const MAX_AUTO_FIT_SPEED: f64 = 1.48;
const TARGET_RMS_DB: f32 = -19.0;
const PEAK_CEILING_DB: f32 = -2.5;
const MAX_AUTO_GAIN_DB: f32 = 10.0;
const SYNTHESIS_CONCURRENCY: usize = 3;
const MAX_PCM_BYTES: usize = speech::SAMPLE_RATE as usize * 2 * 600;
const WSOLA_WINDOW: usize = 720;
const WSOLA_HOP: usize = 360;
const WSOLA_SEARCH: isize = 192;
const EDGE_FADE_SAMPLES: usize = 144;
const MIC_MUTE_DB: f32 = -30.0;

const SPEED_PRESETS: &[(i32, &str)] = &[
    (-20, "0.8×"),
    (-10, "0.9×"),
    (0, "1.0×"),
    (12, "1.1×"),
    (25, "1.25×"),
];

pub(crate) fn is_ai_voice_path(path: &str) -> bool {
    path.starts_with(AI_VOICE_PATH_PREFIX)
}

pub(crate) fn project_has_ai_voice(project: &ProjectConfiguration) -> bool {
    project.timeline.as_ref().is_some_and(|timeline| {
        timeline
            .audio_segments
            .iter()
            .any(|segment| is_ai_voice_path(&segment.path))
    })
}

struct VoiceRow<'a> {
    resource_id: &'a str,
    speaker_id: &'a str,
    name: &'a str,
    tag: &'static str,
    selected: bool,
    synthesizing: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum VoiceFilter {
    #[default]
    All,
    Female,
    Male,
    English,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CredentialState {
    #[default]
    Unknown,
    Checking,
    Missing,
    Ready,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Utterance {
    pub(crate) start: f64,
    pub(crate) slot_end: f64,
    pub(crate) text: String,
}

#[derive(Clone, Debug)]
struct AssembledAiVoice {
    wav_bytes: Vec<u8>,
    start: f64,
    duration: f64,
    initial_gain_db: f32,
}

struct AuditionHandle {
    speaker: String,
    loading: bool,
    cancel: Arc<AtomicBool>,
    generation: u64,
}

impl Drop for AuditionHandle {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct SynthesisState {
    generation: u64,
    done: usize,
    total: usize,
    cancel: Arc<AtomicBool>,
}

impl Drop for SynthesisState {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub(crate) struct AiVoiceUi {
    pub(crate) open: bool,
    filter: VoiceFilter,
    selected_speaker: String,
    resource_id: String,
    custom_voice: Option<(String, String)>,
    speech_rate: i32,
    auto_fit: bool,
    mute_original_mic: bool,
    use_translated: bool,
    credential: CredentialState,
    key_input: Option<Entity<ui::TextInputState>>,
    saving_key: bool,
    key_notice: Option<Result<&'static str, String>>,
    audition: Option<AuditionHandle>,
    audition_generation: u64,
    audition_cache: HashMap<String, Vec<u8>>,
    synthesis: Option<SynthesisState>,
    synthesis_generation: u64,
    error: Option<String>,
    polling_transcript: bool,
}

fn custom_from_settings(saved: &speech::Settings) -> Option<(String, String)> {
    (speech::voice_preset(&saved.speaker).is_none() || saved.resource_id != speech::MODEL)
        .then(|| (saved.resource_id.clone(), saved.speaker.clone()))
}

fn credential_is_ready(state: &AiVoiceUi) -> bool {
    state.credential == CredentialState::Ready
        || ai_store::key_available_cached(Kind::Tts, "doubao") == Some(true)
        || (ai_store::key_available_cached(Kind::Asr, "doubao") == Some(true)
            && speech::can_reuse_recognition_key(&store::store_section(speech::SETTINGS_SECTION)))
}

impl Default for AiVoiceUi {
    fn default() -> Self {
        let saved = load_saved_speech_settings();
        let custom_voice = custom_from_settings(&saved);
        Self {
            open: false,
            filter: VoiceFilter::All,
            selected_speaker: saved.speaker,
            resource_id: saved.resource_id,
            custom_voice,
            speech_rate: 0,
            auto_fit: true,
            mute_original_mic: true,
            use_translated: false,
            credential: CredentialState::Unknown,
            key_input: None,
            saving_key: false,
            key_notice: None,
            audition: None,
            audition_generation: 0,
            audition_cache: HashMap::new(),
            synthesis: None,
            synthesis_generation: 0,
            error: None,
            polling_transcript: false,
        }
    }
}

impl AiVoiceUi {
    pub(crate) fn is_synthesizing(&self) -> bool {
        self.synthesis.is_some()
    }

    pub(crate) fn stop_audition(&mut self) {
        self.audition = None;
    }

    fn cancel_synthesis(&mut self) {
        if let Some(state) = self.synthesis.take() {
            state.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn settings(&self) -> speech::Settings {
        speech::Settings {
            resource_id: self.resource_id.clone(),
            speaker: self.selected_speaker.clone(),
        }
    }

    fn sync_from_project(&mut self, project: &ProjectConfiguration) {
        if let Some(speaker) = project.audio.ai_voice_speaker.as_deref()
            && !speaker.trim().is_empty()
        {
            self.selected_speaker = speaker.to_string();
        }
    }
}

fn load_saved_speech_settings() -> speech::Settings {
    store::store_section(speech::SETTINGS_SECTION)
        .remove(speech::SETTINGS_KEY)
        .and_then(|value| serde_json::from_value(value).ok())
        .filter(|settings: &speech::Settings| settings.validate().is_ok())
        .unwrap_or_default()
}

fn resolve_tts_key() -> Option<String> {
    if let Some(key) = ai_store::key(Kind::Tts, "doubao") {
        return Some(key);
    }
    if let Some(key) = std::env::var("CAPWISE_DOUBAO_TTS_API_KEY")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        return Some(key);
    }
    speech::can_reuse_recognition_key(&store::store_section(speech::SETTINGS_SECTION))
        .then(|| ai_store::key(Kind::Asr, "doubao"))
        .flatten()
}

fn has_spoken_character(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

fn normalize_spoken_text(raw: &str) -> String {
    raw.chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn ends_with_sentence_stop(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '”', '’', ')', '）', ']'])
        .ends_with(['.', '!', '?', '。', '！', '？', '…'])
}

fn ends_with_punctuation(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '”', '’', ')', '）', ']'])
        .ends_with([
            '，', '。', '！', '？', '；', '：', '、', ',', '.', '!', '?', ';', ':', '…',
        ])
}

fn segment_spoken_text(
    segment: &CaptionTrackSegment,
    settings: &CaptionSettings,
    use_translated: bool,
) -> String {
    let original_settings = CaptionSettings {
        filler_language: settings.filler_language.clone(),
        show_filler_words: settings.show_filler_words,
        ..Default::default()
    };
    let original = cap_project::caption_presentation_text(segment, &original_settings);
    let chosen = if use_translated {
        settings
            .translation_for(&segment.id, &original)
            .or_else(|| {
                let source_id = cap_project::source_caption_id(&segment.id);
                settings.translations.get(source_id)
            })
            .map(|translation| translation.text.as_str())
            .unwrap_or(original.as_str())
    } else {
        original.as_str()
    };
    normalize_spoken_text(chosen)
}

fn split_long_utterance(utterance: Utterance) -> Vec<Utterance> {
    let total_chars = utterance.text.chars().count();
    if total_chars <= MAX_UTTERANCE_CHARS {
        return vec![utterance];
    }
    let duration = (utterance.slot_end - utterance.start).max(0.0);
    let mut parts = Vec::new();
    let mut remaining = utterance.text.as_str();
    let mut consumed_chars = 0usize;

    while !remaining.is_empty() {
        let remaining_chars = remaining.chars().count();
        if remaining_chars <= MAX_UTTERANCE_CHARS {
            let start = utterance.start + duration * (consumed_chars as f64 / total_chars as f64);
            let text = remaining.trim().to_string();
            if has_spoken_character(&text) {
                parts.push(Utterance {
                    start,
                    slot_end: utterance.slot_end,
                    text,
                });
            }
            break;
        }
        let mut split_byte = remaining
            .char_indices()
            .nth(MAX_UTTERANCE_CHARS)
            .map_or(remaining.len(), |(idx, _)| idx);
        let search_floor = remaining
            .char_indices()
            .nth(MAX_UTTERANCE_CHARS / 2)
            .map_or(0, |(idx, _)| idx);
        let window = &remaining[search_floor..split_byte];
        if let Some(rel) = window.rfind(|ch| {
            matches!(
                ch,
                '。' | '！' | '？' | '；' | '，' | '.' | '!' | '?' | ';' | ',' | ' ' | '\t'
            )
        }) {
            let ch_len = window[rel..].chars().next().map_or(1, char::len_utf8);
            split_byte = search_floor + rel + ch_len;
        }
        let chunk = remaining[..split_byte].trim();
        let chunk_chars = remaining[..split_byte].chars().count();
        let next_consumed = consumed_chars + chunk_chars;
        if has_spoken_character(chunk) {
            let start = utterance.start + duration * (consumed_chars as f64 / total_chars as f64);
            let slot_end = utterance.start + duration * (next_consumed as f64 / total_chars as f64);
            parts.push(Utterance {
                start,
                slot_end,
                text: chunk.to_string(),
            });
        }
        consumed_chars = next_consumed;
        remaining = remaining[split_byte..].trim_start();
    }
    parts
}

pub(crate) fn plan_utterances(
    caption_segments: &[CaptionTrackSegment],
    settings: &CaptionSettings,
    use_translated: bool,
) -> Vec<Utterance> {
    let mut raw = Vec::new();
    for segment in caption_segments {
        if !segment.start.is_finite() || !segment.end.is_finite() || segment.end <= segment.start {
            continue;
        }
        let text = segment_spoken_text(segment, settings, use_translated);
        if !has_spoken_character(&text) {
            continue;
        }
        raw.push(Utterance {
            start: segment.start.max(0.0),
            slot_end: segment.end,
            text,
        });
    }
    raw.sort_by(|left, right| left.start.total_cmp(&right.start));

    let mut grouped: Vec<Utterance> = Vec::new();
    for next in raw {
        let should_merge = grouped.last().is_some_and(|current| {
            let gap = (next.start - current.slot_end).max(0.0);
            let joined_chars = current.text.chars().count() + next.text.chars().count() + 1;
            gap < MAX_MERGE_GAP_SECS
                && (!ends_with_sentence_stop(&current.text) || gap < SENTENCE_STOP_MERGE_GAP_SECS)
                && joined_chars <= MAX_GROUP_CHARS
        });
        if should_merge && let Some(current) = grouped.last_mut() {
            let gap = (next.start - current.slot_end).max(0.0);
            if cap_project::joins_without_space(&current.text, &next.text) {
                if !ends_with_punctuation(&current.text) && gap >= PUNCT_JOIN_GAP_SECS {
                    current.text.push('，');
                }
            } else {
                current.text.push(' ');
            }
            current.text.push_str(&next.text);
            current.slot_end = current.slot_end.max(next.slot_end);
        } else {
            grouped.push(next);
        }
    }

    grouped.into_iter().flat_map(split_long_utterance).collect()
}

pub(crate) fn compute_signature(
    settings: &speech::Settings,
    speech_rate: i32,
    auto_fit: bool,
    use_translated: bool,
    utterances: &[Utterance],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"capwise-ai-voice-sig-v1\0");
    hasher.update(settings.resource_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(settings.speaker.as_bytes());
    hasher.update(b"\0");
    hasher.update(speech_rate.to_le_bytes());
    hasher.update([u8::from(auto_fit), u8::from(use_translated)]);
    for utterance in utterances {
        hasher.update(utterance.start.to_bits().to_le_bytes());
        hasher.update(utterance.slot_end.to_bits().to_le_bytes());
        hasher.update(utterance.text.as_bytes());
        hasher.update(b"\0");
    }
    format!("{:x}", hasher.finalize())
}

fn cache_key(settings: &speech::Settings, speech_rate: i32, text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"capwise-ai-voice-v1\0");
    hasher.update(settings.resource_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(settings.speaker.as_bytes());
    hasher.update(b"\0");
    hasher.update(speech_rate.to_le_bytes());
    hasher.update(b"\0");
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn pcm_bytes_to_f32(pcm: &[u8]) -> Vec<f32> {
    pcm.chunks_exact(2)
        .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]) as f32 / 32_768.0)
        .collect()
}

fn f32_to_pcm_bytes(samples: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(samples.len() * 2);
    for &sample in samples {
        let clamped = sample.clamp(-1.0, 1.0);
        let quantized = (clamped * 32_767.0).round() as i16;
        bytes.extend_from_slice(&quantized.to_le_bytes());
    }
    bytes
}

fn apply_edge_fade(samples: &mut [f32]) {
    let fade = EDGE_FADE_SAMPLES.min(samples.len() / 2);
    for (index, sample) in samples.iter_mut().take(fade).enumerate() {
        *sample *= index as f32 / fade.max(1) as f32;
    }
    let len = samples.len();
    for index in 0..fade {
        samples[len - 1 - index] *= index as f32 / fade.max(1) as f32;
    }
}

pub(crate) fn wsola_stretch_mono_24k(samples: &[f32], speed: f64) -> Vec<f32> {
    if !speed.is_finite() || speed <= 1.01 || samples.len() < WSOLA_WINDOW * 2 {
        return samples.to_vec();
    }
    let speed = speed.clamp(1.0, 1.50);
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

fn assemble_master_track(
    utterances: &[Utterance],
    synthesized_pcm: &[Vec<u8>],
    auto_fit: bool,
) -> Result<AssembledAiVoice, String> {
    if utterances.is_empty() || utterances.len() != synthesized_pcm.len() {
        return Err("No subtitle lines are available to synthesize.".into());
    }
    let sample_rate = f64::from(speech::SAMPLE_RATE);
    let track_origin = utterances[0].start.max(0.0);
    let mut cursor_sec = track_origin;
    let mut placements: Vec<(usize, Vec<f32>)> = Vec::with_capacity(utterances.len());
    let mut total_frames = 0usize;
    let mut voiced_sq_sum = 0.0_f64;
    let mut voiced_count = 0usize;
    let mut peak = 0.0_f32;

    for (index, (utterance, raw_pcm)) in utterances.iter().zip(synthesized_pcm).enumerate() {
        if raw_pcm.is_empty() || !raw_pcm.len().is_multiple_of(2) {
            return Err("Doubao returned invalid audio data.".into());
        }
        let mut samples = pcm_bytes_to_f32(raw_pcm);
        let placed_start = utterance.start.max(cursor_sec);
        let raw_duration = samples.len() as f64 / sample_rate;

        if auto_fit && let Some(next) = utterances.get(index + 1) {
            let budget =
                (next.start - AUTO_FIT_GUARD_SECS - placed_start).max(MIN_SLOT_BUDGET_SECS);
            if raw_duration > budget {
                let speed = (raw_duration / budget).clamp(1.0, MAX_AUTO_FIT_SPEED);
                if speed > 1.01 {
                    samples = wsola_stretch_mono_24k(&samples, speed);
                }
            }
        }
        apply_edge_fade(&mut samples);

        for &sample in &samples {
            let abs = sample.abs();
            if abs > peak {
                peak = abs;
            }
            voiced_sq_sum += f64::from(sample) * f64::from(sample);
            voiced_count += 1;
        }

        let offset_frames = ((placed_start - track_origin) * sample_rate)
            .round()
            .max(0.0) as usize;
        let end_frame = offset_frames.saturating_add(samples.len());
        total_frames = total_frames.max(end_frame);
        let final_duration = samples.len() as f64 / sample_rate;
        cursor_sec = placed_start + final_duration + INTER_UTTERANCE_GAP_SECS;
        placements.push((offset_frames, samples));
    }

    if total_frames == 0 || total_frames.saturating_mul(2) > MAX_PCM_BYTES {
        return Err("Synthesized AI voiceover exceeds the supported duration.".into());
    }

    let mut master = vec![0.0_f32; total_frames];
    for (offset_frames, samples) in placements {
        for (i, sample) in samples.into_iter().enumerate() {
            if let Some(slot) = master.get_mut(offset_frames + i) {
                *slot = (*slot + sample).clamp(-1.0, 1.0);
            }
        }
    }

    let initial_gain_db = if voiced_count > 0 && peak > 1e-4 {
        let rms = (voiced_sq_sum / voiced_count as f64).sqrt() as f32;
        let rms_db = 20.0 * rms.max(1e-6).log10();
        let peak_db = 20.0 * peak.log10();
        let mix_peak = peak_db - 3.0;
        (TARGET_RMS_DB - rms_db)
            .min(PEAK_CEILING_DB - mix_peak)
            .clamp(0.0, MAX_AUTO_GAIN_DB)
    } else {
        0.0
    };

    let pcm_bytes = f32_to_pcm_bytes(&master);
    let (wav_bytes, duration) = speech::pcm_bytes_to_wav(&pcm_bytes)?;
    Ok(AssembledAiVoice {
        wav_bytes,
        start: track_origin,
        duration,
        initial_gain_db,
    })
}

fn ensure_ai_voice_dir(project: &Path, sub: Option<&str>) -> Result<PathBuf, String> {
    let mut dir = project
        .canonicalize()
        .map_err(|error| format!("Invalid project directory: {error}"))?;
    let mut parts = vec!["content", "ai-voice"];
    if let Some(extra) = sub {
        parts.push(extra);
    }
    for part in parts {
        dir.push(part);
        match std::fs::create_dir(&dir) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("Could not create AI voice directory: {error}")),
        }
        let metadata = std::fs::symlink_metadata(&dir)
            .map_err(|error| format!("Could not inspect AI voice directory: {error}"))?;
        if !metadata.is_dir() || metadata.file_type().is_symlink() {
            return Err("AI voice directory is invalid.".into());
        }
    }
    Ok(dir)
}

fn read_cached_pcm(path: &Path) -> Option<Vec<u8>> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return None;
    }
    let len = metadata.len() as usize;
    if len == 0 || !len.is_multiple_of(2) || len > MAX_PCM_BYTES {
        return None;
    }
    std::fs::read(path).ok()
}

fn write_cached_pcm(dir: &Path, path: &Path, pcm: &[u8]) {
    if pcm.is_empty() || !pcm.len().is_multiple_of(2) || pcm.len() > MAX_PCM_BYTES {
        return;
    }
    if let Ok(mut temp) = tempfile::Builder::new()
        .prefix(".pcm-")
        .suffix(".tmp")
        .tempfile_in(dir)
        && temp.write_all(pcm).is_ok()
        && temp.as_file().sync_all().is_ok()
    {
        let _ = temp.persist(path);
    }
}

fn write_wav_file(project: &Path, wav_bytes: &[u8]) -> Result<String, String> {
    let dir = ensure_ai_voice_dir(project, None)?;
    let filename = format!("ai-voice-{}.wav", uuid::Uuid::new_v4());
    let dest = dir.join(&filename);
    let mut temp = tempfile::Builder::new()
        .prefix(".ai-voice-")
        .suffix(".wav")
        .tempfile_in(&dir)
        .map_err(|error| format!("Could not write AI voice file: {error}"))?;
    temp.write_all(wav_bytes)
        .map_err(|error| format!("Could not write AI voice file: {error}"))?;
    temp.as_file()
        .sync_all()
        .map_err(|error| format!("Could not flush AI voice file: {error}"))?;
    temp.persist_noclobber(&dest)
        .map_err(|error| format!("Could not save AI voice file: {error}"))?;
    Ok(format!("{AI_VOICE_PATH_PREFIX}{filename}"))
}

fn apply_ai_voice_to_project(
    project: &mut ProjectConfiguration,
    relative_path: String,
    track_name: String,
    start: f64,
    duration: f64,
    initial_gain_db: f32,
    next_lane: u32,
    speaker: String,
    signature: String,
    mute_original_mic: bool,
    has_microphone: bool,
) -> Option<u32> {
    let timeline: &mut TimelineConfiguration = project.timeline.as_mut()?;
    let existing = timeline
        .audio_segments
        .iter()
        .find(|segment| is_ai_voice_path(&segment.path))
        .map(|segment| (segment.track, segment.volume_db));
    timeline
        .audio_segments
        .retain(|segment| !is_ai_voice_path(&segment.path));
    let (lane, gain_db) = match existing {
        Some((lane, volume_db)) => (lane, volume_db),
        None => {
            let lane = (0..=next_lane)
                .find(|candidate| {
                    !timeline
                        .audio_segments
                        .iter()
                        .any(|segment| segment.track == *candidate)
                })
                .unwrap_or(next_lane);
            (lane, initial_gain_db)
        }
    };
    let mut segment: AudioTrackSegment = crate::editor_edits::default_audio_segment(
        start,
        start + duration,
        lane,
        relative_path,
        track_name,
        Some(duration),
    );
    segment.volume_db = gain_db;
    crate::editor_edits::insert_audio_segment(timeline, segment);

    if has_microphone {
        if mute_original_mic {
            if project.audio.replaced_mic_volume_db.is_none()
                && project.audio.mic_volume_db > MIC_MUTE_DB
            {
                project.audio.replaced_mic_volume_db = Some(project.audio.mic_volume_db);
            }
            project.audio.mic_volume_db = MIC_MUTE_DB;
        } else if let Some(previous_db) = project.audio.replaced_mic_volume_db.take() {
            if previous_db.is_finite() && previous_db > MIC_MUTE_DB {
                project.audio.mic_volume_db = previous_db;
            } else if project.audio.mic_volume_db <= MIC_MUTE_DB {
                project.audio.mic_volume_db = 0.0;
            }
        }
    }
    project.audio.ai_voice_speaker = Some(speaker);
    project.audio.ai_voice_signature = Some(signature);
    Some(lane)
}

fn restore_original_voice_in_project(project: &mut ProjectConfiguration) -> bool {
    let had_ai_segment = project.timeline.as_ref().is_some_and(|timeline| {
        timeline
            .audio_segments
            .iter()
            .any(|segment| is_ai_voice_path(&segment.path))
    });
    let had_meta = project.audio.ai_voice_speaker.is_some()
        || project.audio.ai_voice_signature.is_some()
        || project.audio.replaced_mic_volume_db.is_some();
    if !had_ai_segment && !had_meta {
        return false;
    }
    if let Some(timeline) = project.timeline.as_mut() {
        timeline
            .audio_segments
            .retain(|segment| !is_ai_voice_path(&segment.path));
    }
    if let Some(previous_db) = project.audio.replaced_mic_volume_db.take()
        && previous_db.is_finite()
        && previous_db > MIC_MUTE_DB
    {
        project.audio.mic_volume_db = previous_db;
    } else if project.audio.mic_volume_db <= MIC_MUTE_DB {
        project.audio.mic_volume_db = 0.0;
    }
    project.audio.ai_voice_speaker = None;
    project.audio.ai_voice_signature = None;
    true
}

fn voice_tag(id: &str) -> &'static str {
    match id {
        speech::VOICE => tr::editor::ai_voice::tag_vivi(),
        "zh_male_shenyeboke_uranus_bigtts" => tr::editor::ai_voice::tag_shenyeboke(),
        "zh_female_cancan_uranus_bigtts" => tr::editor::ai_voice::tag_cancan(),
        "zh_male_liufei_uranus_bigtts" => tr::editor::ai_voice::tag_liufei(),
        "zh_female_shuangkuaisisi_uranus_bigtts" => tr::editor::ai_voice::tag_shuangkuaisisi(),
        "zh_male_m191_uranus_bigtts" => tr::editor::ai_voice::tag_yunzhou(),
        "zh_female_xiaohe_uranus_bigtts" => tr::editor::ai_voice::tag_xiaohe(),
        "zh_male_taocheng_uranus_bigtts" => tr::editor::ai_voice::tag_xiaotian(),
        "zh_male_youyoujunzi_uranus_bigtts" => tr::editor::ai_voice::tag_youyoujunzi(),
        "en_male_tim_uranus_bigtts" => tr::editor::ai_voice::tag_tim(),
        "en_female_dacey_uranus_bigtts" => tr::editor::ai_voice::tag_dacey(),
        _ => tr::editor::ai_voice::custom_voice_tag(),
    }
}

fn voice_display_name(speaker: &str) -> String {
    speech::voice_display_name(speaker)
        .map(str::to_string)
        .unwrap_or_else(|| speaker.to_string())
}

fn matches_filter(preset: &VoicePreset, filter: VoiceFilter) -> bool {
    match filter {
        VoiceFilter::All => true,
        VoiceFilter::Female => preset.gender == VoiceGender::Female,
        VoiceFilter::Male => preset.gender == VoiceGender::Male,
        VoiceFilter::English => preset.language == VoiceLanguage::English,
    }
}

fn sample_text_for_voice(speaker: &str, utterances: &[Utterance]) -> String {
    let english_voice = speech::voice_preset(speaker)
        .is_some_and(|preset| preset.language == VoiceLanguage::English);
    if let Some(first) = utterances.first() {
        let trimmed: String = first.text.chars().take(72).collect();
        let has_cjk = trimmed.chars().any(cap_project::is_unspaced_script);
        if (!english_voice && has_cjk) || (english_voice && !has_cjk) {
            return trimmed;
        }
    }
    if english_voice {
        "Hi, this is how your video narration will sound with this AI voice.".into()
    } else {
        "你好，这是一段视频配音试听效果，替换后会自动对齐你的字幕节奏。".into()
    }
}

fn play_wav_bytes(wav: Vec<u8>, cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Ok(());
    }
    let play = || -> anyhow::Result<()> {
        let (_stream, handle) = rodio::OutputStream::try_default()?;
        let sink = rodio::Sink::try_new(&handle)?;
        sink.set_volume(0.8);
        sink.append(rodio::Decoder::new(Cursor::new(wav))?);
        while !sink.empty() && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(25));
        }
        sink.stop();
        Ok(())
    };
    play().map_err(|_| tr::settings::speech::play_failed().into())
}

fn project_has_translations(project: &ProjectConfiguration) -> bool {
    project
        .captions
        .as_ref()
        .is_some_and(|captions| !captions.settings.translations.is_empty())
}

fn project_caption_segments(project: &ProjectConfiguration) -> &[CaptionTrackSegment] {
    project
        .timeline
        .as_ref()
        .map(|timeline| timeline.caption_segments.as_slice())
        .unwrap_or_default()
}

fn project_utterances(project: &ProjectConfiguration, use_translated: bool) -> Vec<Utterance> {
    let settings = crate::editor_tabs::caption_settings(project);
    let effective_translated = use_translated && project_has_translations(project);
    plan_utterances(
        project_caption_segments(project),
        &settings,
        effective_translated,
    )
}

impl EditorWindow {
    pub(crate) fn open_ai_voice_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar.tab = SidebarTab::Audio;
        self.audio_picker = None;
        self.audio_library.online.cancel_preview();
        self.library_audition = None;
        let saved = load_saved_speech_settings();
        if let Some(custom) = custom_from_settings(&saved) {
            self.sidebar.ai_voice.custom_voice = Some(custom);
        }
        if project_has_ai_voice(&self.project) {
            self.sidebar.ai_voice.sync_from_project(&self.project);
        } else {
            self.sidebar.ai_voice.selected_speaker = saved.speaker;
            self.sidebar.ai_voice.resource_id = saved.resource_id;
        }
        self.sidebar.ai_voice.open = true;
        self.sidebar.ai_voice.error = None;
        self.sidebar.scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.ensure_ai_voice_key_input(window, cx);
        if credential_is_ready(&self.sidebar.ai_voice) {
            self.sidebar.ai_voice.credential = CredentialState::Ready;
        } else {
            self.ensure_ai_voice_credential(window, cx);
        }
        self.invalidate_sidebar(cx);
        cx.notify();
    }

    fn ensure_ai_voice_key_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.key_input.is_some() {
            return;
        }
        let input = cx.new(|cx| {
            let mut input = ui::TextInputState::single_line(window, cx);
            input.set_secret(true, cx);
            input.set_placeholder(tr::editor::ai_voice::key_placeholder());
            input
        });
        self.sidebar.ai_voice.key_input = Some(input);
    }

    fn ensure_ai_voice_credential(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.credential == CredentialState::Checking {
            return;
        }
        if ai_store::key_available_cached(Kind::Tts, "doubao") == Some(true) {
            self.sidebar.ai_voice.credential = CredentialState::Ready;
            return;
        }
        self.sidebar.ai_voice.credential = CredentialState::Checking;
        cx.spawn_in(window, async move |this, cx| {
            let found = gpui_tokio::Tokio::spawn(cx, async {
                tokio::task::spawn_blocking(resolve_tts_key)
                    .await
                    .ok()
                    .flatten()
                    .is_some()
            })
            .await
            .unwrap_or(false);
            let _ = this.update_in(cx, |this, _, cx| {
                this.sidebar.ai_voice.credential = if found {
                    CredentialState::Ready
                } else {
                    CredentialState::Missing
                };
                this.invalidate_sidebar(cx);
            });
        })
        .detach();
    }

    fn save_ai_voice_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.saving_key {
            return;
        }
        let Some(input) = self.sidebar.ai_voice.key_input.clone() else {
            return;
        };
        let typed = input.read(cx).text().trim().to_string();
        if typed.is_empty() {
            self.sidebar.ai_voice.key_notice =
                Some(Err(tr::settings::speech::key_required().to_string()));
            self.invalidate_sidebar(cx);
            return;
        }
        self.sidebar.ai_voice.saving_key = true;
        self.sidebar.ai_voice.key_notice = None;
        self.invalidate_sidebar(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move {
                tokio::task::spawn_blocking(move || ai_store::set_key(Kind::Tts, "doubao", &typed))
                    .await
                    .map_err(|error| error.to_string())?
            })
            .await
            .unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update_in(cx, |this, _, cx| {
                this.sidebar.ai_voice.saving_key = false;
                match result {
                    Ok(()) => {
                        this.sidebar.ai_voice.credential = CredentialState::Ready;
                        this.sidebar.ai_voice.key_notice =
                            Some(Ok(tr::editor::ai_voice::key_saved()));
                        input.update(cx, |state, cx| state.set_text("", cx));
                    }
                    Err(error) => {
                        this.sidebar.ai_voice.key_notice = Some(Err(error));
                    }
                }
                this.invalidate_sidebar(cx);
            });
        })
        .detach();
    }

    fn toggle_ai_voice_audition(
        &mut self,
        speaker: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let same_active = self
            .sidebar
            .ai_voice
            .audition
            .as_ref()
            .is_some_and(|handle| handle.speaker == speaker);
        self.sidebar.ai_voice.stop_audition();
        if same_active {
            self.invalidate_sidebar(cx);
            return;
        }
        self.stop_playback(cx);
        self.library_audition = None;
        self.audio_library.online.cancel_preview();
        self.sidebar.ai_voice.error = None;

        let utterances = project_utterances(&self.project, self.sidebar.ai_voice.use_translated);
        let sample_text = sample_text_for_voice(&speaker, &utterances);
        let settings = speech::Settings {
            resource_id: self.sidebar.ai_voice.resource_id.clone(),
            speaker: speaker.clone(),
        };
        let speech_rate = self.sidebar.ai_voice.speech_rate;
        let mem_key = cache_key(&settings, speech_rate, &sample_text);
        let cached = self.sidebar.ai_voice.audition_cache.get(&mem_key).cloned();

        self.sidebar.ai_voice.audition_generation =
            self.sidebar.ai_voice.audition_generation.wrapping_add(1);
        let generation = self.sidebar.ai_voice.audition_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        self.sidebar.ai_voice.audition = Some(AuditionHandle {
            speaker: speaker.clone(),
            loading: cached.is_none(),
            cancel,
            generation,
        });
        self.invalidate_sidebar(cx);

        cx.spawn_in(window, async move |this, cx| {
            let synth_result = if let Some(wav) = cached {
                Ok(wav)
            } else {
                let synth_settings = settings.clone();
                let fetched = gpui_tokio::Tokio::spawn(cx, async move {
                    let key = tokio::task::spawn_blocking(resolve_tts_key)
                        .await
                        .map_err(|error| error.to_string())?
                        .ok_or_else(|| tr::settings::speech::key_required().to_string())?;
                    let audio = speech::synthesize_with_options(
                        &synth_settings,
                        &key,
                        &sample_text,
                        SynthesisOptions {
                            captions: false,
                            speech_rate,
                        },
                    )
                    .await?;
                    Ok::<Vec<u8>, String>(audio.wav)
                })
                .await
                .unwrap_or_else(|error| Err(error.to_string()));
                if let Ok(wav) = &fetched {
                    let wav_clone = wav.clone();
                    let _ = this.update_in(cx, |this, _, cx| {
                        this.sidebar
                            .ai_voice
                            .audition_cache
                            .insert(mem_key.clone(), wav_clone);
                        if let Some(handle) = this.sidebar.ai_voice.audition.as_mut()
                            && handle.generation == generation
                        {
                            handle.loading = false;
                            this.invalidate_sidebar(cx);
                        }
                    });
                }
                fetched
            };

            let play_result = match synth_result {
                Ok(wav) => {
                    if cancel_worker.load(Ordering::Relaxed) {
                        Ok(())
                    } else {
                        gpui_tokio::Tokio::spawn(cx, async move {
                            tokio::task::spawn_blocking(move || play_wav_bytes(wav, &cancel_worker))
                                .await
                                .map_err(|error| error.to_string())?
                        })
                        .await
                        .unwrap_or_else(|error| Err(error.to_string()))
                    }
                }
                Err(error) => Err(error),
            };

            let _ = this.update_in(cx, |this, _, cx| {
                if this
                    .sidebar
                    .ai_voice
                    .audition
                    .as_ref()
                    .is_some_and(|handle| handle.generation == generation)
                {
                    this.sidebar.ai_voice.audition = None;
                }
                if let Err(error) = play_result {
                    this.sidebar.ai_voice.error = Some(error);
                }
                this.invalidate_sidebar(cx);
            });
        })
        .detach();
    }

    fn start_ai_voice_transcript_poll(&mut self, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.polling_transcript {
            return;
        }
        self.sidebar.ai_voice.polling_transcript = true;
        let path = self.project_path.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let generating = transcription::ui_snapshot(&path).generating;
                let keep_going = this.update(cx, |this, cx| {
                    this.invalidate_sidebar(cx);
                    if !generating {
                        this.sidebar.ai_voice.polling_transcript = false;
                    }
                    generating
                });
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    fn start_ai_voice_synthesis(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.is_synthesizing() || self.busy_reason().is_some() {
            return;
        }
        if !credential_is_ready(&self.sidebar.ai_voice) {
            self.ensure_ai_voice_key_input(window, cx);
            self.ensure_ai_voice_credential(window, cx);
            self.invalidate_sidebar(cx);
            return;
        }
        self.sidebar.ai_voice.credential = CredentialState::Ready;
        let utterances = project_utterances(&self.project, self.sidebar.ai_voice.use_translated);
        if utterances.is_empty() {
            self.sidebar.ai_voice.error = Some(tr::editor::ai_voice::need_captions_hint().into());
            self.invalidate_sidebar(cx);
            return;
        }
        let baseline_utterances = utterances.clone();
        self.sidebar.ai_voice.stop_audition();
        self.stop_playback(cx);
        self.library_audition = None;
        self.audio_library.online.cancel_preview();

        let settings = self.sidebar.ai_voice.settings();
        let speech_rate = self.sidebar.ai_voice.speech_rate;
        let auto_fit = self.sidebar.ai_voice.auto_fit;
        let mute_original_mic = self.sidebar.ai_voice.mute_original_mic;
        let use_translated =
            self.sidebar.ai_voice.use_translated && project_has_translations(&self.project);
        let signature = compute_signature(
            &settings,
            speech_rate,
            auto_fit,
            use_translated,
            &utterances,
        );
        let total = utterances.len();
        self.sidebar.ai_voice.synthesis_generation =
            self.sidebar.ai_voice.synthesis_generation.wrapping_add(1);
        let generation = self.sidebar.ai_voice.synthesis_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        self.sidebar.ai_voice.synthesis = Some(SynthesisState {
            generation,
            done: 0,
            total,
            cancel,
        });
        self.sidebar.ai_voice.error = None;
        let project_path = self.project_path.clone();
        self.invalidate_sidebar(cx);
        cx.notify();

        let (progress_tx, mut progress_rx) = tokio::sync::mpsc::channel::<usize>(total.max(1));
        let worker_settings = settings.clone();
        let worker_project = project_path.clone();
        let worker = gpui_tokio::Tokio::spawn(cx, async move {
            let key = tokio::task::spawn_blocking(resolve_tts_key)
                .await
                .map_err(|error| error.to_string())?
                .ok_or_else(|| tr::settings::speech::key_required().to_string())?;
            let cache_dir = ensure_ai_voice_dir(&worker_project, Some(CACHE_DIR_NAME))?;
            let mut results: Vec<Option<Vec<u8>>> = vec![None; total];
            let mut pending = (0..total).collect::<std::collections::VecDeque<_>>();
            let mut running = FuturesUnordered::new();
            let mut completed = 0usize;

            let spawn_job = |index: usize,
                             utterance: Utterance,
                             settings: speech::Settings,
                             key: String,
                             cache_dir: PathBuf,
                             cancel: Arc<AtomicBool>| async move {
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled".to_string());
                }
                let key_hash = cache_key(&settings, speech_rate, &utterance.text);
                let cache_path = cache_dir.join(format!("{key_hash}.pcm"));
                if let Some(cached_pcm) = read_cached_pcm(&cache_path) {
                    return Ok((index, cached_pcm));
                }
                let audio = speech::synthesize_with_options(
                    &settings,
                    &key,
                    &utterance.text,
                    SynthesisOptions {
                        captions: false,
                        speech_rate,
                    },
                )
                .await?;
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled".to_string());
                }
                write_cached_pcm(&cache_dir, &cache_path, &audio.pcm);
                Ok((index, audio.pcm))
            };

            while running.len() < SYNTHESIS_CONCURRENCY
                && let Some(index) = pending.pop_front()
            {
                running.push(spawn_job(
                    index,
                    utterances[index].clone(),
                    worker_settings.clone(),
                    key.clone(),
                    cache_dir.clone(),
                    cancel_worker.clone(),
                ));
            }

            while let Some(result) = running.next().await {
                if cancel_worker.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                let (index, pcm) = result?;
                results[index] = Some(pcm);
                completed += 1;
                let _ = progress_tx.send(completed).await;
                if let Some(next_index) = pending.pop_front() {
                    running.push(spawn_job(
                        next_index,
                        utterances[next_index].clone(),
                        worker_settings.clone(),
                        key.clone(),
                        cache_dir.clone(),
                        cancel_worker.clone(),
                    ));
                }
            }

            if cancel_worker.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let ordered_pcm: Vec<Vec<u8>> = results
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| "Incomplete AI voice synthesis output.".to_string())?;
            let assembled = tokio::task::spawn_blocking(move || {
                assemble_master_track(&utterances, &ordered_pcm, auto_fit)
            })
            .await
            .map_err(|error| error.to_string())??;
            let rel_path = write_wav_file(&worker_project, &assembled.wav_bytes)?;
            let full_path = worker_project.join(&rel_path);
            let validated_duration = tokio::task::spawn_blocking(move || {
                crate::editor_audio::validate_audio_duration(&full_path)
            })
            .await
            .map_err(|error| error.to_string())??;
            Ok::<Option<(String, AssembledAiVoice, f64)>, String>(Some((
                rel_path,
                assembled,
                validated_duration,
            )))
        });

        cx.spawn_in(window, async move |this, cx| {
            while let Some(done) = progress_rx.recv().await {
                let active = this.update_in(cx, |this, _, cx| {
                    if let Some(state) = this.sidebar.ai_voice.synthesis.as_mut()
                        && state.generation == generation
                    {
                        state.done = done;
                        this.invalidate_sidebar(cx);
                        return true;
                    }
                    false
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
            let result = worker.await.unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update_in(cx, |this, window, cx| {
                if this
                    .sidebar
                    .ai_voice
                    .synthesis
                    .as_ref()
                    .is_none_or(|state| state.generation != generation)
                {
                    return;
                }
                let cancelled = this
                    .sidebar
                    .ai_voice
                    .synthesis
                    .as_ref()
                    .is_some_and(|state| state.cancel.load(Ordering::Relaxed));
                this.sidebar.ai_voice.synthesis = None;
                if cancelled {
                    this.invalidate_sidebar(cx);
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Some((rel_path, assembled, _validated_duration))) => {
                        if project_utterances(&this.project, this.sidebar.ai_voice.use_translated)
                            != baseline_utterances
                        {
                            this.sidebar.ai_voice.error =
                                Some(tr::editor::ai_voice::out_of_sync_hint().into());
                            this.invalidate_sidebar(cx);
                            cx.notify();
                            return;
                        }
                        let voice_name = voice_display_name(&settings.speaker);
                        let track_name = tr::editor::ai_voice::track_name(&voice_name).to_string();
                        let duration = assembled.duration.max(0.1);
                        let has_microphone =
                            this.summary().is_some_and(|summary| summary.has_microphone);
                        let next_lane = this.tracks.audio;
                        let record = crate::editor_audio::record_audio_asset(
                            &this.project_path,
                            &rel_path,
                            &track_name,
                        );
                        let mut placed_lane = None;
                        let committed = this.edit_timeline_project(
                            |project| {
                                placed_lane = apply_ai_voice_to_project(
                                    project,
                                    rel_path.clone(),
                                    track_name.clone(),
                                    assembled.start,
                                    duration,
                                    assembled.initial_gain_db,
                                    next_lane,
                                    settings.speaker.clone(),
                                    signature.clone(),
                                    mute_original_mic,
                                    has_microphone,
                                );
                                placed_lane.is_some()
                            },
                            window,
                            cx,
                        );
                        if committed {
                            if let Ok(value) = serde_json::to_value(&settings) {
                                let _ = store::set_store_setting(
                                    speech::SETTINGS_SECTION,
                                    speech::SETTINGS_KEY,
                                    value,
                                );
                            }
                            if let Ok(record) = record {
                                this.remember_project_asset(record, cx);
                            }
                            this.imported_waveforms_stale = true;
                            this.sync_imported_waveforms(cx);
                            if let Some(lane) = placed_lane {
                                this.reveal_timeline_row(TrackKind::Audio, lane, cx);
                            }
                            this.show_notice(
                                tr::editor::ai_voice::applied_notice(&voice_name),
                                window,
                                cx,
                            );
                        } else {
                            this.sidebar.ai_voice.error =
                                Some(tr::editor::ai_voice::need_captions_hint().into());
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        this.sidebar.ai_voice.error = Some(error);
                    }
                }
                this.invalidate_sidebar(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_original_voice(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.is_synthesizing() {
            return;
        }
        self.sidebar.ai_voice.stop_audition();
        self.stop_playback(cx);
        let restored = self.edit_timeline_project(restore_original_voice_in_project, window, cx);
        if restored {
            self.imported_waveforms_stale = true;
            self.sync_imported_waveforms(cx);
            self.show_notice(tr::editor::ai_voice::restored_notice(), window, cx);
        }
        self.invalidate_sidebar(cx);
        cx.notify();
    }

    pub(crate) fn ai_voice_needs_update(&self) -> bool {
        if !project_has_ai_voice(&self.project) {
            return false;
        }
        if self.summary().is_some_and(|s| s.has_microphone) {
            let mic_muted = self.project.audio.mic_volume_db <= MIC_MUTE_DB;
            if mic_muted != self.sidebar.ai_voice.mute_original_mic {
                return true;
            }
        }
        let utterances = project_utterances(&self.project, self.sidebar.ai_voice.use_translated);
        if utterances.is_empty() {
            return false;
        }
        let settings = self.sidebar.ai_voice.settings();
        let use_translated =
            self.sidebar.ai_voice.use_translated && project_has_translations(&self.project);
        let current_sig = compute_signature(
            &settings,
            self.sidebar.ai_voice.speech_rate,
            self.sidebar.ai_voice.auto_fit,
            use_translated,
            &utterances,
        );
        self.project.audio.ai_voice_signature.as_deref() != Some(current_sig.as_str())
    }

    pub(crate) fn render_ai_voice_section(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let state = &self.sidebar.ai_voice;
        let has_active = project_has_ai_voice(&self.project);
        let active_voice_name = self
            .project
            .audio
            .ai_voice_speaker
            .as_deref()
            .map(voice_display_name)
            .unwrap_or_else(|| voice_display_name(&state.selected_speaker));
        let accent = Hsla::from(theme.editor.accent);
        let card_border = Hsla::from(theme.editor.line);
        let card_bg = Hsla::from(theme.editor.card);

        if !state.open {
            let mut summary_card = div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(12.))
                .rounded(px(10.))
                .bg(card_bg)
                .border_1()
                .border_color(card_border)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .min_w_0()
                                .child(
                                    svg()
                                        .path("icons/volume-2.svg")
                                        .size(px(15.))
                                        .flex_none()
                                        .text_color(accent),
                                )
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(Hsla::from(theme.editor.text_1))
                                        .truncate()
                                        .child(tr::editor::ai_voice::title()),
                                ),
                        ),
                );
            if has_active {
                summary_card = summary_card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .bg(accent.opacity(0.10))
                        .border_1()
                        .border_color(accent.opacity(0.24))
                        .child(
                            svg()
                                .path("icons/check.svg")
                                .size(px(13.))
                                .flex_none()
                                .text_color(accent),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(Hsla::from(theme.editor.text_1))
                                .truncate()
                                .child(tr::editor::ai_voice::active_badge(&active_voice_name)),
                        ),
                );
            } else {
                summary_card = summary_card.child(
                    div()
                        .text_size(px(12.))
                        .text_color(Hsla::from(theme.editor.text_2))
                        .child(tr::editor::ai_voice::subtitle()),
                );
            }
            let actions = if has_active {
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-open")
                            .tinted(&theme)
                            .grow()
                            .height(px(32.))
                            .left_icon("icons/volume-2.svg")
                            .icon_size(px(13.))
                            .label(tr::editor::ai_voice::panel_change_voice())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_ai_voice_panel(window, cx);
                            })),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-restore-collapsed")
                            .outlined(&theme)
                            .height(px(32.))
                            .left_icon("icons/rotate-ccw.svg")
                            .icon_size(px(13.))
                            .label(tr::editor::ai_voice::restore_original())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.restore_original_voice(window, cx);
                            })),
                    )
            } else {
                div().flex().child(
                    ui::EditorButton::plain(&theme, "ai-voice-open")
                        .tinted(&theme)
                        .grow()
                        .height(px(34.))
                        .left_icon("icons/volume-2.svg")
                        .right_icon("icons/chevron-right.svg")
                        .right_icon_end(true)
                        .icon_size(px(14.))
                        .label(tr::editor::ai_voice::open_action())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_ai_voice_panel(window, cx);
                        })),
                )
            };
            return summary_card.child(actions).into_any_element();
        }

        let utterances = project_utterances(&self.project, state.use_translated);
        let has_captions = !utterances.is_empty();
        let has_translations = project_has_translations(&self.project);
        let has_audio = self
            .summary()
            .is_some_and(|summary| summary.has_microphone || summary.has_system_audio);
        let synthesizing = state.synthesis.is_some();
        let needs_update = self.ai_voice_needs_update();
        let trans_snapshot = transcription::ui_snapshot(&self.project_path);

        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_w_0()
                    .child(
                        svg()
                            .path("icons/volume-2.svg")
                            .size(px(15.))
                            .flex_none()
                            .text_color(accent),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(Hsla::from(theme.editor.text_1))
                            .truncate()
                            .child(tr::editor::ai_voice::title()),
                    ),
            )
            .child(
                ui::EditorButton::plain(&theme, "ai-voice-collapse")
                    .width(px(26.))
                    .height(px(26.))
                    .left_icon("icons/x.svg")
                    .icon_size(px(13.))
                    .tooltip(&theme, tr::common::close())
                    .disabled(synthesizing)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar.ai_voice.stop_audition();
                        this.sidebar.ai_voice.open = false;
                        this.invalidate_sidebar(cx);
                    })),
            );

        let mut panel = div()
            .id("ai-voice-panel")
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(12.))
            .rounded(px(10.))
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .child(header);

        if has_active {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(8.))
                    .bg(accent.opacity(0.10))
                    .border_1()
                    .border_color(accent.opacity(0.24))
                    .child(
                        svg()
                            .path("icons/check.svg")
                            .size(px(13.))
                            .flex_none()
                            .text_color(accent),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(Hsla::from(theme.editor.text_1))
                            .truncate()
                            .child(tr::editor::ai_voice::active_badge(&active_voice_name)),
                    ),
            );
        }

        if needs_update && !synthesizing {
            panel = panel.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(Hsla::from(theme.amber_3))
                    .border_1()
                    .border_color(Hsla::from(theme.amber_6).opacity(0.5))
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.amber_11))
                    .child(tr::editor::ai_voice::out_of_sync_hint()),
            );
        }

        let key_ready = credential_is_ready(state);
        if state.credential == CredentialState::Missing && !key_ready {
            let mut key_card = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(Hsla::from(theme.editor.ctl))
                .border_1()
                .border_color(card_border)
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(Hsla::from(theme.editor.text_2))
                        .child(tr::editor::ai_voice::key_setup_hint()),
                );
            if let Some(input) = &state.key_input {
                input.update(cx, |state_input, cx| {
                    state_input.set_disabled(state.saving_key, cx)
                });
                key_card = key_card.child(
                    ui::TextInput::plain(&theme, "ai-voice-key-input", input)
                        .height(px(32.))
                        .text_size(px(12.)),
                );
            }
            key_card = key_card.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-key-save")
                            .filled(&theme)
                            .grow()
                            .height(px(30.))
                            .label(if state.saving_key {
                                tr::editor::ai_voice::key_saving()
                            } else {
                                tr::editor::ai_voice::key_save()
                            })
                            .disabled(state.saving_key)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_ai_voice_key(window, cx);
                            })),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-open-settings")
                            .outlined(&theme)
                            .height(px(30.))
                            .left_icon("icons/arrow-up-right.svg")
                            .icon_size(px(12.))
                            .label(tr::editor::ai_voice::open_speech_settings())
                            .on_click(|_, _, cx| {
                                cx.defer(|cx| {
                                    crate::app_windows::open_ai_settings(
                                        crate::settings_ai::AiTab::Narration,
                                        cx,
                                    )
                                });
                            }),
                    ),
            );
            if let Some(notice) = &state.key_notice {
                let (text, color) = match notice {
                    Ok(message) => (*message, Hsla::from(theme.gray_11)),
                    Err(message) => (message.as_str(), Hsla::from(theme.red_11)),
                };
                key_card = key_card.child(
                    div()
                        .text_size(px(12.))
                        .text_color(color)
                        .child(text.to_string()),
                );
            }
            panel = panel.child(key_card);
        } else if let Some(Ok(saved_msg)) = &state.key_notice {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.gray_11))
                    .child(
                        svg()
                            .path("icons/check.svg")
                            .size(px(12.))
                            .text_color(accent),
                    )
                    .child(*saved_msg),
            );
        }

        if !has_captions {
            let mut empty_card = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(10.))
                .rounded(px(8.))
                .bg(Hsla::from(theme.editor.ctl))
                .border_1()
                .border_color(card_border);
            if trans_snapshot.generating {
                empty_card = empty_card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            ui::CircularProgress::new(
                                px(14.),
                                px(2.),
                                Hsla::from(theme.editor.ctl_active),
                                accent,
                            )
                            .indeterminate(),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(Hsla::from(theme.editor.text_2))
                                .child(tr::editor::ai_voice::transcribing_wait()),
                        ),
                );
            } else {
                empty_card = empty_card.child(
                    div()
                        .text_size(px(12.))
                        .text_color(Hsla::from(theme.editor.text_2))
                        .child(tr::editor::ai_voice::need_captions_hint()),
                );
                let model = self.selected_caption_model();
                let downloaded = trans_snapshot.downloaded.contains(model.name);
                if has_audio && downloaded {
                    empty_card = empty_card.child(
                        ui::EditorButton::plain(&theme, "ai-voice-transcribe-first")
                            .filled(&theme)
                            .height(px(32.))
                            .left_icon("icons/captions.svg")
                            .icon_size(px(13.))
                            .label(tr::editor::ai_voice::transcribe_now())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.generate_transcript(true, window, cx);
                                this.start_ai_voice_transcript_poll(cx);
                            })),
                    );
                }
                empty_card = empty_card.child(
                    ui::EditorButton::plain(&theme, "ai-voice-go-captions")
                        .outlined(&theme)
                        .height(px(30.))
                        .left_icon("icons/settings-2.svg")
                        .icon_size(px(13.))
                        .label(tr::editor::ai_voice::open_captions_tab())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.dismiss_sidebar_panels(cx);
                            this.sidebar.tab = SidebarTab::Captions;
                            this.sidebar.scroll.set_offset(gpui::point(px(0.), px(0.)));
                            this.focus_root(window, cx);
                            cx.notify();
                        })),
                );
            }
            panel = panel.child(empty_card);
        } else {
            let duration_secs = utterances
                .last()
                .map(|last| (last.slot_end - utterances[0].start).max(0.0))
                .unwrap_or(0.0);
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.editor.text_2))
                    .child(tr::editor::ai_voice::source_summary(
                        utterances.len(),
                        workbench_time(duration_secs),
                    )),
            );
            if has_translations {
                panel = panel.child(
                    ui::Field::inline(&theme, tr::editor::ai_voice::source_text_label()).child(
                        ui::SegmentedControl::editor(
                            &theme,
                            "ai-voice-script-source",
                            vec![
                                ui::SegmentOption::new(
                                    tr::editor::ai_voice::source_original(),
                                    !state.use_translated,
                                ),
                                ui::SegmentOption::new(
                                    tr::editor::ai_voice::source_translated(),
                                    state.use_translated,
                                ),
                            ],
                        )
                        .text_size(px(12.))
                        .item_height(px(26.))
                        .on_select(cx.listener(
                            |this, index: &usize, _, cx| {
                                this.sidebar.ai_voice.use_translated = *index == 1;
                                this.invalidate_sidebar(cx);
                            },
                        )),
                    ),
                );
            }
        }

        let filters = [
            (VoiceFilter::All, tr::editor::ai_voice::filter_all()),
            (VoiceFilter::Female, tr::editor::ai_voice::filter_female()),
            (VoiceFilter::Male, tr::editor::ai_voice::filter_male()),
            (VoiceFilter::English, tr::editor::ai_voice::filter_english()),
        ];
        panel = panel.child(
            ui::SegmentedControl::editor(
                &theme,
                "ai-voice-filter",
                filters
                    .iter()
                    .map(|(filter, label)| ui::SegmentOption::new(*label, state.filter == *filter))
                    .collect(),
            )
            .stretch()
            .text_size(px(12.))
            .item_height(px(28.))
            .on_select(cx.listener(move |this, index: &usize, _, cx| {
                if let Some((filter, _)) = filters.get(*index) {
                    this.sidebar.ai_voice.filter = *filter;
                    this.invalidate_sidebar(cx);
                }
            })),
        );

        let mut list = div()
            .id("ai-voice-list")
            .max_h(px(240.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(4.));

        if state.filter == VoiceFilter::All {
            let custom_entry = state.custom_voice.clone().or_else(|| {
                speech::voice_preset(&state.selected_speaker)
                    .is_none()
                    .then(|| (state.resource_id.clone(), state.selected_speaker.clone()))
            });
            if let Some((custom_res, custom_spk)) = custom_entry {
                let selected =
                    state.selected_speaker == custom_spk && state.resource_id == custom_res;
                list = list.child(self.render_ai_voice_row(
                    VoiceRow {
                        resource_id: &custom_res,
                        speaker_id: &custom_spk,
                        name: &custom_spk,
                        tag: tr::editor::ai_voice::custom_voice_tag(),
                        selected,
                        synthesizing,
                    },
                    cx,
                ));
            }
        }
        for preset in speech::VOICE_PRESETS
            .iter()
            .filter(|preset| matches_filter(preset, state.filter))
        {
            let selected =
                state.selected_speaker == preset.id && state.resource_id == speech::MODEL;
            list = list.child(self.render_ai_voice_row(
                VoiceRow {
                    resource_id: speech::MODEL,
                    speaker_id: preset.id,
                    name: preset.name,
                    tag: voice_tag(preset.id),
                    selected,
                    synthesizing,
                },
                cx,
            ));
        }
        panel = panel.child(list);

        panel = panel.child(
            ui::Field::stacked(&theme, tr::editor::ai_voice::speed_label()).child(
                ui::SegmentedControl::editor(
                    &theme,
                    "ai-voice-speed",
                    SPEED_PRESETS
                        .iter()
                        .map(|(rate, label)| {
                            ui::SegmentOption::new(*label, state.speech_rate == *rate)
                                .disabled(synthesizing)
                        })
                        .collect(),
                )
                .stretch()
                .text_size(px(12.))
                .item_height(px(28.))
                .on_select(cx.listener(|this, index: &usize, _, cx| {
                    if let Some(&(rate, _)) = SPEED_PRESETS.get(*index) {
                        this.sidebar.ai_voice.speech_rate = rate;
                        this.sidebar.ai_voice.stop_audition();
                        this.invalidate_sidebar(cx);
                    }
                })),
            ),
        );

        let auto_fit = state.auto_fit;
        let mute_mic = state.mute_original_mic;
        panel = panel
            .child(
                div()
                    .id("ai-voice-auto-fit-row")
                    .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                    .tooltip(move |_, cx| {
                        ui::Tooltip::new(&theme, tr::editor::ai_voice::auto_fit_tooltip()).view(cx)
                    })
                    .child(
                        ui::Field::inline(&theme, tr::editor::ai_voice::auto_fit_label()).value(
                            ui::Toggle::plain(&theme, "ai-voice-auto-fit", auto_fit)
                                .disabled(&theme, synthesizing)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sidebar.ai_voice.auto_fit =
                                        !this.sidebar.ai_voice.auto_fit;
                                    this.invalidate_sidebar(cx);
                                }))
                                .into_any_element(),
                        ),
                    ),
            )
            .when(
                self.summary().is_some_and(|summary| summary.has_microphone),
                |column| {
                    column.child(
                        ui::Field::inline(&theme, tr::editor::ai_voice::mute_mic_label()).value(
                            ui::Toggle::plain(&theme, "ai-voice-mute-mic", mute_mic)
                                .disabled(&theme, synthesizing)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.sidebar.ai_voice.mute_original_mic =
                                        !this.sidebar.ai_voice.mute_original_mic;
                                    this.invalidate_sidebar(cx);
                                }))
                                .into_any_element(),
                        ),
                    )
                },
            );

        if let Some(error) = &state.error {
            panel = panel.child(
                div()
                    .px(px(10.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(Hsla::from(theme.red_3))
                    .border_1()
                    .border_color(Hsla::from(theme.red_9).opacity(0.45))
                    .text_size(px(12.))
                    .text_color(Hsla::from(theme.red_11))
                    .child(error.clone()),
            );
        }

        if let Some(progress) = &state.synthesis {
            let fraction = if progress.total == 0 {
                0.0
            } else {
                progress.done as f32 / progress.total as f32
            };
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .p(px(10.))
                    .rounded(px(8.))
                    .bg(Hsla::from(theme.editor.ctl))
                    .border_1()
                    .border_color(card_border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .min_w_0()
                                    .child(
                                        ui::CircularProgress::new(
                                            px(14.),
                                            px(2.),
                                            Hsla::from(theme.editor.ctl_active),
                                            accent,
                                        )
                                        .indeterminate(),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(Hsla::from(theme.editor.text_1))
                                            .truncate()
                                            .child(tr::editor::ai_voice::progress_status(
                                                progress.done,
                                                progress.total,
                                            )),
                                    ),
                            )
                            .child(
                                ui::EditorButton::plain(&theme, "ai-voice-cancel")
                                    .outlined(&theme)
                                    .height(px(26.))
                                    .text_size(px(12.))
                                    .label(tr::common::cancel())
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar.ai_voice.cancel_synthesis();
                                        this.invalidate_sidebar(cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(5.))
                            .rounded_full()
                            .overflow_hidden()
                            .bg(Hsla::from(theme.editor.ctl_active))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(accent)
                                    .w(relative(fraction)),
                            ),
                    ),
            );
        } else {
            let can_generate = has_captions && key_ready && self.busy_reason().is_none();
            let primary_label = if has_active {
                tr::editor::ai_voice::apply_update()
            } else {
                tr::editor::ai_voice::apply_replace()
            };
            let mut action_row = div().flex().gap(px(8.)).child(
                ui::EditorButton::plain(&theme, "ai-voice-apply")
                    .filled(&theme)
                    .grow()
                    .height(px(36.))
                    .left_icon(if has_active {
                        "icons/refresh-cw.svg"
                    } else {
                        "icons/volume-2.svg"
                    })
                    .icon_size(px(14.))
                    .label(primary_label)
                    .disabled(!can_generate)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.start_ai_voice_synthesis(window, cx);
                    })),
            );
            if has_active {
                action_row = action_row.child(
                    ui::EditorButton::plain(&theme, "ai-voice-restore")
                        .outlined(&theme)
                        .height(px(36.))
                        .left_icon("icons/rotate-ccw.svg")
                        .icon_size(px(13.))
                        .label(tr::editor::ai_voice::restore_original())
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.restore_original_voice(window, cx);
                        })),
                );
            }
            panel = panel.child(action_row);
        }

        panel.into_any_element()
    }

    fn render_ai_voice_row(&self, row: VoiceRow<'_>, cx: &mut Context<Self>) -> gpui::AnyElement {
        let VoiceRow {
            resource_id,
            speaker_id,
            name,
            tag,
            selected,
            synthesizing,
        } = row;
        let theme = self.theme;
        let accent = Hsla::from(theme.editor.accent);
        let audition = self
            .sidebar
            .ai_voice
            .audition
            .as_ref()
            .filter(|handle| handle.speaker == speaker_id);
        let is_loading = audition.is_some_and(|handle| handle.loading);
        let is_playing = audition.is_some_and(|handle| !handle.loading);
        let key_ready = credential_is_ready(&self.sidebar.ai_voice);
        let row_id = SharedString::from(format!("ai-voice-row-{speaker_id}"));
        let play_id = SharedString::from(format!("ai-voice-play-{speaker_id}"));
        let resource_for_row = resource_id.to_string();
        let speaker_for_row = speaker_id.to_string();
        let speaker_for_play = speaker_id.to_string();

        let play_control = div()
            .id(play_id)
            .flex_none()
            .size(px(30.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if is_playing || is_loading {
                accent
            } else {
                Hsla::from(theme.editor.ctl)
            })
            .border_1()
            .border_color(if is_playing || is_loading {
                accent
            } else {
                Hsla::from(theme.editor.line)
            })
            .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
            .tooltip(move |_, cx| {
                ui::Tooltip::new(
                    &theme,
                    if is_playing || is_loading {
                        tr::editor::ai_voice::audition_stop_tooltip()
                    } else {
                        tr::editor::ai_voice::audition_tooltip()
                    },
                )
                .view(cx)
            })
            .when(key_ready && !synthesizing, |btn| {
                btn.cursor_pointer()
                    .when(!is_playing && !is_loading, |btn| {
                        btn.hover(|style| style.bg(Hsla::from(theme.editor.ctl_active)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.toggle_ai_voice_audition(speaker_for_play.clone(), window, cx);
                    }))
            })
            .when(!key_ready || synthesizing, |btn| btn.opacity(0.45))
            .child(if is_loading {
                ui::CircularProgress::new(
                    px(14.),
                    px(2.),
                    gpui::white().opacity(0.35),
                    gpui::white(),
                )
                .indeterminate()
                .into_any_element()
            } else {
                svg()
                    .path(if is_playing {
                        "icons/square.svg"
                    } else {
                        "icons/play.svg"
                    })
                    .size(px(11.))
                    .text_color(if is_playing {
                        Hsla::from(gpui::rgb(0xffffff))
                    } else {
                        Hsla::from(theme.editor.text_1)
                    })
                    .into_any_element()
            });

        div()
            .id(row_id)
            .flex_none()
            .h(px(46.))
            .px(px(8.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .border_1()
            .border_color(if selected {
                accent.opacity(0.55)
            } else {
                Hsla::from(gpui::transparent_black())
            })
            .bg(if selected {
                accent.opacity(0.10)
            } else {
                Hsla::from(gpui::transparent_black())
            })
            .when(!synthesizing, |row| {
                row.cursor_pointer()
                    .when(!selected, |row| {
                        row.hover(|style| style.bg(Hsla::from(theme.editor.ctl_hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.sidebar.ai_voice.resource_id = resource_for_row.clone();
                        this.sidebar.ai_voice.selected_speaker = speaker_for_row.clone();
                        this.sidebar.ai_voice.error = None;
                        this.invalidate_sidebar(cx);
                    }))
            })
            .child(play_control)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(theme.editor.text_1))
                            .truncate()
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(Hsla::from(theme.editor.text_2))
                            .truncate()
                            .child(tag),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .size(px(20.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(selected, |slot| {
                        slot.child(
                            svg()
                                .path("icons/check.svg")
                                .size(px(14.))
                                .text_color(accent),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cap_project::CaptionWord;

    fn caption(id: &str, start: f64, end: f64, text: &str) -> CaptionTrackSegment {
        CaptionTrackSegment {
            id: id.into(),
            start,
            end,
            text: text.into(),
            words: Vec::new(),
            manual_timing: false,
            fade_duration_override: None,
            linger_duration_override: None,
            position_override: None,
            color_override: None,
            background_color_override: None,
            font_size_override: None,
        }
    }

    fn sine_pcm_bytes(seconds: f64, freq_hz: f64, amp: f32) -> Vec<u8> {
        let count = (seconds * f64::from(speech::SAMPLE_RATE)).round() as usize;
        let samples: Vec<f32> = (0..count)
            .map(|i| {
                let t = i as f64 / f64::from(speech::SAMPLE_RATE);
                (2.0 * std::f64::consts::PI * freq_hz * t).sin() as f32 * amp
            })
            .collect();
        f32_to_pcm_bytes(&samples)
    }

    #[test]
    fn plan_utterances_merges_close_lines_and_respects_sentence_stops() {
        let settings = CaptionSettings::default();
        let segments = vec![
            caption("1", 1.0, 2.0, "大家好"),
            caption("2", 2.1, 3.0, "欢迎来到灵录。"),
            caption("3", 3.3, 4.0, "下面开始演示"),
            caption("4", 5.0, 6.0, "这是第二段"),
        ];
        let utterances = plan_utterances(&segments, &settings, false);
        assert_eq!(utterances.len(), 3);
        assert_eq!(utterances[0].text, "大家好欢迎来到灵录。");
        assert_eq!(utterances[0].start, 1.0);
        assert_eq!(utterances[0].slot_end, 3.0);
        assert_eq!(utterances[1].text, "下面开始演示");
        assert_eq!(utterances[2].text, "这是第二段");
    }

    #[test]
    fn plan_utterances_excludes_hidden_fillers_and_skips_punctuation_noise() {
        let settings = CaptionSettings {
            show_filler_words: false,
            ..Default::default()
        };
        let segments = vec![
            CaptionTrackSegment {
                words: vec![
                    CaptionWord {
                        text: "um".into(),
                        start: 0.0,
                        end: 0.4,
                        hidden: true,
                    },
                    CaptionWord {
                        text: "hello".into(),
                        start: 0.5,
                        end: 0.9,
                        hidden: false,
                    },
                    CaptionWord {
                        text: "world".into(),
                        start: 1.0,
                        end: 1.5,
                        hidden: false,
                    },
                ],
                ..caption("1", 0.0, 1.5, "um hello world")
            },
            caption("2", 2.0, 2.5, "。。。"),
        ];
        let utterances = plan_utterances(&segments, &settings, false);
        assert_eq!(utterances.len(), 1);
        assert_eq!(utterances[0].text, "hello world");
    }

    #[test]
    fn plan_utterances_uses_translated_text_when_enabled() {
        let mut settings = CaptionSettings::default();
        settings.set_translation("1", "你好世界", "Hello world".into(), "en".into());
        let segments = vec![
            caption("1", 0.0, 1.0, "你好世界"),
            caption("2", 2.0, 3.0, "没有翻译"),
        ];
        let utterances = plan_utterances(&segments, &settings, true);
        assert_eq!(utterances.len(), 2);
        assert_eq!(utterances[0].text, "Hello world");
        assert_eq!(utterances[1].text, "没有翻译");
    }

    #[test]
    fn plan_utterances_splits_text_longer_than_limit_with_interpolated_times() {
        let settings = CaptionSettings::default();
        let long_text = "这是一段很长的演示台词，".repeat(100);
        let segments = vec![caption("1", 2.0, 12.0, &long_text)];
        let utterances = plan_utterances(&segments, &settings, false);
        assert!(utterances.len() >= 2);
        for utterance in &utterances {
            assert!(utterance.text.chars().count() <= MAX_UTTERANCE_CHARS);
            assert!(utterance.slot_end > utterance.start);
        }
        assert!((utterances[0].start - 2.0).abs() < 1e-6);
        assert!((utterances.last().unwrap().slot_end - 12.0).abs() < 1e-6);
    }

    #[test]
    fn wsola_stretch_shortens_audio_and_keeps_samples_finite() {
        let raw = pcm_bytes_to_f32(&sine_pcm_bytes(1.0, 220.0, 0.4));
        let stretched = wsola_stretch_mono_24k(&raw, 1.25);
        let expected_len = (raw.len() as f64 / 1.25).round() as usize;
        assert!((stretched.len() as isize - expected_len as isize).abs() <= 4);
        assert!(
            stretched
                .iter()
                .all(|sample| sample.is_finite() && sample.abs() <= 1.0)
        );
        let max_amp = stretched
            .iter()
            .fold(0.0_f32, |acc, &sample| acc.max(sample.abs()));
        assert!(max_amp > 0.2);
    }

    #[test]
    fn assemble_master_track_prevents_overlap_and_computes_safe_gain() {
        let utterances = vec![
            Utterance {
                start: 1.0,
                slot_end: 2.0,
                text: "第一句".into(),
            },
            Utterance {
                start: 2.0,
                slot_end: 3.0,
                text: "第二句".into(),
            },
        ];
        let pcm = vec![
            sine_pcm_bytes(1.2, 300.0, 0.2),
            sine_pcm_bytes(0.8, 350.0, 0.2),
        ];
        let assembled = assemble_master_track(&utterances, &pcm, true).unwrap();
        assert!((assembled.start - 1.0).abs() < 1e-6);
        assert!(assembled.duration > 1.5 && assembled.duration < 2.2);
        assert!((0.0..=MAX_AUTO_GAIN_DB).contains(&assembled.initial_gain_db));
        assert_eq!(&assembled.wav_bytes[..4], b"RIFF");
    }

    #[test]
    fn signature_and_cache_key_change_with_voice_parameters() {
        let utterances = vec![Utterance {
            start: 0.0,
            slot_end: 1.0,
            text: "测试".into(),
        }];
        let base = speech::Settings::default();
        let other = speech::Settings {
            speaker: "zh_male_liufei_uranus_bigtts".into(),
            ..base.clone()
        };
        let sig_a = compute_signature(&base, 0, true, false, &utterances);
        let sig_b = compute_signature(&other, 0, true, false, &utterances);
        let sig_c = compute_signature(&base, 12, true, false, &utterances);
        let sig_d = compute_signature(&base, 0, false, false, &utterances);
        let sig_e = compute_signature(&base, 0, true, true, &utterances);
        assert_ne!(sig_a, sig_b);
        assert_ne!(sig_a, sig_c);
        assert_ne!(sig_a, sig_d);
        assert_ne!(sig_a, sig_e);
        assert_eq!(cache_key(&base, 0, "测试"), cache_key(&base, 0, "测试"));
        assert_ne!(cache_key(&base, 0, "测试"), cache_key(&other, 0, "测试"));
        assert_ne!(cache_key(&base, 0, "测试"), cache_key(&base, 12, "测试"));
    }

    #[test]
    fn apply_and_restore_preserve_original_mic_volume_and_other_audio_tracks() {
        let mut project = ProjectConfiguration {
            timeline: Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [{"start": 0.0, "end": 10.0, "timescale": 1.0}],
                    "zoomSegments": [],
                    "audioSegments": [{
                        "start": 0.0,
                        "end": 10.0,
                        "track": 0,
                        "path": "assets/audio/bgm.mp3",
                        "volumeDb": -8.0
                    }]
                }))
                .unwrap(),
            ),
            ..Default::default()
        };
        project.audio.mic_volume_db = -2.5;
        project.audio.system_volume_db = -4.0;

        let lane_1 = apply_ai_voice_to_project(
            &mut project,
            "content/ai-voice/ai-voice-1.wav".into(),
            "AI Voice · Vivi 2.0".into(),
            1.0,
            5.0,
            3.0,
            1,
            speech::VOICE.into(),
            "sig-1".into(),
            true,
            true,
        )
        .unwrap();
        assert_eq!(lane_1, 1);
        assert_eq!(project.audio.mic_volume_db, MIC_MUTE_DB);
        assert_eq!(project.audio.replaced_mic_volume_db, Some(-2.5));
        assert_eq!(project.audio.system_volume_db, -4.0);
        assert!(!project.audio.mute);
        assert_eq!(project.timeline.as_ref().unwrap().audio_segments.len(), 2);

        let lane_2 = apply_ai_voice_to_project(
            &mut project,
            "content/ai-voice/ai-voice-2.wav".into(),
            "AI Voice · Tim".into(),
            1.0,
            5.5,
            1.0,
            2,
            "en_male_tim_uranus_bigtts".into(),
            "sig-2".into(),
            true,
            true,
        )
        .unwrap();
        assert_eq!(lane_2, 1);
        assert_eq!(project.audio.replaced_mic_volume_db, Some(-2.5));
        assert_eq!(project.timeline.as_ref().unwrap().audio_segments.len(), 2);

        let ai_segment = project
            .timeline
            .as_ref()
            .unwrap()
            .audio_segments
            .iter()
            .find(|segment| is_ai_voice_path(&segment.path))
            .unwrap();
        assert_eq!(ai_segment.volume_db, 3.0);

        assert!(restore_original_voice_in_project(&mut project));
        assert_eq!(project.audio.mic_volume_db, -2.5);
        assert_eq!(project.audio.replaced_mic_volume_db, None);
        assert_eq!(project.audio.ai_voice_speaker, None);
        assert_eq!(project.audio.ai_voice_signature, None);
        let remaining = &project.timeline.as_ref().unwrap().audio_segments;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].path, "assets/audio/bgm.mp3");
        assert!(!restore_original_voice_in_project(&mut project));
    }

    #[test]
    fn unchecking_mute_original_mic_on_update_restores_saved_mic_level() {
        let mut project = ProjectConfiguration {
            timeline: Some(
                serde_json::from_value(serde_json::json!({
                    "segments": [{"start": 0.0, "end": 10.0, "timescale": 1.0}],
                    "zoomSegments": [],
                    "audioSegments": []
                }))
                .unwrap(),
            ),
            ..Default::default()
        };
        project.audio.mic_volume_db = -2.5;

        assert!(
            apply_ai_voice_to_project(
                &mut project,
                "content/ai-voice/ai-voice-1.wav".into(),
                "AI Voice · Vivi 2.0".into(),
                1.0,
                4.0,
                2.0,
                0,
                speech::VOICE.into(),
                "sig-1".into(),
                true,
                true,
            )
            .is_some()
        );
        assert_eq!(project.audio.mic_volume_db, MIC_MUTE_DB);
        assert_eq!(project.audio.replaced_mic_volume_db, Some(-2.5));

        assert!(
            apply_ai_voice_to_project(
                &mut project,
                "content/ai-voice/ai-voice-2.wav".into(),
                "AI Voice · Vivi 2.0".into(),
                1.0,
                4.0,
                2.0,
                0,
                speech::VOICE.into(),
                "sig-2".into(),
                false,
                true,
            )
            .is_some()
        );
        assert_eq!(project.audio.mic_volume_db, -2.5);
        assert_eq!(project.audio.replaced_mic_volume_db, None);
        assert_eq!(project.timeline.as_ref().unwrap().audio_segments.len(), 1);
    }

    #[test]
    fn custom_from_settings_detects_cloned_model_and_custom_speaker() {
        assert_eq!(custom_from_settings(&speech::Settings::default()), None);
        let cloned = speech::Settings {
            resource_id: "seed-icl-2.0".into(),
            speaker: speech::VOICE.into(),
        };
        assert_eq!(
            custom_from_settings(&cloned),
            Some(("seed-icl-2.0".into(), speech::VOICE.into()))
        );
        let custom_speaker = speech::Settings {
            resource_id: speech::MODEL.into(),
            speaker: "S_my_cloned_voice".into(),
        };
        assert_eq!(
            custom_from_settings(&custom_speaker),
            Some((speech::MODEL.into(), "S_my_cloned_voice".into()))
        );
    }
}
