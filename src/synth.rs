//! Deterministic DSP synthesis blocks: seeded noise, pink noise, RBJ filters, modal banks,
//! Schroeder reverb, stereo widening, spectral/timbre shaping, and EBU R128 loudness leveling.

use crate::facts::{self, FULL_SCALE, MIN_SAMPLE};
use crate::math::{cos_turns, exp, pow10, sin_turns, tanh};
use crate::style::{
    AttackShape, DensityLevel, DistanceKind, DynamicsMode, RegisterBand, ReleaseShape,
    ResolvedSoundStyle, SoundKindRole, SpaceKind, StereoWidth, TimbreTrait,
};

/// Sample rate of every generated sound: 48 kHz.
pub const RATE: u32 = 48_000;
const SR: f64 = RATE as f64;
const BUTTERWORTH: f64 = std::f64::consts::FRAC_1_SQRT_2;

/// Default peak for one-shot effects without a `cdsz` loudness target: -6 dBFS.
pub const PEAK: f64 = 0.501_187_233_627_272_3;
/// -1.0 dBTP ceiling for general audio.
pub const MAX_TP_GENERAL_DB: f64 = -1.0;
/// -3.0 dBTP ceiling for continuous ambient loops (`de-kat-windmill`).
pub const MAX_TP_AMBIENT_DB: f64 = -3.0;

pub fn samples(seconds: f64) -> usize {
    (seconds * SR).round().max(1.0) as usize
}

pub fn time(i: usize) -> f64 {
    i as f64 / SR
}

/// Deterministic SplitMix64 PRNG.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng(seed)
    }

    pub fn bits(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        let unit = (self.bits() >> 11) as f64 / (1u64 << 53) as f64;
        lo + (hi - lo) * unit
    }
}

pub fn noise(n: usize, rng: &mut Rng) -> Vec<f64> {
    (0..n).map(|_| rng.range(-1.0, 1.0)).collect()
}

/// Paul Kellet -3 dB/oct pink noise filter on deterministic white noise.
pub fn pink_noise(n: usize, rng: &mut Rng) -> Vec<f64> {
    let (mut b0, mut b1, mut b2, mut b3, mut b4, mut b5, mut b6) =
        (0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let w = rng.range(-1.0, 1.0);
        b0 = 0.99886 * b0 + w * 0.0555179;
        b1 = 0.99332 * b1 + w * 0.0750759;
        b2 = 0.96900 * b2 + w * 0.1538520;
        b3 = 0.86650 * b3 + w * 0.3104856;
        b4 = 0.55000 * b4 + w * 0.5329522;
        b5 = -0.7616 * b5 - w * 0.0168980;
        let pink = (b0 + b1 + b2 + b3 + b4 + b5 + b6 + w * 0.5362) * 0.11;
        b6 = w * 0.115926;
        out.push(pink);
    }
    out
}

#[derive(Clone, Copy)]
enum Pass {
    Low,
    High,
}

fn filter(x: &[f64], pass: Pass, edge: impl Fn(usize) -> f64) -> Vec<f64> {
    let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
    let mut out = Vec::with_capacity(x.len());
    for (i, &x0) in x.iter().enumerate() {
        let turns = edge(i).clamp(20.0, SR * 0.45) / SR;
        let cw = cos_turns(turns);
        let alpha = sin_turns(turns) / (2.0 * BUTTERWORTH);
        let (b0, b1) = match pass {
            Pass::Low => ((1.0 - cw) / 2.0, 1.0 - cw),
            Pass::High => ((1.0 + cw) / 2.0, -(1.0 + cw)),
        };
        let y0 = (b0 * x0 + b1 * x1 + b0 * x2 + 2.0 * cw * y1 - (1.0 - alpha) * y2) / (1.0 + alpha);
        (x2, x1) = (x1, x0);
        (y2, y1) = (y1, y0);
        out.push(y0);
    }
    out
}

pub fn lowpass(x: &[f64], cutoff_hz: f64) -> Vec<f64> {
    filter(x, Pass::Low, |_| cutoff_hz)
}

