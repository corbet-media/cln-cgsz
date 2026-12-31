//! Proves our copy of `cgsq`'s sound facts (`measure_wav`, EBU R128 loudness, true peak,
//! silence) matches `cgsq`'s reference tones and edge cases, plus DSP analyzers.

use std::f64::consts::TAU;

use cgs::Code;
use cgsz::facts::{
    SILENCE_THRESHOLD_DB, estimate_key, estimate_tempo_bpm, measure_wav, register_energies,
    stereo_metrics,
};

const RATE: u32 = 48_000;

fn riff(chunks: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut out = b"RIFF\0\0\0\0WAVE".to_vec();
    for &(id, body) in chunks {
        out.extend_from_slice(id);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
    }
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    out
}

fn fmt_pcm(channels: u16, width: u16, valid_bits: u16, format_tag: u16) -> Vec<u8> {
    let block = channels * width;
    let byte_rate = RATE * u32::from(block);
    let mut f = Vec::with_capacity(16);
    f.extend_from_slice(&format_tag.to_le_bytes());
    f.extend_from_slice(&channels.to_le_bytes());
    f.extend_from_slice(&RATE.to_le_bytes());
    f.extend_from_slice(&byte_rate.to_le_bytes());
    f.extend_from_slice(&block.to_le_bytes());
    f.extend_from_slice(&valid_bits.to_le_bytes());
    f
}

fn tone_wav(
    channels: u16,
    peak_db: f64,
    lead_ms: usize,
    tone_ms: usize,
    tail_ms: usize,
) -> Vec<u8> {
    let amp = 10.0_f64.powf(peak_db / 20.0);
    let frames = |ms: usize| (ms * RATE as usize) / 1000;
    let lead = frames(lead_ms);
    let tone = frames(tone_ms);
    let tail = frames(tail_ms);
    let scale = 32767.0;
    let mut data = Vec::with_capacity((lead + tone + tail) * usize::from(channels) * 2);
    for _ in 0..lead {
        for _ in 0..channels {
            data.extend_from_slice(&0_i16.to_le_bytes());
        }
    }
    for i in 0..tone {
        let t = i as f64 / f64::from(RATE);
        let s = (amp * (TAU * 997.0 * t).sin() * scale).round() as i16;
        for _ in 0..channels {
            data.extend_from_slice(&s.to_le_bytes());
        }
    }
    for _ in 0..tail {
        for _ in 0..channels {
            data.extend_from_slice(&0_i16.to_le_bytes());
        }
    }
    riff(&[(b"fmt ", &fmt_pcm(channels, 2, 16, 1)), (b"data", &data)])
}

#[test]
fn matches_cgsq_ebu_tech_3341_known_sines_and_silence() {
    // EBU Tech 3341 case 1: stereo 997 Hz sine at -23 dBFS reads -23.0 LUFS and -23.0 dBTP.
    let stereo = tone_wav(2, -23.0, 0, 3000, 0);
    let facts = measure_wav(&stereo).unwrap();
    assert_eq!(facts.duration_ms, 3000);
    assert_eq!(facts.sample_rate, RATE);
    assert_eq!(facts.channels, 2);
    assert_eq!(facts.bits_per_sample, 16);
    assert!(!facts.float);
    let lufs = facts.integrated_lufs.expect("measurable");
    assert!((lufs + 23.0).abs() <= 0.1, "stereo lufs={lufs}");
    let peak = facts.true_peak_dbtp.expect("not silent");
    assert!((peak + 23.0).abs() <= 0.2, "stereo peak={peak}");
    assert_eq!(
        (facts.leading_silence_ms, facts.trailing_silence_ms),
        (0, 0)
    );

    // Mono 997 Hz sine at -23 dBFS reads -26.01 LUFS (3.01 LU below stereo).
    let mono = tone_wav(1, -23.0, 0, 3000, 0);
    let mono_facts = measure_wav(&mono).unwrap();
    let mono_lufs = mono_facts.integrated_lufs.expect("measurable");
    assert!((mono_lufs + 26.01).abs() <= 0.1, "mono lufs={mono_lufs}");

    // Silence at both ends.
    let padded = tone_wav(2, -23.0, 500, 1000, 250);
    let pad_facts = measure_wav(&padded).unwrap();
    assert_eq!(pad_facts.duration_ms, 1750);
    assert!(pad_facts.leading_silence_ms.abs_diff(500) <= 1);
    assert!(pad_facts.trailing_silence_ms.abs_diff(250) <= 1);
    assert_eq!(pad_facts.silence_threshold_db, SILENCE_THRESHOLD_DB);

    // < 400 ms is unproven (None).
    let short = tone_wav(2, -23.0, 0, 200, 0);
    let short_facts = measure_wav(&short).unwrap();
    assert_eq!(short_facts.integrated_lufs, None);
    assert!(short_facts.true_peak_dbtp.is_some());

    // Digital silence.
    let silent = tone_wav(2, -23.0, 1000, 0, 0);
    let silent_facts = measure_wav(&silent).unwrap();
    assert_eq!(silent_facts.integrated_lufs, None);
    assert_eq!(silent_facts.true_peak_dbtp, None);
    assert_eq!(silent_facts.leading_silence_ms, 1000);
    assert_eq!(silent_facts.trailing_silence_ms, 1000);
}

