//! Byte-measured quality checks for `cgsz` and offered `cdsq` entry checks.

use std::io::Cursor;

use cgs::kit::{Check, Fault, Finding, Made, MadeOutput, Make};
use cgs::noun::CdsqAnswer;
use cgs::reason::ReasonCode;
use png::Decoder;

use crate::brief::{EffectBrief, JingleBrief, KIND_EFFECT, KIND_JINGLE, Mode, ResolvedEffect};
use crate::facts::{self, AudioFacts, FULL_SCALE};
use crate::math::log10;
use crate::sounds;
use crate::style::{
    AttackShape, RegisterBand, ReleaseShape, ResolvedSoundStyle, StereoWidth, TimbreTrait,
    VariationMode,
};
use crate::synth::RATE;

pub const CHECKS: [(&str, ReasonCode); 13] = [
    ("z.format", ReasonCode::Format),
    ("z.level_safety", ReasonCode::Clipping),
    ("z.loudness", ReasonCode::Loudness),
    ("z.silence", ReasonCode::Silence),
    ("z.ends", ReasonCode::Clipping),
    ("z.dc", ReasonCode::Defect),
    ("z.seam", ReasonCode::Silence),
    ("z.length", ReasonCode::Duration),
    ("z.register", ReasonCode::OffStyle),
    ("z.tempo", ReasonCode::Pace),
    ("z.key", ReasonCode::OffStyle),
    ("z.stereo_width", ReasonCode::OffStyle),
    ("z.takes", ReasonCode::Defect),
];

fn ans(field: &str, measure: &str) -> CdsqAnswer {
    CdsqAnswer {
        category: "sound".to_owned(),
        field: field.to_owned(),
        measure: Some(measure.to_owned()),
    }
}

/// `cdsq` code checks directly answered by each declared `cgsz` check.
pub fn cdsq_answers(id: &str) -> Vec<CdsqAnswer> {
    match id {
        "z.level_safety" => vec![ans("whole", "audio.level_safety")],
        "z.seam" => vec![ans("whole", "audio.seam")],
        "z.register" => vec![ans("register", "audio.register")],
        "z.tempo" => vec![ans("tempo", "audio.tempo_bpm")],
        "z.key" => vec![ans("key", "audio.key")],
        "z.stereo_width" => vec![ans("stereo-width", "audio.stereo_width")],
        _ => Vec::new(),
    }
}

struct ZCheck(&'static str, ReasonCode, fn(&Made, &Make<'_>) -> Finding);

impl Check for ZCheck {
    fn id(&self) -> &str {
        self.0
    }
    fn code(&self) -> ReasonCode {
        self.1
    }
    fn commit(&self) -> Option<String> {
        option_env!("CGS_BUILD_COMMIT").map(str::to_owned)
    }
    fn run(&self, made: &Made, make: &Make<'_>) -> Finding {
        (self.2)(made, make)
    }
}

pub fn all() -> Vec<Box<dyn Check>> {
    vec![
        Box::new(ZCheck("z.format", ReasonCode::Format, check_format)),
        Box::new(ZCheck(
            "z.level_safety",
            ReasonCode::Clipping,
            check_level_safety,
        )),
        Box::new(ZCheck("z.loudness", ReasonCode::Loudness, check_loudness)),
        Box::new(ZCheck("z.silence", ReasonCode::Silence, check_silence)),
        Box::new(ZCheck("z.ends", ReasonCode::Clipping, check_ends)),
        Box::new(ZCheck("z.dc", ReasonCode::Defect, check_dc)),
        Box::new(ZCheck("z.seam", ReasonCode::Silence, check_seam)),
        Box::new(ZCheck("z.length", ReasonCode::Duration, check_length)),
        Box::new(ZCheck("z.register", ReasonCode::OffStyle, check_register)),
        Box::new(ZCheck("z.tempo", ReasonCode::Pace, check_tempo)),
        Box::new(ZCheck("z.key", ReasonCode::OffStyle, check_key)),
        Box::new(ZCheck(
            "z.stereo_width",
            ReasonCode::OffStyle,
            check_stereo_width,
        )),
        Box::new(ZCheck("z.takes", ReasonCode::Defect, check_takes)),
    ]
}

enum ParsedOrder {
    Effect(ResolvedEffect),
    Jingle(JingleBrief),
}

impl ParsedOrder {
    fn from_make(make: &Make<'_>) -> Result<Self, String> {
        match make.order.kind.as_str() {
            KIND_EFFECT => EffectBrief::resolve(&make.order.brief, make.preset)
                .map(ParsedOrder::Effect)
                .map_err(|r| r.reason),
            KIND_JINGLE => JingleBrief::from_map(&make.order.brief)
                .map(ParsedOrder::Jingle)
                .map_err(|r| r.reason),
            other => Err(format!("unknown kind {other:?}")),
        }
    }

    fn is_jingle(&self) -> bool {
        matches!(self, ParsedOrder::Jingle(_))
    }

    fn is_continuous(&self) -> bool {
        match self {
            ParsedOrder::Effect(e) => e.event.is_continuous(),
            ParsedOrder::Jingle(_) => false,
        }
    }