pub fn highpass(x: &[f64], cutoff_hz: f64) -> Vec<f64> {
    filter(x, Pass::High, |_| cutoff_hz)
}

pub fn band(x: &[f64], lo: f64, hi: f64) -> Vec<f64> {
    filter(&filter(x, Pass::High, |_| lo), Pass::Low, |_| hi)
}

pub fn circular_wrap<F: Fn(&[f64]) -> Vec<f64>>(x: &[f64], is_loop: bool, op: F) -> Vec<f64> {
    if !is_loop || x.len() < 16 {
        return op(x);
    }
    let warmup = samples(0.15).min(x.len());
    let mut buf = Vec::with_capacity(warmup + x.len());
    buf.extend_from_slice(&x[x.len() - warmup..]);
    buf.extend_from_slice(x);
    let out = op(&buf);
    out[warmup..].to_vec()
}

pub fn gliding_band(x: &[f64], lo: impl Fn(usize) -> f64, hi: impl Fn(usize) -> f64) -> Vec<f64> {
    filter(&filter(x, Pass::High, lo), Pass::Low, hi)
}

pub fn level(mut x: Vec<f64>, target_peak: f64) -> Vec<f64> {
    let peak = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if peak > 0.0 {
        let gain = target_peak / peak;
        x.iter_mut().for_each(|v| *v *= gain);
    }
    x
}

pub fn shape(mut x: Vec<f64>, gain: impl Fn(f64) -> f64) -> Vec<f64> {
    for (i, v) in x.iter_mut().enumerate() {
        *v *= gain(time(i));
    }
    x
}

pub fn hit(x: Vec<f64>, attack: f64, tau: f64) -> Vec<f64> {
    shape(x, |t| (t / attack).min(1.0) * exp(-t / tau))
}

pub fn ring(from: f64, to: f64, tau: f64, seconds: f64) -> Vec<f64> {
    let n = samples(seconds);
    let mut phase = 0.0;
    let sine = (0..n)
        .map(|i| {
            let v = sin_turns(phase);
            phase += (to + (from - to) * exp(-time(i) / tau)) / SR;
            v
        })
        .collect();
    hit(sine, 0.0005, tau)
}

/// Synthesizes a modal impact bank: `partials` holds `(from_hz, to_hz, tau_s, gain)`.
pub fn modal_bank(partials: &[(f64, f64, f64, f64)], seconds: f64) -> Vec<f64> {
    let n = samples(seconds);
    let mut out = vec![0.0; n];
    for &(from, to, tau, gain) in partials {
        if from > SR * 0.44 || tau <= 0.0 || gain <= 0.0 {
            continue;
        }
        let dur = (7.0 * tau).min(seconds);
        let p = ring(from, to, tau, dur);
        add(&mut out, &p, 0.0, gain);
    }
    out
}

pub fn swell(t: f64, seconds: f64, top: f64) -> f64 {
    const FLOOR: f64 = 0.08;
    let at = (t / seconds).clamp(0.0, 1.0);
    let half = if at < top {
        at / top
    } else {
        (1.0 - at) / (1.0 - top)
    };
    let raised = 0.5 - 0.5 * cos_turns(half / 2.0);
    if at < top {
        FLOOR + (1.0 - FLOOR) * raised
    } else {
        raised
    }
}

pub fn waver(x: Vec<f64>, step: f64, depth: f64, rng: &mut Rng) -> Vec<f64> {
    let points: Vec<f64> = (0..(time(x.len()) / step) as usize + 2)
        .map(|_| rng.range(-1.0, 1.0))
        .collect();
    shape(x, |t| {
        let at = t / step;
        let k = (at as usize).min(points.len() - 2);
        let f = at - k as f64;
        1.0 + depth * (points[k] * (1.0 - f) + points[k + 1] * f)
    })
}

pub fn add(into: &mut [f64], part: &[f64], at: f64, gain: f64) {
    for (out, v) in into.iter_mut().skip(samples(at)).zip(part) {
        *out += gain * v;
    }
}

