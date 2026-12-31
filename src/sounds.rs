//! Physical and interface sound-effect synthesis (`sound.effect`), preserving the 15 named
//! sounds as presets and adding general events, materials, sizes, forces, seamless loops,
//! `cdsz` styling, rough mode, and cut-ready marks.

use cgs::noun::{Mark, MarkKind, MarkPosition};
use serde_json::json;

use crate::brief::{
    EffectEvent, Material, Mode, MusicalKey, ResolvedEffect, Size, SoundPreset, midi_to_hz,
};
use crate::math::{pow2, sin_turns, tanh};
use crate::style::{
    AttackShape, ContourShape, DensityLevel, ReleaseShape, ResolvedSoundStyle, SoundOrigin,
    VariationMode,
};
use crate::synth::{
    RATE, Rng, add, add_wrapped, apply_style_pipeline, band, circular_wrap, duration_ms,
    gliding_band, hit, level, loop_noise, modal_bank, noise, pink_noise, quantise,
    render_space_and_stereo, ring, samples, shape, swell, time, waver,
};

#[derive(Clone, Debug)]
pub struct RenderedEffect {
    pub channels: u16,
    pub duration_ms: u64,
    pub is_loop: bool,
    pub takes: Vec<Vec<i32>>,
    pub marks: Vec<Mark>,
}

struct TakeCtx {
    seconds: f64,
    pitch: f64,
    decay: f64,
    brightness: f64,
    punch: f64,
    roughness: f64,
    density: DensityLevel,
    key: Option<MusicalKey>,
    attack: Option<AttackShape>,
    rng: Rng,
}

impl TakeCtx {
    fn tuned_hz(&self, concert_hz: f64) -> f64 {
        concert_hz.clamp(25.0, RATE as f64 * 0.43)
    }

    fn key_tonic_hz(&self, default_hz: f64) -> f64 {
        match self.key {
            Some(k) if k.mode != Mode::Atonal => midi_to_hz(60 + k.tonic_pc),
            _ => default_hz,
        }
    }

    fn key_third_semitones(&self) -> f64 {
        match self.key.map(|k| k.mode) {
            Some(Mode::Minor | Mode::Dorian) => 3.0,
            Some(Mode::Phrygian) => 1.0,
            _ => 4.0,
        }
    }

    fn key_fifth_semitones(&self) -> f64 {
        match self.key.map(|k| k.mode) {
            Some(Mode::Lydian) => 6.0,
            _ => 7.0,
        }
    }
    fn hz(&self, hz: f64) -> f64 {
        (hz * self.pitch).clamp(25.0, RATE as f64 * 0.43)
    }

    fn hi_hz(&self, hz: f64) -> f64 {
        (hz * self.pitch * self.brightness).clamp(80.0, RATE as f64 * 0.44)
    }

    fn tau(&self, seconds: f64) -> f64 {
        (seconds * self.decay).max(0.001)
    }

    fn len(&self) -> usize {
        samples(self.seconds)
    }

    fn hiss(&mut self, seconds: f64, lo: f64, hi: f64) -> Vec<f64> {
        let raw = noise(samples(seconds), &mut self.rng);
        level(band(&raw, self.hz(lo), self.hi_hz(hi)), 1.0)
    }

    /// Contact/rupture hiss whose macro resonance floor responds to size/material while retaining
    /// microscopic HF texture (`hi >= min_hi_hz`) so huge objects do not vanish below 6 kHz.
    fn hiss_min_top(&mut self, seconds: f64, lo: f64, hi: f64, min_hi_hz: f64) -> Vec<f64> {
        let raw = noise(samples(seconds), &mut self.rng);
        let lo_h = self.hz(lo).min(min_hi_hz * 0.45);
        let hi_h = self.hi_hz(hi).max(min_hi_hz).min(RATE as f64 * 0.44);
        level(band(&raw, lo_h, hi_h), 1.0)
    }

    fn pink_hiss_min_top(&mut self, seconds: f64, lo: f64, hi: f64, min_hi_hz: f64) -> Vec<f64> {
        let raw = pink_noise(samples(seconds), &mut self.rng);
        let lo_h = self.hz(lo).min(min_hi_hz * 0.45);
        let hi_h = self.hi_hz(hi).max(min_hi_hz).min(RATE as f64 * 0.44);
        level(band(&raw, lo_h, hi_h), 1.0)
    }

    fn knock(&self, into: &mut [f64], hz: f64, tau: f64, at: f64, gain: f64) {
        let tau = self.tau(tau);
        let f = self.hz(hz);
        let tone = ring(f, f, tau, (8.0 * tau).min(self.seconds));
        add(into, &tone, at, gain);
    }
}

/// Resolves effective duration in seconds and updates `used_fields` / `not_followed` for `duration`.
pub fn resolve_effect_seconds(effect: &ResolvedEffect, style: &mut ResolvedSoundStyle) -> f64 {
    if let Some(sec) = effect.explicit_seconds {
        if let Some((lo, hi)) = style.duration_range {
            if (lo..=hi).contains(&sec) {
                style.mark_used("duration");
            } else {
                style.mark_not_followed(
                    "duration",
                    json!([lo, hi]),
                    format!("explicit brief.seconds ({sec:.2}s) overrides cdsz duration range"),
                );
            }
        }
        return sec;
    }
    if let Some((lo, hi)) = style.duration_range {
        if effect.stretched || effect.event.is_continuous() {
            let chosen = lo.clamp(0.15, 30.0);
            if (lo..=hi).contains(&chosen) {
                style.mark_used("duration");
                return chosen;
            }
        }
        let natural = effect.default_seconds;
        if (lo..=hi).contains(&natural) {
            style.mark_used("duration");
        } else {
            style.mark_not_followed(
                "duration",
                json!([lo, hi]),
                format!(
                    "fixed one-shot event uses its physical length ({natural:.2}s) outside [{lo}, {hi}]"
                ),
            );
        }
        return natural;
    }
    effect.default_seconds
}

