//! Algorithmic and explicit-note `sound.jingle` synthesis (1 to 10 seconds), with simple
//! rules of harmony, `cdsz` styling, candidate variation, rough mode, and cut-ready marks.

use cgs::Result;
use cgs::noun::{Mark, MarkKind, MarkPosition};
use serde_json::json;

use crate::brief::{
    JingleBrief, JingleMood, Mode, MusicalKey, Voice, midi_to_hz, parse_musical_key,
    parse_pitch_midi,
};
use crate::math::{exp, sin_turns};
use crate::style::{ContourShape, DensityLevel, ResolvedSoundStyle, SoundOrigin};
use crate::synth::{
    RATE, Rng, add, apply_style_pipeline, duration_ms, hit, lowpass, noise, quantise,
    render_space_and_stereo, ring, samples, shape, time,
};

#[derive(Clone, Debug)]
pub struct RenderedJingle {
    pub channels: u16,
    pub duration_ms: u64,
    pub master: Vec<i32>,
    pub marks: Vec<Mark>,
    pub resolved_key: MusicalKey,
    pub resolved_tempo_bpm: f64,
}

#[derive(Clone, Debug)]
struct PlannedNote {
    midi: u8,
    start_s: f64,
    length_s: f64,
    voice: Voice,
    velocity: f64,
    label: String,
}