/// Adds `part` wrapping modulo `into.len()`, preserving exact seamless loop boundaries.
pub fn add_wrapped(into: &mut [f64], part: &[f64], at_frame: usize, gain: f64) {
    let n = into.len();
    if n == 0 {
        return;
    }
    for (i, &v) in part.iter().enumerate() {
        into[(at_frame + i) % n] += gain * v;
    }
}

/// Generates `n` frames of seamlessly wrapped noise by generating `n + overlap` samples and
/// applying an equal-power (`sin`/`cos`) overlap-add crossfade at the boundary.
pub fn loop_noise(
    n: usize,
    overlap: usize,
    rng: &mut Rng,
    pink: bool,
    lo_hz: f64,
    hi_hz: f64,
) -> Vec<f64> {
    let ov = overlap.min(n / 2).max(1);
    let raw = if pink {
        pink_noise(n + ov, rng)
    } else {
        noise(n + ov, rng)
    };
    let filtered = band(&raw, lo_hz, hi_hz);
    let mut out = filtered[..n].to_vec();
    for k in 0..ov {
        let frac = k as f64 / ov as f64;
        let fade_in = sin_turns(frac * 0.25);
        let fade_out = cos_turns(frac * 0.25);
        out[k] = out[k] * fade_in + filtered[n + k] * fade_out;
    }
    out
}