/// Renders all takes, marks, and channel format for a `sound.effect` order.
pub fn render_effect(
    effect: &ResolvedEffect,
    style: &mut ResolvedSoundStyle,
    rough: bool,
    candidate: Option<u32>,
) -> RenderedEffect {
    let seconds = resolve_effect_seconds(effect, style);
    let is_loop = effect.loop_seam || style.release == Some(ReleaseShape::Loop);
    let is_continuous = effect.event.is_continuous();
    let takes = if effect.explicit_takes.is_none() && style.variation == Some(VariationMode::Single)
    {
        1
    } else {
        effect.takes
    };

    if is_loop
        && let Some(rel) = style.release
        && rel != ReleaseShape::Loop
    {
        let label = match rel {
            ReleaseShape::CleanStop => "clean-stop",
            ReleaseShape::RingOut => "ring-out",
            ReleaseShape::FadeOut => "fade-out",
            ReleaseShape::Loop => "loop",
        };
        style.mark_not_followed(
            "release",
            json!(label),
            "seamless loop repeats continuously without a release fade or cutoff",
        );
    }

    if style.variation == Some(VariationMode::Single) && takes > 1 {
        style.mark_not_followed(
            "variation",
            json!("single"),
            format!("brief ordered {takes} distinct takes"),
        );
    } else if matches!(
        style.variation,
        Some(VariationMode::Varied | VariationMode::Stepped)
    ) && takes == 1
    {
        style.mark_not_followed(
            "variation",
            json!(if style.variation == Some(VariationMode::Stepped) {
                "stepped"
            } else {
                "varied"
            }),
            "single-take order has no take-to-take variation",
        );
    }
    if is_loop && style.has_used("attack") {
        style.mark_not_followed(
            "attack",
            json!("loop"),
            "seamless loops omit fade-in envelopes to keep wrap continuity exact",
        );
    }
    let has_pitch_key = matches!(
        effect.event,
        EffectEvent::Success
            | EffectEvent::Error
            | EffectEvent::Notice
            | EffectEvent::Rise
            | EffectEvent::Fall
    );
    if !has_pitch_key && style.has_used("key") {
        style.mark_not_followed(
            "key",
            json!(effect.event.name()),
            "event is unpitched noise or inharmonic modal impact without a musical key",
        );
    }
    let accepts_contour = !is_loop
        && !matches!(effect.preset, Some(SoundPreset::Drawer | SoundPreset::Page))
        && matches!(
            effect.event,
            EffectEvent::Whoosh
                | EffectEvent::Rise
                | EffectEvent::Fall
                | EffectEvent::Slide
                | EffectEvent::Tear
        );
    if !accepts_contour && style.has_used("contour") {
        style.mark_not_followed(
            "contour",
            json!(effect.event.name()),
            "fixed-envelope cue or stationary loop does not trace an external pitch contour",
        );
    }

    let cand_salt = u64::from(candidate.unwrap_or(1)).wrapping_mul(0x517c_c1b7_2722_0a95);
    let seed = effect.seed ^ cand_salt;
    let marks = build_marks(effect, seconds, is_loop);

    let mut rendered_takes = Vec::with_capacity(usize::from(takes));
    let mut target_energy: Option<f64> = None;

    for take_idx in 0..takes {
        let mut best: Option<(f64, Vec<f64>, ResolvedSoundStyle)> = None;
        let draws: u64 = if rough { 1 } else { 32 };
        for draw in 0..draws {
            let k = take_key(seed, effect.event.name(), take_idx, draw);
            let mut take_style = style.clone();
            let mono = if rough {
                render_rough_effect(effect, seconds, is_loop, take_idx, &marks)
            } else {
                render_single_mono(effect, seconds, is_loop, take_idx, k, &mut take_style)
            };
            let (channels, spaced) = render_space_and_stereo(&mono, &take_style, is_loop);
            let shaped = apply_style_pipeline(
                spaced,
                channels,
                &mut take_style,
                is_loop,
                is_continuous,
                false,
            );
            let e = energy(&shaped);
            let dist = target_energy.map_or(0.0, |ref_e| {
                (e / ref_e.max(1e-12)).max(ref_e / e.max(1e-12))
            });
            let dup = rendered_takes.iter().any(|prev: &Vec<f64>| {
                let diff: Vec<f64> = prev.iter().zip(&shaped).map(|(a, b)| a - b).collect();
                energy(&diff) < 0.005 * energy(prev).max(1e-12)
            });
            let seam_bad = is_loop && !rough && {
                let (_, _, ws) = crate::facts::end_steps(&shaped, channels);
                ws > 0.020
            };
            let penalty = if dup {
                1e9 + dist
            } else if seam_bad {
                1e6 + dist
            } else {
                dist
            };
            if best.as_ref().is_none_or(|(b, _, _)| penalty < *b) {
                best = Some((penalty, shaped, take_style));
            }
            if !dup && !seam_bad && target_energy.is_none_or(|_| dist <= 1.25) {
                break;
            }
        }
        let (_, chosen, chosen_style) = best.expect("at least one draw");
        if take_idx == 0 {
            *style = chosen_style;
        } else {
            for nf in chosen_style.not_followed {
                style.mark_not_followed(&nf.field, nf.value, &nf.reason);
            }
        }
        if target_energy.is_none() {
            target_energy = Some(energy(&chosen));
        }
        rendered_takes.push(chosen);
    }

    let channels = style.channels();
    let frames = rendered_takes[0].len() / usize::from(channels);
    let takes_i32 = rendered_takes.iter().map(|v| quantise(v)).collect();

    RenderedEffect {
        channels,
        duration_ms: duration_ms(frames),
        is_loop,
        takes: takes_i32,
        marks,
    }
}

const SECOND_CUE_FRAC: f64 = 0.32;

fn build_marks(effect: &ResolvedEffect, seconds: f64, is_loop: bool) -> Vec<Mark> {
    let dur_ms = (seconds * 1000.0).round() as u64;
    let mut marks = vec![Mark {
        id: "start".to_owned(),
        kind: MarkKind::Time,
        position: MarkPosition::Number(0),
        length: Some(dur_ms),
        words: Some(format!(
            "{} ({})",
            effect.event.name(),
            effect.material.name()
        )),
    }];
    match effect.event {
        EffectEvent::Drop => {
            marks.push(Mark {
                id: "hit".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(0),
                length: Some(if seconds >= 0.12 { 98 } else { 45 }),
                words: Some(format!("{} drop hit", effect.material.name())),
            });
            marks.push(Mark {
                id: "hit-1".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(0),
                length: Some(45),
                words: Some(format!("primary {} drop", effect.material.name())),
            });
            if seconds >= 0.12 {
                marks.push(Mark {
                    id: "hit-2".to_owned(),
                    kind: MarkKind::Time,
                    position: MarkPosition::Number(68),
                    length: Some(30),
                    words: Some("secondary bounce".to_owned()),
                });
            }
        }
        EffectEvent::Press => {
            marks.push(Mark {
                id: "hit".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(0),
                length: Some(if seconds > 0.06 { 80 } else { 20 }),
                words: Some("key press hit".to_owned()),
            });
            marks.push(Mark {
                id: "hit-1".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(0),
                length: Some(20),
                words: Some("key press down".to_owned()),
            });
            if seconds > 0.06 {
                marks.push(Mark {
                    id: "hit-2".to_owned(),
                    kind: MarkKind::Time,
                    position: MarkPosition::Number(60),
                    length: Some(20),
                    words: Some("key release".to_owned()),
                });
            }
        }
        EffectEvent::Slide if effect.preset == Some(SoundPreset::Drawer) => {
            let stop_ms = ((seconds - 0.15).max(seconds * 0.6) * 1000.0).round() as i64;
            marks.push(Mark {
                id: "hit".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(stop_ms),
                length: Some(150),
                words: Some("drawer stop knock".to_owned()),
            });
        }
        EffectEvent::Slide if effect.preset == Some(SoundPreset::Page) => {
            let flap_ms = (seconds * 0.74 * 1000.0).round() as i64;
            marks.push(Mark {
                id: "hit".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(flap_ms),
                length: Some(dur_ms.saturating_sub(flap_ms as u64)),
                words: Some("page settle flap".to_owned()),
            });
        }
        EffectEvent::Cut => {
            let tick_ms = ((seconds - 0.02).max(0.05) * 1000.0).round() as i64;
            marks.push(Mark {
                id: "hit".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(tick_ms),
                length: Some(20),
                words: Some("blade lift click".to_owned()),
            });
        }
        EffectEvent::Success | EffectEvent::Error | EffectEvent::Notice => {
            marks.push(Mark {
                id: "hit".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(0),
                length: Some(dur_ms),
                words: Some(format!("{} cue tones", effect.event.name())),
            });
            marks.push(Mark {
                id: "hit-1".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(0),
                length: Some(110),
                words: Some(format!("{} cue first tone", effect.event.name())),
            });
            let second_ms = (seconds * SECOND_CUE_FRAC * 1000.0).round() as i64;
            marks.push(Mark {
                id: "hit-2".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(second_ms),
                length: Some(dur_ms.saturating_sub(second_ms as u64)),
                words: Some(format!("{} cue second tone", effect.event.name())),
            });
        }
        _ if is_loop => {
            marks.push(Mark {
                id: "seam".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(dur_ms as i64),
                length: Some(0),
                words: Some("seamless loop wrap".to_owned()),
            });
        }
        _ if effect.event.is_percussive_head() => {
            marks.push(Mark {
                id: "hit".to_owned(),
                kind: MarkKind::Time,
                position: MarkPosition::Number(0),
                length: Some(dur_ms),
                words: Some(format!(
                    "{} ({})",
                    effect.event.name(),
                    effect.material.name()
                )),
            });
        }
        _ => {}
    }
    marks.push(Mark {
        id: "end".to_owned(),
        kind: MarkKind::Time,
        position: MarkPosition::Number(dur_ms as i64),
        length: Some(0),
        words: Some("effect end".to_owned()),
    });
    marks
}