/// Renders a `sound.jingle` order (explicit notes or motif from mood/tempo/length).
pub fn render_jingle(
    brief: &JingleBrief,
    style: &mut ResolvedSoundStyle,
    rough: bool,
    candidate: Option<u32>,
) -> Result<RenderedJingle> {
    let mut seconds = brief.duration_seconds();
    if let Some((lo, hi)) = style.duration_range {
        if brief.seconds.is_none() && brief.notes.is_none() {
            seconds = lo.clamp(1.0, 10.0);
        }
        if (lo..=hi).contains(&seconds) {
            style.mark_used("duration");
        } else {
            style.mark_not_followed(
                "duration",
                json!([lo, hi]),
                format!("jingle duration {seconds:.2}s lies outside cdsz duration [{lo}, {hi}]"),
            );
        }
    }

    let resolved_tempo = match (brief.tempo, style.tempo_bpm) {
        (Some(bt), Some(st)) => {
            if (bt - st).abs() <= 1.0 {
                style.mark_used("tempo");
            } else {
                style.mark_not_followed(
                    "tempo",
                    json!(st),
                    format!("brief.tempo ({bt} BPM) takes precedence over cdsz tempo ({st} BPM)"),
                );
            }
            bt
        }
        (Some(bt), None) => bt,
        (None, Some(st)) => {
            style.mark_used("tempo");
            st
        }
        (None, None) => 120.0,
    };

    let resolved_key = match (&brief.key, style.key) {
        (Some(bk), Some(sk)) => {
            let parsed = parse_musical_key(bk).expect("validated in JingleBrief::check");
            if parsed == sk {
                style.mark_used("key");
            } else {
                style.mark_not_followed(
                    "key",
                    json!(format!("{} {}", sk.tonic_name, sk.mode.name())),
                    format!("brief.key ({bk}) takes precedence over cdsz key"),
                );
            }
            parsed
        }
        (Some(bk), None) => parse_musical_key(bk).expect("validated in JingleBrief::check"),
        (None, Some(sk)) => {
            if brief.notes.is_some() && style.density != DensityLevel::Dense {
                style.mark_not_followed(
                    "key",
                    json!(format!("{} {}", sk.tonic_name, sk.mode.name())),
                    "explicit brief.notes fix pitches without dense key accompaniment",
                );
            } else {
                style.mark_used("key");
            }
            sk
        }
        (None, None) => default_key_for_mood(brief.mood.unwrap_or(JingleMood::Bright)),
    };

    if style.has_used("variation") {
        style.mark_not_followed(
            "variation",
            json!("multiple takes"),
            "sound.jingle renders one master per candidate rather than multi-take effect sets",
        );
    }

    let base_seed = brief.seed.unwrap_or(0);
    let cand_idx = candidate.unwrap_or(1);
    let seed = base_seed ^ u64::from(cand_idx).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let mut rng = Rng::new(seed);

    if style.groove.unpulsed && style.has_used("meter") {
        let val = style
            .meter
            .map(|(n, d)| json!(format!("{n}/{d}")))
            .unwrap_or_else(|| json!("free"));
        style.mark_not_followed(
            "meter",
            val,
            "unpulsed groove has no strict beat grid for bar meter",
        );
    }

    let mut notes_tail_scale = 1.0_f64;
    let planned: Vec<PlannedNote> = match &brief.notes {
        Some(notes) => {
            if style.has_used("meter") {
                style.mark_not_followed(
                    "meter",
                    json!("explicit notes"),
                    "explicit brief.notes specify exact timing in seconds",
                );
            }
            if style.has_used("groove") {
                style.mark_not_followed(
                    "groove",
                    json!("explicit notes"),
                    "explicit brief.notes specify exact onset times",
                );
            }
            if style.has_used("contour") {
                style.mark_not_followed(
                    "contour",
                    json!("explicit notes"),
                    "explicit brief.notes specify exact pitches",
                );
            }
            if style.tempo_bpm.is_some() && brief.tempo.is_none() {
                style.mark_not_followed(
                    "tempo",
                    json!(resolved_tempo),
                    "explicit brief.notes specify exact onset times rather than beat tempo",
                );
            }
            // Keep explicit pitches exact across candidates; vary performance accent balance & tail resonance
            // while keeping the opening tonic note balanced so tonal balance stays intact.
            let variant = cand_idx.saturating_sub(1) % 4;
            notes_tail_scale = match variant {
                1 => 0.72,
                2 => 0.86,
                3 => 1.12,
                _ => 1.0,
            };
            let n_total = notes.len().max(1);
            notes
                .iter()
                .enumerate()
                .map(|(idx, n)| {
                    let midi = parse_pitch_midi(&n.pitch).expect("validated in JingleBrief::check");
                    let u = if n_total > 1 {
                        idx as f64 / (n_total - 1) as f64
                    } else {
                        0.5
                    };
                    let accent = match variant {
                        1 => 1.05 - 0.14 * u,
                        2 => {
                            if idx == 0 {
                                1.06
                            } else {
                                0.92 + 0.10 * u
                            }
                        }
                        3 => {
                            if idx % 2 == 0 {
                                1.08
                            } else {
                                0.88
                            }
                        }
                        _ => 1.0,
                    };
                    PlannedNote {
                        midi,
                        start_s: n.start,
                        length_s: n.length,
                        voice: n.voice,
                        velocity: (n.velocity.unwrap_or(0.82) * accent).clamp(0.15, 1.0),
                        label: n.pitch.clone(),
                    }
                })
                .collect()
        }
        None => compose_motif(
            brief.mood.unwrap_or(JingleMood::Bright),
            resolved_tempo,
            seconds,
            resolved_key,
            brief.voice,
            style,
            base_seed,
            cand_idx,
            &mut rng,
        ),
    };

    let n_frames = samples(seconds);
    let mut mono = vec![0.0; n_frames];
    let mut marks = Vec::with_capacity(planned.len() + 2);
    marks.push(Mark {
        id: "start".to_owned(),
        kind: MarkKind::Time,
        position: MarkPosition::Number(0),
        length: Some((seconds * 1000.0).round() as u64),
        words: Some(format!("jingle start ({})", brief.title)),
    });

    for (idx, note) in planned.iter().enumerate() {
        let start_ms = (note.start_s * 1000.0).round() as i64;
        let len_ms = (note.length_s * 1000.0).round() as u64;
        marks.push(Mark {
            id: format!("note-{}", idx + 1),
            kind: MarkKind::Time,
            position: MarkPosition::Number(start_ms),
            length: Some(len_ms),
            words: Some(format!("{} ({})", note.label, note.voice.name())),
        });
        let hz = midi_to_hz(note.midi);
        let voice_audio = if rough {
            let dur = (note.length_s + 0.05).min(seconds - note.start_s).max(0.03);
            ring(hz, hz, dur * 0.65, dur)
        } else {
            let voice_len = if brief.notes.is_none() && seconds > 4.0 && resolved_tempo >= 150.0 {
                note.length_s.min((60.0 / resolved_tempo) * 0.72)
            } else {
                note.length_s * notes_tail_scale
            };
            let v = synthesize_voice(note.voice, hz, voice_len, style.origin, &mut rng);
            let max_s = (seconds - note.start_s).max(0.03);
            let keep_n = samples(max_s).min(v.len());
            v[..keep_n].to_vec()
        };
        add(&mut mono, &voice_audio, note.start_s, note.velocity);
    }

    // Add gentle chord/root support on Motif mode (or Dense mode) keeping 500-2000 Hz clear
    // when Sparse, and keeping 2nd/3rd harmonics >200 Hz for small speakers.
    let explicit_notes = brief.notes.is_some();
    if !rough && (!explicit_notes || style.density == DensityLevel::Dense) {
        add_harmonic_support(
            &mut mono,
            resolved_key,
            resolved_tempo,
            seconds,
            style,
            &planned,
            explicit_notes,
            &mut rng,
        );
    }

    if let Some(first) = planned.first() {
        let first_ms = (first.start_s * 1000.0).round() as i64;
        let last_end_ms = planned
            .iter()
            .map(|n| ((n.start_s + n.length_s) * 1000.0).round() as i64)
            .max()
            .unwrap_or(first_ms);
        marks.push(Mark {
            id: "note".to_owned(),
            kind: MarkKind::Time,
            position: MarkPosition::Number(first_ms),
            length: Some(u64::try_from((last_end_ms - first_ms).max(0)).unwrap_or(0)),
            words: Some(format!("{} notes", planned.len())),
        });
    }
    marks.push(Mark {
        id: "end".to_owned(),
        kind: MarkKind::Time,
        position: MarkPosition::Number((seconds * 1000.0).round() as i64),
        length: Some(0),
        words: Some("jingle end".to_owned()),
    });

    let (channels, spaced) = render_space_and_stereo(&mono, style, false);
    let shaped = if style.loudness_lufs.is_none() && seconds >= 0.4 {
        // Default broadcast/video jingle target under -1 dBTP without mutating cdsz state or
        // emitting spurious not_followed records for an unrequested loudness field.
        let mut fallback_style = style.clone();
        fallback_style.loudness_lufs = Some(-16.0);
        apply_style_pipeline(spaced, channels, &mut fallback_style, false, false, false)
    } else {
        apply_style_pipeline(spaced, channels, style, false, false, false)
    };
    let frames = shaped.len() / usize::from(channels);
    Ok(RenderedJingle {
        channels,
        duration_ms: duration_ms(frames),
        master: quantise(&shaped),
        marks,
        resolved_key,
        resolved_tempo_bpm: resolved_tempo,
    })
}