    fn is_loop(&self, style: &ResolvedSoundStyle) -> bool {
        match self {
            ParsedOrder::Effect(e) => e.loop_seam || style.release == Some(ReleaseShape::Loop),
            ParsedOrder::Jingle(_) => false,
        }
    }

    fn expected_wav_count(&self) -> usize {
        match self {
            ParsedOrder::Effect(e) => usize::from(e.takes),
            ParsedOrder::Jingle(_) => 1,
        }
    }

    fn wanted_seconds(&self, style: &mut ResolvedSoundStyle) -> f64 {
        match self {
            ParsedOrder::Effect(e) => sounds::resolve_effect_seconds(e, style),
            ParsedOrder::Jingle(j) => {
                if let Some((lo, _)) = style.duration_range
                    && j.seconds.is_none()
                    && j.notes.is_none()
                {
                    return lo.clamp(1.0, 10.0);
                }
                j.duration_seconds()
            }
        }
    }
}

fn audio_outputs(outputs: &[MadeOutput]) -> Vec<&MadeOutput> {
    outputs.iter().filter(|o| o.role == "wav").collect()
}

fn picture_output(outputs: &[MadeOutput]) -> Option<&MadeOutput> {
    outputs.iter().find(|o| o.role == "sheet")
}

struct DecodedAudio<'a> {
    role: &'a str,
    channels: u16,
    samples_i32: Vec<i32>,
    samples_f64: Vec<f64>,
    facts: AudioFacts,
    output: &'a MadeOutput,
}

fn decode_all<'a>(outputs: &'a [MadeOutput]) -> Result<Vec<DecodedAudio<'a>>, Vec<Fault>> {
    let audios = audio_outputs(outputs);
    if audios.is_empty() {
        return Err(vec![Fault::new(
            "no audio outputs produced",
            "emit WAV take/master outputs",
        )]);
    }
    let mut out = Vec::with_capacity(audios.len());
    let mut faults = Vec::new();
    for o in audios {
        if o.media_type != "audio/wav" {
            faults.push(Fault::new(
                format!("{}: media type {:?} is not audio/wav", o.role, o.media_type),
                "encode audio outputs as audio/wav",
            ));
            continue;
        }
        let (info, samples_f64) = match facts::decode_pcm_f64(&o.bytes) {
            Ok(v) => v,
            Err(r) => {
                faults.push(Fault::new(
                    format!("{}: {}", o.role, r.reason),
                    "emit valid 48 kHz 24-bit mono or stereo PCM WAV",
                ));
                continue;
            }
        };
        if info.sample_rate != RATE
            || info.valid_bits != 24
            || info.is_float
            || !matches!(info.channels, 1 | 2)
        {
            faults.push(Fault::new(
                format!(
                    "{}: expected 48 kHz 24-bit mono/stereo PCM, got {} Hz {}-bit {} ch",
                    o.role, info.sample_rate, info.valid_bits, info.channels
                ),
                "encode 48 kHz 24-bit mono or stereo PCM WAV",
            ));
            continue;
        }
        let mut meter = match cstt_cut::facts::StreamMeter::new(info.channels, info.sample_rate) {
            Ok(m) => m,
            Err(e) => {
                faults.push(Fault::new(
                    format!("{}: {e}", o.role),
                    "emit readable WAV audio",
                ));
                continue;
            }
        };
        meter.feed_block(&samples_f64);
        let facts = meter.into_facts(&info);
        let samples_i32: Vec<i32> = samples_f64
            .iter()
            .map(|&s| (s * 8_388_608.0).round() as i32)
            .collect();
        out.push(DecodedAudio {
            role: o.role.as_str(),
            channels: info.channels,
            samples_i32,
            samples_f64,
            facts,
            output: o,
        });
    }
    if faults.is_empty() {
        Ok(out)
    } else {
        Err(faults)
    }
}

fn faults_to_finding(faults: Vec<Fault>) -> Finding {
    if faults.is_empty() {
        Finding::Pass
    } else {
        Finding::Faults(faults)
    }
}

fn resolve_style(make: &Make<'_>, parsed: &ParsedOrder) -> ResolvedSoundStyle {
    ResolvedSoundStyle::from_make(
        make.entries,
        make.tool,
        parsed.is_jingle(),
        parsed.is_continuous(),
        make.design.usual(),
    )
    .unwrap_or_else(|_| ResolvedSoundStyle::from_usual(make.design.usual()))
}