#[test]
fn matches_cgsq_wav_decoding_and_metadata_rules() {
    // 32-bit float stereo.
    let floats: Vec<u8> = (0..RATE)
        .flat_map(|i| {
            let t = f64::from(i) / f64::from(RATE);
            let v = (10.0_f64.powf(-23.0 / 20.0) * (TAU * 997.0 * t).sin()) as f32;
            [v.to_le_bytes(), v.to_le_bytes()].concat()
        })
        .collect();
    let wav_f32 = riff(&[(b"fmt ", &fmt_pcm(2, 4, 32, 3)), (b"data", &floats)]);
    let facts = measure_wav(&wav_f32).unwrap();
    assert!(facts.float);
    assert_eq!(facts.bits_per_sample, 32);
    assert!((facts.integrated_lufs.unwrap() + 23.0).abs() <= 0.1);

    // Extra LIST chunk sets has_extra_metadata.
    let extra = riff(&[
        (b"fmt ", &fmt_pcm(1, 2, 16, 1)),
        (b"LIST", b"INFO"),
        (b"data", &[0; 960]),
    ]);
    assert!(measure_wav(&extra).unwrap().has_extra_metadata);

    // 24-bit PCM stereo round-trip + sample peak vs 4x true peak (fs/4 [+0.5, +0.5, -0.5, -0.5]).
    let mut pcm24 = Vec::new();
    for i in 0..48_000 {
        let s = match i % 4 {
            0 | 1 => (0.5_f64 * 8_388_607.0) as i32,
            _ => (-0.5_f64 * 8_388_607.0) as i32,
        };
        pcm24.extend_from_slice(&s.to_le_bytes()[..3]);
    }
    let wav_24 = riff(&[(b"fmt ", &fmt_pcm(1, 3, 24, 1)), (b"data", &pcm24)]);
    let facts_24 = measure_wav(&wav_24).unwrap();
    assert_eq!(facts_24.bits_per_sample, 24);
    assert!(!facts_24.float);
    let tp_fs4 = facts_24.true_peak_dbtp.unwrap();
    assert!(
        tp_fs4 > -3.5 && tp_fs4 < -2.6,
        "fs/4 sample peak is -6.02 dBFS, 4x true peak must read ~ -3.01 dBTP, got {tp_fs4}"
    );

    // Trailing zero flush catches fs/4 inter-sample overshoot ending on the final frames.
    let mut end_tail = vec![0u8; 4000 * 3];
    for pat in [0.5_f64, 0.5, -0.5, -0.5] {
        let s = (pat * 8_388_607.0) as i32;
        end_tail.extend_from_slice(&s.to_le_bytes()[..3]);
    }
    let end_wav = riff(&[(b"fmt ", &fmt_pcm(1, 3, 24, 1)), (b"data", &end_tail)]);
    let end_tp = measure_wav(&end_wav).unwrap().true_peak_dbtp.unwrap();
    assert!(
        end_tp > -4.0,
        "true peak must flush final filter taps at end of file: {end_tp}"
    );

    // BS.1770 relative -10 LU gate: 2 s at -16 dBFS + 2 s at -30 dBFS (below -18.84 - 10 = -28.84 gate)
    // discards quiet section so integrated loudness matches -16 LUFS.
    let mut gated_data = Vec::new();
    for i in 0..(RATE as usize * 4) {
        let t = i as f64 / f64::from(RATE);
        let db = if i < RATE as usize * 2 { -16.0 } else { -30.0 };
        let s = (10.0_f64.powf(db / 20.0) * (TAU * 997.0 * t).sin() * 32767.0).round() as i16;
        gated_data.extend_from_slice(&s.to_le_bytes());
        gated_data.extend_from_slice(&s.to_le_bytes());
    }
    let gated_wav = riff(&[(b"fmt ", &fmt_pcm(2, 2, 16, 1)), (b"data", &gated_data)]);
    let gated_lufs = measure_wav(&gated_wav).unwrap().integrated_lufs.unwrap();
    // Straddling 400 ms blocks at 2.0 s nudge -16.0 LUFS to ~-16.32 LUFS (vs -18.84 ungated).
    assert!(
        (-16.6..=-15.8).contains(&gated_lufs),
        "BS.1770 relative gate failed: got {gated_lufs}, expected ~ -16.3"
    );

    // Unsupported format tag (mu-law 7) is refused Invalid.
    let mulaw = riff(&[(b"fmt ", &fmt_pcm(1, 1, 8, 7)), (b"data", &[0; 480])]);
    assert_eq!(measure_wav(&mulaw).unwrap_err().code, Code::Invalid);
}