/// Rough mode: plain sine/triangle markers at exact event timestamps, complete marks.
fn render_rough_effect(
    effect: &ResolvedEffect,
    seconds: f64,
    is_loop: bool,
    take_idx: u8,
    marks: &[Mark],
) -> Vec<f64> {
    let n = samples(seconds);
    let mut out = vec![0.0; n];
    let take_pitch = 1.0 + 0.035 * f64::from(take_idx);
    let take_gain = 1.0 - 0.05 * f64::from(take_idx);
    if is_loop {
        // Integer-cycle soft plain tone so loop seam is exact even in rough mode.
        let cycles = (220.0 * take_pitch * seconds).round().max(1.0);
        for (i, v) in out.iter_mut().enumerate() {
            *v = 0.25 * take_gain * sin_turns(cycles * (i as f64 / n as f64));
        }
        return out;
    }
    let base_hz = match effect.size {
        Size::Tiny => 880.0,
        Size::Small => 660.0,
        Size::Medium => 440.0,
        Size::Large => 293.66,
        Size::Huge => 196.0,
    };
    for (idx, m) in marks.iter().enumerate() {
        let MarkPosition::Number(pos_ms) = m.position else {
            continue;
        };
        let dur_s = m
            .length
            .map_or(0.08, |ms| (ms as f64 / 1000.0).max(0.04))
            .min(seconds);
        let freq = base_hz * take_pitch * (1.0 + 0.25 * idx as f64);
        let tone = ring(freq, freq, (dur_s * 0.45).max(0.02), dur_s);
        add(&mut out, &tone, pos_ms as f64 / 1000.0, 0.8 * take_gain);
    }
    out
}

fn render_single_mono(
    effect: &ResolvedEffect,
    seconds: f64,
    is_loop: bool,
    take_idx: u8,
    seed: u64,
    style: &mut ResolvedSoundStyle,
) -> Vec<f64> {
    let mut rng = Rng::new(seed);
    let (m_pitch, m_decay, m_bright) = effect.material.factors();
    let (s_pitch, s_decay) = effect.size.factors();
    let (f_bright, f_punch, f_rough) = effect.force.factors();

    let step_mult = if style.variation == Some(VariationMode::Stepped) {
        pow2(f64::from(take_idx) / 12.0)
    } else {
        1.0
    };

    let mut t = TakeCtx {
        seconds,
        pitch: if style.key.is_some()
            && (matches!(
                effect.event,
                EffectEvent::Success
                    | EffectEvent::Error
                    | EffectEvent::Notice
                    | EffectEvent::Rise
                    | EffectEvent::Fall
            ) || matches!(effect.preset, Some(SoundPreset::Down | SoundPreset::Gate)))
        {
            // Keep musical key true to concert pitch (size shifts whole octaves only).
            let oct_shift = match effect.size {
                Size::Tiny | Size::Small => 2.0,
                Size::Large | Size::Huge => 0.5,
                Size::Medium => 1.0,
            };
            oct_shift * step_mult * rng.range(0.996, 1.004)
        } else {
            m_pitch * s_pitch * step_mult * rng.range(0.97, 1.03)
        },
        decay: m_decay * s_decay * rng.range(0.92, 1.08),
        brightness: m_bright * f_bright,
        punch: f_punch,
        roughness: f_rough,
        density: style.density,
        key: style.key,
        attack: style.attack,
        rng,
    };

    // Route presets directly to their tuned recipes, upgraded with multi-partial physical models.
    let mut raw = if let Some(preset) = effect.preset {
        match preset {
            SoundPreset::Label => preset_label(&mut t),
            SoundPreset::Slide => friction(&mut t, 700.0, 3500.0, 0.27, style.contour),
            SoundPreset::Strip => friction(&mut t, 1200.0, 5000.0, 0.22, style.contour),
            SoundPreset::Cut => preset_cut(&mut t),
            SoundPreset::Pencil => event_write(&mut t),
            SoundPreset::Down => preset_down(&mut t),
            SoundPreset::Pad => preset_pad(&mut t),
            SoundPreset::Gate => preset_gate(&mut t),
            SoundPreset::Drawer => preset_drawer(&mut t),
            SoundPreset::Tap => event_hit(&mut t, effect.material),
            SoundPreset::Click => preset_click(&mut t),
            SoundPreset::Page => preset_page(&mut t),
            SoundPreset::Whoosh => event_whoosh(&mut t, style.contour),
            SoundPreset::Pop => event_pop(&mut t),
            SoundPreset::Tick => event_tick(&mut t, effect.material),
        }
    } else {
        match effect.event {
            EffectEvent::Hit => event_hit(&mut t, effect.material),
            EffectEvent::Press => preset_click(&mut t),
            EffectEvent::Slide => friction(&mut t, 650.0, 3600.0, 0.28, style.contour),
            EffectEvent::Tear => event_tear(&mut t, style.contour),
            EffectEvent::Whoosh => event_whoosh(&mut t, style.contour),
            EffectEvent::Pop => event_pop(&mut t),
            EffectEvent::Tick => event_tick(&mut t, effect.material),
            EffectEvent::Rise => {
                event_contour_cue(&mut t, style.contour.unwrap_or(ContourShape::Rising))
            }
            EffectEvent::Fall => {
                event_contour_cue(&mut t, style.contour.unwrap_or(ContourShape::Falling))
            }
            EffectEvent::Success => event_success(&mut t),
            EffectEvent::Error => event_error(&mut t),
            EffectEvent::Notice => event_notice(&mut t),
            EffectEvent::Write => event_write(&mut t),
            EffectEvent::Cut => preset_cut(&mut t),
            EffectEvent::Knock => event_knock(&mut t, effect.material),
            EffectEvent::Drop => event_drop(&mut t, effect.material),
            EffectEvent::Hum => event_hum(&mut t, is_loop),
            EffectEvent::Rain => event_rain(&mut t, is_loop),
            EffectEvent::Wind => event_wind(&mut t, is_loop),
            EffectEvent::Room => event_room(&mut t, is_loop),
        }
    };

    // Shape harmonic/grain density across all effects while preserving > 6 kHz air and 220-750 Hz body.
    match style.density {
        DensityLevel::Sparse => {
            let mid = circular_wrap(&raw, is_loop, |s| band(s, 750.0, 1900.0));
            for (s, m) in raw.iter_mut().zip(mid.iter()) {
                *s -= m * 0.16;
            }
        }
        DensityLevel::Moderate => {}
        DensityLevel::Dense => {
            let rich = circular_wrap(&raw, is_loop, |s| band(s, 550.0, 6200.0));
            for (s, r) in raw.iter_mut().zip(rich.iter()) {
                *s = *s * 0.86 + tanh(*r * 1.9) * 0.28;
            }
        }
    }

    // Differentiate origin cleanly on sound.effect (electronic harmonic edge, hybrid octave layer).
    let raw_len = raw.len().max(1) as f64;
    match style.origin {
        SoundOrigin::Acoustic => {}
        SoundOrigin::Electronic => {
            if is_loop {
                let c = (330.0 * t.seconds).round().max(1.0);
                for (i, s) in raw.iter_mut().enumerate() {
                    *s = tanh(*s * 1.35) * 0.88 + 0.06 * sin_turns(c * (i as f64 / raw_len));
                }
            } else {
                for (i, s) in raw.iter_mut().enumerate() {
                    *s = tanh(*s * 1.35) * 0.86 + *s * 0.18 * sin_turns(420.0 * time(i));
                }
            }
        }
        SoundOrigin::Hybrid => {
            if is_loop {
                let c = (165.0 * t.seconds).round().max(1.0);
                for (i, s) in raw.iter_mut().enumerate() {
                    *s = *s * 0.88 + 0.09 * sin_turns(c * (i as f64 / raw_len));
                }
            } else {
                let over = band(&raw, 900.0, 4200.0);
                for (i, s) in raw.iter_mut().enumerate() {
                    *s = *s * 0.90 + tanh(over[i] * 1.4) * 0.22;
                }
            }
        }
    }
    raw
}