fn check_format(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let wanted_ch = style.channels();
    let mut faults = Vec::new();
    match decode_all(&made.outputs) {
        Err(mut fs) => faults.append(&mut fs),
        Ok(tracks) => {
            for t in tracks {
                if t.channels != wanted_ch {
                    faults.push(Fault::new(
                        format!(
                            "{}: {} channel(s), description asked for {} channel(s)",
                            t.role, t.channels, wanted_ch
                        ),
                        "match WAV channel count to stereo-width",
                    ));
                }
            }
        }
    }
    for o in &made.outputs {
        if o.role != "wav" && o.role != "sheet" {
            faults.push(Fault::new(
                format!(
                    "unexpected output role {:?} (expected \"wav\" or \"sheet\")",
                    o.role
                ),
                "emit outputs strictly with roles \"wav\" and \"sheet\"",
            ));
        }
    }
    match picture_output(&made.outputs) {
        None => faults.push(Fault::new(
            "missing waveform and spectrogram sheet output (role \"sheet\")",
            "emit a PNG waveform + spectrogram with role \"sheet\"",
        )),
        Some(pic) => {
            if pic.media_type != "image/png" {
                faults.push(Fault::new(
                    format!("sheet: media type {:?} is not image/png", pic.media_type),
                    "encode waveform/spectrogram sheet as image/png",
                ));
            } else {
                let dec = Decoder::new(Cursor::new(&pic.bytes));
                match dec.read_info() {
                    Err(e) => faults.push(Fault::new(
                        format!("picture PNG does not decode: {e}"),
                        "encode valid PNG via png crate",
                    )),
                    Ok(reader) => {
                        let info = reader.info();
                        if let Some(px) = pic.pixels
                            && (px.width != info.width || px.height != info.height)
                        {
                            faults.push(Fault::new(
                                format!(
                                    "picture dimensions {}x{} do not match stated {}x{}",
                                    info.width, info.height, px.width, px.height
                                ),
                                "match Output.pixels to decoded PNG dimensions",
                            ));
                        }
                    }
                }
            }
        }
    }
    faults_to_finding(faults)
}

fn check_level_safety(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let is_ambient = parsed.is_continuous() || parsed.is_loop(&style);
    let max_tp = if is_ambient { -3.0 } else { -1.0 };

    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    for t in tracks {
        // Check consecutive full-scale samples.
        let full_run = t
            .samples_i32
            .split(|s| s.unsigned_abs() < FULL_SCALE as u32)
            .map(<[i32]>::len)
            .max()
            .unwrap_or(0);
        if full_run >= 2 {
            faults.push(Fault::new(
                format!("{}: clipped at full scale ({full_run} samples)", t.role),
                "reduce gain so peaks stay under true-peak ceiling",
            ));
        }
        match t.facts.true_peak_dbtp {
            None => faults.push(Fault::new(
                format!("{}: digital silence", t.role),
                "ensure signal is non-silent",
            )),
            Some(tp) if tp > max_tp => faults.push(Fault::new(
                format!(
                    "{}: true peak {tp:.2} dBTP exceeds {max_tp:.1} dBTP",
                    t.role
                ),
                format!("scale level below {max_tp:.1} dBTP"),
            )),
            _ => {}
        }
        // Crest check for continuous ambient renders (<= 12 dB per de-kat-windmill / cdsq).
        let mono = facts::to_mono(&t.samples_f64, t.channels);
        let rms = (mono.iter().map(|v| v * v).sum::<f64>() / mono.len().max(1) as f64).sqrt();
        let peak = mono.iter().fold(0.0_f64, |m, v| m.max(v.abs()));
        if is_ambient && rms > 1e-9 && !make.order.rough {
            let crest_db = 20.0 * log10(peak / rms);
            if crest_db > 12.5 {
                faults.push(Fault::new(
                    format!(
                        "{}: ambient crest factor {crest_db:.1} dB exceeds 12 dB",
                        t.role
                    ),
                    "apply controlled dynamics compression to continuous bed",
                ));
            }
        }
        // Small-speaker phone-band check (220 Hz - 12 kHz) and unintended HF dulling (> 6 kHz).
        let sub_only = style.register == [RegisterBand::Sub];
        let intentionally_dark = style.timbre.iter().any(|tr| {
            matches!(
                tr,
                TimbreTrait::Dark | TimbreTrait::Soft | TimbreTrait::Warm
            )
        }) || (!style.register.is_empty()
            && !style.register.contains(&RegisterBand::High));
        let distant_far = style.distance == crate::style::DistanceKind::Far;
        let low_fundamental_only = matches!(
            &parsed,
            ParsedOrder::Effect(e)
                if matches!(
                    e.event,
                    crate::brief::EffectEvent::Hum
                        | crate::brief::EffectEvent::Error
                        | crate::brief::EffectEvent::Hit
                        | crate::brief::EffectEvent::Knock
                        | crate::brief::EffectEvent::Drop
                ) && matches!(
                    e.material,
                    crate::brief::Material::Wood
                        | crate::brief::Material::Soft
                        | crate::brief::Material::Stone
                )
        );
        let tonal_chime_only = matches!(
            &parsed,
            ParsedOrder::Effect(e)
                if matches!(
                    e.event,
                    crate::brief::EffectEvent::Success
                        | crate::brief::EffectEvent::Notice
                        | crate::brief::EffectEvent::Error
                )
        );
        if !sub_only && !make.order.rough {
            let reg = facts::register_energies(&mono, RATE);
            if reg.phone_band_share < 0.08 {
                faults.push(Fault::new(
                    format!(
                        "{}: only {:.1}% energy in 220 Hz-12 kHz phone band",
                        t.role,
                        reg.phone_band_share * 100.0
                    ),
                    "add harmonics above 220 Hz for small speakers",
                ));
            }
            let is_modal_bright = matches!(
                &parsed,
                ParsedOrder::Effect(e)
                    if e.preset != Some(crate::brief::SoundPreset::Pad)
                        && !matches!(
                            e.size,
                            crate::brief::Size::Large | crate::brief::Size::Huge
                        )
                        && (matches!(
                            e.event,
                            crate::brief::EffectEvent::Press | crate::brief::EffectEvent::Tick
                        ) || (e.event == crate::brief::EffectEvent::Hit
                            && matches!(
                                e.material,
                                crate::brief::Material::Metal
                                    | crate::brief::Material::Glass
                                    | crate::brief::Material::Plastic
                                    | crate::brief::Material::Paper
                            )))
            );
            let is_noise_bright = matches!(
                &parsed,
                ParsedOrder::Effect(e)
                    if matches!(
                        e.event,
                        crate::brief::EffectEvent::Tear
                            | crate::brief::EffectEvent::Cut
                            | crate::brief::EffectEvent::Rain
                    )
            );
            let is_slide_frict = matches!(
                &parsed,
                ParsedOrder::Effect(e)
                    if e.event == crate::brief::EffectEvent::Slide
                        && e.preset != Some(crate::brief::SoundPreset::Drawer)
            );
            let bright_ordered = style.timbre.contains(&TimbreTrait::Bright);
            let dull_1800 =
                (is_modal_bright || is_noise_bright || is_slide_frict) && reg.high_share < 0.04;
            let dull_6k = !distant_far
                && ((is_noise_bright
                    && (reg.above_6khz_share < if bright_ordered { 0.04 } else { 0.008 }
                        || (reg.high_share > 0.08
                            && reg.above_6khz_share / reg.high_share < 0.14)))
                    || (is_modal_bright
                        && reg.above_6khz_share < if bright_ordered { 0.03 } else { 0.002 }));
            if !intentionally_dark
                && !low_fundamental_only
                && !tonal_chime_only
                && (dull_1800 || dull_6k)
            {
                faults.push(Fault::new(
                    format!(
                        "{}: unintended high-frequency dulling (high={:.3}, >6kHz={:.5})",
                        t.role, reg.high_share, reg.above_6khz_share
                    ),
                    "preserve natural harmonics above 6 kHz unless dark/soft is ordered",
                ));
            }
        }
    }
    faults_to_finding(faults)
}