fn default_key_for_mood(mood: JingleMood) -> MusicalKey {
    match mood {
        JingleMood::Bright | JingleMood::Resolved => MusicalKey {
            tonic_pc: 0,
            tonic_name: "C",
            mode: Mode::Major,
        },
        JingleMood::Playful => MusicalKey {
            tonic_pc: 7,
            tonic_name: "G",
            mode: Mode::Major,
        },
        JingleMood::Calm | JingleMood::Warm => MusicalKey {
            tonic_pc: 5,
            tonic_name: "F",
            mode: Mode::Major,
        },
        JingleMood::Serious => MusicalKey {
            tonic_pc: 9,
            tonic_name: "A",
            mode: Mode::Minor,
        },
        JingleMood::Urgent => MusicalKey {
            tonic_pc: 2,
            tonic_name: "D",
            mode: Mode::Minor,
        },
        JingleMood::Curious => MusicalKey {
            tonic_pc: 2,
            tonic_name: "D",
            mode: Mode::Dorian,
        },
    }
}

fn default_voice_for_mood(mood: JingleMood, origin: SoundOrigin) -> Voice {
    if origin == SoundOrigin::Electronic {
        return match mood {
            JingleMood::Bright | JingleMood::Resolved => Voice::Chime,
            JingleMood::Urgent | JingleMood::Playful => Voice::Synth,
            JingleMood::Serious => Voice::Pad,
            _ => Voice::Pluck,
        };
    }
    match mood {
        JingleMood::Bright => Voice::Bell,
        JingleMood::Calm | JingleMood::Warm => Voice::Piano,
        JingleMood::Playful | JingleMood::Curious => Voice::Marimba,
        JingleMood::Serious => Voice::Brass,
        JingleMood::Urgent => Voice::Pluck,
        JingleMood::Resolved => Voice::Piano,
    }
}