/// Sticker slapped on paper: membrane thump + multi-partial paper resonance + skin crackle.
fn preset_label(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let modes = modal_bank(
        &[
            (t.hz(120.0), t.hz(115.0), t.tau(0.045), 0.55),
            (t.hz(195.0), t.hz(195.0), t.tau(0.028), 0.28),
            (t.hz(340.0), t.hz(340.0), t.tau(0.016), 0.14),
        ],
        t.seconds,
    );
    add(&mut out, &modes, 0.0, 0.85);
    let skin = t.hiss_min_top(t.seconds, 1200.0, 7800.0, 8200.0);
    add(
        &mut out,
        &hit(skin, 0.0015, t.tau(0.028)),
        0.0,
        1.35 * t.punch,
    );
    out
}

/// Broadband friction (paper pushed over a mat or strip moved): zero sine tones.
fn friction(
    t: &mut TakeCtx,
    lo: f64,
    hi: f64,
    top: f64,
    contour: Option<ContourShape>,
) -> Vec<f64> {
    let seconds = t.seconds;
    let raw = pink_noise(t.len(), &mut t.rng);
    let n = t.len().max(1) as f64;
    let lo_h = t.hz(lo).min(2400.0);
    // Physical object size shifts macro resonance, not microscopic paper/surface friction grain.
    let hi_h = t.hi_hz(hi).max(6800.0).min(RATE as f64 * 0.44);
    let swept = match contour {
        Some(ContourShape::Rising) => {
            gliding_band(&raw, |_| lo_h, |i| hi_h * (0.75 + 0.40 * i as f64 / n))
        }
        Some(ContourShape::Falling) => {
            gliding_band(&raw, |_| lo_h, |i| hi_h * (1.15 - 0.35 * i as f64 / n))
        }
        Some(ContourShape::Arch) => gliding_band(
            &raw,
            |_| lo_h,
            |i| hi_h * (0.80 + 0.40 * sin_turns(0.5 * i as f64 / n)),
        ),
        _ => band(&raw, lo_h, hi_h),
    };
    let pushed = shape(level(swept, 1.0), |at| swell(at, seconds, top));
    waver(pushed, 0.09, 0.18, &mut t.rng)
}

/// Paper/fabric tearing: broadband fiber-rupture impulses + sweeping fibrous noise.
fn event_tear(t: &mut TakeCtx, contour: Option<ContourShape>) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let raw = pink_noise(t.len(), &mut t.rng);
    let n = t.len().max(1) as f64;
    let lo = t.hz(900.0).min(2200.0);
    let hi = t.hi_hz(8400.0).max(8600.0).min(RATE as f64 * 0.44);
    let sweep = gliding_band(
        &raw,
        |_| lo,
        |i| {
            let u = i as f64 / n;
            match contour {
                Some(ContourShape::Falling) => hi * (1.15 - 0.30 * u),
                Some(ContourShape::Arch) => hi * (0.85 + 0.30 * sin_turns(0.5 * u)),
                Some(ContourShape::Steady) => hi,
                _ => hi * (0.85 + 0.30 * u),
            }
        },
    );
    let base = shape(level(sweep, 1.0), |at| swell(at, t.seconds, 0.35));
    add(&mut out, &base, 0.0, 0.65);

    // Deterministic fiber-rupture bursts across the tear, capped for long clips to keep HF transient grit crisp.
    let mut cursor = 0.015;
    while cursor < t.seconds - 0.03 {
        let burst = t.hiss_min_top(0.022, 1800.0, 9600.0, 9000.0);
        let amp = t.rng.range(0.35, 0.95) * t.punch;
        add(&mut out, &hit(burst, 0.0006, t.tau(0.004)), cursor, amp);
        cursor += t.rng.range(0.012, 0.028);
    }
    out
}