fn check_loudness(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    let mut unproven_note: Option<String> = None;

    for t in tracks {
        let Some(lufs) = t.facts.integrated_lufs else {
            unproven_note.get_or_insert_with(|| {
                format!(
                    "{}: shorter than 400 ms or below BS.1770 gate (loudness unproven)",
                    t.role
                )
            });
            continue;
        };
        if let Some(target_lufs) = style.loudness_lufs {
            let loudness_not_followed = made
                .not_followed
                .iter()
                .any(|nf| nf.category == "sound" && nf.field == "loudness");
            if make.order.rough {
                unproven_note.get_or_insert_with(|| {
                    format!(
                        "{}: rough mode renders uncalibrated plain tone against cdsz loudness {target_lufs:.1} LUFS",
                        t.role
                    )
                });
            } else if loudness_not_followed {
                unproven_note.get_or_insert_with(|| {
                    format!(
                        "{}: cdsz loudness {target_lufs:.1} LUFS was declared not_followed",
                        t.role
                    )
                });
            } else if (lufs - target_lufs).abs() > 0.5 {
                faults.push(Fault::new(
                    format!(
                        "{}: measured {lufs:.2} LUFS, expected {target_lufs:.1} +/- 0.5 LU",
                        t.role
                    ),
                    "adjust output gain to reach target LUFS",
                ));
            }
        } else if !(-55.0..=-4.0).contains(&lufs) {
            faults.push(Fault::new(
                format!(
                    "{}: integrated loudness {lufs:.1} LUFS out of safe bounds",
                    t.role
                ),
                "normalize loudness into [-55, -4] LUFS",
            ));
        }
    }
    if !faults.is_empty() {
        return Finding::Faults(faults);
    }
    if let Some(note) = unproven_note {
        return Finding::unproven(note);
    }
    Finding::Pass
}

fn check_silence(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let is_loop = parsed.is_loop(&style);
    let stretched = match &parsed {
        ParsedOrder::Effect(e) => e.stretched || e.event.is_continuous(),
        ParsedOrder::Jingle(_) => false,
    };
    let (earliest_note_ms, last_note_end_ms) = match &parsed {
        ParsedOrder::Jingle(j) => match &j.notes {
            Some(notes) => {
                let first = notes
                    .iter()
                    .map(|n| (n.start * 1000.0).round() as u64)
                    .min()
                    .unwrap_or(0);
                let last = notes
                    .iter()
                    .map(|n| ((n.start + n.length) * 1000.0).round() as u64)
                    .max()
                    .unwrap_or(0);
                (first, Some(last))
            }
            None => (0, None),
        },
        ParsedOrder::Effect(_) => (0, None),
    };
    let mut head_limit_ms: u64 = match style.attack {
        Some(AttackShape::Swell) => 120,
        Some(AttackShape::Gentle) => 45,
        _ if stretched => 30,
        _ => 12,
    };
    if earliest_note_ms > 0 {
        head_limit_ms = head_limit_ms.max(earliest_note_ms + 25);
    }

    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    for t in tracks {
        if t.facts.leading_silence_ms >= t.facts.duration_ms {
            faults.push(Fault::new(
                format!("{}: sound is silent throughout at -60 dBFS", t.role),
                "generate audible signal above -60 dBFS",
            ));
            continue;
        }
        if t.facts.leading_silence_ms > head_limit_ms {
            faults.push(Fault::new(
                format!(
                    "{}: leading silence {} ms exceeds {head_limit_ms} ms",
                    t.role, t.facts.leading_silence_ms
                ),
                "trim dead silence at head",
            ));
        }
        let tail_limit_ms = if is_loop {
            25
        } else {
            let explicit_tail = last_note_end_ms
                .map(|end_ms| t.facts.duration_ms.saturating_sub(end_ms) + 30)
                .unwrap_or(0);
            (t.facts.duration_ms / 3).max(220).max(explicit_tail)
        };
        if t.facts.trailing_silence_ms > tail_limit_ms {
            faults.push(Fault::new(
                format!(
                    "{}: trailing silence {} ms exceeds {tail_limit_ms} ms",
                    t.role, t.facts.trailing_silence_ms
                ),
                "trim excessive trailing silence",
            ));
        }
    }
    faults_to_finding(faults)
}