#[allow(clippy::too_many_arguments)]
fn compose_motif(
    mood: JingleMood,
    tempo_bpm: f64,
    seconds: f64,
    key: MusicalKey,
    brief_voice: Option<Voice>,
    style: &ResolvedSoundStyle,
    base_seed: u64,
    candidate: u32,
    _rng: &mut Rng,
) -> Vec<PlannedNote> {
    let beat_s = 60.0 / tempo_bpm;
    let voice = brief_voice.unwrap_or_else(|| default_voice_for_mood(mood, style.origin));
    let scale = key.mode.scale();
    let base_midi = 60 + key.tonic_pc; // C4..B4 octave

    // Candidate-indexed melodic degree patterns (0-indexed scale degrees, >= 7 wraps +octave).
    // Simple harmony rules: strong tonic/dominant anchors, stepwise bridges, clean cadence.
    const RISING: [&[i8]; 4] = [
        &[0, 2, 4, 5, 7],
        &[0, 1, 2, 4, 7],
        &[0, 4, 5, 6, 7],
        &[0, 2, 3, 4, 7],
    ];
    const FALLING: [&[i8]; 4] = [
        &[7, 5, 4, 2, 0],
        &[7, 4, 3, 2, 0],
        &[7, 6, 4, 2, 0],
        &[4, 3, 2, 1, 0],
    ];
    const CURIOUS: [&[i8]; 4] = [
        &[0, 2, 4, 3, 4],
        &[0, 4, 2, 5, 4],
        &[0, 1, 4, 6, 4],
        &[0, 2, 4, 6, 4],
    ];
    const PLAYFUL: [&[i8]; 4] = [
        &[0, 4, 2, 5, 4, 7],
        &[0, 2, 4, 2, 7, 4],
        &[4, 5, 4, 2, 0, 4],
        &[0, 2, 5, 4, 7],
    ];
    const SERIOUS: [&[i8]; 4] = [
        &[0, 0, 4, 3, 0],
        &[0, 2, 4, 5, 4, 0],
        &[4, 3, 2, 1, 0],
        &[0, 4, 5, 3, 0],
    ];
    const STEADY: [&[i8]; 4] = [
        &[0, 0, 1, 0, 0],
        &[2, 2, 1, 2, 2],
        &[4, 4, 5, 4, 4],
        &[0, 1, 0, -1, 0],
    ];
    const ARCH: [&[i8]; 4] = [
        &[0, 2, 5, 4, 2, 0],
        &[0, 4, 7, 5, 2, 0],
        &[2, 4, 7, 6, 4, 2],
        &[0, 1, 4, 6, 4, 0],
    ];
    const DEFAULT_PAT: [&[i8]; 4] = [
        &[0, 2, 4, 5, 7],
        &[0, 4, 2, 5, 4, 0],
        &[0, 2, 5, 7, 4],
        &[0, 4, 5, 3, 2, 0],
    ];

    let pattern_bank: [&[i8]; 4] = match (mood, style.contour) {
        (_, Some(ContourShape::Rising)) => RISING,
        (_, Some(ContourShape::Falling)) => FALLING,
        (_, Some(ContourShape::Steady)) => STEADY,
        (_, Some(ContourShape::Arch)) => ARCH,
        (JingleMood::Curious, _) => CURIOUS,
        (JingleMood::Playful, _) => PLAYFUL,
        (JingleMood::Serious | JingleMood::Urgent, _) => SERIOUS,
        _ => DEFAULT_PAT,
    };

    let mut base_rng = Rng::new(base_seed);
    let pat_offset = (base_rng.bits() as usize) % pattern_bank.len();
    let pat_idx = (candidate as usize - 1 + pat_offset) % pattern_bank.len();
    let base_pat = pattern_bank[pat_idx];

    // Account for meter numerator AND denominator (`6/8` has eighth subdivisions in 3.0 quarter-note bars
    // vs `6/4` having 6.0 quarter-note bars).
    let usable_s = (seconds - 0.35).max(0.6);
    let is_compound_eighth = style.meter.is_some_and(|(n, d)| d == 8 && n >= 6);
    let mut step_beats = if is_compound_eighth || seconds <= 2.2 {
        0.5
    } else {
        1.0
    };
    while step_beats > 0.25 && beat_s * step_beats > (seconds - 0.16) / 2.2 {
        // Halve slow-tempo note steps iteratively (1.0 -> 0.5 -> 0.25) so >=3 notes fit cleanly.
        step_beats *= 0.5;
    }

    let mut notes = Vec::new();
    let total_slots = ((usable_s / (beat_s * step_beats)).floor() as usize).max(3);
    let max_notes = if seconds <= 4.0 { 10 } else { 44 };
    let count = total_slots.min(max_notes);
    let bar_quarters = style.meter.map_or(4.0, |(n, d)| {
        f64::from(n.max(1)) * (4.0 / f64::from(d.max(1)))
    });

    for i in 0..count {
        let is_last_slot =
            i + 1 == count || (i as f64 + 1.0) * step_beats * beat_s >= seconds - 0.12;
        let deg = if is_last_slot && count >= 3 {
            match mood {
                JingleMood::Curious => 4,
                _ => {
                    if style.contour == Some(ContourShape::Rising) {
                        7
                    } else {
                        0
                    }
                }
            }
        } else if count <= 3
            && i == 1
            && !base_pat[..count.min(base_pat.len()).saturating_sub(1)].contains(&2)
        {
            // Preserve the mode-defining third on compact 3-note 1-second motifs.
            2
        } else {
            let pat_i = if seconds > 4.0 && tempo_bpm >= 150.0 {
                let phrase_shift = if (i / 4) % 2 == 1 { 2 } else { 0 };
                (i + phrase_shift) % base_pat.len()
            } else {
                i % base_pat.len()
            };
            base_pat[pat_i]
        };
        let oct = deg.div_euclid(scale.len() as i8);
        let idx = deg.rem_euclid(scale.len() as i8) as usize;
        let midi = (i32::from(base_midi) + i32::from(scale[idx]) + i32::from(oct) * 12)
            .clamp(36, 96) as u8;

        let nominal_beats = i as f64 * step_beats;
        let mut shifted_beats = nominal_beats;
        if style.meter_free || style.groove.unpulsed {
            shifted_beats += 0.06 * sin_turns(i as f64 * 0.31);
        } else {
            if style.groove.swung && (nominal_beats * 2.0).round() as usize % 2 == 1 {
                shifted_beats += 0.16 * step_beats;
            }
            if style.groove.syncopated && i > 0 && i + 1 < count && i % 2 == 1 {
                shifted_beats -= 0.12 * step_beats;
            }
        }
        let start_s = (shifted_beats * beat_s).max(0.0);
        if start_s >= seconds - 0.12 {
            break;
        }
        let is_last = i + 1 == count || (shifted_beats + step_beats) * beat_s >= seconds - 0.12;
        let artic = if style.groove.unpulsed {
            1.08
        } else if style.groove.driving {
            0.72
        } else {
            0.90
        };
        let length_s = if is_last {
            (seconds - start_s - 0.08).clamp(0.18, 1.8)
        } else {
            (beat_s * step_beats * artic).clamp(0.08, 1.2)
        };
        let rem = nominal_beats % bar_quarters;
        let downbeat = rem < 1e-6 || (bar_quarters - rem).abs() < 1e-6;
        let mut vel: f64 = if style.meter_free || style.groove.unpulsed {
            0.80
        } else if style.groove.driving {
            if downbeat { 0.96 } else { 0.88 }
        } else if downbeat || is_last {
            0.89
        } else {
            0.79
        };
        if style.groove.syncopated && i % 2 == 1 {
            vel = (vel + 0.06).min(1.0);
        }

        notes.push(PlannedNote {
            midi,
            start_s,
            length_s,
            voice,
            velocity: vel,
            label: midi_name(midi),
        });
    }
    notes
}