fn preset_cut(t: &mut TakeCtx) -> Vec<f64> {
    let lift = (t.seconds - 0.02).max(0.05);
    let raw = noise(t.len(), &mut t.rng);
    let lo = t.hz(2800.0).min(2400.0);
    let hi = t.hi_hz(8400.0).max(8600.0).min(RATE as f64 * 0.42);
    let n = t.len() as f64;
    let scrape = gliding_band(&raw, |_| lo, |i| hi * (1.0 + 0.12 * i as f64 / n));
    let mut out = shape(level(scrape, 1.0), |at| {
        (at / 0.001).min(1.0) * ((lift - at) / 0.001).clamp(0.0, 1.0)
    });
    let tick = modal_bank(
        &[
            (
                t.hz(3500.0).max(2600.0),
                t.hz(3500.0).max(2600.0),
                t.tau(0.002),
                0.35,
            ),
            (
                t.hz(6800.0).max(6600.0),
                t.hz(6800.0).max(6600.0),
                t.tau(0.0012),
                0.24,
            ),
        ],
        0.02,
    );
    add(&mut out, &tick, lift, 1.0);
    out
}

fn event_write(t: &mut TakeCtx) -> Vec<f64> {
    let graphite = t.hiss(t.seconds, 1800.0, 6000.0);
    let mut pressure = vec![0.0; graphite.len()];
    let mut start = 0.0;
    while start < t.seconds {
        if start > 0.0 && t.seconds - start < 0.040 {
            break;
        }
        let length = t.rng.range(0.060, 0.120);
        let loud = t.rng.range(0.45, 1.0);
        let first = samples(start);
        let m = samples(length).min(pressure.len().saturating_sub(first));
        for (k, p) in pressure[first..first + m].iter_mut().enumerate() {
            *p = loud * (0.1 + 0.9 * sin_turns(k as f64 / m as f64 / 2.0));
        }
        start += length + t.rng.range(0.015, 0.040);
    }
    graphite.iter().zip(&pressure).map(|(a, b)| a * b).collect()
}

fn preset_down(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let first = modal_bank(
        &[
            (t.hz(620.0), t.hz(620.0), t.tau(0.012), 0.8),
            (t.hz(1680.0), t.hz(1680.0), t.tau(0.006), 0.35),
            (t.hz(3250.0), t.hz(3250.0), t.tau(0.003), 0.15),
        ],
        t.seconds,
    );
    let second = modal_bank(
        &[
            (t.hz(1450.0), t.hz(1450.0), t.tau(0.010), 0.5),
            (t.hz(3800.0), t.hz(3800.0), t.tau(0.004), 0.2),
        ],
        t.seconds,
    );
    add(&mut out, &first, 0.0, 1.0);
    add(&mut out, &second, 0.07, 0.75);
    out
}

fn preset_pad(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    // Keep soft pad impact overtones >= 240 Hz audible on small speakers even at Size::Huge
    // (preserving >= 220 Hz energy through the 42.7 ms spectral measurement window).
    let low_fund = t.hz(185.0) < 220.0;
    let modes = modal_bank(
        &[
            (
                t.hz(185.0),
                t.hz(165.0),
                t.tau(0.032),
                if low_fund { 0.45 } else { 0.60 },
            ),
            (
                t.hz(410.0),
                t.hz(395.0),
                t.tau(0.022),
                if low_fund { 0.55 } else { 0.50 },
            ),
            (
                t.hz(640.0).max(260.0),
                t.hz(640.0).max(260.0),
                t.tau(0.016).max(if low_fund { 0.022 } else { 0.0 }),
                if low_fund { 0.52 } else { 0.35 },
            ),
            (
                t.hz(980.0).max(380.0),
                t.hz(980.0).max(380.0),
                t.tau(0.012).max(if low_fund { 0.018 } else { 0.0 }),
                if low_fund { 0.38 } else { 0.24 },
            ),
        ],
        t.seconds,
    );
    add(&mut out, &modes, 0.0, 1.0);
    let crumb = t.hiss_min_top(t.seconds, 450.0, 2600.0, 1400.0);
    add(&mut out, &hit(crumb, 0.001, t.tau(0.014)), 0.0, 0.35);
    out
}

fn preset_gate(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let modes = modal_bank(
        &[
            (t.hz(240.0), t.hz(240.0), t.tau(0.032), 0.65),
            (t.hz(510.0), t.hz(510.0), t.tau(0.026), 0.45),
            (t.hz(1080.0), t.hz(1080.0), t.tau(0.012), 0.20),
        ],
        t.seconds,
    );
    add(&mut out, &modes, 0.0, 1.0);
    let swish = shape(t.hiss(0.4, 800.0, 3000.0), |at| swell(at, 0.4, 0.5));
    add(&mut out, &swish, 0.03, 0.4);
    out
}

fn preset_drawer(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let slide = (t.seconds - 0.15).max(t.seconds * 0.6);
    let raw = pink_noise(samples(slide), &mut t.rng);
    let lo = t.hz(150.0).min(240.0);
    let hi = t.hi_hz(1400.0).max(650.0);
    let rumble = shape(level(band(&raw, lo, hi), 1.0), |at| {
        let start = 0.1 + 0.9 * (at / 0.05).min(1.0);
        let stop = ((slide - at) / 0.02).clamp(0.0, 1.0);
        start * stop * (1.0 + 0.45 * sin_turns(20.0 * at))
    });
    add(&mut out, &rumble, 0.0, 0.78);
    let stop_knock = modal_bank(
        &[
            (t.hz(190.0), t.hz(185.0), t.tau(0.024), 0.70),
            (t.hz(440.0), t.hz(440.0), t.tau(0.012), 0.30),
        ],
        0.15,
    );
    add(&mut out, &stop_knock, slide, 0.85);
    out
}

