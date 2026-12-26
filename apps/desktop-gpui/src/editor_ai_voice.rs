use std::{
    collections::HashMap,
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
use cap_utils::speech::{self, VoiceGender, VoiceLanguage};
use futures_util::{StreamExt, stream::FuturesUnordered};
use gpui::{
    AppContext as _, Context, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement as _,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px, relative, svg,
};
use sha2::{Digest, Sha256};

use crate::{
    ai_store::{self, Endpoint, Kind},
    editor_sidebar::SidebarTab,
    editor_timeline::TrackKind,
    editor_window::EditorWindow,
    editor_workbench::workbench_time,
    i18n::tr,
    store, transcription,
    tts_providers::{self, KeySource, TtsConfig, TtsVoice},
    ui,
};

pub(crate) const AI_VOICE_PATH_PREFIX: &str = "content/ai-voice/";
const CACHE_DIR_NAME: &str = ".cache";
const MAX_ORPHAN_CJK_CHARS: usize = 4;
const MAX_ORPHAN_WORDS: usize = 1;
const MAX_MERGE_GROUP_CHARS: usize = 28;
const MAX_MERGE_DURATION_SECS: f64 = 4.0;
const MAX_MERGE_GAP_SECS: f64 = 0.06;
const MAX_UTTERANCE_CHARS: usize = 850;
const PUNCT_JOIN_GAP_SECS: f64 = 0.04;
const INTER_UTTERANCE_GAP_SECS: f64 = 0.02;
const AUTO_FIT_GUARD_SECS: f64 = 0.04;
const MIN_SLOT_BUDGET_SECS: f64 = 0.12;
const MAX_AUTO_FIT_SPEED: f64 = 1.48;
const TARGET_RMS_DB: f32 = -19.0;
const PEAK_CEILING_DB: f32 = -2.5;
const MAX_AUTO_GAIN_DB: f32 = 10.0;
const SYNTHESIS_CONCURRENCY: usize = 4;
const MAX_PCM_BYTES: usize = speech::SAMPLE_RATE as usize * 2 * 600;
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

pub(crate) fn project_has_any_ai_voice(project: &ProjectConfiguration) -> bool {
    project.timeline.as_ref().is_some_and(|timeline| {
        timeline
            .audio_segments
            .iter()
            .any(|segment| is_ai_voice_path(&segment.path))
    })
}

pub(crate) fn project_has_ai_voice(project: &ProjectConfiguration) -> bool {
    project.timeline.as_ref().is_some_and(|timeline| {
        timeline
            .audio_segments
            .iter()
            .any(|segment| segment.enabled && is_ai_voice_path(&segment.path))
    })
}

fn voice_path_tag(provider_id: &str, speaker: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(provider_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(speaker.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    hex[..12].to_string()
}

fn segment_matches_voice(
    segment: &AudioTrackSegment,
    project: &ProjectConfiguration,
    provider_id: &str,
    speaker: &str,
) -> bool {
    if !is_ai_voice_path(&segment.path) {
        return false;
    }
    let filename = segment
        .path
        .strip_prefix(AI_VOICE_PATH_PREFIX)
        .unwrap_or(&segment.path);
    let tagged_prefix = format!("ai-voice-{}-", voice_path_tag(provider_id, speaker));
    if filename.starts_with(&tagged_prefix) {
        return true;
    }
    let is_legacy_untagged = filename
        .strip_prefix("ai-voice-")
        .and_then(|rest| rest.strip_suffix(".wav"))
        .is_some_and(|stem| uuid::Uuid::parse_str(stem).is_ok());
    if is_legacy_untagged {
        return project
            .audio
            .ai_voice_provider
            .as_deref()
            .unwrap_or("doubao")
            == provider_id
            && project.audio.ai_voice_speaker.as_deref() == Some(speaker);
    }
    false
}

fn find_matching_ai_voice_index(
    project: &ProjectConfiguration,
    provider_id: &str,
    speaker: &str,
) -> Option<usize> {
    let segments = &project.timeline.as_ref()?.audio_segments;
    segments
        .iter()
        .enumerate()
        .rev()
        .find(|(_, seg)| seg.enabled && segment_matches_voice(seg, project, provider_id, speaker))
        .or_else(|| {
            segments
                .iter()
                .enumerate()
                .rev()
                .find(|(_, seg)| segment_matches_voice(seg, project, provider_id, speaker))
        })
        .map(|(idx, _)| idx)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ApplyMode {
    NewTrack,
    UpdateCurrentTrack,
}

struct VoiceRow<'a> {
    speaker_id: &'a str,
    name: &'a str,
    tag: String,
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
    provider_id: String,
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
    provider_id: String,
    base_url: String,
    model: String,
    selected_speaker: String,
    provider_menu_open: bool,
    key_editor_open: bool,
    custom_voice_open: bool,
    filter: VoiceFilter,
    speech_rate: i32,
    auto_fit: bool,
    mute_original_mic: bool,
    use_translated: bool,
    credential: CredentialState,
    key_source: Option<KeySource>,
    key_input: Option<Entity<ui::TextInputState>>,
    base_url_input: Option<Entity<ui::TextInputState>>,
    model_input: Option<Entity<ui::TextInputState>>,
    custom_voice_input: Option<Entity<ui::TextInputState>>,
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

impl Default for AiVoiceUi {
    fn default() -> Self {
        let active_id = tts_providers::active_provider_id();
        let config = tts_providers::provider_config(active_id);
        let custom_voice_open =
            config.provider_id == "custom" || config.spec().voice(&config.speaker).is_none();
        Self {
            open: false,
            provider_id: config.provider_id,
            base_url: config.base_url,
            model: config.model,
            selected_speaker: config.speaker,
            provider_menu_open: false,
            key_editor_open: false,
            custom_voice_open,
            filter: VoiceFilter::All,
            speech_rate: 0,
            auto_fit: true,
            mute_original_mic: true,
            use_translated: false,
            credential: CredentialState::Unknown,
            key_source: None,
            key_input: None,
            base_url_input: None,
            model_input: None,
            custom_voice_input: None,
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

    pub(crate) fn close(&mut self) {
        self.open = false;
        self.provider_menu_open = false;
        self.stop_audition();
    }

    fn cancel_synthesis(&mut self) {
        if let Some(state) = self.synthesis.take() {
            state.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn config(&self) -> TtsConfig {
        TtsConfig {
            provider_id: self.provider_id.clone(),
            base_url: self.base_url.clone(),
            model: self.model.clone(),
            speaker: self.selected_speaker.clone(),
        }
    }

    fn is_ready(&self) -> bool {
        self.credential == CredentialState::Ready
            || tts_providers::cached_key_source(&self.provider_id, &self.base_url).is_some()
    }

    fn apply_provider_config(&mut self, config: TtsConfig) {
        self.custom_voice_open =
            config.provider_id == "custom" || config.spec().voice(&config.speaker).is_none();
        self.provider_id = config.provider_id;
        self.base_url = config.base_url;
        self.model = config.model;
        self.selected_speaker = config.speaker;
        self.provider_menu_open = false;
        self.key_notice = None;
        self.error = None;
        self.credential = CredentialState::Unknown;
        self.key_source = None;
        self.filter = VoiceFilter::All;
    }

    fn sync_from_project(&mut self, project: &ProjectConfiguration) {
        let project_provider = project
            .audio
            .ai_voice_provider
            .as_deref()
            .filter(|id| tts_providers::provider(id).is_some())
            .unwrap_or("doubao");
        let config = tts_providers::provider_config(project_provider);
        self.apply_provider_config(config);
        if let Some(speaker) = project.audio.ai_voice_speaker.as_deref()
            && !speaker.trim().is_empty()
        {
            self.selected_speaker = speaker.to_string();
            let spec =
                tts_providers::provider(&self.provider_id).unwrap_or(&tts_providers::PROVIDERS[0]);
            self.custom_voice_open =
                self.provider_id == "custom" || spec.voice(&self.selected_speaker).is_none();
        }
    }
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

fn ends_with_punctuation(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '”', '’', ')', '）', ']'])
        .ends_with([
            '，', '。', '！', '？', '；', '：', '、', ',', '.', '!', '?', ';', ':', '…',
        ])
}

fn is_tiny_orphan(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || ends_with_punctuation(trimmed) {
        return false;
    }
    if trimmed.chars().any(cap_project::is_unspaced_script) {
        trimmed.chars().filter(|ch| !ch.is_whitespace()).count() <= MAX_ORPHAN_CJK_CHARS
    } else {
        trimmed.split_whitespace().count() <= MAX_ORPHAN_WORDS
    }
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
            let joined_duration = (next.slot_end - current.start).max(0.0);
            is_tiny_orphan(&current.text)
                && gap < MAX_MERGE_GAP_SECS
                && joined_chars <= MAX_MERGE_GROUP_CHARS
                && joined_duration <= MAX_MERGE_DURATION_SECS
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
    config: &TtsConfig,
    speech_rate: i32,
    auto_fit: bool,
    use_translated: bool,
    utterances: &[Utterance],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"capwise-ai-voice-sig-v2\0");
    hasher.update(config.provider_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.base_url.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.model.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.speaker.as_bytes());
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

fn cache_key(config: &TtsConfig, speech_rate: i32, text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"capwise-ai-voice-v2\0");
    hasher.update(config.provider_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.base_url.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.model.as_bytes());
    hasher.update(b"\0");
    hasher.update(config.speaker.as_bytes());
    hasher.update(b"\0");
    hasher.update(speech_rate.to_le_bytes());
    hasher.update(b"\0");
    hasher.update(text.as_bytes());
    format!("{:x}", hasher.finalize())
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
            return Err("Provider returned invalid audio data.".into());
        }
        let mut samples = tts_providers::pcm_bytes_to_f32(raw_pcm);
        let placed_start = utterance.start.max(cursor_sec);
        let raw_duration = samples.len() as f64 / sample_rate;

        if auto_fit && let Some(next) = utterances.get(index + 1) {
            let budget =
                (next.start - AUTO_FIT_GUARD_SECS - placed_start).max(MIN_SLOT_BUDGET_SECS);
            if raw_duration > budget {
                let speed = (raw_duration / budget).clamp(1.0, MAX_AUTO_FIT_SPEED);
                if speed > 1.01 {
                    samples = tts_providers::wsola_stretch_mono_24k(&samples, speed);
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

    let pcm_bytes = tts_providers::f32_to_pcm_bytes(&master);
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

fn write_wav_file(
    project: &Path,
    provider_id: &str,
    speaker: &str,
    wav_bytes: &[u8],
) -> Result<String, String> {
    let dir = ensure_ai_voice_dir(project, None)?;
    let tag = voice_path_tag(provider_id, speaker);
    let filename = format!("ai-voice-{tag}-{}.wav", uuid::Uuid::new_v4());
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

struct ApplyAiVoice {
    relative_path: String,
    track_name: String,
    start: f64,
    duration: f64,
    initial_gain_db: f32,
    next_lane: u32,
    provider_id: String,
    speaker: String,
    signature: String,
    mute_original_mic: bool,
    has_microphone: bool,
    mode: ApplyMode,
}

fn apply_ai_voice_to_project(
    project: &mut ProjectConfiguration,
    params: ApplyAiVoice,
) -> Option<(u32, bool)> {
    let ApplyAiVoice {
        relative_path,
        track_name,
        start,
        duration,
        initial_gain_db,
        next_lane,
        provider_id,
        speaker,
        signature,
        mute_original_mic,
        has_microphone,
        mode,
    } = params;
    let update_index = (mode == ApplyMode::UpdateCurrentTrack)
        .then(|| find_matching_ai_voice_index(project, &provider_id, &speaker))
        .flatten();
    let timeline: &mut TimelineConfiguration = project.timeline.as_mut()?;
    let (lane, updated_in_place) = if let Some(target_idx) = update_index {
        for (idx, seg) in timeline.audio_segments.iter_mut().enumerate() {
            if idx != target_idx && is_ai_voice_path(&seg.path) {
                seg.enabled = false;
            }
        }
        let seg = timeline.audio_segments.get_mut(target_idx)?;
        let lane = seg.track;
        seg.path = relative_path;
        seg.name = Some(track_name);
        seg.start = start;
        seg.end = start + duration;
        seg.trim_start = 0.0;
        seg.duration = Some(duration);
        seg.enabled = true;
        seg.fade_in = seg.fade_in.min(duration);
        seg.fade_out = seg.fade_out.min(duration);
        (lane, true)
    } else {
        for seg in &mut timeline.audio_segments {
            if is_ai_voice_path(&seg.path) {
                seg.enabled = false;
            }
        }
        let end = start + duration;
        let max_candidate = timeline
            .audio_segments
            .iter()
            .map(|seg| seg.track.saturating_add(1))
            .max()
            .unwrap_or(0)
            .max(next_lane);
        let lane = (0..=max_candidate)
            .find(|&candidate| {
                !timeline
                    .audio_segments
                    .iter()
                    .any(|seg| seg.track == candidate && seg.start < end && seg.end > start)
            })
            .unwrap_or(max_candidate);
        let mut segment: AudioTrackSegment = crate::editor_edits::default_audio_segment(
            start,
            end,
            lane,
            relative_path,
            track_name,
            Some(duration),
        );
        segment.volume_db = initial_gain_db;
        segment.enabled = true;
        crate::editor_edits::insert_audio_segment(timeline, segment);
        (lane, false)
    };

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
    project.audio.ai_voice_provider = Some(provider_id);
    project.audio.ai_voice_speaker = Some(speaker);
    project.audio.ai_voice_signature = Some(signature);
    Some((lane, updated_in_place))
}

fn toggle_ai_voice_track_in_project(
    project: &mut ProjectConfiguration,
    target_index: usize,
    mute_original_mic: bool,
    has_microphone: bool,
) -> Option<(u32, bool)> {
    let timeline = project.timeline.as_mut()?;
    let target = timeline.audio_segments.get(target_index)?;
    if !is_ai_voice_path(&target.path) {
        return None;
    }
    let lane = target.track;
    let enable = !target.enabled;
    if enable {
        for (idx, seg) in timeline.audio_segments.iter_mut().enumerate() {
            if is_ai_voice_path(&seg.path) {
                seg.enabled = idx == target_index;
            }
        }
        if has_microphone && mute_original_mic {
            if project.audio.replaced_mic_volume_db.is_none()
                && project.audio.mic_volume_db > MIC_MUTE_DB
            {
                project.audio.replaced_mic_volume_db = Some(project.audio.mic_volume_db);
            }
            project.audio.mic_volume_db = MIC_MUTE_DB;
        }
    } else {
        timeline.audio_segments[target_index].enabled = false;
        let any_enabled = timeline
            .audio_segments
            .iter()
            .any(|seg| seg.enabled && is_ai_voice_path(&seg.path));
        if !any_enabled {
            if let Some(previous_db) = project.audio.replaced_mic_volume_db.take()
                && previous_db.is_finite()
                && previous_db > MIC_MUTE_DB
            {
                project.audio.mic_volume_db = previous_db;
            } else if project.audio.mic_volume_db <= MIC_MUTE_DB {
                project.audio.mic_volume_db = 0.0;
            }
        }
    }
    Some((lane, enable))
}

fn restore_original_voice_in_project(project: &mut ProjectConfiguration) -> bool {
    let mut muted_any = false;
    if let Some(timeline) = project.timeline.as_mut() {
        for segment in &mut timeline.audio_segments {
            if is_ai_voice_path(&segment.path) && segment.enabled {
                segment.enabled = false;
                muted_any = true;
            }
        }
    }
    let mut restored_mic = false;
    if let Some(previous_db) = project.audio.replaced_mic_volume_db.take()
        && previous_db.is_finite()
        && previous_db > MIC_MUTE_DB
    {
        project.audio.mic_volume_db = previous_db;
        restored_mic = true;
    } else if project.audio.mic_volume_db <= MIC_MUTE_DB {
        project.audio.mic_volume_db = 0.0;
        restored_mic = true;
    }
    let cleared_sig = project.audio.ai_voice_signature.take().is_some();
    muted_any || restored_mic || cleared_sig
}

fn voice_tag(provider_id: &str, voice: &TtsVoice) -> String {
    if provider_id == "doubao" {
        let tag = match voice.id {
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
        };
        return tag.to_string();
    }
    let gender = match voice.gender {
        VoiceGender::Female => tr::editor::ai_voice::filter_female(),
        VoiceGender::Male => tr::editor::ai_voice::filter_male(),
    };
    let lang = match voice.language {
        VoiceLanguage::Chinese => "中文",
        VoiceLanguage::English => tr::editor::ai_voice::filter_english(),
    };
    format!("{lang} · {gender}")
}

fn matches_filter(voice: &TtsVoice, filter: VoiceFilter) -> bool {
    match filter {
        VoiceFilter::All => true,
        VoiceFilter::Female => voice.gender == VoiceGender::Female,
        VoiceFilter::Male => voice.gender == VoiceGender::Male,
        VoiceFilter::English => voice.language == VoiceLanguage::English,
    }
}

fn sample_text_for_voice(provider_id: &str, speaker: &str, utterances: &[Utterance]) -> String {
    let english_voice = tts_providers::provider(provider_id)
        .and_then(|spec| spec.voice(speaker))
        .is_some_and(|voice| voice.language == VoiceLanguage::English);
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
        sink.set_volume(0.85);
        sink.append(rodio::Decoder::new(Cursor::new(wav))?);
        while !sink.empty() && !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(25));
        }
        sink.stop();
        Ok(())
    };
    play().map_err(|error| format!("{} ({error})", tr::settings::speech::play_failed()))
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
        self.reveal_audio_sidebar(window, cx);
        self.audio_picker = None;
        self.audio_library.online.cancel_preview();
        self.library_audition = None;
        if project_has_ai_voice(&self.project) {
            self.sidebar.ai_voice.sync_from_project(&self.project);
        } else {
            let active = tts_providers::active_provider_id();
            self.sidebar
                .ai_voice
                .apply_provider_config(tts_providers::provider_config(active));
        }
        self.sidebar.ai_voice.open = true;
        self.sidebar.ai_voice.key_editor_open = false;
        self.sidebar.ai_voice.error = None;
        self.ensure_ai_voice_inputs(window, cx);
        self.sync_ai_voice_input_values(cx);
        self.ensure_ai_voice_credential(window, cx);
        self.invalidate_sidebar(cx);
        cx.notify();
    }

    fn ensure_ai_voice_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.key_input.is_none() {
            let input = cx.new(|cx| {
                let mut input = ui::TextInputState::single_line(window, cx);
                input.set_secret(true, cx);
                input.set_placeholder(tr::editor::ai_voice::key_placeholder());
                input
            });
            self.sidebar.ai_voice.key_input = Some(input);
        }
        if self.sidebar.ai_voice.base_url_input.is_none() {
            let input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
            self.sidebar.ai_voice.base_url_input = Some(input);
        }
        if self.sidebar.ai_voice.model_input.is_none() {
            let input = cx.new(|cx| ui::TextInputState::single_line(window, cx));
            self.sidebar.ai_voice.model_input = Some(input);
        }
        if self.sidebar.ai_voice.custom_voice_input.is_none() {
            let input = cx.new(|cx| {
                let mut input = ui::TextInputState::single_line(window, cx);
                input.set_placeholder(tr::editor::ai_voice::custom_voice_placeholder());
                input
            });
            self.sidebar.ai_voice.custom_voice_input = Some(input);
        }
    }

    fn sync_ai_voice_input_values(&mut self, cx: &mut Context<Self>) {
        let base_url = self.sidebar.ai_voice.base_url.clone();
        let model = self.sidebar.ai_voice.model.clone();
        let speaker = self.sidebar.ai_voice.selected_speaker.clone();
        if let Some(input) = self.sidebar.ai_voice.base_url_input.clone() {
            input.update(cx, |state, cx| state.set_text(base_url, cx));
        }
        if let Some(input) = self.sidebar.ai_voice.model_input.clone() {
            input.update(cx, |state, cx| state.set_text(model, cx));
        }
        if let Some(input) = self.sidebar.ai_voice.custom_voice_input.clone() {
            input.update(cx, |state, cx| state.set_text(speaker, cx));
        }
        if let Some(input) = self.sidebar.ai_voice.key_input.clone() {
            input.update(cx, |state, cx| state.set_text("", cx));
        }
    }

    fn select_ai_voice_provider(
        &mut self,
        provider_id: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.ai_voice.is_synthesizing() {
            return;
        }
        self.sidebar.ai_voice.stop_audition();
        let config = tts_providers::provider_config(provider_id);
        self.sidebar.ai_voice.apply_provider_config(config);
        self.sidebar.ai_voice.key_editor_open = false;
        self.ensure_ai_voice_inputs(window, cx);
        self.sync_ai_voice_input_values(cx);
        self.ensure_ai_voice_credential(window, cx);
        self.invalidate_sidebar(cx);
        cx.notify();
    }

    fn ensure_ai_voice_credential(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let provider_id = self.sidebar.ai_voice.provider_id.clone();
        let base_url = self.sidebar.ai_voice.base_url.clone();
        self.sidebar.ai_voice.credential = CredentialState::Checking;
        cx.spawn_in(window, async move |this, cx| {
            let source = gpui_tokio::Tokio::spawn(cx, async move {
                tokio::task::spawn_blocking(move || {
                    tts_providers::key_candidates(&provider_id, &base_url)
                        .into_iter()
                        .next()
                        .map(|(src, _)| src)
                })
                .await
                .ok()
                .flatten()
            })
            .await
            .ok()
            .flatten();
            let _ = this.update_in(cx, |this, _, cx| {
                this.sidebar.ai_voice.key_source = source;
                this.sidebar.ai_voice.credential = if source.is_some() {
                    CredentialState::Ready
                } else {
                    CredentialState::Missing
                };
                if source.is_none() {
                    this.sidebar.ai_voice.key_editor_open = true;
                }
                this.invalidate_sidebar(cx);
            });
        })
        .detach();
    }

    fn save_ai_voice_provider_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sidebar.ai_voice.saving_key {
            return;
        }
        let provider_id = self.sidebar.ai_voice.provider_id.clone();
        let typed_key = self
            .sidebar
            .ai_voice
            .key_input
            .as_ref()
            .map(|input| input.read(cx).text().trim().to_string())
            .unwrap_or_default();
        let base_url = self
            .sidebar
            .ai_voice
            .base_url_input
            .as_ref()
            .map(|input| input.read(cx).text().trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| self.sidebar.ai_voice.base_url.clone());
        let model = self
            .sidebar
            .ai_voice
            .model_input
            .as_ref()
            .map(|input| input.read(cx).text().trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| self.sidebar.ai_voice.model.clone());
        let speaker = self.sidebar.ai_voice.selected_speaker.clone();

        if provider_id != "custom" && typed_key.is_empty() && !self.sidebar.ai_voice.is_ready() {
            self.sidebar.ai_voice.key_notice =
                Some(Err(tr::settings::speech::key_required().to_string()));
            self.invalidate_sidebar(cx);
            return;
        }

        let config = TtsConfig {
            provider_id: provider_id.clone(),
            base_url: base_url.clone(),
            model: model.clone(),
            speaker,
        };
        self.sidebar.ai_voice.saving_key = true;
        self.sidebar.ai_voice.key_notice = None;
        self.invalidate_sidebar(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = gpui_tokio::Tokio::spawn(cx, async move {
                tokio::task::spawn_blocking(move || {
                    let key_opt = (!typed_key.is_empty()).then_some(typed_key.as_str());
                    tts_providers::save_provider_config(&config, key_opt)?;
                    let source = tts_providers::key_candidates(&provider_id, &base_url)
                        .into_iter()
                        .next()
                        .map(|(src, _)| src);
                    Ok::<_, String>((base_url, model, source))
                })
                .await
                .map_err(|error| error.to_string())?
            })
            .await
            .unwrap_or_else(|error| Err(error.to_string()));
            let _ = this.update_in(cx, |this, _, cx| {
                this.sidebar.ai_voice.saving_key = false;
                match result {
                    Ok((saved_url, saved_model, source)) => {
                        this.sidebar.ai_voice.base_url = saved_url;
                        this.sidebar.ai_voice.model = saved_model;
                        this.sidebar.ai_voice.key_source = source;
                        this.sidebar.ai_voice.credential = if source.is_some() {
                            CredentialState::Ready
                        } else {
                            CredentialState::Missing
                        };
                        this.sidebar.ai_voice.key_editor_open = source.is_none();
                        this.sidebar.ai_voice.key_notice =
                            Some(Ok(tr::editor::ai_voice::key_saved()));
                        this.sidebar.ai_voice.error = None;
                        if let Some(input) = this.sidebar.ai_voice.key_input.clone() {
                            input.update(cx, |state, cx| state.set_text("", cx));
                        }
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
        let provider_id = self.sidebar.ai_voice.provider_id.clone();
        let same_active = self
            .sidebar
            .ai_voice
            .audition
            .as_ref()
            .is_some_and(|handle| handle.provider_id == provider_id && handle.speaker == speaker);
        self.sidebar.ai_voice.stop_audition();
        if same_active {
            self.invalidate_sidebar(cx);
            return;
        }
        self.stop_playback(cx);
        self.library_audition = None;
        self.audio_library.online.cancel_preview();
        self.sidebar.ai_voice.selected_speaker = speaker.clone();
        self.sidebar.ai_voice.error = None;
        if !self.sidebar.ai_voice.is_ready() {
            self.sidebar.ai_voice.key_editor_open = true;
            self.ensure_ai_voice_inputs(window, cx);
            if let Some(input) = &self.sidebar.ai_voice.key_input {
                window.focus(&input.read(cx).focus_handle(), cx);
            }
            self.sidebar.ai_voice.key_notice =
                Some(Err(tr::settings::speech::key_required().to_string()));
            self.invalidate_sidebar(cx);
            return;
        }

        let utterances = project_utterances(&self.project, self.sidebar.ai_voice.use_translated);
        let sample_text = sample_text_for_voice(&provider_id, &speaker, &utterances);
        let config = TtsConfig {
            provider_id: provider_id.clone(),
            base_url: self.sidebar.ai_voice.base_url.clone(),
            model: self.sidebar.ai_voice.model.clone(),
            speaker: speaker.clone(),
        };
        let speech_rate = self.sidebar.ai_voice.speech_rate;
        let mem_key = cache_key(&config, speech_rate, &sample_text);
        let cached = self.sidebar.ai_voice.audition_cache.get(&mem_key).cloned();

        self.sidebar.ai_voice.audition_generation =
            self.sidebar.ai_voice.audition_generation.wrapping_add(1);
        let generation = self.sidebar.ai_voice.audition_generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_worker = cancel.clone();
        self.sidebar.ai_voice.audition = Some(AuditionHandle {
            provider_id,
            speaker,
            loading: cached.is_none(),
            cancel,
            generation,
        });
        self.invalidate_sidebar(cx);

        cx.spawn_in(window, async move |this, cx| {
            let synth_result = if let Some(wav) = cached {
                Ok(wav)
            } else {
                let fetched = gpui_tokio::Tokio::spawn(cx, async move {
                    let audio =
                        tts_providers::synthesize_tts(&config, &sample_text, speech_rate, None)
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

            let _ = this.update_in(cx, |this, window, cx| {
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
                    if speech::is_auth_or_permission_error(&error) {
                        this.sidebar.ai_voice.key_editor_open = true;
                    }
                    this.show_notice(error.clone(), window, cx);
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

    fn start_ai_voice_synthesis(
        &mut self,
        mode: ApplyMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.ai_voice.is_synthesizing() || self.busy_reason().is_some() {
            return;
        }
        if !self.sidebar.ai_voice.is_ready() {
            self.sidebar.ai_voice.key_editor_open = true;
            self.ensure_ai_voice_inputs(window, cx);
            if let Some(input) = &self.sidebar.ai_voice.key_input {
                window.focus(&input.read(cx).focus_handle(), cx);
            }
            self.sidebar.ai_voice.key_notice =
                Some(Err(tr::settings::speech::key_required().to_string()));
            self.ensure_ai_voice_credential(window, cx);
            self.invalidate_sidebar(cx);
            return;
        }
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

        let config = self.sidebar.ai_voice.config();
        let speech_rate = self.sidebar.ai_voice.speech_rate;
        let auto_fit = self.sidebar.ai_voice.auto_fit;
        let mute_original_mic = self.sidebar.ai_voice.mute_original_mic;
        let use_translated =
            self.sidebar.ai_voice.use_translated && project_has_translations(&self.project);
        let signature =
            compute_signature(&config, speech_rate, auto_fit, use_translated, &utterances);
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
        let worker_config = config.clone();
        let worker_project = project_path.clone();
        let worker = gpui_tokio::Tokio::spawn(cx, async move {
            let provider_id = worker_config.provider_id.clone();
            let base_url = worker_config.base_url.clone();
            let candidates = Arc::new(
                tokio::task::spawn_blocking(move || {
                    tts_providers::key_candidates(&provider_id, &base_url)
                })
                .await
                .map_err(|error| error.to_string())?,
            );
            if candidates.is_empty() {
                return Err(tr::settings::speech::key_required().to_string());
            }
            let winning_key = Arc::new(tokio::sync::RwLock::new(None::<String>));
            let cache_dir = ensure_ai_voice_dir(&worker_project, Some(CACHE_DIR_NAME))?;
            let mut results: Vec<Option<Vec<u8>>> = vec![None; total];
            let mut pending = (0..total).collect::<std::collections::VecDeque<_>>();
            let mut running = FuturesUnordered::new();
            let mut completed = 0usize;

            let spawn_job = |index: usize,
                             utterance: Utterance,
                             cfg: TtsConfig,
                             candidates: Arc<Vec<(KeySource, String)>>,
                             winning_key: Arc<tokio::sync::RwLock<Option<String>>>,
                             cache_dir: PathBuf,
                             cancel: Arc<AtomicBool>| async move {
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled".to_string());
                }
                let key_hash = cache_key(&cfg, speech_rate, &utterance.text);
                let cache_path = cache_dir.join(format!("{key_hash}.pcm"));
                if let Some(cached_pcm) = read_cached_pcm(&cache_path) {
                    return Ok((index, cached_pcm));
                }
                let known_key = winning_key.read().await.clone();
                let pcm = if let Some(key) = known_key {
                    tts_providers::synthesize_with_known_key(
                        &cfg,
                        &key,
                        &utterance.text,
                        speech_rate,
                    )
                    .await?
                    .pcm
                } else {
                    let (audio, used_key) = tts_providers::synthesize_tts_with_candidates(
                        &cfg,
                        &candidates,
                        &utterance.text,
                        speech_rate,
                    )
                    .await?;
                    let mut guard = winning_key.write().await;
                    if guard.is_none() {
                        *guard = Some(used_key);
                    }
                    audio.pcm
                };
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled".to_string());
                }
                write_cached_pcm(&cache_dir, &cache_path, &pcm);
                Ok((index, pcm))
            };

            while running.len() < SYNTHESIS_CONCURRENCY
                && let Some(index) = pending.pop_front()
            {
                running.push(spawn_job(
                    index,
                    utterances[index].clone(),
                    worker_config.clone(),
                    candidates.clone(),
                    winning_key.clone(),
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
                        worker_config.clone(),
                        candidates.clone(),
                        winning_key.clone(),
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
            let rel_path = write_wav_file(
                &worker_project,
                &worker_config.provider_id,
                &worker_config.speaker,
                &assembled.wav_bytes,
            )?;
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
                        let voice_name =
                            tts_providers::voice_display_name(&config.provider_id, &config.speaker);
                        let full_voice_label = format!(
                            "{} · {voice_name}",
                            tts_providers::provider_label(&config.provider_id)
                        );
                        let track_name =
                            tr::editor::ai_voice::track_name(&full_voice_label).to_string();
                        let duration = assembled.duration.max(0.1);
                        let has_microphone =
                            this.summary().is_some_and(|summary| summary.has_microphone);
                        let next_lane = this.tracks.audio;
                        let record = crate::editor_audio::record_audio_asset(
                            &this.project_path,
                            &rel_path,
                            &track_name,
                        );
                        let mut outcome = None;
                        let committed = this.edit_timeline_project(
                            |project| {
                                outcome = apply_ai_voice_to_project(
                                    project,
                                    ApplyAiVoice {
                                        relative_path: rel_path.clone(),
                                        track_name: track_name.clone(),
                                        start: assembled.start,
                                        duration,
                                        initial_gain_db: assembled.initial_gain_db,
                                        next_lane,
                                        provider_id: config.provider_id.clone(),
                                        speaker: config.speaker.clone(),
                                        signature: signature.clone(),
                                        mute_original_mic,
                                        has_microphone,
                                        mode,
                                    },
                                );
                                outcome.is_some()
                            },
                            window,
                            cx,
                        );
                        if committed {
                            let _ = tts_providers::save_voice(&config.provider_id, &config.speaker);
                            let _ = ai_store::set_endpoint(
                                Kind::Tts,
                                &config.provider_id,
                                &Endpoint {
                                    base_url: config.base_url.clone(),
                                    model: config.model.clone(),
                                },
                            );
                            if config.provider_id == "doubao"
                                && let Ok(value) = serde_json::to_value(speech::Settings {
                                    resource_id: config.model.clone(),
                                    speaker: config.speaker.clone(),
                                })
                            {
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
                            if let Some((lane, updated_in_place)) = outcome {
                                this.reveal_timeline_row(TrackKind::Audio, lane, cx);
                                let notice = if updated_in_place {
                                    tr::editor::ai_voice::updated_notice(&full_voice_label)
                                } else {
                                    tr::editor::ai_voice::applied_notice(&full_voice_label)
                                };
                                this.show_notice(notice, window, cx);
                            }
                        } else {
                            this.sidebar.ai_voice.error =
                                Some(tr::editor::ai_voice::need_captions_hint().into());
                        }
                    }
                    Ok(None) => {}
                    Err(error) => {
                        if speech::is_auth_or_permission_error(&error) {
                            this.sidebar.ai_voice.key_editor_open = true;
                        }
                        this.show_notice(error.clone(), window, cx);
                        this.sidebar.ai_voice.error = Some(error);
                    }
                }
                this.invalidate_sidebar(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_ai_voice_track_active(
        &mut self,
        target_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sidebar.ai_voice.is_synthesizing() {
            return;
        }
        self.sidebar.ai_voice.stop_audition();
        self.stop_playback(cx);
        let mute_original_mic = self.sidebar.ai_voice.mute_original_mic;
        let has_microphone = self.summary().is_some_and(|summary| summary.has_microphone);
        let mut outcome = None;
        let changed = self.edit_timeline_project(
            |project| {
                outcome = toggle_ai_voice_track_in_project(
                    project,
                    target_index,
                    mute_original_mic,
                    has_microphone,
                );
                outcome.is_some()
            },
            window,
            cx,
        );
        if changed && let Some((lane, enabled)) = outcome {
            if enabled {
                self.reveal_timeline_row(TrackKind::Audio, lane, cx);
            } else if !project_has_ai_voice(&self.project) {
                self.show_notice(tr::editor::ai_voice::restored_notice(), window, cx);
            }
        }
        self.invalidate_sidebar(cx);
        cx.notify();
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
        let config = self.sidebar.ai_voice.config();
        let use_translated =
            self.sidebar.ai_voice.use_translated && project_has_translations(&self.project);
        let current_sig = compute_signature(
            &config,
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
        let active_provider = self
            .project
            .audio
            .ai_voice_provider
            .as_deref()
            .unwrap_or(tts_providers::active_provider_id());
        let active_voice_name = self
            .project
            .audio
            .ai_voice_speaker
            .as_deref()
            .map(|spk| tts_providers::voice_display_name(active_provider, spk))
            .unwrap_or_else(|| {
                tts_providers::voice_display_name(&state.provider_id, &state.selected_speaker)
            });
        let accent = Hsla::from(theme.editor.accent);
        let card_border = Hsla::from(theme.editor.line);
        let card_bg = Hsla::from(theme.editor.card);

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
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(Hsla::from(theme.editor.text_2))
                            .child(tts_providers::provider_label(
                                tts_providers::active_provider_id(),
                            )),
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
                    .label(if project_has_any_ai_voice(&self.project) {
                        tr::editor::ai_voice::panel_change_voice()
                    } else {
                        tr::editor::ai_voice::open_action()
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_ai_voice_panel(window, cx);
                    })),
            )
        };
        summary_card.child(actions).into_any_element()
    }

    pub(crate) fn render_ai_voice_workspace(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        let state = &self.sidebar.ai_voice;
        let spec =
            tts_providers::provider(&state.provider_id).unwrap_or(&tts_providers::PROVIDERS[0]);
        let has_active = project_has_ai_voice(&self.project);
        let utterances = project_utterances(&self.project, state.use_translated);
        let has_captions = !utterances.is_empty();
        let has_translations = project_has_translations(&self.project);
        let has_audio = self
            .summary()
            .is_some_and(|summary| summary.has_microphone || summary.has_system_audio);
        let has_microphone = self.summary().is_some_and(|summary| summary.has_microphone);
        let synthesizing = state.synthesis.is_some();
        let needs_update = self.ai_voice_needs_update();
        let key_ready = state.is_ready();
        let trans_snapshot = transcription::ui_snapshot(&self.project_path);

        let accent = Hsla::from(theme.editor.accent);
        let line = Hsla::from(theme.editor.line);
        let text_1 = Hsla::from(theme.editor.text_1);
        let text_2 = Hsla::from(theme.editor.text_2);
        let ctl_bg = Hsla::from(theme.editor.ctl);

        let duration_secs = utterances
            .last()
            .map(|last| (last.slot_end - utterances[0].start).max(0.0))
            .unwrap_or(0.0);

        let mut header_zone = div()
            .flex_none()
            .px(px(16.))
            .pt(px(12.))
            .pb(px(8.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .border_b_1()
            .border_color(line)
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
                            .gap(px(7.))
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
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(text_1)
                                    .truncate()
                                    .child(tr::editor::ai_voice::title()),
                            )
                            .when(has_captions, |row| {
                                row.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(text_2)
                                        .truncate()
                                        .child(format!(
                                            "{} 句 · {}",
                                            utterances.len(),
                                            workbench_time(duration_secs)
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .child(
                                ui::EditorButton::plain(&theme, "ai-voice-open-settings-top")
                                    .width(px(26.))
                                    .height(px(26.))
                                    .left_icon("icons/settings-2.svg")
                                    .icon_size(px(13.))
                                    .tooltip(&theme, tr::editor::ai_voice::open_speech_settings())
                                    .on_click(|_, _, cx| {
                                        cx.defer(|cx| {
                                            crate::app_windows::open_ai_settings(
                                                crate::settings_ai::AiTab::Narration,
                                                cx,
                                            )
                                        });
                                    }),
                            )
                            .child(
                                ui::EditorButton::plain(&theme, "ai-voice-collapse")
                                    .filled(&theme)
                                    .padding_x(px(10.))
                                    .height(px(26.))
                                    .text_size(px(12.))
                                    .label(tr::editor::audio::library::done())
                                    .disabled(synthesizing)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar.ai_voice.close();
                                        this.invalidate_sidebar(cx);
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("ai-voice-provider-toggle")
                            .flex_1()
                            .min_w_0()
                            .h(px(30.))
                            .px(px(10.))
                            .rounded(px(7.))
                            .bg(ctl_bg)
                            .border_1()
                            .border_color(if state.provider_menu_open {
                                accent.opacity(0.6)
                            } else {
                                line
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.))
                            .cursor_pointer()
                            .hover(|style| style.bg(Hsla::from(theme.editor.ctl_hover)))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar.ai_voice.provider_menu_open =
                                    !this.sidebar.ai_voice.provider_menu_open;
                                this.invalidate_sidebar(cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.))
                                    .min_w_0()
                                    .child(div().size(px(7.)).flex_none().rounded_full().bg(
                                        if key_ready {
                                            Hsla::from(gpui::rgb(0x22c55e))
                                        } else {
                                            text_2.opacity(0.45)
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(text_1)
                                            .truncate()
                                            .child(spec.display_name),
                                    ),
                            )
                            .child(
                                svg()
                                    .path(if state.provider_menu_open {
                                        "icons/chevron-up.svg"
                                    } else {
                                        "icons/chevron-down.svg"
                                    })
                                    .size(px(12.))
                                    .flex_none()
                                    .text_color(text_2),
                            ),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-toggle-key-editor")
                            .outlined(&theme)
                            .height(px(30.))
                            .padding_x(px(10.))
                            .text_size(px(12.))
                            .label(if key_ready {
                                tr::editor::ai_voice::manage_key()
                            } else {
                                tr::editor::ai_voice::configure_key()
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.ensure_ai_voice_inputs(window, cx);
                                this.sidebar.ai_voice.key_editor_open =
                                    !this.sidebar.ai_voice.key_editor_open;
                                this.sidebar.ai_voice.provider_menu_open = false;
                                if this.sidebar.ai_voice.key_editor_open {
                                    this.sync_ai_voice_input_values(cx);
                                }
                                this.invalidate_sidebar(cx);
                            })),
                    ),
            );

        if state.provider_menu_open {
            let mut menu = div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .p(px(4.))
                .rounded(px(8.))
                .bg(Hsla::from(theme.editor.card))
                .border_1()
                .border_color(line);
            for item in tts_providers::PROVIDERS {
                let selected = item.id == state.provider_id;
                let ready = tts_providers::is_provider_ready(item.id);
                let item_id = item.id;
                menu = menu.child(
                    div()
                        .id(SharedString::from(format!("ai-voice-provider-{item_id}")))
                        .h(px(30.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .cursor_pointer()
                        .bg(if selected {
                            accent.opacity(0.12)
                        } else {
                            gpui::transparent_black()
                        })
                        .when(!selected, |row| {
                            row.hover(|style| style.bg(Hsla::from(theme.editor.ctl_hover)))
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.select_ai_voice_provider(item_id, window, cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .child(div().size(px(6.)).flex_none().rounded_full().bg(if ready {
                                    Hsla::from(gpui::rgb(0x22c55e))
                                } else {
                                    text_2.opacity(0.35)
                                }))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(text_1)
                                        .truncate()
                                        .child(item.display_name),
                                ),
                        )
                        .when(selected, |row| {
                            row.child(
                                svg()
                                    .path("icons/check.svg")
                                    .size(px(12.))
                                    .flex_none()
                                    .text_color(accent),
                            )
                        }),
                );
            }
            header_zone = header_zone.child(menu);
        }

        if state.key_editor_open {
            let mut key_card = div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(8.))
                .rounded(px(8.))
                .bg(ctl_bg)
                .border_1()
                .border_color(line);
            if let Some(input) = &state.key_input {
                input.update(cx, |s, cx| s.set_disabled(state.saving_key, cx));
                key_card = key_card.child(
                    ui::TextInput::plain(&theme, "ai-voice-key-input", input)
                        .height(px(28.))
                        .text_size(px(12.)),
                );
            }
            if state.provider_id == "custom" {
                if let Some(input) = &state.base_url_input {
                    input.update(cx, |s, cx| {
                        s.set_placeholder("http://127.0.0.1:8880/v1");
                        s.set_disabled(state.saving_key, cx);
                    });
                    key_card = key_card.child(
                        ui::TextInput::plain(&theme, "ai-voice-base-url-input", input)
                            .height(px(28.))
                            .text_size(px(12.)),
                    );
                }
                if let Some(input) = &state.model_input {
                    input.update(cx, |s, cx| {
                        s.set_placeholder("tts-1");
                        s.set_disabled(state.saving_key, cx);
                    });
                    key_card = key_card.child(
                        ui::TextInput::plain(&theme, "ai-voice-model-input", input)
                            .height(px(28.))
                            .text_size(px(12.)),
                    );
                }
            }
            let mut key_actions = div().flex().gap(px(6.)).child(
                ui::EditorButton::plain(&theme, "ai-voice-key-save")
                    .filled(&theme)
                    .grow()
                    .height(px(28.))
                    .text_size(px(12.))
                    .label(if state.saving_key {
                        tr::editor::ai_voice::key_saving()
                    } else {
                        tr::editor::ai_voice::key_save()
                    })
                    .disabled(state.saving_key)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.save_ai_voice_provider_settings(window, cx);
                    })),
            );
            if let Some(url) = spec.key_url {
                key_actions = key_actions.child(
                    ui::EditorButton::plain(&theme, "ai-voice-get-key")
                        .outlined(&theme)
                        .height(px(28.))
                        .text_size(px(12.))
                        .left_icon("icons/arrow-up-right.svg")
                        .icon_size(px(11.))
                        .label(tr::settings::ai::get_key())
                        .on_click(move |_, _, cx| cx.open_url(url)),
                );
            }
            key_card = key_card.child(key_actions);
            if let Some(notice) = &state.key_notice {
                let (text, color) = match notice {
                    Ok(message) => (*message, text_2),
                    Err(message) => (message.as_str(), Hsla::from(theme.red_11)),
                };
                key_card = key_card.child(
                    div()
                        .text_size(px(11.))
                        .text_color(color)
                        .child(text.to_string()),
                );
            }
            header_zone = header_zone.child(key_card);
        }

        if let Some(error) = &state.error {
            header_zone = header_zone.child(
                div()
                    .px(px(8.))
                    .py(px(6.))
                    .rounded(px(7.))
                    .bg(Hsla::from(theme.red_3))
                    .border_1()
                    .border_color(Hsla::from(theme.red_9).opacity(0.45))
                    .text_size(px(11.))
                    .text_color(Hsla::from(theme.red_11))
                    .child(error.clone()),
            );
        } else if needs_update && !synthesizing {
            header_zone = header_zone.child(
                div()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(7.))
                    .bg(Hsla::from(theme.amber_3))
                    .border_1()
                    .border_color(Hsla::from(theme.amber_6).opacity(0.5))
                    .text_size(px(11.))
                    .text_color(Hsla::from(theme.amber_11))
                    .child(tr::editor::ai_voice::out_of_sync_hint()),
            );
        }

        if has_captions && has_translations {
            header_zone = header_zone.child(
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
                .stretch()
                .text_size(px(11.))
                .item_height(px(24.))
                .on_select(cx.listener(|this, index: &usize, _, cx| {
                    this.sidebar.ai_voice.use_translated = *index == 1;
                    this.invalidate_sidebar(cx);
                })),
            );
        }

        let filters = [
            (VoiceFilter::All, tr::editor::ai_voice::filter_all()),
            (VoiceFilter::Female, tr::editor::ai_voice::filter_female()),
            (VoiceFilter::Male, tr::editor::ai_voice::filter_male()),
            (VoiceFilter::English, tr::editor::ai_voice::filter_english()),
        ];
        header_zone = header_zone.child(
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
            .item_height(px(26.))
            .on_select(cx.listener(move |this, index: &usize, _, cx| {
                if let Some((filter, _)) = filters.get(*index) {
                    this.sidebar.ai_voice.filter = *filter;
                    this.invalidate_sidebar(cx);
                }
            })),
        );

        let mut list_zone = div()
            .id("ai-voice-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(12.))
            .py(px(6.))
            .flex()
            .flex_col()
            .gap(px(3.));

        let ai_tracks: Vec<(usize, String, bool)> = self
            .project
            .timeline
            .as_ref()
            .map(|timeline| {
                timeline
                    .audio_segments
                    .iter()
                    .enumerate()
                    .filter(|(_, seg)| is_ai_voice_path(&seg.path))
                    .map(|(index, seg)| {
                        let name = seg
                            .name
                            .clone()
                            .filter(|n| !n.is_empty())
                            .unwrap_or_else(|| tr::editor::ai_voice::title().to_string());
                        (index, name, seg.enabled)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if !ai_tracks.is_empty() {
            let mut tracks_card = div()
                .mb(px(4.))
                .p(px(8.))
                .rounded(px(8.))
                .bg(ctl_bg.opacity(0.65))
                .border_1()
                .border_color(line)
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(text_2)
                                .child(tr::editor::ai_voice::tracks_label()),
                        )
                        .when(has_active, |row| {
                            row.child(
                                ui::EditorButton::plain(&theme, "ai-voice-restore-top")
                                    .outlined(&theme)
                                    .height(px(22.))
                                    .padding_x(px(8.))
                                    .text_size(px(11.))
                                    .left_icon("icons/rotate-ccw.svg")
                                    .icon_size(px(11.))
                                    .label(tr::editor::ai_voice::restore_original())
                                    .disabled(synthesizing)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.restore_original_voice(window, cx);
                                    })),
                            )
                        }),
                );
            for (index, name, enabled) in ai_tracks {
                tracks_card = tracks_card.child(
                    div()
                        .id(SharedString::from(format!("ai-voice-track-toggle-{index}")))
                        .h(px(30.))
                        .px(px(8.))
                        .rounded(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .bg(if enabled {
                            accent.opacity(0.12)
                        } else {
                            gpui::transparent_black()
                        })
                        .border_1()
                        .border_color(if enabled {
                            accent.opacity(0.45)
                        } else {
                            gpui::transparent_black()
                        })
                        .when(!synthesizing, |row| {
                            row.cursor_pointer()
                                .when(!enabled, |row| {
                                    row.hover(|style| style.bg(Hsla::from(theme.editor.ctl_hover)))
                                })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.toggle_ai_voice_track_active(index, window, cx);
                                }))
                        })
                        .child(
                            svg()
                                .path(if enabled {
                                    "icons/volume-2.svg"
                                } else {
                                    "icons/volume-x.svg"
                                })
                                .size(px(13.))
                                .flex_none()
                                .text_color(if enabled { accent } else { text_2 }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(if enabled { text_1 } else { text_2 })
                                .truncate()
                                .child(name),
                        ),
                );
            }
            list_zone = list_zone.child(tracks_card);
        }

        if !has_captions {
            let mut empty_card = div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(12.))
                .rounded(px(8.))
                .bg(ctl_bg)
                .border_1()
                .border_color(line);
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
                                .text_color(text_2)
                                .child(tr::editor::ai_voice::transcribing_wait()),
                        ),
                );
            } else {
                empty_card = empty_card.child(
                    div()
                        .text_size(px(12.))
                        .text_color(text_2)
                        .child(tr::editor::ai_voice::need_captions_hint()),
                );
                let model = self.selected_caption_model();
                let downloaded = trans_snapshot.downloaded.contains(model.name);
                if has_audio && downloaded {
                    empty_card = empty_card.child(
                        ui::EditorButton::plain(&theme, "ai-voice-transcribe-first")
                            .filled(&theme)
                            .height(px(30.))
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
                        .height(px(28.))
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
            list_zone = list_zone.child(empty_card);
        }

        for voice in spec
            .voices
            .iter()
            .filter(|voice| matches_filter(voice, state.filter))
        {
            let selected = state.selected_speaker == voice.id;
            list_zone = list_zone.child(self.render_ai_voice_row(
                VoiceRow {
                    speaker_id: voice.id,
                    name: voice.name,
                    tag: voice_tag(spec.id, voice),
                    selected,
                    synthesizing,
                },
                cx,
            ));
        }

        let mut custom_box = div()
            .mt(px(4.))
            .p(px(6.))
            .rounded(px(8.))
            .bg(ctl_bg.opacity(0.6))
            .border_1()
            .border_color(line)
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .id("ai-voice-custom-toggle")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.))
                    .text_color(text_2)
                    .hover(|style| style.text_color(text_1))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.ensure_ai_voice_inputs(window, cx);
                        this.sidebar.ai_voice.custom_voice_open =
                            !this.sidebar.ai_voice.custom_voice_open;
                        this.invalidate_sidebar(cx);
                    }))
                    .child(tr::editor::ai_voice::custom_voice_tag())
                    .child(
                        svg()
                            .path(if state.custom_voice_open {
                                "icons/chevron-up.svg"
                            } else {
                                "icons/chevron-down.svg"
                            })
                            .size(px(11.))
                            .text_color(text_2),
                    ),
            );
        if state.custom_voice_open
            && let Some(input) = &state.custom_voice_input
        {
            let current_custom = input.read(cx).text().trim().to_string();
            let preview_id = if current_custom.is_empty() {
                state.selected_speaker.clone()
            } else {
                current_custom.clone()
            };
            custom_box = custom_box.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        div().flex_1().min_w_0().child(
                            ui::TextInput::plain(&theme, "ai-voice-custom-input", input)
                                .height(px(26.))
                                .text_size(px(12.)),
                        ),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-custom-use")
                            .outlined(&theme)
                            .height(px(26.))
                            .padding_x(px(8.))
                            .text_size(px(11.))
                            .label(tr::editor::ai_voice::custom_voice_apply())
                            .disabled(synthesizing || current_custom.is_empty())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let typed = this
                                    .sidebar
                                    .ai_voice
                                    .custom_voice_input
                                    .as_ref()
                                    .map(|i| i.read(cx).text().trim().to_string())
                                    .unwrap_or_default();
                                if !typed.is_empty() {
                                    this.toggle_ai_voice_audition(typed, window, cx);
                                } else if !preview_id.is_empty() {
                                    this.toggle_ai_voice_audition(preview_id.clone(), window, cx);
                                }
                            })),
                    ),
            );
        }
        list_zone = list_zone.child(custom_box);

        let auto_fit = state.auto_fit;
        let mute_mic = state.mute_original_mic;
        let mut footer_zone = div()
            .flex_none()
            .px(px(16.))
            .pt(px(10.))
            .pb(px(14.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .border_t_1()
            .border_color(line)
            .bg(Hsla::from(theme.editor.card))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .text_color(text_2)
                            .child(tr::editor::ai_voice::speed_label()),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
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
                            .text_size(px(11.))
                            .item_height(px(24.))
                            .on_select(cx.listener(
                                |this, index: &usize, _, cx| {
                                    if let Some(&(rate, _)) = SPEED_PRESETS.get(*index) {
                                        this.sidebar.ai_voice.speech_rate = rate;
                                        this.sidebar.ai_voice.stop_audition();
                                        this.invalidate_sidebar(cx);
                                    }
                                },
                            )),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        div()
                            .id("ai-voice-auto-fit-row")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .tooltip_show_delay(ui::TOOLTIP_SHOW_DELAY)
                            .tooltip(move |_, cx| {
                                ui::Tooltip::new(&theme, tr::editor::ai_voice::auto_fit_tooltip())
                                    .view(cx)
                            })
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(text_2)
                                    .child(tr::editor::ai_voice::auto_fit_short()),
                            )
                            .child(
                                ui::Toggle::plain(&theme, "ai-voice-auto-fit", auto_fit)
                                    .disabled(&theme, synthesizing)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.sidebar.ai_voice.auto_fit =
                                            !this.sidebar.ai_voice.auto_fit;
                                        this.invalidate_sidebar(cx);
                                    })),
                            ),
                    )
                    .when(has_microphone, |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(text_2)
                                        .child(tr::editor::ai_voice::mute_mic_short()),
                                )
                                .child(
                                    ui::Toggle::plain(&theme, "ai-voice-mute-mic", mute_mic)
                                        .disabled(&theme, synthesizing)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.sidebar.ai_voice.mute_original_mic =
                                                !this.sidebar.ai_voice.mute_original_mic;
                                            this.invalidate_sidebar(cx);
                                        })),
                                ),
                        )
                    }),
            );

        if let Some(progress) = &state.synthesis {
            let fraction = if progress.total == 0 {
                0.0
            } else {
                progress.done as f32 / progress.total as f32
            };
            footer_zone = footer_zone.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .p(px(8.))
                    .rounded(px(8.))
                    .bg(ctl_bg)
                    .border_1()
                    .border_color(line)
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
                                    .gap(px(6.))
                                    .min_w_0()
                                    .child(
                                        ui::CircularProgress::new(
                                            px(13.),
                                            px(2.),
                                            Hsla::from(theme.editor.ctl_active),
                                            accent,
                                        )
                                        .indeterminate(),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(text_1)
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
                                    .height(px(24.))
                                    .text_size(px(11.))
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
                            .h(px(4.))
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
            let can_generate = has_captions && self.busy_reason().is_none();
            let has_matching_track = find_matching_ai_voice_index(
                &self.project,
                &state.provider_id,
                &state.selected_speaker,
            )
            .is_some();
            let action_row = if has_matching_track {
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-update-current")
                            .filled(&theme)
                            .grow()
                            .height(px(36.))
                            .left_icon("icons/refresh-cw.svg")
                            .icon_size(px(13.))
                            .label(tr::editor::ai_voice::apply_update())
                            .disabled(!can_generate)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_ai_voice_synthesis(
                                    ApplyMode::UpdateCurrentTrack,
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        ui::EditorButton::plain(&theme, "ai-voice-apply-new")
                            .outlined(&theme)
                            .grow()
                            .height(px(36.))
                            .left_icon("icons/plus.svg")
                            .icon_size(px(13.))
                            .label(tr::editor::ai_voice::apply_new_track())
                            .disabled(!can_generate)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_ai_voice_synthesis(ApplyMode::NewTrack, window, cx);
                            })),
                    )
            } else {
                let mut row = div().flex().gap(px(8.)).child(
                    ui::EditorButton::plain(&theme, "ai-voice-apply")
                        .filled(&theme)
                        .grow()
                        .height(px(36.))
                        .left_icon("icons/volume-2.svg")
                        .icon_size(px(14.))
                        .label(tr::editor::ai_voice::apply_replace())
                        .disabled(!can_generate)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.start_ai_voice_synthesis(ApplyMode::NewTrack, window, cx);
                        })),
                );
                if has_active {
                    row = row.child(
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
                row
            };
            footer_zone = footer_zone.child(action_row);
        }

        div()
            .id("ai-voice-panel")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .h_full()
            .child(header_zone)
            .child(list_zone)
            .child(footer_zone)
            .into_any_element()
    }

    fn render_ai_voice_row(&self, row: VoiceRow<'_>, cx: &mut Context<Self>) -> gpui::AnyElement {
        let VoiceRow {
            speaker_id,
            name,
            tag,
            selected,
            synthesizing,
        } = row;
        let theme = self.theme;
        let accent = Hsla::from(theme.editor.accent);
        let audition = self.sidebar.ai_voice.audition.as_ref().filter(|handle| {
            handle.provider_id == self.sidebar.ai_voice.provider_id && handle.speaker == speaker_id
        });
        let is_loading = audition.is_some_and(|handle| handle.loading);
        let is_playing = audition.is_some_and(|handle| !handle.loading);
        let key_ready = self.sidebar.ai_voice.is_ready();
        let row_id = SharedString::from(format!("ai-voice-row-{speaker_id}"));
        let play_id = SharedString::from(format!("ai-voice-play-{speaker_id}"));
        let speaker_for_row = speaker_id.to_string();
        let speaker_for_play = speaker_id.to_string();

        let play_control = div()
            .id(play_id)
            .flex_none()
            .size(px(28.))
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
            .when(!synthesizing, |btn| {
                btn.cursor_pointer()
                    .when(!is_playing && !is_loading, |btn| {
                        btn.hover(|style| style.bg(Hsla::from(theme.editor.ctl_active)))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.toggle_ai_voice_audition(speaker_for_play.clone(), window, cx);
                    }))
            })
            .when(synthesizing, |btn| btn.opacity(0.45))
            .when(!synthesizing && !key_ready, |btn| btn.opacity(0.72))
            .child(if is_loading {
                ui::CircularProgress::new(
                    px(12.),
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
                    .size(px(10.))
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
            .h(px(40.))
            .px(px(8.))
            .rounded(px(8.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_1()
            .border_color(if selected {
                accent.opacity(0.55)
            } else {
                gpui::transparent_black()
            })
            .bg(if selected {
                accent.opacity(0.10)
            } else {
                gpui::transparent_black()
            })
            .when(!synthesizing, |row| {
                row.cursor_pointer()
                    .when(!selected, |row| {
                        row.hover(|style| style.bg(Hsla::from(theme.editor.ctl_hover)))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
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
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(theme.editor.text_1))
                            .truncate()
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .text_size(px(10.))
                            .text_color(Hsla::from(theme.editor.text_2))
                            .truncate()
                            .child(tag),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .size(px(16.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(selected, |slot| {
                        slot.child(
                            svg()
                                .path("icons/check.svg")
                                .size(px(13.))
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
        tts_providers::f32_to_pcm_bytes(&samples)
    }

    #[test]
    fn plan_utterances_keeps_subtitles_aligned_and_only_merges_tiny_orphans() {
        let settings = CaptionSettings::default();
        let segments = vec![
            caption("1", 1.00, 2.38, "大家好，我是向阳乔木"),
            caption("2", 2.38, 4.38, "然后细品最近两天做了一个功能的更新"),
            caption("3", 4.99, 6.80, "我们增加了一个学习 agent"),
            caption("4", 6.80, 7.57, "怎么理解呢？"),
            caption("5", 7.57, 10.14, "这个 agent 可以你可以任意跟他提问"),
        ];
        let utterances = plan_utterances(&segments, &settings, false);
        assert_eq!(utterances.len(), 5);
        assert_eq!(utterances[0].start, 1.00);
        assert_eq!(utterances[1].start, 2.38);
        assert_eq!(utterances[4].start, 7.57);

        let with_orphan = vec![
            caption("1", 1.00, 1.30, "大家好"),
            caption("2", 1.30, 2.50, "欢迎来到灵录。"),
            caption("3", 2.60, 4.00, "下面开始演示"),
        ];
        let merged = plan_utterances(&with_orphan, &settings, false);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].text, "大家好欢迎来到灵录。");
        assert_eq!(merged[1].text, "下面开始演示");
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
    fn signature_and_cache_key_change_with_provider_and_voice_parameters() {
        let utterances = vec![Utterance {
            start: 0.0,
            slot_end: 1.0,
            text: "测试".into(),
        }];
        let base = TtsConfig {
            provider_id: "doubao".into(),
            base_url: speech::RECOGNITION_ENDPOINT.into(),
            model: speech::MODEL.into(),
            speaker: speech::VOICE.into(),
        };
        let other_provider = TtsConfig {
            provider_id: "mimo".into(),
            base_url: "https://api.xiaomimimo.com/v1".into(),
            model: "mimo-v2.5-tts".into(),
            speaker: "冰糖".into(),
        };
        let sig_a = compute_signature(&base, 0, true, false, &utterances);
        let sig_b = compute_signature(&other_provider, 0, true, false, &utterances);
        let sig_c = compute_signature(&base, 12, true, false, &utterances);
        let sig_d = compute_signature(&base, 0, false, false, &utterances);
        let sig_e = compute_signature(&base, 0, true, true, &utterances);
        assert_ne!(sig_a, sig_b);
        assert_ne!(sig_a, sig_c);
        assert_ne!(sig_a, sig_d);
        assert_ne!(sig_a, sig_e);
        assert_eq!(cache_key(&base, 0, "测试"), cache_key(&base, 0, "测试"));
        assert_ne!(
            cache_key(&base, 0, "测试"),
            cache_key(&other_provider, 0, "测试")
        );
        assert_ne!(cache_key(&base, 0, "测试"), cache_key(&base, 12, "测试"));
    }

    #[test]
    fn new_track_mutes_previous_ai_track_and_update_current_edits_in_place() {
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

        let doubao_tag = voice_path_tag("doubao", speech::VOICE);
        let mimo_tag = voice_path_tag("mimo", "冰糖");

        let (lane_1, updated_1) = apply_ai_voice_to_project(
            &mut project,
            ApplyAiVoice {
                relative_path: format!("content/ai-voice/ai-voice-{doubao_tag}-1.wav"),
                track_name: "AI 配音 · 豆包语音 · Vivi 2.0".into(),
                start: 1.0,
                duration: 5.0,
                initial_gain_db: 3.0,
                next_lane: 1,
                provider_id: "doubao".into(),
                speaker: speech::VOICE.into(),
                signature: "sig-1".into(),
                mute_original_mic: true,
                has_microphone: true,
                mode: ApplyMode::NewTrack,
            },
        )
        .unwrap();
        assert_eq!(lane_1, 1);
        assert!(!updated_1);
        assert_eq!(project.audio.mic_volume_db, MIC_MUTE_DB);
        assert_eq!(project.audio.replaced_mic_volume_db, Some(-2.5));
        assert_eq!(project.audio.ai_voice_provider.as_deref(), Some("doubao"));
        assert_eq!(project.audio.system_volume_db, -4.0);
        assert!(!project.audio.mute);
        assert_eq!(project.timeline.as_ref().unwrap().audio_segments.len(), 2);

        let (lane_2, updated_2) = apply_ai_voice_to_project(
            &mut project,
            ApplyAiVoice {
                relative_path: format!("content/ai-voice/ai-voice-{mimo_tag}-2.wav"),
                track_name: "AI 配音 · 小米 MiMo · 冰糖".into(),
                start: 1.0,
                duration: 5.5,
                initial_gain_db: 1.0,
                next_lane: 2,
                provider_id: "mimo".into(),
                speaker: "冰糖".into(),
                signature: "sig-2".into(),
                mute_original_mic: true,
                has_microphone: true,
                mode: ApplyMode::NewTrack,
            },
        )
        .unwrap();
        assert_eq!(lane_2, 2);
        assert!(!updated_2);
        let segs = &project.timeline.as_ref().unwrap().audio_segments;
        assert_eq!(segs.len(), 3);
        let bgm = segs
            .iter()
            .find(|s| s.path == "assets/audio/bgm.mp3")
            .unwrap();
        assert!(bgm.enabled);
        let first_ai = segs.iter().find(|s| s.path.contains(&doubao_tag)).unwrap();
        assert_eq!(first_ai.track, 1);
        assert!(!first_ai.enabled);
        let second_ai = segs.iter().find(|s| s.path.contains(&mimo_tag)).unwrap();
        assert_eq!(second_ai.track, 2);
        assert!(second_ai.enabled);

        let (lane_3, updated_3) = apply_ai_voice_to_project(
            &mut project,
            ApplyAiVoice {
                relative_path: format!("content/ai-voice/ai-voice-{doubao_tag}-3.wav"),
                track_name: "AI 配音 · 豆包语音 · Vivi 2.0".into(),
                start: 1.0,
                duration: 5.2,
                initial_gain_db: 0.0,
                next_lane: 3,
                provider_id: "doubao".into(),
                speaker: speech::VOICE.into(),
                signature: "sig-3".into(),
                mute_original_mic: true,
                has_microphone: true,
                mode: ApplyMode::UpdateCurrentTrack,
            },
        )
        .unwrap();
        assert_eq!(lane_3, 1);
        assert!(updated_3);
        let segs = &project.timeline.as_ref().unwrap().audio_segments;
        assert_eq!(segs.len(), 3);
        let first_ai = segs.iter().find(|s| s.path.contains(&doubao_tag)).unwrap();
        assert!(first_ai.enabled);
        assert_eq!(first_ai.volume_db, 3.0);
        let second_ai = segs.iter().find(|s| s.path.contains(&mimo_tag)).unwrap();
        assert!(!second_ai.enabled);

        assert!(restore_original_voice_in_project(&mut project));
        assert_eq!(project.audio.mic_volume_db, -2.5);
        assert_eq!(project.audio.replaced_mic_volume_db, None);
        assert_eq!(project.audio.ai_voice_signature, None);
        let mimo_idx = {
            let segs = &project.timeline.as_ref().unwrap().audio_segments;
            assert_eq!(segs.len(), 3);
            assert!(
                segs.iter()
                    .find(|s| s.path == "assets/audio/bgm.mp3")
                    .unwrap()
                    .enabled
            );
            assert!(
                segs.iter()
                    .filter(|s| is_ai_voice_path(&s.path))
                    .all(|s| !s.enabled)
            );
            segs.iter()
                .position(|s| s.path.contains(&mimo_tag))
                .unwrap()
        };
        assert!(!project_has_ai_voice(&project));
        assert!(project_has_any_ai_voice(&project));
        assert!(!restore_original_voice_in_project(&mut project));

        let (solo_lane, solo_enabled) =
            toggle_ai_voice_track_in_project(&mut project, mimo_idx, true, true).unwrap();
        assert_eq!(solo_lane, 2);
        assert!(solo_enabled);
        assert_eq!(project.audio.mic_volume_db, MIC_MUTE_DB);
        assert!(project_has_ai_voice(&project));
        let segs = &project.timeline.as_ref().unwrap().audio_segments;
        assert!(
            segs.iter()
                .find(|s| s.path.contains(&mimo_tag))
                .unwrap()
                .enabled
        );
        assert!(
            !segs
                .iter()
                .find(|s| s.path.contains(&doubao_tag))
                .unwrap()
                .enabled
        );

        let (_, muted_again) =
            toggle_ai_voice_track_in_project(&mut project, mimo_idx, true, true).unwrap();
        assert!(!muted_again);
        assert_eq!(project.audio.mic_volume_db, -2.5);
        assert!(!project_has_ai_voice(&project));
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
        let doubao_tag = voice_path_tag("doubao", speech::VOICE);

        assert!(
            apply_ai_voice_to_project(
                &mut project,
                ApplyAiVoice {
                    relative_path: format!("content/ai-voice/ai-voice-{doubao_tag}-1.wav"),
                    track_name: "AI Voice · Vivi 2.0".into(),
                    start: 1.0,
                    duration: 4.0,
                    initial_gain_db: 2.0,
                    next_lane: 0,
                    provider_id: "doubao".into(),
                    speaker: speech::VOICE.into(),
                    signature: "sig-1".into(),
                    mute_original_mic: true,
                    has_microphone: true,
                    mode: ApplyMode::NewTrack,
                },
            )
            .is_some()
        );
        assert_eq!(project.audio.mic_volume_db, MIC_MUTE_DB);
        assert_eq!(project.audio.replaced_mic_volume_db, Some(-2.5));

        assert!(
            apply_ai_voice_to_project(
                &mut project,
                ApplyAiVoice {
                    relative_path: format!("content/ai-voice/ai-voice-{doubao_tag}-2.wav"),
                    track_name: "AI Voice · Vivi 2.0".into(),
                    start: 1.0,
                    duration: 4.0,
                    initial_gain_db: 2.0,
                    next_lane: 0,
                    provider_id: "doubao".into(),
                    speaker: speech::VOICE.into(),
                    signature: "sig-2".into(),
                    mute_original_mic: false,
                    has_microphone: true,
                    mode: ApplyMode::UpdateCurrentTrack,
                },
            )
            .is_some()
        );
        assert_eq!(project.audio.mic_volume_db, -2.5);
        assert_eq!(project.audio.replaced_mic_volume_db, None);
    }
}