fn check_ends(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let is_loop = parsed.is_loop(&style);
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    for t in tracks {
        if is_loop {
            continue;
        }
        let (head_abs, tail_abs, _) = facts::end_steps(&t.samples_f64, t.channels);
        let (_, tail_jump) = facts::end_edge_jumps(&t.samples_f64, t.channels, RATE);
        let ch = usize::from(t.channels.max(1));
        let frames = t.samples_f64.len() / ch;
        let mut head_sample1_step = 0.0_f64;
        if frames >= 2 {
            for c in 0..ch {
                head_sample1_step =
                    head_sample1_step.max((t.samples_f64[ch + c] - t.samples_f64[c]).abs());
            }
        }
        if head_abs > 0.002 || tail_abs > 0.002 || head_sample1_step > 0.04 || tail_jump > 0.06 {
            faults.push(Fault::new(
                format!(
                    "{}: edge click risk (head={head_abs:.4}, tail={tail_abs:.4}, s1_step={head_sample1_step:.4}, tail_jump={tail_jump:.4})",
                    t.role
                ),
                "apply raised-cosine fade to zero at start and end",
            ));
        }
    }
    faults_to_finding(faults)
}

fn check_dc(made: &Made, _make: &Make<'_>) -> Finding {
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    for t in tracks {
        let dc = facts::dc_offset(&t.samples_f64, t.channels);
        if dc > 0.002 {
            faults.push(Fault::new(
                format!("{}: DC offset {dc:.5} exceeds 0.002", t.role),
                "subtract per-channel mean before encoding",
            ));
        }
    }
    faults_to_finding(faults)
}

fn check_seam(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    if !parsed.is_loop(&style) {
        return Finding::Pass;
    }
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    for t in tracks {
        let (_, _, wrap_step) = facts::end_steps(&t.samples_f64, t.channels);
        let ch = usize::from(t.channels.max(1));
        let frames = t.samples_f64.len() / ch;
        let mut slope_jump = 0.0_f64;
        if frames >= 3 {
            for c in 0..ch {
                let f0 = t.samples_f64[c];
                let f1 = t.samples_f64[ch + c];
                let last = t.samples_f64[(frames - 1) * ch + c];
                let prev = t.samples_f64[(frames - 2) * ch + c];
                let seam_d = f0 - last;
                let adj_d = 0.5 * ((f1 - f0) + (last - prev));
                slope_jump = slope_jump.max((seam_d - adj_d).abs());
            }
        }
        if wrap_step > 0.025 && slope_jump > 0.025 {
            faults.push(Fault::new(
                format!(
                    "{}: loop wrap discontinuity (step={wrap_step:.4}, slope_jump={slope_jump:.4})",
                    t.role
                ),
                "use equal-power crossfade and integer-cycle partials at loop boundary",
            ));
        }
        let dip_db = facts::seam_dip_db(&t.samples_f64, t.channels, RATE);
        if dip_db < -12.0 {
            faults.push(Fault::new(
                format!(
                    "{}: loop seam 5 ms RMS dip {dip_db:.1} dB < -12.0 dB",
                    t.role
                ),
                "avoid end fades on loops and use constant-power sin/cos overlap-add",
            ));
        }
    }
    faults_to_finding(faults)
}

fn check_length(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let mut style = resolve_style(make, &parsed);
    let wanted = parsed.wanted_seconds(&mut style);
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    for t in tracks {
        let frames = t.samples_f64.len() / usize::from(t.channels);
        let seconds = frames as f64 / f64::from(RATE);
        let Some(ms) = t.output.duration_ms else {
            faults.push(Fault::new(
                format!("{}: output duration_ms missing", t.role),
                "set duration_ms on WAV output",
            ));
            continue;
        };
        let stated = ms as f64 / 1000.0;
        if (seconds - wanted).abs() > 0.020 || (stated - seconds).abs() > 0.002 {
            faults.push(Fault::new(
                format!(
                    "{}: actual {seconds:.3} s, stated {stated:.3} s, expected {wanted:.3} s",
                    t.role
                ),
                "match synthesized length and duration_ms to ordered duration",
            ));
        }
    }
    faults_to_finding(faults)
}