/// Modal rigid-body hit with contact noise burst and 5 inharmonic partials whose decay shrinks
/// with frequency (Chaigne & Doutaut 1997 / Rossing), keeping >220 Hz presence and HF attack bite.
fn event_hit(t: &mut TakeCtx, material: Material) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let (f0, ratios, q_scale): (f64, &[f64], f64) = match material {
        Material::Metal => (520.0, &[1.0, 2.76, 5.40, 8.93, 13.34], 2.2),
        Material::Glass => (560.0, &[1.0, 2.76, 5.40, 8.93, 13.34], 2.2),
        Material::Plastic => (420.0, &[1.0, 2.76, 5.40, 8.93, 13.34], 0.80),
        Material::Stone => (240.0, &[1.0, 1.92, 3.15, 4.40], 0.9),
        Material::Paper | Material::Card => (220.0, &[1.0, 1.59, 2.29, 3.15, 4.90], 0.65),
        Material::Soft => (245.0, &[1.0, 1.58, 2.35, 3.45, 5.20], 0.55),
        _ => (250.0, &[1.0, 2.76, 5.40, 8.93], 1.0), // Euler-Bernoulli wood bar
    };
    let base_tau = 0.026 * q_scale;
    let low_fund = t.hz(f0 * ratios[0]) < 155.0;
    let partials: Vec<(f64, f64, f64, f64)> = ratios
        .iter()
        .enumerate()
        .map(|(i, &r)| {
            let amp = if material == Material::Plastic {
                match i {
                    0 => 0.52,
                    1 => 0.62,
                    2 => 0.55,
                    3 => 0.38,
                    _ => 0.24,
                }
            } else if low_fund {
                match i {
                    0 => 0.55,
                    1 => 0.56,
                    2 => 0.52,
                    3 => 0.38,
                    _ => 0.28,
                }
            } else {
                match i {
                    0 => 0.72,
                    1 => 0.56,
                    2 => 0.34,
                    3 => 0.24,
                    _ => 0.20,
                }
            };
            let raw_tau = t.tau(base_tau / (1.0 + 0.45 * i as f64));
            let mut freq = t.hz(f0 * r);
            if i >= 2 && freq < 260.0 {
                // Ensure upper resonant partials stay audible above 220 Hz on small speakers.
                freq = (freq * 1.4).max(260.0);
            }
            // Let modal energy finish decaying naturally inside the clip window, while keeping
            // >=220 Hz harmonics sustaining beside sub-220 fundamentals across the measurement window.
            let min_tau = if low_fund && freq >= 240.0 {
                0.020
            } else {
                0.012
            };
            let tau = raw_tau.min((t.seconds * 0.28 / (1.0 + 0.25 * i as f64)).max(min_tau));
            let tau = if low_fund && freq >= 240.0 {
                tau.max(min_tau)
            } else {
                tau
            };
            (freq, freq, tau, amp)
        })
        .collect();
    let modes = modal_bank(&partials, t.seconds);
    add(&mut out, &modes, 0.0, 0.85);

    // Initial contact transient burst with ~4-15 ms damped decay, preserving >6 kHz bite
    // on crisp rigid contacts (metal, glass, plastic, paper, card).
    let crisp_top = matches!(
        material,
        Material::Metal | Material::Glass | Material::Plastic | Material::Paper | Material::Card
    );
    let snap = if crisp_top {
        t.hiss_min_top(t.seconds.min(0.04), 1900.0, 9600.0, 8400.0)
    } else {
        t.hiss_min_top(t.seconds.min(0.04), 600.0, 4800.0, 1800.0)
    };
    let snap_hit = hit(
        snap,
        0.0004,
        t.tau((if crisp_top { 0.009 } else { 0.004 }) + 0.003 * t.roughness),
    );
    let snap_weight = if crisp_top {
        (2.15 + 0.40 * t.roughness) * t.punch
    } else {
        (0.85 + 0.35 * t.roughness) * t.punch
    };
    add(&mut out, &snap_hit, 0.0, snap_weight);
    out
}

fn event_knock(t: &mut TakeCtx, material: Material) -> Vec<f64> {
    let mut out = event_hit(t, material);
    // Double-hollow wooden/panel body knock, keeping >=220 Hz overtone audible on small speakers.
    t.knock(&mut out, 240.0, 0.028, 0.0, 0.38);
    t.knock(&mut out, 560.0_f64.max(260.0 / t.pitch), 0.018, 0.0, 0.38);
    t.knock(&mut out, 1180.0_f64.max(380.0 / t.pitch), 0.012, 0.0, 0.28);
    out
}

fn event_drop(t: &mut TakeCtx, material: Material) -> Vec<f64> {
    let mut out = event_hit(t, material);
    if t.seconds >= 0.12 {
        let bounce = event_hit(t, material);
        add(&mut out, &bounce, 0.068, 0.42);
    }
    out
}

fn preset_click(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    for (at, g) in [(0.0, 1.0), (0.06, 0.28)] {
        if at >= t.seconds {
            continue;
        }
        let snap = t.hiss_min_top(0.02, 2000.0, 9600.0, 8800.0);
        add(
            &mut out,
            &hit(snap, 0.0004, t.tau(0.0032)),
            at,
            1.45 * g * t.punch,
        );
        let modes = modal_bank(
            &[
                (t.hz(2150.0), t.hz(2150.0), t.tau(0.0032), 0.65 * g),
                (t.hz(4400.0), t.hz(4400.0), t.tau(0.0018), 0.32 * g),
                (
                    t.hz(6900.0).max(6600.0),
                    t.hz(6900.0).max(6600.0),
                    t.tau(0.0012),
                    0.20 * g,
                ),
            ],
            0.03,
        );
        add(&mut out, &modes, at, 1.0);
    }
    out
}

fn preset_page(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let seconds = t.seconds;
    let flight = seconds * 0.8;
    let raw = pink_noise(samples(flight), &mut t.rng);
    let lo = t.hz(800.0).min(1200.0);
    let hi = t.hi_hz(3800.0).max(4600.0).min(RATE as f64 * 0.42);
    let rustle = gliding_band(
        &raw,
        |_| lo,
        |i| hi + 0.6 * hi * swell(time(i), flight, 0.5),
    );
    let rustle = shape(level(rustle, 1.0), |at| swell(at, flight, 0.35));
    add(&mut out, &waver(rustle, 0.035, 0.5, &mut t.rng), 0.0, 0.72);
    let flap = t.pink_hiss_min_top(seconds * 0.2, 200.0, 2400.0, 2800.0);
    add(
        &mut out,
        &hit(flap, 0.004, t.tau(0.025)),
        seconds * 0.74,
        0.60,
    );
    out
}

fn event_whoosh(t: &mut TakeCtx, contour: Option<ContourShape>) -> Vec<f64> {
    let seconds = t.seconds;
    let raw = pink_noise(t.len(), &mut t.rng);
    let open = |i: usize| {
        let frac = time(i) / seconds.max(0.01);
        match contour {
            Some(ContourShape::Rising) => frac.clamp(0.0, 1.0),
            Some(ContourShape::Falling) => (1.0 - frac).clamp(0.0, 1.0),
            _ => swell(time(i), seconds, 0.55),
        }
    };
    let top = match t.attack {
        Some(AttackShape::Immediate) => 0.18,
        Some(AttackShape::Gentle) => 0.38,
        Some(AttackShape::Swell) => 0.68,
        None => 0.52,
    };
    let (low, high) = (t.hz(220.0), t.hi_hz(650.0));
    let air = gliding_band(
        &raw,
        |i| low + 2.0 * low * open(i),
        |i| high + 3.2 * high * open(i),
    );
    shape(air, |at| swell(at, seconds, top))
}

fn event_pop(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let modes = modal_bank(
        &[
            (t.hz(350.0), t.hz(950.0), t.tau(0.018), 1.0),
            (t.hz(720.0), t.hz(1850.0), t.tau(0.009), 0.28),
        ],
        t.seconds,
    );
    add(&mut out, &modes, 0.0, 1.0);
    let puff = t.hiss(t.seconds, 600.0, 3200.0);
    add(&mut out, &hit(puff, 0.001, t.tau(0.004)), 0.0, 0.25);
    out
}