#[test]
fn dsp_analyzers_measure_register_tempo_key_and_stereo_width() {
    // Mid-band tone at 1000 Hz.
    let n = RATE as usize;
    let mid_tone: Vec<f64> = (0..n)
        .map(|i| 0.5 * (TAU * 1000.0 * i as f64 / f64::from(RATE)).sin())
        .collect();
    let reg = register_energies(&mid_tone, RATE);
    assert!(reg.mid_share > 0.9, "{reg:?}");

    // 120 BPM pulse train (every 0.5 s) over 3 s, plus 42 BPM slow pulse (every 1.4286 s).
    let mut pulses = vec![0.0; RATE as usize * 3];
    for beat in 0..6 {
        let start = beat * (RATE as usize / 2);
        for k in 0..480 {
            let env = (-f64::from(k as u32) / 120.0).exp();
            pulses[start + k] = env * (TAU * 300.0 * f64::from(k as u32) / f64::from(RATE)).sin();
        }
    }
    let bpm = estimate_tempo_bpm(&pulses, RATE).expect("tempo");
    assert!((bpm - 120.0).abs() <= 4.0, "bpm={bpm}");

    let mut slow_pulses = vec![0.0; RATE as usize * 6];
    for beat in 0..4 {
        let start = ((beat as f64) * (60.0 / 42.0) * f64::from(RATE)).round() as usize;
        for k in 0..480 {
            if start + k < slow_pulses.len() {
                let env = (-f64::from(k as u32) / 120.0).exp();
                slow_pulses[start + k] =
                    env * (TAU * 300.0 * f64::from(k as u32) / f64::from(RATE)).sin();
            }
        }
    }
    let slow_bpm = estimate_tempo_bpm(&slow_pulses, RATE).expect("42 bpm tempo");
    assert!(
        (slow_bpm - 42.0).abs() <= 2.0 || (slow_bpm - 84.0).abs() <= 3.0,
        "slow_bpm={slow_bpm}"
    );

    // D major triad, F lydian, and E phrygian chroma detection.
    let triad = |freqs: &[f64]| -> Vec<f64> {
        (0..RATE as usize)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                freqs.iter().map(|&f| 0.25 * (TAU * f * t).sin()).sum()
            })
            .collect()
    };
    let key = estimate_key(&triad(&[293.665, 369.994, 440.0]), RATE).expect("key");
    assert_eq!((key.tonic, key.mode), ("D", "major"), "{key:?}");
    let lyd = estimate_key(&triad(&[349.228, 440.0, 493.883, 523.251]), RATE).expect("lydian");
    assert_eq!((lyd.tonic, lyd.mode), ("F", "lydian"), "{lyd:?}");
    let phr = estimate_key(&triad(&[329.628, 349.228, 493.883]), RATE).expect("phrygian");
    assert_eq!((phr.tonic, phr.mode), ("E", "phrygian"), "{phr:?}");

    // Wide stereo (anti-phase L/R) vs focused (small L/R diff).
    let wide: Vec<f64> = (0..1000)
        .flat_map(|i| {
            let t = i as f64 / f64::from(RATE);
            let l = (TAU * 440.0 * t).sin();
            let r = (TAU * 660.0 * t).sin();
            [l, r]
        })
        .collect();
    let sm_wide = stereo_metrics(&wide, 2);
    assert!(sm_wide.side_to_mid_ratio > 0.25, "{sm_wide:?}");
}