#[allow(clippy::too_many_arguments)]
fn add_harmonic_support(
    mono: &mut [f64],
    key: MusicalKey,
    tempo_bpm: f64,
    seconds: f64,
    style: &ResolvedSoundStyle,
    planned: &[PlannedNote],
    explicit_notes: bool,
    rng: &mut Rng,
) {
    let beat_s = 60.0 / tempo_bpm;
    let scale = key.mode.scale();
    // Root + fifth bass notes in octave 3 (e.g. C3 = 48 + tonic_pc), with >200 Hz harmonics.
    let root_midi = 48 + key.tonic_pc;
    let fifth_midi = root_midi + scale.get(4).copied().unwrap_or(7);

    let mut t_beat = 0.0;
    let mut step = 0usize;
    while t_beat < seconds - 0.25 {
        let midi = if tempo_bpm >= 150.0 {
            if step % 2 == 1 { fifth_midi } else { root_midi }
        } else if step % 4 == 2 {
            fifth_midi
        } else {
            root_midi
        };
        let dur = (beat_s * if tempo_bpm >= 150.0 { 0.72 } else { 0.95 })
            .min(seconds - t_beat - 0.05)
            .max(0.10);
        let bass_voice = synthesize_voice(Voice::Bass, midi_to_hz(midi), dur, style.origin, rng);
        add(mono, &bass_voice, t_beat, 0.36);

        // Keep beat pulse articulate in motif mode when dense/driving, or on long/fast motifs
        // (>4 s and >=150 BPM) without injecting beats into explicit brief.notes compositions.
        if !explicit_notes
            && (style.density == DensityLevel::Dense
                || style.groove.driving
                || (seconds > 4.0 && tempo_bpm >= 150.0))
        {
            let click = hit(noise(samples(0.025), rng), 0.0005, 0.005);
            let pulse_gain = if seconds > 4.0 && tempo_bpm >= 150.0 {
                if step % 2 == 0 { 0.30 } else { 0.25 }
            } else {
                0.08
            };
            add(mono, &lowpass(&click, 3400.0), t_beat, pulse_gain);
        }
        t_beat += beat_s;
        step += 1;
    }

    // Gentle tonic triad pad on first note if not sparse (including tonic anchor so thirds/fifths stay grounded).
    if style.density != DensityLevel::Sparse && !planned.is_empty() {
        let tonic = 60 + key.tonic_pc;
        let third = tonic + scale.get(2).copied().unwrap_or(4);
        let fifth = tonic + scale.get(4).copied().unwrap_or(7);
        let pad_dur = (seconds - 0.15).max(0.4);
        let p_root = synthesize_voice(Voice::Pad, midi_to_hz(tonic), pad_dur, style.origin, rng);
        add(mono, &p_root, 0.0, 0.22);
        for m in [third, fifth] {
            let p = synthesize_voice(Voice::Pad, midi_to_hz(m), pad_dur, style.origin, rng);
            add(mono, &p, 0.0, 0.12);
        }
    }
}