fn event_tick(t: &mut TakeCtx, material: Material) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let snap = t.hiss_min_top(t.seconds, 2600.0, 9600.0, 9000.0);
    add(
        &mut out,
        &hit(snap, 0.0003, t.tau(0.0022)),
        0.0,
        0.95 * t.punch,
    );
    let base = match material {
        Material::Wood | Material::Soft => 1150.0,
        _ => 1900.0,
    };
    let modes = modal_bank(
        &[
            (t.hz(base), t.hz(base), t.tau(0.0038), 0.45),
            (t.hz(base * 2.21), t.hz(base * 2.21), t.tau(0.0024), 0.55),
            (t.hz(base * 3.85), t.hz(base * 3.85), t.tau(0.0012), 0.28),
        ],
        t.seconds,
    );
    add(&mut out, &modes, 0.0, 1.0);
    out
}

fn event_contour_cue(t: &mut TakeCtx, contour: ContourShape) -> Vec<f64> {
    let n = t.len();
    let mut out = vec![0.0; n];
    // When an explicit musical key is ordered, step along scale degrees so both tonic and mode hold.
    if let Some(k) = t.key.filter(|k| k.mode != Mode::Atonal) {
        let scale = k.mode.scale();
        let root_midi = 60 + i32::from(k.tonic_pc);
        let degrees: &[i32] = match contour {
            ContourShape::Rising => &[0, 2, 3, 4, 7],
            ContourShape::Falling => &[7, 4, 3, 2, 0],
            ContourShape::Arch => &[0, 2, 3, 4, 0],
            ContourShape::Steady => &[0, 2, 4, 2, 0],
        };
        let step_s = (t.seconds * 0.72 / degrees.len() as f64).max(0.05);
        for (idx, &deg) in degrees.iter().enumerate() {
            let oct = deg.div_euclid(scale.len() as i32);
            let s_idx = deg.rem_euclid(scale.len() as i32) as usize;
            let semi = i32::from(scale[s_idx]) + oct * 12;
            let hz = t.tuned_hz(midi_to_hz((root_midi + semi) as u8) * t.pitch);
            let at = idx as f64 * step_s;
            let dur = (t.seconds - at).max(0.08);
            let gain = 0.65 + 0.08 * idx as f64;
            add(&mut out, &chime_tone(hz, dur, t), at, gain);
        }
        // Gentle tonic pedal root so the tonal centre remains unambiguously on the key tonic.
        let tonic_hz = t.tuned_hz(midi_to_hz(root_midi as u8) * t.pitch);
        add(
            &mut out,
            &chime_tone(tonic_hz, t.seconds * 0.9, t),
            0.0,
            0.75,
        );
        return out;
    }

    let (f_start, f_end) = match contour {
        ContourShape::Rising => (t.hz(280.0), t.hz(740.0)),
        ContourShape::Falling => (t.hz(700.0), t.hz(250.0)),
        ContourShape::Steady => (t.hz(440.0), t.hz(440.0)),
        ContourShape::Arch => (t.hz(330.0), t.hz(580.0)),
    };
    let mut phase = 0.0;
    for (i, sample) in out.iter_mut().enumerate() {
        let u = i as f64 / n.max(1) as f64;
        let f = if contour == ContourShape::Arch {
            f_start + (f_end - f_start) * sin_turns(u * 0.5)
        } else {
            f_start + (f_end - f_start) * u
        };
        phase += f / RATE as f64;
        let env = swell(time(i), t.seconds, 0.65);
        *sample = env
            * (0.65 * sin_turns(phase)
                + 0.25 * sin_turns(phase * 2.0)
                + 0.10 * sin_turns(phase * 3.0));
    }
    out
}

fn chime_tone(freq: f64, dur: f64, t: &TakeCtx) -> Vec<f64> {
    let d1 = t.tau(dur * 0.24).min((dur * 0.25).max(0.02));
    let d2 = t.tau(dur * 0.16).min((dur * 0.18).max(0.015));
    let d3 = t.tau(dur * 0.10).min((dur * 0.12).max(0.010));
    let d4 = t.tau(dur * 0.06).min((dur * 0.07).max(0.008));
    let r4 = if t.key.is_some() { 4.0 } else { 4.2 };
    modal_bank(
        &[
            (freq, freq, d1, 0.70),
            (freq * 2.0, freq * 2.0, d2, 0.35),
            (freq * 3.0, freq * 3.0, d3, 0.14),
            (freq * r4, freq * r4, d4, 0.06),
        ],
        dur,
    )
}

fn event_success(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let f1 = if t.key.is_some() {
        t.tuned_hz(t.key_tonic_hz(523.25) * t.pitch)
    } else {
        t.hz(523.25)
    };
    let f2 = f1 * pow2(t.key_fifth_semitones() / 12.0);
    let gap = t.seconds * SECOND_CUE_FRAC;
    add(&mut out, &chime_tone(f1, t.seconds * 0.5, t), 0.0, 0.90);
    // Include tonic + mode-defining third when key is specified so tonic anchors key estimation.
    if t.key.is_some() {
        let third = f1 * pow2(t.key_third_semitones() / 12.0);
        add(&mut out, &chime_tone(f1, t.seconds - gap, t), gap, 0.85);
        add(&mut out, &chime_tone(f2, t.seconds - gap, t), gap, 0.65);
        add(&mut out, &chime_tone(third, t.seconds - gap, t), gap, 0.45);
    } else {
        add(&mut out, &chime_tone(f2, t.seconds - gap, t), gap, 1.0);
    }
    out
}

/// Non-scolding error cue: warm low-mid descending two-note cue keeping 2nd/3rd harmonics >=220 Hz.
fn event_error(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let f2 = if t.key.is_some() {
        t.tuned_hz(t.key_tonic_hz(261.63) * t.pitch)
    } else {
        t.hz(261.63)
    };
    let f1 = f2 * pow2(t.key_third_semitones() / 12.0);
    let gap = t.seconds * SECOND_CUE_FRAC;
    for &(freq, at, dur, gain) in &[
        (f1, 0.0, t.seconds * 0.45, 1.0),
        (f2, gap, t.seconds - gap, 0.78),
    ] {
        let d1 = t.tau(dur * 0.22).min((dur * 0.24).max(0.02));
        let d2 = t.tau(dur * 0.14).min((dur * 0.16).max(0.015));
        let d3 = t.tau(dur * 0.10).min((dur * 0.12).max(0.012));
        // Keep harmonics above 220 Hz when size/material drops fundamental below ~180 Hz.
        let (h2_amp, h3_amp) = if freq < 200.0 {
            (0.65, 0.48)
        } else {
            (0.35, 0.14)
        };
        let tone = modal_bank(
            &[
                (freq, freq, d1, 0.85),
                (freq * 2.0, freq * 2.0, d2, h2_amp),
                (freq * 3.0, freq * 3.0, d3, h3_amp),
            ],
            dur,
        );
        add(&mut out, &tone, at, gain);
    }
    if t.key.is_some() {
        let fifth = f2 * pow2(t.key_fifth_semitones() / 12.0);
        add(&mut out, &chime_tone(f2, t.seconds - gap, t), gap, 0.72);
        add(&mut out, &chime_tone(f1, t.seconds - gap, t), gap, 0.52);
        add(&mut out, &chime_tone(fifth, t.seconds - gap, t), gap, 0.42);
    }
    out
}