fn check_register(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    if style.register.is_empty() {
        return Finding::Pass;
    }
    if make.order.rough {
        return Finding::unproven("rough mode omits spectral register shaping");
    }
    if made
        .not_followed
        .iter()
        .any(|nf| nf.category == "sound" && nf.field == "register")
    {
        return Finding::unproven("sound.register was declared not_followed for this order");
    }
    match register_faults(&made.outputs, &style.register) {
        Ok(faults) | Err(faults) => faults_to_finding(faults),
    }
}

/// Which of these takes do not sit where `wanted` says. `Err`: a take cannot be read at all.
pub(crate) fn register_faults(
    outputs: &[MadeOutput],
    wanted: &[RegisterBand],
) -> Result<Vec<Fault>, Vec<Fault>> {
    let mut faults = Vec::new();
    for t in decode_all(outputs)? {
        let mono = facts::to_mono(&t.samples_f64, t.channels);
        let reg = facts::register_energies(&mono, RATE);
        let mut wanted_sum = 0.0;
        let mut missing_band: Option<&RegisterBand> = None;
        for b in wanted {
            let share = match b {
                RegisterBand::Sub => reg.sub_share,
                RegisterBand::Low => reg.low_share,
                RegisterBand::Mid => reg.mid_share,
                RegisterBand::High => reg.high_share,
            };
            if wanted.len() > 1 && share < 0.03 {
                missing_band = Some(b);
            }
            wanted_sum += share;
        }
        if wanted_sum < 0.50 || missing_band.is_some() {
            faults.push(Fault::new(
                format!(
                    "{}: requested register {wanted:?} holds {:.1}% total (missing={missing_band:?}, sub={:.0}%, low={:.0}%, mid={:.0}%, high={:.0}%)",
                    t.role,
                    wanted_sum * 100.0,
                    reg.sub_share * 100.0,
                    reg.low_share * 100.0,
                    reg.mid_share * 100.0,
                    reg.high_share * 100.0
                ),
                "shape spectral bands into all requested registers",
            ));
        }
    }
    Ok(faults)
}

fn check_tempo(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let target_bpm = match &parsed {
        ParsedOrder::Jingle(j) => j.tempo.or(style.tempo_bpm),
        ParsedOrder::Effect(_) => None,
    };
    let Some(target_bpm) = target_bpm else {
        return Finding::Pass;
    };
    if made
        .not_followed
        .iter()
        .any(|nf| nf.category == "sound" && nf.field == "tempo")
    {
        return Finding::unproven("sound.tempo was declared not_followed for this order");
    }
    if make.order.rough && matches!(&parsed, ParsedOrder::Jingle(j) if j.tempo.is_none()) {
        return Finding::unproven("rough mode does not enforce unbriefed cdsz tempo calibration");
    }
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    let mut unproven = None;
    for t in tracks {
        // Autocorrelation needs >2 full beat periods at target_bpm (and >=1.2 s) to distinguish beat lag.
        let min_tempo_ms = ((2.2 * 60_000.0 / target_bpm).round() as u64).max(1200);
        if t.facts.duration_ms < min_tempo_ms {
            unproven.get_or_insert_with(|| {
                format!(
                    "{}: clip ({} ms) too short for autocorrelation tempo at {target_bpm:.0} BPM (needs >= {min_tempo_ms} ms)",
                    t.role, t.facts.duration_ms
                )
            });
            continue;
        }
        let mono = facts::to_mono(&t.samples_f64, t.channels);
        match facts::estimate_tempo_bpm(&mono, RATE) {
            None => {
                unproven.get_or_insert_with(|| {
                    format!("{}: no periodic onset pulse detected for tempo", t.role)
                });
            }
            Some(est) => {
                // Accept exact BPM or clean 2x / 0.5x metrical subdivision within +/-3%.
                let matches = [est, est * 2.0, est * 0.5]
                    .into_iter()
                    .any(|cand| (cand - target_bpm).abs() / target_bpm <= 0.03);
                if !matches {
                    faults.push(Fault::new(
                        format!(
                            "{}: measured tempo {est:.1} BPM differs from target {target_bpm:.1} BPM by > 3%",
                            t.role
                        ),
                        "align note/beat onsets to exact beat period 60/BPM",
                    ));
                }
            }
        }
    }
    if !faults.is_empty() {
        return Finding::Faults(faults);
    }
    if let Some(note) = unproven {
        return Finding::unproven(note);
    }
    Finding::Pass
}