fn synthesize_voice(
    voice: Voice,
    hz: f64,
    length_s: f64,
    origin: SoundOrigin,
    rng: &mut Rng,
) -> Vec<f64> {
    let tail = match voice {
        Voice::Bell | Voice::Chime => 0.35,
        Voice::Pad => 0.25,
        Voice::Piano | Voice::Marimba => 0.20,
        _ => 0.10,
    };
    let total_s = (length_s + tail).max(0.06);
    let n = samples(total_s);
    let mut out = vec![0.0; n];

    match voice {
        Voice::Bell => {
            for &(ratio, tau_m, amp) in &[
                (1.0, 0.55, 0.65),
                (2.0, 0.38, 0.38),
                (2.76, 0.22, 0.22),
                (4.07, 0.12, 0.12),
            ] {
                let p = ring(hz * ratio, hz * ratio, (total_s * tau_m).max(0.02), total_s);
                add(&mut out, &p, 0.0, amp);
            }
        }
        Voice::Chime => {
            for &(ratio, tau_m, amp) in &[
                (1.0, 0.65, 0.65),
                (2.0, 0.42, 0.35),
                (3.0, 0.25, 0.20),
                (4.5, 0.14, 0.10),
            ] {
                let p = ring(hz * ratio, hz * ratio, (total_s * tau_m).max(0.02), total_s);
                add(&mut out, &p, 0.0, amp);
            }
        }
        Voice::Marimba => {
            for &(ratio, tau_m, amp) in &[(1.0, 0.42, 0.80), (4.0, 0.10, 0.28), (9.2, 0.03, 0.08)] {
                let p = ring(
                    hz * ratio,
                    hz * ratio,
                    (total_s * tau_m).max(0.015),
                    total_s,
                );
                add(&mut out, &p, 0.0, amp);
            }
            let mallet = hit(noise(samples(0.015), rng), 0.0004, 0.002);
            add(&mut out, &lowpass(&mallet, 2200.0), 0.0, 0.16);
        }
        Voice::Pluck => {
            for (h, amp) in [
                (1.0, 0.60),
                (2.0, 0.35),
                (3.0, 0.22),
                (4.0, 0.14),
                (5.0, 0.08),
            ] {
                let tau = (length_s * 0.65) / h;
                let p = ring(hz * h, hz * h, tau.max(0.015), total_s);
                add(&mut out, &p, 0.0, amp);
            }
        }
        Voice::Piano => {
            for (h, amp) in [
                (1.0, 0.62),
                (2.0, 0.38),
                (3.0, 0.20),
                (4.0, 0.11),
                (5.0, 0.05),
            ] {
                let tau = (total_s * 0.52) / (0.6 + 0.4 * h);
                let p = ring(hz * h, hz * h, tau.max(0.02), total_s);
                add(&mut out, &p, 0.0, amp);
            }
            if origin != SoundOrigin::Electronic {
                let hammer = hit(noise(samples(0.012), rng), 0.0004, 0.002);
                add(&mut out, &lowpass(&hammer, 1800.0), 0.0, 0.12);
            }
        }
        Voice::Brass => {
            let mut phase = 0.0;
            for (i, s) in out.iter_mut().enumerate() {
                let t = time(i);
                let env =
                    (t / 0.022).min(1.0) * (1.0 - (t - length_s).max(0.0) / tail).clamp(0.0, 1.0);
                let pitch_glide = hz * (1.0 - 0.02 * exp(-t / 0.015));
                phase += pitch_glide / RATE as f64;
                *s = env
                    * (0.50 * sin_turns(phase)
                        + 0.30 * sin_turns(phase * 2.0)
                        + 0.20 * sin_turns(phase * 3.0)
                        + 0.12 * sin_turns(phase * 4.0));
            }
        }
        Voice::Pad => {
            let atk = (length_s * 0.25).clamp(0.02, 0.18);
            for (i, s) in out.iter_mut().enumerate() {
                let t = time(i);
                let env =
                    (t / atk).min(1.0) * (1.0 - (t - length_s).max(0.0) / tail).clamp(0.0, 1.0);
                let a = sin_turns(hz * t);
                let b = sin_turns(hz * 1.003 * t);
                let c = sin_turns(hz * 0.997 * t);
                let h2 = sin_turns(hz * 2.0 * t);
                *s = env * (0.30 * (a + b + c) + 0.18 * h2);
            }
        }
        Voice::Bass => {
            // Includes strong 2nd/3rd harmonics (>200 Hz) so bass stays clear on small speakers.
            for (i, s) in out.iter_mut().enumerate() {
                let t = time(i);
                let env =
                    (t / 0.008).min(1.0) * (1.0 - (t - length_s).max(0.0) / tail).clamp(0.0, 1.0);
                *s = env
                    * (0.55 * sin_turns(hz * t)
                        + 0.35 * sin_turns(hz * 2.0 * t)
                        + 0.20 * sin_turns(hz * 3.0 * t));
            }
        }
        Voice::Synth => {
            for (i, s) in out.iter_mut().enumerate() {
                let t = time(i);
                let env =
                    (t / 0.006).min(1.0) * (1.0 - (t - length_s).max(0.0) / tail).clamp(0.0, 1.0);
                let bright = exp(-t / (length_s * 0.6).max(0.05));
                *s = env
                    * (0.55 * sin_turns(hz * t)
                        + 0.30 * bright * sin_turns(hz * 2.0 * t)
                        + 0.18 * bright * sin_turns(hz * 3.0 * t));
            }
        }
    }

    // Apply SoundOrigin timbral layering across all voices (acoustic strike vs hybrid shimmer vs electronic purity).
    match origin {
        SoundOrigin::Acoustic => {
            if !matches!(voice, Voice::Piano | Voice::Marimba) {
                let body = hit(noise(samples(0.012).min(n), rng), 0.0004, 0.002);
                add(&mut out, &lowpass(&body, 2000.0), 0.0, 0.09);
            }
        }
        SoundOrigin::Electronic => {
            for (i, s) in out.iter_mut().enumerate() {
                let t = time(i);
                let shimmer = exp(-t / (total_s * 0.4).max(0.04));
                *s = *s * 0.90 + 0.08 * shimmer * sin_turns(hz * 2.0 * t);
            }
        }
        SoundOrigin::Hybrid => {
            let click = hit(noise(samples(0.010).min(n), rng), 0.0003, 0.0018);
            add(&mut out, &lowpass(&click, 2400.0), 0.0, 0.07);
            for (i, s) in out.iter_mut().enumerate() {
                let t = time(i);
                *s = *s * 0.88 + 0.10 * exp(-t / 0.20) * sin_turns(hz * 2.0 * t);
            }
        }
    }

    // Ensure clean zero-crossing taper on individual voice buffer.
    shape(out, |t| {
        let end_fade = ((total_s - t) / 0.004).clamp(0.0, 1.0);
        (t / 0.002).min(1.0) * end_fade
    })
}

fn midi_name(midi: u8) -> String {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
    ];
    let pc = (midi % 12) as usize;
    let oct = i32::from(midi / 12) - 1;
    format!("{}{oct}", NAMES[pc])
}