/// Applies deterministic room acoustics (early reflections + Schroeder reverb) and stereo width /
/// distance, returning `(channels, interleaved_f64)`.
pub fn render_space_and_stereo(
    mono: &[f64],
    style: &ResolvedSoundStyle,
    is_loop: bool,
) -> (u16, Vec<f64>) {
    let n = mono.len();
    if n == 0 {
        return (style.channels(), Vec::new());
    }

    // Distance air absorption on direct signal.
    let direct = match style.distance {
        DistanceKind::Close => mono.to_vec(),
        DistanceKind::Mid => circular_wrap(mono, is_loop, |s| lowpass(s, 14_000.0)),
        DistanceKind::Far => circular_wrap(mono, is_loop, |s| lowpass(s, 6_500.0)),
    };

    let (wet_mix, er_scale, rt60) = match style.space {
        SpaceKind::Dry => (0.0, 0.0, 0.0),
        SpaceKind::Intimate => (0.22, 0.7, 0.18),
        SpaceKind::Hall => (0.38, 1.3, 0.60),
        SpaceKind::Vast => (0.55, 2.2, 1.35),
        SpaceKind::Outdoor => (0.20, 2.5, 0.22),
    };
    let (dry_gain, wet_gain) = if style.space == SpaceKind::Dry {
        (1.0, 0.0)
    } else {
        match style.distance {
            DistanceKind::Close => (0.90, wet_mix * 0.65),
            DistanceKind::Mid => (0.75, wet_mix),
            DistanceKind::Far => (0.50, wet_mix * 1.40),
        }
    };

    // Deterministic early reflections + Schroeder comb/allpass late field.
    let mut wet_l = vec![0.0; n];
    let mut wet_r = vec![0.0; n];
    if wet_gain > 0.0 {
        let er_ms = [11.0, 17.0, 23.0, 31.0];
        let er_gains = [0.42, 0.31, 0.22, 0.15];
        for (idx, (&ms, &g)) in er_ms.iter().zip(er_gains.iter()).enumerate() {
            let delay = samples((ms * er_scale) / 1000.0);
            let target = if idx % 2 == 0 { &mut wet_l } else { &mut wet_r };
            for (i, &d) in direct.iter().enumerate().take(n) {
                let dst = if is_loop {
                    (i + delay) % n
                } else if i + delay < n {
                    i + delay
                } else {
                    continue;
                };
                target[dst] += d * g;
            }
        }
        if style.space != SpaceKind::Outdoor && rt60 > 0.0 {
            let combs_l = [1559usize, 1777, 1993, 2179];
            let combs_r = [1607usize, 1823, 2039, 2237];
            for (&d_l, &d_r) in combs_l.iter().zip(combs_r.iter()) {
                let fb_l = exp(-3.0 * (d_l as f64 / SR) / rt60).min(0.88);
                let fb_r = exp(-3.0 * (d_r as f64 / SR) / rt60).min(0.88);
                let mut buf_l = vec![0.0; d_l];
                let mut buf_r = vec![0.0; d_r];
                let warmup = if is_loop { samples(0.25).min(n) } else { 0 };
                for idx in 0..warmup {
                    let i = n - warmup + idx;
                    let dl = buf_l[idx % d_l];
                    let dr = buf_r[idx % d_r];
                    buf_l[idx % d_l] = direct[i] * 0.25 + dl * fb_l;
                    buf_r[idx % d_r] = direct[i] * 0.25 + dr * fb_r;
                }
                for i in 0..n {
                    let slot_l = (warmup + i) % d_l;
                    let slot_r = (warmup + i) % d_r;
                    let dl = buf_l[slot_l];
                    let dr = buf_r[slot_r];
                    buf_l[slot_l] = direct[i] * 0.25 + dl * fb_l;
                    buf_r[slot_r] = direct[i] * 0.25 + dr * fb_r;
                    wet_l[i] += dl * 0.35;
                    wet_r[i] += dr * 0.35;
                }
            }
        }
        if style.space == SpaceKind::Outdoor {
            wet_l = circular_wrap(&wet_l, is_loop, |s| lowpass(s, 4200.0));
            wet_r = circular_wrap(&wet_r, is_loop, |s| lowpass(s, 4200.0));
        }
    }

    match style.stereo_width {
        StereoWidth::Mono => {
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                out.push(direct[i] * dry_gain + 0.5 * (wet_l[i] + wet_r[i]) * wet_gain);
            }
            (1, out)
        }
        StereoWidth::Focused | StereoWidth::Wide => {
            let (side_gain, d1, d2) = match style.stereo_width {
                StereoWidth::Focused => (0.34, samples(0.0031), samples(0.0073)),
                StereoWidth::Wide => (1.15, samples(0.0053), samples(0.0117)),
                StereoWidth::Mono => unreachable!(),
            };
            let mut out = Vec::with_capacity(n * 2);
            for i in 0..n {
                let sample_at = |d: usize| -> f64 {
                    if is_loop {
                        direct[(i + n - d % n) % n]
                    } else if i >= d {
                        direct[i - d]
                    } else {
                        0.0
                    }
                };
                let mid = direct[i] * dry_gain + 0.5 * (wet_l[i] + wet_r[i]) * wet_gain;
                let wet_side = 0.5 * (wet_l[i] - wet_r[i]) * wet_gain;
                let decorr = 0.65 * sample_at(d1) - 0.55 * sample_at(d2);
                let side = if style.stereo_width == StereoWidth::Wide {
                    // Scale Haas side decorrelation with total energy so wide distant rooms keep S/M>=0.15.
                    decorr * side_gain * (dry_gain + 0.60 * wet_gain) + wet_side * 1.35
                } else {
                    decorr * side_gain * dry_gain + wet_side
                };
                out.push(mid + side);
                out.push(mid - side);
            }
            (2, out)
        }
    }
}