fn event_notice(t: &mut TakeCtx) -> Vec<f64> {
    let mut out = vec![0.0; t.len()];
    let f1 = if t.key.is_some() {
        t.tuned_hz(t.key_tonic_hz(440.0) * t.pitch)
    } else {
        t.hz(440.0)
    };
    let is_minor_family = t
        .key
        .is_some_and(|k| matches!(k.mode, Mode::Minor | Mode::Dorian | Mode::Phrygian));
    let semi = if is_minor_family {
        t.key_third_semitones()
    } else {
        t.key_fifth_semitones()
    };
    let f2 = f1 * pow2(semi / 12.0);
    let gap = t.seconds * SECOND_CUE_FRAC;
    add(&mut out, &chime_tone(f1, t.seconds * 0.45, t), 0.0, 1.0);
    add(&mut out, &chime_tone(f2, t.seconds - gap, t), gap, 0.55);
    // When an explicit key is ordered, complete the tonic triad gently on the second chime
    // so tonal centre stays locked to tonic rather than drifting to the dominant/relative mode.
    if t.key.is_some() {
        add(&mut out, &chime_tone(f1, t.seconds - gap, t), gap, 0.72);
        let third_or_fifth = if is_minor_family {
            f1 * pow2(t.key_fifth_semitones() / 12.0)
        } else {
            f1 * pow2(t.key_third_semitones() / 12.0)
        };
        add(
            &mut out,
            &chime_tone(third_or_fifth, t.seconds - gap, t),
            gap,
            0.42,
        );
    }
    out
}

/// Seamless electrical/HVAC hum: integer-cycle fundamental + >220 Hz harmonics + wrapped air.
fn event_hum(t: &mut TakeCtx, is_loop: bool) -> Vec<f64> {
    let n = t.len();
    let mut out = loop_noise(n, samples(0.15), &mut t.rng, true, 90.0, 950.0);
    for s in &mut out {
        *s *= 0.14;
    }
    // Quantize base frequency to integer cycles over `t.seconds` so phase(T) == phase(0).
    let base_target = t.hz(60.0).max(40.0);
    let cycles = (base_target * t.seconds).round().max(1.0);
    let base_hz = cycles / t.seconds.max(0.01);
    for mult_idx in 1..=12 {
        let m = f64::from(mult_idx);
        let freq = base_hz * m;
        if freq > 900.0 {
            break;
        }
        // Keep >= 220 Hz overtones clear for small speakers even on huge/deep hums.
        let amp = if freq >= 220.0 {
            0.26 / (0.6 + 0.3 * m)
        } else {
            0.38 / (0.7 + 0.3 * m)
        };
        let c = cycles * m;
        // Stagger phases deterministically so harmonics do not align into a sawtooth crest at t=0.
        let phase = (m * 0.37 + m * m * 0.13).fract();
        for (i, v) in out.iter_mut().enumerate() {
            *v += amp * sin_turns(c * (i as f64 / n as f64) + phase);
        }
    }
    if !is_loop {
        out = shape(out, |at| swell(at, t.seconds, 0.5));
    }
    out
}

/// Seamless rain loop: pink droplet noise bed + stratified wrapped Poisson water droplets.
fn event_rain(t: &mut TakeCtx, _is_loop: bool) -> Vec<f64> {
    let n = t.len();
    let lo = t.hz(350.0).min(1400.0);
    // Rain splatter air extends above 8 kHz regardless of storm/surface size scaling.
    let hi = t.hi_hz(8800.0).max(8600.0).min(RATE as f64 * 0.44);
    let mut out = loop_noise(n, samples(0.18), &mut t.rng, true, lo, hi);
    for s in &mut out {
        *s *= 0.85;
    }
    let drop_rate = match t.density {
        DensityLevel::Sparse => 14.0,
        DensityLevel::Moderate => 28.0,
        DensityLevel::Dense => 50.0,
    };
    let count = ((t.seconds * drop_rate).round() as usize).max(4);
    for idx in 0..count {
        let jitter = t.rng.range(0.15, 0.85);
        let at_frame = (((idx as f64 + jitter) / count as f64) * n as f64) as usize % n.max(1);
        let raw_f = t.rng.range(480.0, 2200.0);
        let f_start = t.hz(raw_f);
        let drop_ring = ring(f_start, f_start * 1.45, t.tau(0.010), 0.040);
        let splash = t.hiss_min_top(0.020, 1400.0, 9000.0, 8600.0);
        let amp = t.rng.range(0.07, 0.16);
        add_wrapped(&mut out, &drop_ring, at_frame, amp * 0.48);
        add_wrapped(&mut out, &hit(splash, 0.0008, 0.004), at_frame, amp * 0.28);
    }
    out
}

/// Seamless outdoor wind loop: turbulent pink airflow modulated by integer-cycle gust LFO.
fn event_wind(t: &mut TakeCtx, is_loop: bool) -> Vec<f64> {
    let n = t.len();
    let (lo1, hi1) = (t.hz(120.0), t.hi_hz(850.0));
    let raw_lo = loop_noise(n, samples(0.22), &mut t.rng, true, lo1, hi1);
    let (lo2, hi2) = (t.hz(700.0), t.hi_hz(3200.0));
    let raw_hi = loop_noise(n, samples(0.22), &mut t.rng, true, lo2, hi2);
    let gust_cycles = (0.45 * t.seconds).round().max(1.0);
    let mut out = vec![0.0; n];
    for i in 0..n {
        let phase = if is_loop {
            gust_cycles * (i as f64 / n as f64)
        } else {
            0.45 * time(i)
        };
        let gust = 0.55 + 0.45 * sin_turns(phase);
        out[i] = raw_lo[i] * (0.60 + 0.40 * gust) + raw_hi[i] * (0.20 + 0.65 * gust);
    }
    out
}

/// Seamless room tone loop: warm ambient noise floor (`60..1400 Hz`).
fn event_room(t: &mut TakeCtx, _is_loop: bool) -> Vec<f64> {
    let n = t.len();
    let (lo, hi) = (t.hz(65.0), t.hi_hz(1800.0));
    let mut out = loop_noise(n, samples(0.20), &mut t.rng, true, lo, hi);
    // Subtle warm room resonance cycles.
    let cycles = (110.0 * t.seconds).round().max(1.0);
    for (i, v) in out.iter_mut().enumerate() {
        *v = *v * 0.85 + 0.08 * sin_turns(cycles * (i as f64 / n as f64));
    }
    out
}

pub fn energy(x: &[f64]) -> f64 {
    x.iter().map(|v| v * v).sum::<f64>() / x.len().max(1) as f64
}

fn take_key(seed: u64, name: &str, take: u8, draw: u64) -> u64 {
    let h = name
        .bytes()
        .fold(seed, |k, b| Rng::new(k ^ u64::from(b)).bits());
    Rng::new(h ^ (u64::from(take) << 32) ^ draw).bits()
}
