use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

use cap_project::{CursorEvents, ProjectConfiguration, RecordingMeta, StudioRecordingMeta};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;
use crate::transcript::cuts::{
    ONSET_GUARD, TAIL_GUARD, apply_source_cuts, plan_filler_cuts, plan_word_cuts, quietest_point,
};
use crate::transcript::energy::{EnergyEnvelope, HOP_SECONDS};
use crate::transcript::model::{TranscriptDoc, TranscriptEdl, recording_offsets, voiced_spans};

const MAX_CONTEXT_WORDS: usize = 600;
const MAX_PROPOSALS: usize = 60;
const MAX_WORD_SPAN: usize = 120;
const MIN_CONTEXT_PAUSE: f64 = 0.6;
const MIN_PAUSE_KEEP: f64 = 0.15;
const MAX_PAUSE_KEEP: f64 = 2.0;
const DEFAULT_PAUSE_KEEP: f64 = 0.35;
const MIN_PAUSE_SAVES: f64 = 0.08;
const CLICK_MARGIN_SECONDS: f64 = 0.15;
const SPEECH_OVER_THRESHOLD_DB: f32 = 3.0;
const MAX_PAUSE_SPEECH_SECONDS: f64 = 0.20;
const PAUSE_INTERIOR_PAD: f64 = 0.08;
const PAUSE_SEARCH_WINDOW: f64 = 0.06;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DialogueCutKind {
    Retake,
    Filler,
    Pause,
    OffTopic,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DialogueCutProposal {
    pub kind: DialogueCutKind,
    pub start_word: usize,
    pub end_word: usize,
    #[serde(default)]
    pub keep_seconds: Option<f64>,
    pub reason: String,
    #[serde(default)]
    pub needs_review: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewGuard {
    HasScreenClicks,
    AcousticTight,
    JudgmentCall,
}

#[derive(Clone, Debug)]
pub(crate) struct ResolvedCut {
    pub id: usize,
    pub kind: DialogueCutKind,
    pub reason: String,
    pub removed_text: String,
    pub context_before: String,
    pub context_after: String,
    pub source_ranges: Vec<Range<f64>>,
    pub output_range: Range<f64>,
    pub guards: Vec<ReviewGuard>,
    pub needs_review: bool,
    pub included: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct RoughCutReview {
    pub cuts: Vec<ResolvedCut>,
    pub safe_expanded: bool,
    pub active_audition: Option<(usize, bool)>,
}

impl RoughCutReview {
    pub fn selected_count(&self) -> usize {
        self.cuts.iter().filter(|cut| cut.included).count()
    }

    pub fn needs_review_count(&self) -> usize {
        self.cuts.iter().filter(|cut| cut.needs_review).count()
    }

    pub fn safe_count(&self) -> usize {
        self.cuts.iter().filter(|cut| !cut.needs_review).count()
    }

    pub fn all_safe_included(&self) -> bool {
        self.safe_count() > 0
            && self
                .cuts
                .iter()
                .filter(|cut| !cut.needs_review)
                .all(|cut| cut.included)
    }

    pub fn toggle(&mut self, id: usize) {
        if let Some(cut) = self.cuts.iter_mut().find(|cut| cut.id == id) {
            cut.included = !cut.included;
        }
    }

    pub fn set_all_safe(&mut self, included: bool) {
        for cut in &mut self.cuts {
            if !cut.needs_review {
                cut.included = included;
            }
        }
    }
}

pub(crate) fn load_click_source_times(
    project_path: &Path,
    recording_durations: &[f64],
) -> Vec<f64> {
    let Ok(meta) = RecordingMeta::load_for_project(project_path) else {
        return Vec::new();
    };
    let cursor_paths: Vec<Option<std::path::PathBuf>> = match meta.studio_meta() {
        Some(StudioRecordingMeta::SingleSegment { segment }) => {
            vec![segment.cursor.as_ref().map(|path| meta.path(path))]
        }
        Some(StudioRecordingMeta::MultipleSegments { inner }) => inner
            .segments
            .iter()
            .map(|segment| segment.cursor.as_ref().map(|path| meta.path(path)))
            .collect(),
        None => return Vec::new(),
    };
    let offsets = recording_offsets(recording_durations);
    let mut times = Vec::new();
    for (index, cursor_path) in cursor_paths.into_iter().enumerate() {
        let Some(path) = cursor_path else {
            continue;
        };
        let Ok(clicks) = CursorEvents::load_clicks_from_file(&path) else {
            continue;
        };
        let offset = offsets.get(index).copied().unwrap_or(0.0);
        for click in clicks {
            if click.down && click.time_ms.is_finite() && click.time_ms >= 0.0 {
                times.push(offset + click.time_ms / 1000.0);
            }
        }
    }
    times.sort_by(f64::total_cmp);
    times
}

fn has_click_in_range(clicks: &[f64], range: &Range<f64>, margin: f64) -> bool {
    if clicks.is_empty() || range.end <= range.start {
        return false;
    }
    let lo = range.start - margin;
    let hi = range.end + margin;
    let start = clicks.partition_point(|time| *time < lo);
    clicks.get(start).is_some_and(|time| *time <= hi)
}

fn is_speech_at(energy: &EnergyEnvelope, source_time: f64) -> bool {
    let (Some(db), Some(threshold)) = (
        energy.smoothed_db(source_time),
        energy.silence_threshold_db(source_time),
    ) else {
        return false;
    };
    db > threshold + SPEECH_OVER_THRESHOLD_DB
}

fn speech_seconds_in_range(energy: &EnergyEnvelope, range: &Range<f64>) -> f64 {
    if range.end <= range.start {
        return 0.0;
    }
    let mut speech_hops = 0usize;
    let mut time = range.start + HOP_SECONDS * 0.5;
    while time < range.end {
        if is_speech_at(energy, time) {
            speech_hops += 1;
        }
        time += HOP_SECONDS;
    }
    speech_hops as f64 * HOP_SECONDS
}

fn build_doc_and_edl(
    project: &ProjectConfiguration,
    durations: &[f64],
    energy: Option<&EnergyEnvelope>,
) -> Option<(TranscriptDoc, TranscriptEdl)> {
    let captions = project
        .captions
        .as_ref()
        .filter(|captions| captions.source_timed)?;
    let timeline = project.timeline.as_ref()?;
    let mut doc = TranscriptDoc::build(captions);
    if let Some(energy) = energy {
        doc.voiced = voiced_spans(&doc.words, energy);
    }
    let edl = TranscriptEdl::build(&doc, timeline, durations);
    Some((doc, edl))
}

fn gap_between_words(
    doc: &TranscriptDoc,
    edl: &TranscriptEdl,
    first: usize,
    second: usize,
) -> Option<(Range<f64>, Range<f64>, f64, f64)> {
    let first_heard = edl.audible_part(&doc.voiced[first])?;
    let second_heard = edl.audible_part(&doc.voiced[second])?;
    let from = edl.output_end_of(&first_heard)?;
    let until = edl.output_start_of(&second_heard)?;
    Some((first_heard, second_heard, from, until))
}

pub(crate) fn build_context(
    project: &ProjectConfiguration,
    durations: &[f64],
    energy: Option<&EnergyEnvelope>,
    click_times: &[f64],
) -> Option<serde_json::Value> {
    let (doc, edl) = build_doc_and_edl(project, durations, energy)?;
    let kept_indices: Vec<usize> = edl
        .kept
        .iter()
        .enumerate()
        .filter_map(|(index, kept)| kept.then_some(index))
        .collect();
    let total_kept_words = kept_indices.len();
    let partial = total_kept_words > MAX_CONTEXT_WORDS;
    let sample = &kept_indices[..total_kept_words.min(MAX_CONTEXT_WORDS)];

    let words: Vec<_> = sample
        .iter()
        .map(|&index| serde_json::json!([index, doc.words[index].text]))
        .collect();

    let mut pauses = Vec::new();
    for pair in sample.windows(2) {
        let (prev, next) = (pair[0], pair[1]);
        let Some((prev_heard, next_heard, from, until)) = gap_between_words(&doc, &edl, prev, next)
        else {
            continue;
        };
        let gap = until - from;
        if gap < MIN_CONTEXT_PAUSE {
            continue;
        }
        let interior =
            (prev_heard.end + PAUSE_INTERIOR_PAD)..(next_heard.start - PAUSE_INTERIOR_PAD);
        let has_clicks = has_click_in_range(
            click_times,
            &(prev_heard.end..next_heard.start),
            CLICK_MARGIN_SECONDS,
        );
        let has_speech_sound = energy.is_some_and(|env| {
            interior.end > interior.start
                && speech_seconds_in_range(env, &interior) > MAX_PAUSE_SPEECH_SECONDS
        });
        pauses.push(serde_json::json!({
            "after_word": prev,
            "next_word": next,
            "seconds": (gap * 100.0).round() / 100.0,
            "has_clicks": has_clicks,
            "has_speech_sound": has_speech_sound,
        }));
    }

    Some(serde_json::json!({
        "words": words,
        "pauses": pauses,
        "partial": partial,
        "total_kept_words": total_kept_words,
    }))
}

fn kept_context(
    doc: &TranscriptDoc,
    edl: &TranscriptEdl,
    anchor: usize,
    include_anchor: bool,
    forward: bool,
) -> String {
    let mut indices = Vec::new();
    if include_anchor && edl.is_kept(anchor) {
        indices.push(anchor);
    }
    let mut cursor = anchor;
    while indices.len() < 4 {
        if forward {
            cursor += 1;
            if cursor >= doc.words.len() {
                break;
            }
        } else {
            if cursor == 0 {
                break;
            }
            cursor -= 1;
        }
        if edl.is_kept(cursor) {
            indices.push(cursor);
        }
    }
    if !forward {
        indices.reverse();
    }
    join_words(doc, &indices)
}

fn join_words(doc: &TranscriptDoc, indices: &[usize]) -> String {
    let mut out = String::new();
    for &index in indices {
        let word = doc.words[index].text.trim();
        if word.is_empty() {
            continue;
        }
        let prev_needs_space = out.chars().next_back().is_some_and(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, ',' | '.' | ';' | ':' | '!' | '?' | ')')
        });
        let next_needs_space = word
            .chars()
            .next()
            .is_some_and(|ch| ch.is_ascii_alphanumeric());
        if prev_needs_space && next_needs_space {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn resolve_pause_cut(
    doc: &TranscriptDoc,
    edl: &TranscriptEdl,
    energy: Option<&EnergyEnvelope>,
    proposal: &DialogueCutProposal,
) -> Result<Option<(Vec<Range<f64>>, Range<f64>, String)>, String> {
    if proposal.start_word >= proposal.end_word || proposal.end_word >= doc.words.len() {
        return Err(tr::editor::assistant::invalid().into());
    }
    if !edl.is_kept(proposal.start_word) || !edl.is_kept(proposal.end_word) {
        return Ok(None);
    }
    if (proposal.start_word + 1..proposal.end_word).any(|idx| edl.is_kept(idx)) {
        return Err(tr::editor::assistant::invalid().into());
    }
    let keep = proposal.keep_seconds.unwrap_or(DEFAULT_PAUSE_KEEP);
    if !keep.is_finite() || !(MIN_PAUSE_KEEP..=MAX_PAUSE_KEEP).contains(&keep) {
        return Err(tr::editor::assistant::invalid().into());
    }
    let Some((before_heard, next_heard, from, until)) =
        gap_between_words(doc, edl, proposal.start_word, proposal.end_word)
    else {
        return Ok(None);
    };
    let length = until - from;
    if length <= keep + MIN_PAUSE_SAVES {
        return Ok(None);
    }
    let Some(pieces) = edl.source_pieces(from..until) else {
        return Ok(None);
    };
    let source = before_heard.end..next_heard.start;
    if pieces
        .iter()
        .any(|piece| piece.start < source.start - 1e-6 || piece.end > source.end + 1e-6)
    {
        return Ok(None);
    }
    let lead = keep * 0.45;
    let trail = keep - lead;
    let lo_limit = from + TAIL_GUARD.min(lead);
    let hi_limit = until - ONSET_GUARD.min(trail);
    let start_target = from + lead;
    let end_target = until - trail;
    let map_edge = |target: f64, lo: f64, hi: f64| -> f64 {
        let Some(energy) = energy else {
            return target.clamp(lo, hi);
        };
        let (Some(s_lo), Some(s_hi)) = (edl.output_to_source(lo), edl.output_to_source(hi)) else {
            return target.clamp(lo, hi);
        };
        let quiet_source = quietest_point(Some(energy), s_lo, s_hi);
        edl.source_to_output(quiet_source)
            .unwrap_or(target)
            .clamp(lo, hi)
    };
    let cut_start = map_edge(
        start_target,
        (start_target - PAUSE_SEARCH_WINDOW).max(lo_limit),
        (start_target + PAUSE_SEARCH_WINDOW).min(end_target),
    );
    let cut_end = map_edge(
        end_target,
        (end_target - PAUSE_SEARCH_WINDOW).max(cut_start),
        (end_target + PAUSE_SEARCH_WINDOW).min(hi_limit),
    );
    if cut_end - cut_start < MIN_PAUSE_SAVES {
        return Ok(None);
    }
    let Some(source_ranges) = edl.source_pieces(cut_start..cut_end) else {
        return Ok(None);
    };
    if let Some(env) = energy {
        let unexplained_speech: f64 = source_ranges
            .iter()
            .map(|range| speech_seconds_in_range(env, range))
            .sum();
        if unexplained_speech > MAX_PAUSE_SPEECH_SECONDS {
            return Ok(None);
        }
    }
    let label = format!("{length:.1}s → {keep:.1}s");
    Ok(Some((source_ranges, cut_start..cut_end, label)))
}

fn resolve_word_span_cut(
    doc: &TranscriptDoc,
    edl: &TranscriptEdl,
    energy: Option<&EnergyEnvelope>,
    proposal: &DialogueCutProposal,
) -> Result<Option<(Vec<Range<f64>>, Range<f64>, String)>, String> {
    if proposal.start_word > proposal.end_word
        || proposal.end_word >= doc.words.len()
        || proposal.end_word - proposal.start_word >= MAX_WORD_SPAN
    {
        return Err(tr::editor::assistant::invalid().into());
    }
    let span = proposal.start_word..proposal.end_word + 1;
    let kept_indices: Vec<usize> = span.clone().filter(|idx| edl.is_kept(*idx)).collect();
    if kept_indices.is_empty() {
        return Ok(None);
    }
    let ranges = [span.clone()];
    let source_ranges = if proposal.kind == DialogueCutKind::Filler {
        plan_filler_cuts(doc, energy, Some(&edl.kept), &ranges)
    } else {
        plan_word_cuts(doc, energy, Some(&edl.kept), &ranges)
    };
    if source_ranges.is_empty() {
        return Ok(None);
    }
    let first_word = *kept_indices.first().unwrap();
    let last_word = *kept_indices.last().unwrap();
    let out_start = source_ranges
        .first()
        .and_then(|range| edl.source_to_output(range.start))
        .or_else(|| edl.output_start_of(&doc.voiced[first_word]))
        .unwrap_or(0.0);
    let out_end = source_ranges
        .last()
        .and_then(|range| edl.source_to_output(range.end))
        .or_else(|| edl.output_end_of(&doc.voiced[last_word]))
        .unwrap_or(out_start);
    let output_range = out_start..out_end.max(out_start);
    let removed_text = doc.text_of(span);
    Ok(Some((source_ranges, output_range, removed_text)))
}

pub(crate) fn resolve_dialogue_cuts(
    project: &ProjectConfiguration,
    durations: &[f64],
    energy: Option<&EnergyEnvelope>,
    click_times: &[f64],
    proposals: &[DialogueCutProposal],
) -> Result<RoughCutReview, String> {
    if proposals.is_empty() || proposals.len() > MAX_PROPOSALS {
        return Err(tr::editor::assistant::invalid().into());
    }
    let (doc, edl) = build_doc_and_edl(project, durations, energy)
        .ok_or_else(|| tr::editor::assistant::invalid().to_string())?;
    let base_timeline = project
        .timeline
        .as_ref()
        .ok_or_else(|| tr::editor::assistant::invalid().to_string())?;

    let mut claimed_words = HashSet::new();
    let mut claimed_pauses = HashSet::new();
    let mut cuts = Vec::new();

    for proposal in proposals {
        let reason = proposal.reason.trim();
        if reason.is_empty() || reason.chars().count() > 240 || reason.chars().any(char::is_control)
        {
            return Err(tr::editor::assistant::invalid().into());
        }
        let resolved = match proposal.kind {
            DialogueCutKind::Pause => {
                let pair = (proposal.start_word, proposal.end_word);
                if claimed_pauses.contains(&pair) {
                    continue;
                }
                let Some(found) = resolve_pause_cut(&doc, &edl, energy, proposal)? else {
                    continue;
                };
                claimed_pauses.insert(pair);
                found
            }
            DialogueCutKind::Retake | DialogueCutKind::Filler | DialogueCutKind::OffTopic => {
                if (proposal.start_word..=proposal.end_word).any(|idx| claimed_words.contains(&idx))
                {
                    continue;
                }
                let Some(found) = resolve_word_span_cut(&doc, &edl, energy, proposal)? else {
                    continue;
                };
                for idx in proposal.start_word..=proposal.end_word {
                    claimed_words.insert(idx);
                }
                found
            }
        };
        let (source_ranges, output_range, removed_text) = resolved;

        let mut probe_timeline = base_timeline.clone();
        let probe_report = apply_source_cuts(&mut probe_timeline, durations, &source_ranges);
        if probe_report.applied == 0 || probe_report.skipped() > 0 {
            continue;
        }

        let mut guards = Vec::new();
        if source_ranges
            .iter()
            .any(|range| has_click_in_range(click_times, range, CLICK_MARGIN_SECONDS))
        {
            guards.push(ReviewGuard::HasScreenClicks);
        }
        if let Some(env) = energy
            && source_ranges
                .iter()
                .any(|range| is_speech_at(env, range.start) || is_speech_at(env, range.end))
        {
            guards.push(ReviewGuard::AcousticTight);
        }
        if proposal.needs_review
            || matches!(
                proposal.kind,
                DialogueCutKind::Retake | DialogueCutKind::OffTopic
            )
        {
            guards.push(ReviewGuard::JudgmentCall);
        }

        let needs_review = !guards.is_empty();
        let included = !guards.contains(&ReviewGuard::HasScreenClicks);
        let include_anchor = proposal.kind == DialogueCutKind::Pause;
        let context_before = kept_context(&doc, &edl, proposal.start_word, include_anchor, false);
        let context_after = kept_context(&doc, &edl, proposal.end_word, include_anchor, true);

        cuts.push(ResolvedCut {
            id: 0,
            kind: proposal.kind,
            reason: reason.to_owned(),
            removed_text,
            context_before,
            context_after,
            source_ranges,
            output_range,
            guards,
            needs_review,
            included,
        });
    }

    cuts.sort_by(|a, b| a.output_range.start.total_cmp(&b.output_range.start));
    for (id, cut) in cuts.iter_mut().enumerate() {
        cut.id = id;
    }

    Ok(RoughCutReview {
        cuts,
        safe_expanded: false,
        active_audition: None,
    })
}

pub(crate) fn compile_rough_cut(
    base_project: &ProjectConfiguration,
    durations: &[f64],
    review: &RoughCutReview,
) -> Result<ProjectConfiguration, String> {
    let source_ranges: Vec<Range<f64>> = review
        .cuts
        .iter()
        .filter(|cut| cut.included)
        .flat_map(|cut| cut.source_ranges.iter().cloned())
        .collect();
    if source_ranges.is_empty() {
        return Ok(base_project.clone());
    }
    let mut next = base_project.clone();
    let timeline = next
        .timeline
        .as_mut()
        .ok_or_else(|| tr::editor::assistant::invalid().to_string())?;
    let report = apply_source_cuts(timeline, durations, &source_ranges);
    if report.skipped() > 0 {
        return Err(tr::editor::assistant::cut_blocked().into());
    }
    cap_project::synchronize_captions(&mut next, durations);
    crate::editor_title_cards::normalize_edit(&mut next, base_project, false)
        .map_err(|_| tr::editor::assistant::cut_blocked().to_string())?;
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project_from_words(words: &[(&str, f32, f32)]) -> ProjectConfiguration {
        let mut project: ProjectConfiguration = serde_json::from_value(serde_json::json!({
            "timeline": {
                "segments": [{"start": 0.0, "end": 12.0, "timescale": 1.0}],
                "zoomSegments": [],
                "audioSegments": [{"path": "content/audio/existing.m4a", "start": 0.0, "end": 12.0}]
            }
        }))
        .unwrap();
        let text = words
            .iter()
            .map(|(w, _, _)| *w)
            .collect::<Vec<_>>()
            .join(" ");
        let cap_words = words
            .iter()
            .map(|&(text, start, end)| cap_project::CaptionWord {
                text: text.into(),
                start,
                end,
                hidden: false,
            })
            .collect();
        project.captions = Some(cap_project::CaptionsData {
            segments: vec![cap_project::CaptionSegment {
                manual_timing: None,
                id: "s1".into(),
                start: words.first().map_or(0.0, |w| w.1),
                end: words.last().map_or(0.0, |w| w.2),
                text,
                words: cap_words,
            }],
            settings: Default::default(),
            source_timed: true,
        });
        cap_project::synchronize_captions(&mut project, &[12.0]);
        project
    }

    fn test_project() -> ProjectConfiguration {
        project_from_words(&[
            ("um", 0.2, 0.45),
            ("first", 0.6, 1.0),
            ("try", 1.1, 1.4),
            ("actually", 1.6, 2.1),
            ("final", 2.3, 2.8),
            ("take", 2.9, 3.4),
            ("next", 6.4, 6.9),
            ("point", 7.1, 7.6),
        ])
    }

    fn energy_with_speech_spans(duration: f64, speech_spans: &[Range<f64>]) -> EnergyEnvelope {
        let hops = (duration / HOP_SECONDS).ceil() as usize;
        let mut clip = vec![1e-6f32; hops];
        for span in speech_spans {
            let start = (span.start / HOP_SECONDS).floor() as usize;
            let end = (span.end / HOP_SECONDS).ceil() as usize;
            for hop in start.min(hops)..end.min(hops) {
                clip[hop] = 0.05;
            }
        }
        EnergyEnvelope::new(vec![clip], &[duration])
    }

    fn proposal(
        kind: DialogueCutKind,
        s: usize,
        e: usize,
        keep: Option<f64>,
    ) -> DialogueCutProposal {
        DialogueCutProposal {
            kind,
            start_word: s,
            end_word: e,
            keep_seconds: keep,
            reason: "test".into(),
            needs_review: false,
        }
    }

    #[test]
    fn pause_cut_skipped_when_unexplained_speech_is_present_in_energy() {
        let project = test_project();
        let energy = energy_with_speech_spans(12.0, &[0.2..3.4, 4.2..5.5, 6.4..7.6]);
        let ctx = build_context(&project, &[12.0], Some(&energy), &[]).unwrap();
        assert_eq!(ctx["pauses"][0]["has_speech_sound"], true);
        let cuts = [proposal(DialogueCutKind::Pause, 5, 6, Some(0.35))];
        let review = resolve_dialogue_cuts(&project, &[12.0], Some(&energy), &[], &cuts).unwrap();
        assert!(review.cuts.is_empty());
    }

    #[test]
    fn click_inside_pause_flags_has_screen_clicks_and_defaults_excluded() {
        let project = test_project();
        let energy = energy_with_speech_spans(12.0, &[0.2..3.4, 6.4..7.6]);
        let clicks = [4.8];
        let ctx = build_context(&project, &[12.0], Some(&energy), &clicks).unwrap();
        assert_eq!(ctx["pauses"][0]["has_clicks"], true);
        assert_eq!(ctx["pauses"][0]["has_speech_sound"], false);
        let cuts = [proposal(DialogueCutKind::Pause, 5, 6, Some(0.35))];
        let review =
            resolve_dialogue_cuts(&project, &[12.0], Some(&energy), &clicks, &cuts).unwrap();
        assert_eq!(review.cuts.len(), 1);
        assert!(review.cuts[0].needs_review);
        assert!(!review.cuts[0].included);
        assert!(
            review.cuts[0]
                .guards
                .contains(&ReviewGuard::HasScreenClicks)
        );
    }

    #[test]
    fn retake_and_filler_split_into_needs_review_and_safe_edits_and_toggle_recompiles() {
        let project = test_project();
        let energy = energy_with_speech_spans(12.0, &[0.2..0.45, 0.6..2.1, 2.3..3.4, 6.4..7.6]);
        let cuts = [
            proposal(DialogueCutKind::Filler, 0, 0, None),
            proposal(DialogueCutKind::Retake, 1, 3, None),
            proposal(DialogueCutKind::Pause, 5, 6, Some(0.35)),
        ];
        let mut review =
            resolve_dialogue_cuts(&project, &[12.0], Some(&energy), &[], &cuts).unwrap();
        assert_eq!(review.cuts.len(), 3);
        assert_eq!(review.safe_count(), 2);
        assert_eq!(review.needs_review_count(), 1);
        assert_eq!(review.selected_count(), 3);
        let dur_all = compile_rough_cut(&project, &[12.0], &review)
            .unwrap()
            .timeline
            .unwrap()
            .duration();
        assert!(dur_all < 8.5, "got {dur_all}");
        let retake_id = review
            .cuts
            .iter()
            .find(|c| c.kind == DialogueCutKind::Retake)
            .unwrap()
            .id;
        review.toggle(retake_id);
        let dur_toggled = compile_rough_cut(&project, &[12.0], &review)
            .unwrap()
            .timeline
            .unwrap()
            .duration();
        assert!(dur_toggled > dur_all);
        review.set_all_safe(false);
        assert_eq!(review.selected_count(), 0);
        let dur_none = compile_rough_cut(&project, &[12.0], &review)
            .unwrap()
            .timeline
            .unwrap()
            .duration();
        assert!((dur_none - 12.0).abs() < 1e-6);
    }

    #[test]
    fn acoustic_tight_edge_flags_needs_review_and_keeps_valid_cut() {
        let project = test_project();
        let energy = energy_with_speech_spans(12.0, &[0.1..3.5, 6.4..7.6]);
        let cuts = [proposal(DialogueCutKind::Filler, 0, 0, None)];
        let review = resolve_dialogue_cuts(&project, &[12.0], Some(&energy), &[], &cuts).unwrap();
        assert_eq!(review.cuts.len(), 1);
        assert!(review.cuts[0].needs_review);
        assert!(review.cuts[0].guards.contains(&ReviewGuard::AcousticTight));
        assert!(review.cuts[0].included);
    }

    #[test]
    fn join_words_omits_spaces_for_chinese_and_keeps_for_english() {
        let project = project_from_words(&[
            ("今", 0.2, 0.4),
            ("天", 0.4, 0.6),
            ("用", 0.6, 0.8),
            ("Capwise", 0.9, 1.4),
            ("demo", 1.5, 1.9),
            ("好", 3.5, 3.8),
            ("了", 3.8, 4.1),
        ]);
        let cuts = [proposal(DialogueCutKind::Pause, 4, 5, Some(0.35))];
        let review = resolve_dialogue_cuts(&project, &[12.0], None, &[], &cuts).unwrap();
        assert_eq!(review.cuts[0].context_before, "天用Capwise demo");
        assert_eq!(review.cuts[0].context_after, "好了");
    }
}