/// Applies `cdsz` timbre, register, attack/release envelope, dynamics, DC removal, and loudness
/// normalization (reporting `loudness` as `not_followed` if < 400 ms or peak ceiling prevents).
pub fn apply_style_pipeline(
    interleaved: Vec<f64>,
    channels: u16,
    style: &mut ResolvedSoundStyle,
    is_loop: bool,
    is_continuous_ambient: bool,
    skip_end_fades: bool,
) -> Vec<f64> {
    let ch = usize::from(channels);
    let frames = interleaved.len() / ch.max(1);
    if frames == 0 {
        return interleaved;
    }

    // Split per channel for linear filters.
    let mut chans: Vec<Vec<f64>> = (0..ch)
        .map(|c| (0..frames).map(|f| interleaved[f * ch + c]).collect())
        .collect();

    // 0. Functional role shaping (when cdsz specifies `kind`).
    if let Some(role) = style.kind_role {
        match role {
            SoundKindRole::Ui => {
                for c in &mut chans {
                    let pres = circular_wrap(c, is_loop, |s| band(s, 1400.0, 4200.0));
                    for i in 0..frames {
                        c[i] += pres[i] * 0.22;
                    }
                }
            }
            SoundKindRole::Effect => {
                // Keep punchy crisp transient presence across the spectrum.
                for c in &mut chans {
                    let snap = circular_wrap(c, is_loop, |s| highpass(s, 1200.0));
                    for i in 0..frames {
                        c[i] += snap[i] * 0.08;
                    }
                }
            }
            SoundKindRole::Ambience => {
                for c in &mut chans {
                    let soft_top = circular_wrap(c, is_loop, |s| lowpass(s, 7200.0));
                    for i in 0..frames {
                        c[i] = c[i] * 0.72 + soft_top[i] * 0.28;
                    }
                }
            }
            SoundKindRole::Bed => {
                // Gentle mid carve even in Moderate/Dense densities so dialogue sits cleanly over the bed.
                for c in &mut chans {
                    let mid_carve = circular_wrap(c, is_loop, |s| band(s, 600.0, 1900.0));
                    for i in 0..frames {
                        c[i] -= mid_carve[i] * 0.22;
                    }
                }
            }
            SoundKindRole::Stinger => {
                for c in &mut chans {
                    let edge = circular_wrap(c, is_loop, |s| highpass(s, 2200.0));
                    for i in 0..frames {
                        c[i] = tanh((c[i] + edge[i] * 0.25) * 1.18);
                    }
                }
            }
            SoundKindRole::Logo => {
                for c in &mut chans {
                    let air = circular_wrap(c, is_loop, |s| band(s, 2000.0, 6500.0));
                    for i in 0..frames {
                        c[i] += air[i] * 0.20;
                    }
                }
            }
            SoundKindRole::Music => {
                for c in &mut chans {
                    let warm = circular_wrap(c, is_loop, |s| band(s, 160.0, 520.0));
                    for i in 0..frames {
                        c[i] += warm[i] * 0.20;
                    }
                }
            }
        }
    }

    // 1. Register shaping (when explicitly specified in cdsz).
    if !style.register.is_empty() {
        let has_sub = style.register.contains(&RegisterBand::Sub);
        let has_low = style.register.contains(&RegisterBand::Low);
        let has_mid = style.register.contains(&RegisterBand::Mid);
        let has_high = style.register.contains(&RegisterBand::High);
        let multi = style.register.len() > 1;

        for c in &mut chans {
            let mut mixed = vec![0.0; frames];
            // When multiple bands are ordered on a band-limited source, gentle nonlinear
            // harmonic enrichment supplies overtone presence in requested upper bands.
            let enriched: Vec<f64> = if multi {
                let pk = c.iter().fold(0.0_f64, |m, v| m.max(v.abs())).max(1e-6);
                c.iter().map(|&s| tanh((s / pk) * 2.4) * pk).collect()
            } else {
                Vec::new()
            };
            if has_sub {
                let sub = circular_wrap(c, is_loop, |s| lowpass(s, 90.0));
                // Keep >200 Hz harmonic warmth for small-speaker audibility (cdsz/guide.md).
                let overtone = circular_wrap(c, is_loop, |s| band(s, 220.0, 900.0));
                for i in 0..frames {
                    mixed[i] += sub[i] * 1.15 + overtone[i] * 0.40;
                }
            }
            if has_low {
                let low = circular_wrap(c, is_loop, |s| band(s, 70.0, 500.0));
                for i in 0..frames {
                    mixed[i] += low[i] * 1.05;
                }
            }
            if has_mid {
                let src = if multi { &enriched } else { c.as_slice() };
                let mid = circular_wrap(src, is_loop, |s| band(s, 500.0, 2000.0));
                let boost = if multi { 1.45 } else { 1.0 };
                for i in 0..frames {
                    mixed[i] += mid[i] * boost;
                }
            }
            if has_high {
                let src = if multi { &enriched } else { c.as_slice() };
                let high = circular_wrap(src, is_loop, |s| highpass(s, 2000.0));
                let boost = if multi { 1.35 } else { 1.0 };
                for i in 0..frames {
                    mixed[i] += high[i] * boost;
                }
            }
            *c = mixed;
        }
    }

    // 2. Timbre shaping.
    for trait_item in &style.timbre {
        match trait_item {
            TimbreTrait::Warm => {
                for c in &mut chans {
                    let body = circular_wrap(c, is_loop, |s| band(s, 120.0, 550.0));
                    let top = circular_wrap(c, is_loop, |s| lowpass(s, 8500.0));
                    for i in 0..frames {
                        c[i] = top[i] * 0.85 + body[i] * 0.45;
                    }
                }
            }
            TimbreTrait::Bright => {
                for c in &mut chans {
                    let air = circular_wrap(c, is_loop, |s| highpass(s, 2800.0));
                    for i in 0..frames {
                        c[i] += air[i] * 0.55;
                    }
                }
            }
            TimbreTrait::Dark => {
                for c in &mut chans {
                    *c = circular_wrap(c, is_loop, |s| lowpass(s, 3600.0));
                }
            }
            TimbreTrait::Soft => {
                for c in &mut chans {
                    *c = circular_wrap(c, is_loop, |s| lowpass(s, 5500.0));
                }
            }
            TimbreTrait::Hard => {
                for c in &mut chans {
                    let bite = circular_wrap(c, is_loop, |s| highpass(s, 1800.0));
                    for i in 0..frames {
                        c[i] = tanh((c[i] + bite[i] * 0.35) * 1.25);
                    }
                }
            }
            TimbreTrait::Smooth => {
                for c in &mut chans {
                    *c = circular_wrap(c, is_loop, |s| lowpass(s, 9500.0));
                }
            }
            TimbreTrait::Rough => {
                let cycles = (43.0 * frames as f64 / SR).round().max(1.0);
                for c in &mut chans {
                    for (i, s) in c.iter_mut().enumerate() {
                        let phase = if is_loop {
                            cycles * (i as f64 / frames as f64)
                        } else {
                            43.0 * time(i)
                        };
                        let mod_g = 1.0 + 0.14 * sin_turns(phase);
                        *s = tanh(*s * 1.45) * mod_g;
                    }
                }
            }
            TimbreTrait::Deep => {
                for c in &mut chans {
                    let sub = circular_wrap(c, is_loop, |s| band(s, 45.0, 220.0));
                    let overtone = circular_wrap(c, is_loop, |s| band(s, 230.0, 750.0));
                    for i in 0..frames {
                        c[i] += sub[i] * 0.65 + overtone[i] * 0.25;
                    }
                }
            }
        }
    }

    // 3. Density (for sparse beds: open 500-2000 Hz speech band slightly).
    if style.density == DensityLevel::Sparse
        && matches!(
            style.kind_role,
            Some(crate::style::SoundKindRole::Bed | crate::style::SoundKindRole::Ambience)
        )
    {
        for c in &mut chans {
            let speech = circular_wrap(c, is_loop, |s| band(s, 600.0, 1900.0));
            for i in 0..frames {
                c[i] -= speech[i] * 0.35;
            }
        }
    }

    // 4. Attack & Release clip envelope (loops skip end fades so wrap continuity is exact).
    if !is_loop && !skip_end_fades {
        let atk_s = match style.attack {
            Some(AttackShape::Immediate) | None => 0.0025,
            Some(AttackShape::Gentle) => 0.035_f64.min(frames as f64 / SR * 0.20),
            Some(AttackShape::Swell) => 0.25_f64.min(frames as f64 / SR * 0.45),
        };
        let atk_n = samples(atk_s).min(frames / 2);
        let rel_n = match style.release {
            Some(ReleaseShape::FadeOut) => samples(0.18).min(frames / 3),
            Some(ReleaseShape::RingOut) => samples(0.025).min(frames / 4),
            Some(ReleaseShape::CleanStop) | Some(ReleaseShape::Loop) | None => {
                samples(0.010).min(frames / 4)
            }
        };
        for c in &mut chans {
            for (k, s) in c.iter_mut().enumerate().take(atk_n) {
                let g = 0.5 - 0.5 * cos_turns(k as f64 / atk_n.max(1) as f64 / 2.0);
                *s *= g;
            }
            for k in 0..rel_n {
                let g = 0.5 - 0.5 * cos_turns(k as f64 / rel_n.max(1) as f64 / 2.0);
                c[frames - 1 - k] *= g;
            }
            if frames >= 2 {
                c[0] = 0.0;
                c[frames - 1] = 0.0;
            }
        }
    }

    // 5. Dynamics compression / crest control (strictly monotonic: Flat > Controlled > Wide).
    let apply_drive = |chans: &mut [Vec<f64>], drive: f64| {
        let norm = tanh(drive);
        for c in chans.iter_mut() {
            let peak = c.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
            if peak > 1e-9 {
                for s in c.iter_mut() {
                    *s = tanh((*s / peak) * drive) / norm * peak;
                }
            }
        }
    };
    match style.dynamics {
        DynamicsMode::Flat => apply_drive(&mut chans, 2.8),
        DynamicsMode::Controlled => apply_drive(&mut chans, 2.1),
        DynamicsMode::Wide if is_continuous_ambient => {
            // Soft-knee peak limiter on both per-channel and mono sum for continuous ambient beds
            // so rare 4-sigma spikes on 30 s wide stereo noise stay <= 11.8 dB mono crest.
            let n = (chans.len() * frames).max(1) as f64;
            let sq_sum: f64 = chans.iter().flat_map(|c| c.iter()).map(|v| v * v).sum();
            let rms = (sq_sum / n).sqrt().max(1e-12);
            let max_peak = rms * 3.60;
            let knee = max_peak * 0.78;
            let headroom = (max_peak - knee).max(1e-9);
            for c in &mut chans {
                for s in c.iter_mut() {
                    let a = s.abs();
                    if a > knee {
                        let over = (a - knee) / headroom;
                        *s = s.signum() * (knee + headroom * tanh(over));
                    }
                }
            }
            if ch > 1 {
                let mut mono_sq = 0.0;
                for f in 0..frames {
                    let m = chans.iter().map(|c| c[f]).sum::<f64>() / ch as f64;
                    mono_sq += m * m;
                }
                let mono_rms = (mono_sq / frames.max(1) as f64).sqrt().max(1e-12);
                let mono_limit = mono_rms * 3.55;
                let mono_knee = mono_limit * 0.78;
                let mono_head = (mono_limit - mono_knee).max(1e-9);
                for f in 0..frames {
                    let m = chans.iter().map(|c| c[f]).sum::<f64>() / ch as f64;
                    let am = m.abs();
                    if am > mono_knee {
                        let target_am = mono_knee + mono_head * tanh((am - mono_knee) / mono_head);
                        let scale = target_am / am;
                        for c in &mut chans {
                            c[f] *= scale;
                        }
                    }
                }
            }
        }
        DynamicsMode::Wide => {}
    }

    // 6. DC removal (after waveshaping so asymmetric saturation cannot re-introduce DC).
    for c in &mut chans {
        let mean = c.iter().sum::<f64>() / frames as f64;
        for s in c.iter_mut() {
            *s -= mean;
        }
        if !is_loop && frames >= 2 {
            c[0] = 0.0;
            c[frames - 1] = 0.0;
        }
    }

    let mut out = Vec::with_capacity(frames * ch);
    for f in 0..frames {
        for c in &chans {
            out.push(c[f]);
        }
    }

    // 7. Loudness & True-Peak ceiling.
    let tp_limit_db = if is_continuous_ambient || is_loop {
        MAX_TP_AMBIENT_DB
    } else {
        MAX_TP_GENERAL_DB
    };
    let tp_limit_lin = pow10(tp_limit_db / 20.0);

    if let Some(target_lufs) = style.loudness_lufs {
        if frames < samples(0.4) {
            style.mark_not_followed(
                "loudness",
                serde_json::json!(target_lufs),
                "clip is shorter than 400 ms; ITU-R BS.1770 / EBU R 128 requires >= 400 ms",
            );
            return scale_under_true_peak(out, channels, PEAK.min(tp_limit_lin * 0.95));
        }
        // Iterative LUFS gain convergence with soft peak limiting under tp_limit_lin.
        let mut cur = out;
        for _ in 0..5 {
            let levels = facts::measure_levels_f64(&cur, channels, RATE);
            let Some(lufs) = levels.integrated_lufs else {
                break;
            };
            let err_db = target_lufs - lufs;
            if err_db.abs() <= 0.10 {
                break;
            }
            let gain = pow10(err_db / 20.0);
            for s in &mut cur {
                *s *= gain;
            }
            // Transparent soft limiter if transient peak exceeds tp_limit_lin * 0.96.
            let ceiling = tp_limit_lin * 0.95;
            let levels_after = facts::measure_levels_f64(&cur, channels, RATE);
            if levels_after
                .true_peak_dbtp
                .is_some_and(|tp| tp > tp_limit_db - 0.15)
            {
                for s in &mut cur {
                    let a = s.abs();
                    if a > ceiling * 0.80 {
                        let excess = (a - ceiling * 0.80) / (ceiling * 0.20);
                        let limited = ceiling * 0.80 + ceiling * 0.20 * tanh(excess);
                        *s = s.signum() * limited;
                    }
                }
            }
        }
        let final_levels = facts::measure_levels_f64(&cur, channels, RATE);
        if final_levels
            .integrated_lufs
            .is_some_and(|l| (l - target_lufs).abs() <= 0.5)
            && final_levels
                .true_peak_dbtp
                .is_some_and(|tp| tp <= tp_limit_db)
        {
            style.mark_used("loudness");
            return cur;
        }
        // If peak ceiling prevented reaching LUFS, clamp cleanly and record not_followed.
        let clamped = scale_under_true_peak(cur, channels, tp_limit_lin * 0.95);
        let clamped_levels = facts::measure_levels_f64(&clamped, channels, RATE);
        if clamped_levels
            .integrated_lufs
            .is_some_and(|l| (l - target_lufs).abs() <= 0.5)
        {
            style.mark_used("loudness");
        } else {
            style.mark_not_followed(
                "loudness",
                serde_json::json!(target_lufs),
                format!(
                    "cannot reach {target_lufs} LUFS under {tp_limit_db} dBTP ceiling (reached {:.1} LUFS)",
                    clamped_levels.integrated_lufs.unwrap_or(-99.0)
                ),
            );
        }
        clamped
    } else {
        let target_peak = if is_continuous_ambient || is_loop {
            (tp_limit_lin * 0.82).min(PEAK) // ~ -4.7 dBTP safe continuous peak
        } else {
            PEAK
        };
        scale_under_true_peak(out, channels, target_peak)
    }
}

fn scale_under_true_peak(mut samples: Vec<f64>, channels: u16, target_peak: f64) -> Vec<f64> {
    let levels = facts::measure_levels_f64(&samples, channels, RATE);
    let tp_lin = levels
        .true_peak_dbtp
        .map(|db| pow10(db / 20.0))
        .unwrap_or(0.0);
    let sample_peak = samples.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
    let peak = tp_lin.max(sample_peak);
    if peak > 1e-12 {
        let gain = target_peak / peak;
        for s in &mut samples {
            *s *= gain;
        }
    }
    samples
}

/// Final single quantization to 24-bit signed PCM integers.
pub fn quantise(x: &[f64]) -> Vec<i32> {
    x.iter()
        .map(|v| {
            let scaled = (v * f64::from(FULL_SCALE)).round() as i32;
            scaled.clamp(MIN_SAMPLE, FULL_SCALE)
        })
        .collect()
}

pub fn duration_ms(frames: usize) -> u64 {
    (frames as u64 * 1000 + u64::from(RATE) / 2) / u64::from(RATE)
}