fn check_key(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let target_key = match &parsed {
        ParsedOrder::Jingle(j) => j
            .key
            .as_deref()
            .and_then(|k| crate::brief::parse_musical_key(k).ok())
            .or(style.key),
        ParsedOrder::Effect(_) => style.key,
    };
    let Some(target) = target_key else {
        return Finding::Pass;
    };
    let key_not_followed = made
        .not_followed
        .iter()
        .any(|nf| nf.category == "sound" && nf.field == "key");
    if key_not_followed {
        return Finding::unproven("sound.key was declared not_followed for this order");
    }
    if make.order.rough {
        return Finding::unproven(
            "rough mode renders uncalibrated plain tone instead of key harmony",
        );
    }
    if !parsed.is_jingle() {
        // For pitched sound.effect cues (notice/success/error/rise/fall), verify when pitched.
        let pitched = matches!(
            &parsed,
            ParsedOrder::Effect(e)
                if matches!(
                    e.event,
                    crate::brief::EffectEvent::Success
                        | crate::brief::EffectEvent::Error
                        | crate::brief::EffectEvent::Notice
                        | crate::brief::EffectEvent::Rise
                        | crate::brief::EffectEvent::Fall
                )
        );
        if !pitched {
            return Finding::unproven("unpitched effect event has no musical key centre");
        }
    }
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    let mut unproven_note: Option<String> = None;
    let sparse_explicit_notes = if target.mode != Mode::Atonal
        && let ParsedOrder::Jingle(j) = &parsed
        && let Some(notes) = &j.notes
    {
        let scale = target.mode.scale();
        let mut all_in_scale = true;
        let mut pcs = Vec::new();
        for n in notes {
            if let Ok(midi) = crate::brief::parse_pitch_midi(&n.pitch) {
                let pc = midi % 12;
                pcs.push(pc);
                let rel = (pc + 12 - target.tonic_pc) % 12;
                if !scale.contains(&rel) {
                    all_in_scale = false;
                }
            }
        }
        pcs.sort_unstable();
        pcs.dedup();
        all_in_scale && pcs.len() < 3
    } else {
        false
    };
    for t in tracks {
        let mono = facts::to_mono(&t.samples_f64, t.channels);
        let Some(est) = facts::estimate_key(&mono, RATE) else {
            faults.push(Fault::new(
                format!("{}: silent or non-tonal chroma", t.role),
                "synthesize pitched harmonic notes in requested key",
            ));
            continue;
        };
        if target.mode == Mode::Atonal {
            if est.chroma_flatness < 0.55 {
                faults.push(Fault::new(
                    format!(
                        "{}: chroma flatness {:.2} suggests tonal centre ({} {}), expected atonal",
                        t.role, est.chroma_flatness, est.tonic, est.mode
                    ),
                    "spread pitch classes evenly for atonal jingle",
                ));
            }
            continue;
        }
        let target_tonic = target.tonic_name;
        let target_is_minor_family =
            matches!(target.mode, Mode::Minor | Mode::Dorian | Mode::Phrygian);
        let est_is_minor_family = matches!(est.mode, "minor" | "dorian" | "phrygian");
        let same_tonic_and_mode_family =
            est.tonic == target_tonic && target_is_minor_family == est_is_minor_family;
        if !same_tonic_and_mode_family {
            if sparse_explicit_notes && est.tonic == target_tonic {
                unproven_note.get_or_insert_with(|| {
                    format!(
                        "{}: explicit notes lack a mode-defining third to distinguish {} from {} from bytes",
                        t.role,
                        target.mode.name(),
                        est.mode
                    )
                });
            } else {
                faults.push(Fault::new(
                    format!(
                        "{}: estimated key {} {} (corr {:.2}), expected {} {}",
                        t.role,
                        est.tonic,
                        est.mode,
                        est.correlation,
                        target.tonic_name,
                        target.mode.name()
                    ),
                    "anchor root/cadence and scale notes to requested key",
                ));
            }
        }
    }
    if !faults.is_empty() {
        return Finding::Faults(faults);
    }
    if let Some(note) = unproven_note {
        return Finding::unproven(note);
    }
    Finding::Pass
}

fn check_stereo_width(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    for t in tracks {
        let m = facts::stereo_metrics(&t.samples_f64, t.channels);
        match style.stereo_width {
            StereoWidth::Mono => {
                if m.channels != 1 {
                    faults.push(Fault::new(
                        format!(
                            "{}: expected 1-channel mono, got {} ch (S/M={:.3})",
                            t.role, m.channels, m.side_to_mid_ratio
                        ),
                        "output 1-channel mono WAV",
                    ));
                }
            }
            StereoWidth::Focused => {
                if m.channels != 2
                    || m.correlation < 0.45
                    || !(0.002..=0.40).contains(&m.side_to_mid_ratio)
                {
                    faults.push(Fault::new(
                        format!(
                            "{}: expected focused stereo (corr>=0.45, S/M in 0.002..0.40), got corr={:.2}, S/M={:.3}",
                            t.role, m.correlation, m.side_to_mid_ratio
                        ),
                        "keep stereo image focused near centre",
                    ));
                }
            }
            StereoWidth::Wide => {
                if m.channels != 2 || m.side_to_mid_ratio < 0.15 {
                    faults.push(Fault::new(
                        format!(
                            "{}: expected wide stereo (S/M>=0.15), got {} ch S/M={:.3}",
                            t.role, m.channels, m.side_to_mid_ratio
                        ),
                        "broaden stereo L/R decorrelation",
                    ));
                }
            }
        }
    }
    faults_to_finding(faults)
}

fn check_takes(made: &Made, make: &Make<'_>) -> Finding {
    let Ok(parsed) = ParsedOrder::from_make(make) else {
        return Finding::fail("invalid order brief");
    };
    let style = resolve_style(make, &parsed);
    let expected_wavs = match &parsed {
        ParsedOrder::Effect(e)
            if e.explicit_takes.is_none() && style.variation == Some(VariationMode::Single) =>
        {
            1
        }
        _ => parsed.expected_wav_count(),
    };
    let tracks = match decode_all(&made.outputs) {
        Ok(t) => t,
        Err(fs) => return faults_to_finding(fs),
    };
    let mut faults = Vec::new();
    if tracks.len() != expected_wavs {
        faults.push(Fault::new(
            format!(
                "got {} WAV output(s) with role \"wav\", expected {expected_wavs}",
                tracks.len()
            ),
            "emit one \"wav\" output per take (effect) or master (jingle) plus \"sheet\"",
        ));
    }
    for (i, a) in tracks.iter().enumerate() {
        for (j_off, b) in tracks[i + 1..].iter().enumerate() {
            let j = i + 1 + j_off;
            let ea = sounds::energy(&a.samples_f64);
            let eb = sounds::energy(&b.samples_f64);
            let diff_e = a
                .samples_f64
                .iter()
                .zip(&b.samples_f64)
                .map(|(x, y)| (x - y).powi(2))
                .sum::<f64>()
                / a.samples_f64.len().max(1) as f64;
            if diff_e <= ea.max(eb) / 10_000.0 {
                faults.push(Fault::new(
                    format!("wav #{} and wav #{} are identical", i + 1, j + 1),
                    "vary PRNG seed and micro-parameters per take",
                ));
            }
            if ea > 0.0 && eb > 0.0 {
                let db_apart = (10.0 * log10(ea / eb)).abs();
                if db_apart > 3.0 {
                    faults.push(Fault::new(
                        format!(
                            "wav #{} and wav #{} differ in loudness by {db_apart:.1} dB (> 3.0 dB)",
                            i + 1,
                            j + 1
                        ),
                        "draw takes within 3 dB of the first take",
                    ));
                }
            }
        }
    }
    faults_to_finding(faults)
}

/// Evaluates `cdsq` `sound.duration` and `sound.loudness` checks offered in `Make::entry_checks`
/// across every audio take using our copy of `cgsq` (`facts::measure_wav`).
pub fn evaluate_offered_entry_checks(
    entry_checks: &[cgs::descriptions::EntryCheck],
    outputs: &[MadeOutput],
    style: &ResolvedSoundStyle,
    rough: bool,
) -> Vec<cgs::descriptions::MadeEntryCheck> {
    let mut out = Vec::new();
    let wavs = audio_outputs(outputs);
    if wavs.is_empty() {
        return out;
    }
    let measured: Vec<(&str, AudioFacts)> = wavs
        .into_iter()
        .filter_map(|o| {
            facts::measure_wav(&o.bytes)
                .ok()
                .map(|f| (o.role.as_str(), f))
        })
        .collect();
    if measured.is_empty() {
        return out;
    }

    for ec in entry_checks {
        if ec.category != "sound" || ec.who != cgs::reason::Judged::Code {
            continue;
        }
        if let Some(nf) = style
            .not_followed
            .iter()
            .find(|n| n.category == "sound" && n.field == ec.field)
        {
            out.push(cgs::descriptions::MadeEntryCheck {
                category: ec.category.clone(),
                field: ec.field.clone(),
                finding: Finding::unproven(format!("not_followed: {}", nf.reason)),
                judge: Some(cgs::noun::Judge::CODE),
            });
            continue;
        }
        let finding = match ec.field.as_str() {
            "duration" => {
                if let Some((lo, hi)) = style.duration_range {
                    let mut bad = Vec::new();
                    for (role, f) in &measured {
                        let sec = f.duration_ms as f64 / 1000.0;
                        if sec + 0.025 < lo || sec - 0.025 > hi {
                            bad.push(format!("{role}: {sec:.3} s outside [{lo}, {hi}] s"));
                        }
                    }
                    if bad.is_empty() {
                        Finding::Pass
                    } else {
                        Finding::fail(bad.join("; "))
                    }
                } else {
                    Finding::Pass
                }
            }
            "loudness" => {
                if rough && style.loudness_lufs.is_some() {
                    Finding::unproven(
                        "rough mode renders uncalibrated plain tone against cdsz loudness",
                    )
                } else if let Some(target) = style.loudness_lufs {
                    let mut bad = Vec::new();
                    let mut unproven = false;
                    for (role, f) in &measured {
                        match f.integrated_lufs {
                            Some(got) if (got - target).abs() > 0.5 => {
                                bad.push(format!("{role}: {got:.2} LUFS vs {target:.1} LUFS"));
                            }
                            None => unproven = true,
                            _ => {}
                        }
                    }
                    if !bad.is_empty() {
                        Finding::fail(bad.join("; "))
                    } else if unproven {
                        Finding::unproven(
                            "shorter than 400 ms or below BS.1770 gate; loudness cannot be metered",
                        )
                    } else {
                        Finding::Pass
                    }
                } else {
                    Finding::Pass
                }
            }
            _ => continue,
        };
        out.push(cgs::descriptions::MadeEntryCheck {
            category: ec.category.clone(),
            field: ec.field.clone(),
            finding,
            judge: Some(cgs::noun::Judge::CODE),
        });
    }
    out
}

pub fn jingle_key_name(key: &crate::brief::MusicalKey) -> String {
    if key.mode == Mode::Atonal {
        "atonal".to_owned()
    } else {
        format!("{} {}", key.tonic_name, key.mode.name())
    }
}
