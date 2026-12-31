//! Sound facts and DSP analyzers: delegates WAV I/O, ITU-R BS.1770-4 / EBU R 128 loudness,
//! 4x oversampled true peak, `-60 dBFS` silence, and DC offset to `cstt-cut`, and adds
//! spectral, tempo, key, stereo-width, attack/decay, and loop-seam analyzers for `cgsz`.

use cgs::{Refusal, Result};
pub use cstt_cut::facts::{
    AudioFacts, Levels, SILENCE_THRESHOLD_DB, dc_offset, measure_levels_f64,
};
use cstt_cut::wav::{SampleFormat, WavInfo};

use crate::math::{cos_turns, exp, ln, log2, log10, sin_turns};
use crate::synth::RATE;

/// The largest positive sample of signed 24-bit PCM.
pub const FULL_SCALE: i32 = 8_388_607;
/// The lowest negative sample of signed 24-bit PCM.
pub const MIN_SAMPLE: i32 = -8_388_608;

#[derive(Clone, Debug, PartialEq)]
pub struct RegisterEnergies {
    pub sub_share: f64,
    pub low_share: f64,
    pub mid_share: f64,
    pub high_share: f64,
    pub above_6khz_share: f64,
    pub phone_band_share: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StereoMetrics {
    pub channels: u16,
    pub correlation: f64,
    pub side_to_mid_ratio: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyEstimate {
    pub tonic: &'static str,
    pub mode: &'static str,
    pub correlation: f64,
    pub chroma_flatness: f64,
}

/// Checks whether `interleaved_samples` (stereo upper bound) fits within a 4 GiB RIFF WAV file.
pub fn fits_pcm24_samples(interleaved_samples: usize) -> bool {
    cstt_cut::wav::fits_riff((interleaved_samples / 2) as u64, 2, SampleFormat::Pcm24)
}

/// Encodes interleaved normalized `f64` samples as 48 kHz 24-bit PCM WAV via `cstt-cut`.
pub fn encode_pcm24_f64(channels: u16, interleaved: &[f64]) -> Result<Vec<u8>> {
    cstt_cut::wav::encode_bytes(RATE, channels, SampleFormat::Pcm24, interleaved)
        .map_err(|e| Refusal::invalid(format!("wav encode failed: {e}")))
}

/// Encodes interleaved signed 24-bit integer samples as 48 kHz 24-bit PCM WAV via `cstt-cut`.
pub fn encode_pcm24(channels: u16, samples_i32: &[i32]) -> Result<Vec<u8>> {
    let f64s: Vec<f64> = samples_i32
        .iter()
        .map(|&s| f64::from(s) / 8_388_608.0)
        .collect();
    encode_pcm24_f64(channels, &f64s)
}

/// Decodes WAV bytes into `(WavInfo, interleaved f64)` via `cstt-cut`.
pub fn decode_pcm_f64(bytes: &[u8]) -> Result<(WavInfo, Vec<f64>)> {
    cstt_cut::wav::decode_bytes(bytes)
        .map_err(|e| Refusal::invalid(format!("format: the wav file does not decode: {e}")))
}

/// Measures a WAV byte buffer using `cstt-cut`.
pub fn measure_wav(bytes: &[u8]) -> Result<AudioFacts> {
    cstt_cut::facts::measure_wav(bytes)
        .map_err(|e| Refusal::invalid(format!("format: the wav file does not decode: {e}")))
}

/// Downmixes interleaved `f64` samples (`channels` 1 or 2) to mono `f64`.
pub fn to_mono(interleaved: &[f64], channels: u16) -> Vec<f64> {
    if channels == 1 {
        return interleaved.to_vec();
    }
    let ch = usize::from(channels);
    interleaved
        .chunks_exact(ch)
        .map(|frame| frame.iter().sum::<f64>() / f64::from(channels))
        .collect()
}

/// In-place Cooley-Tukey radix-2 FFT (`n` must be a power of 2).
pub fn fft_radix2(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    assert!(n.is_power_of_two() && im.len() == n);
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let turns = -1.0 / len as f64;
        let (wlen_re, wlen_im) = (cos_turns(turns), sin_turns(turns));
        for i in (0..n).step_by(len) {
            let (mut w_re, mut w_im) = (1.0, 0.0);
            for k in 0..(len / 2) {
                let u_re = re[i + k];
                let u_im = im[i + k];
                let v_re = re[i + k + len / 2] * w_re - im[i + k + len / 2] * w_im;
                let v_im = re[i + k + len / 2] * w_im + im[i + k + len / 2] * w_re;
                re[i + k] = u_re + v_re;
                im[i + k] = u_im + v_im;
                re[i + k + len / 2] = u_re - v_re;
                im[i + k + len / 2] = u_im - v_im;
                let next_re = w_re * wlen_re - w_im * wlen_im;
                w_im = w_re * wlen_im + w_im * wlen_re;
                w_re = next_re;
            }
        }
        len <<= 1;
    }
}

/// Computes Hann-windowed power spectrum summed across overlapping frames.
fn average_power_spectrum(mono: &[f64], nfft: usize) -> Vec<f64> {
    let mut power = vec![0.0; nfft / 2 + 1];
    if mono.is_empty() {
        return power;
    }
    let hop = nfft / 2;
    let mut re = vec![0.0; nfft];
    let mut im = vec![0.0; nfft];
    let hann: Vec<f64> = (0..nfft)
        .map(|i| 0.5 * (1.0 - cos_turns(i as f64 / nfft as f64)))
        .collect();
    let mut start = 0usize;
    let mut frames = 0usize;
    loop {
        re.fill(0.0);
        im.fill(0.0);
        for k in 0..nfft {
            if let Some(&s) = mono.get(start + k) {
                re[k] = s * hann[k];
            }
        }
        fft_radix2(&mut re, &mut im);
        for (bin, p) in power.iter_mut().enumerate() {
            *p += re[bin] * re[bin] + im[bin] * im[bin];
        }
        frames += 1;
        if start + nfft >= mono.len() {
            break;
        }
        start += hop;
    }
    for p in &mut power {
        *p /= frames as f64;
    }
    power
}

/// Computes energy shares in `sub` (20-70 Hz), `low` (70-500 Hz), `mid` (500-2000 Hz),
/// `high` (2000-20000 Hz), plus >6 kHz and 220 Hz-12 kHz phone-band shares.
pub fn register_energies(mono: &[f64], rate: u32) -> RegisterEnergies {
    let nfft = 4096;
    let power = average_power_spectrum(mono, nfft);
    let bin_hz = f64::from(rate) / nfft as f64;
    let (mut sub, mut low, mut mid, mut high) = (0.0, 0.0, 0.0, 0.0);
    let (mut above_6k, mut phone, mut total) = (0.0, 0.0, 0.0);
    for (bin, &p) in power.iter().enumerate() {
        let hz = bin as f64 * bin_hz;
        if hz < 20.0 || hz > 20_000.0 {
            continue;
        }
        total += p;
        if hz < 70.0 {
            sub += p;
        } else if hz < 500.0 {
            low += p;
        } else if hz < 2000.0 {
            mid += p;
        } else {
            high += p;
        }
        if hz >= 6000.0 {
            above_6k += p;
        }
        if (220.0..=12_000.0).contains(&hz) {
            phone += p;
        }
    }
    if total <= 0.0 {
        return RegisterEnergies {
            sub_share: 0.0,
            low_share: 0.0,
            mid_share: 0.0,
            high_share: 0.0,
            above_6khz_share: 0.0,
            phone_band_share: 0.0,
        };
    }
    RegisterEnergies {
        sub_share: sub / total,
        low_share: low / total,
        mid_share: mid / total,
        high_share: high / total,
        above_6khz_share: above_6k / total,
        phone_band_share: phone / total,
    }
}

/// Power-weighted spectral centroid in Hz.
pub fn spectral_centroid_hz(mono: &[f64], rate: u32) -> f64 {
    let nfft = 2048;
    let power = average_power_spectrum(mono, nfft);
    let bin_hz = f64::from(rate) / nfft as f64;
    let (mut num, mut den) = (0.0, 0.0);
    for (bin, &p) in power.iter().enumerate().skip(1) {
        let hz = bin as f64 * bin_hz;
        num += hz * p;
        den += p;
    }
    if den > 0.0 { num / den } else { 0.0 }
}

/// Estimates attack time (ms from -40 dB onset to peak) and -20 dB decay time (ms from peak
/// to sustained 5 ms RMS drop below -20 dB of peak, or end of clip).
pub fn attack_and_decay_ms(mono: &[f64], rate: u32) -> (f64, f64) {
    if mono.is_empty() || rate == 0 {
        return (0.0, 0.0);
    }
    let mut peak = 0.0_f64;
    let mut peak_idx = 0usize;
    for (i, &s) in mono.iter().enumerate() {
        let a = s.abs();
        if a > peak {
            peak = a;
            peak_idx = i;
        }
    }
    if peak <= 0.0 {
        return (0.0, 0.0);
    }
    let onset_thresh = peak * 0.01; // -40 dB
    let onset_idx = mono
        .iter()
        .position(|s| s.abs() > onset_thresh)
        .unwrap_or(0);
    let win = (rate as usize / 200).max(1); // 5 ms envelope window
    let win_rms = |start: usize| -> f64 {
        let end = (start + win).min(mono.len());
        let sum = mono[start..end].iter().map(|v| v * v).sum::<f64>();
        (sum / (end - start).max(1) as f64).sqrt()
    };
    let peak_rms = (peak_idx.saturating_sub(win / 2)..=(peak_idx + win / 2).min(mono.len() - 1))
        .step_by((win / 4).max(1))
        .map(win_rms)
        .fold(0.0_f64, f64::max)
        .max(peak * 0.25);
    let decay_thresh = peak_rms * 0.1; // -20 dB
    let mut decay_idx = mono.len();
    for idx in (peak_idx..mono.len()).step_by((win / 2).max(1)) {
        if win_rms(idx) < decay_thresh {
            decay_idx = idx;
            break;
        }
    }
    let to_ms = |frames: usize| frames as f64 * 1000.0 / f64::from(rate);
    (
        to_ms(peak_idx.saturating_sub(onset_idx)),
        to_ms(decay_idx.saturating_sub(peak_idx)),
    )
}

/// Estimates pulse tempo in BPM via 10 ms frame onset envelope and lag autocorrelation.
pub fn estimate_tempo_bpm(mono: &[f64], rate: u32) -> Option<f64> {
    let hop = (rate as usize / 100).max(1); // 10 ms frame -> 100 Hz onset rate
    let frames = mono.len() / hop;
    if frames < 60 {
        return None;
    }
    let mut env = Vec::with_capacity(frames);
    for f in 0..frames {
        let slice = &mono[f * hop..(f + 1) * hop];
        let rms = (slice.iter().map(|v| v * v).sum::<f64>() / slice.len() as f64).sqrt();
        env.push(rms);
    }
    // Average across 50 ms (5 frames) to suppress inharmonic partial beating (e.g. bell 2.76x)
    // before extracting onset flux.
    let mut smooth_env = vec![0.0; frames];
    for (f, dst) in smooth_env.iter_mut().enumerate() {
        let start = f.saturating_sub(2);
        let end = (f + 3).min(frames);
        *dst = env[start..end].iter().sum::<f64>() / (end - start) as f64;
    }
    let mut flux = vec![0.0; frames];
    for f in 1..frames {
        flux[f] = (smooth_env[f] - smooth_env[f - 1]).max(0.0);
    }
    let max_flux = flux.iter().copied().fold(0.0_f64, f64::max);
    if max_flux <= 1e-6 {
        return None;
    }
    // Smooth onset flux slightly across +/-20 ms so non-integer beat lags (e.g. 51.7 frames
    // at 116 BPM) correlate without 10 ms comb dropouts.
    let mut smooth_flux = vec![0.0; frames];
    for (f, dst) in smooth_flux.iter_mut().enumerate() {
        let mut acc = 0.0;
        for (off, w) in [(-2_isize, 0.25), (-1, 0.60), (0, 1.0), (1, 0.60), (2, 0.25)] {
            let idx = f as isize + off;
            if idx >= 0 && (idx as usize) < frames {
                acc += flux[idx as usize] * w;
            }
        }
        *dst = acc;
    }
    // Evaluate lags corresponding to 40..=220 BPM (in 10 ms frames: 6000 / lag).
    let mut best_bpm = None;
    let mut best_score = 0.0_f64;
    for bpm_x2 in 80..=440 {
        let bpm = f64::from(bpm_x2) * 0.5;
        let lag = 6000.0 / bpm;
        let lag_i = lag.round() as usize;
        if lag_i >= frames {
            continue;
        }
        let mut sum = 0.0;
        for t in lag_i..frames {
            sum += smooth_flux[t] * smooth_flux[t - lag_i];
        }
        // Divide by total frames (not trailing window `count`) so slow 40-75 BPM lags
        // are not inflated by shorter overlap windows on 2-3 s clips.
        let prior = if (75.0..=165.0).contains(&bpm) {
            1.05
        } else {
            1.0
        };
        let score = (sum / frames.max(1) as f64) * prior;
        if score > best_score {
            best_score = score;
            best_bpm = Some(bpm);
        }
    }
    (best_score > 0.0).then_some(best_bpm?)
}

/// Estimates tonal centre and mode via 12-bin chromagram correlation against pitch-class templates.
pub fn estimate_key(mono: &[f64], rate: u32) -> Option<KeyEstimate> {
    const NAMES: [&str; 12] = [
        "C", "C#", "D", "Eb", "E", "F", "F#", "G", "Ab", "A", "Bb", "B",
    ];
    const TEMPLATES: [(&str, [f64; 12]); 6] = [
        (
            "major",
            [2.0, 0.0, 1.0, 0.0, 1.5, 1.0, 0.0, 1.7, 0.0, 1.0, 0.0, 1.0],
        ),
        (
            "minor",
            [2.0, 0.0, 1.0, 1.5, 0.0, 1.0, 0.0, 1.7, 1.0, 0.0, 1.0, 0.2],
        ),
        (
            "dorian",
            [2.0, 0.0, 1.0, 1.5, 0.0, 1.0, 0.0, 1.7, 0.0, 1.2, 1.0, 0.0],
        ),
        (
            "mixolydian",
            [2.0, 0.0, 1.0, 0.0, 1.5, 1.0, 0.0, 1.7, 0.0, 1.0, 1.2, 0.0],
        ),
        (
            "lydian",
            [2.0, 0.0, 1.0, 0.0, 1.5, 0.0, 1.2, 1.7, 0.0, 1.0, 0.0, 1.0],
        ),
        (
            "phrygian",
            [2.0, 1.2, 0.0, 1.5, 0.0, 1.0, 0.0, 1.7, 1.0, 0.0, 1.0, 0.0],
        ),
    ];

    let nfft = 16384;
    let power = average_power_spectrum(mono, nfft);
    let bin_hz = f64::from(rate) / nfft as f64;
    let mut chroma = [0.0_f64; 12];
    for (bin, &p) in power.iter().enumerate().skip(1) {
        let hz = bin as f64 * bin_hz;
        if !(65.0..=2200.0).contains(&hz) {
            continue;
        }
        let midi = 69.0 + 12.0 * log2(hz / 440.0);
        let pc = ((midi.round() as i32) % 12 + 12) as usize % 12;
        chroma[pc] += p;
    }
    let total: f64 = chroma.iter().sum();
    if total <= 1e-9 {
        return None;
    }
    for c in &mut chroma {
        *c /= total;
    }
    let geom = chroma.iter().map(|&c| ln(c.max(1e-9))).sum::<f64>() / 12.0;
    let chroma_flatness = exp(geom) / (1.0 / 12.0);

    let mean_c = 1.0 / 12.0;
    let std_c = chroma
        .iter()
        .map(|&c| (c - mean_c).powi(2))
        .sum::<f64>()
        .sqrt();
    if std_c <= 1e-9 {
        return Some(KeyEstimate {
            tonic: "C",
            mode: "atonal",
            correlation: 0.0,
            chroma_flatness,
        });
    }

    let mut best = None;
    for (tonic_idx, &tonic_name) in NAMES.iter().enumerate() {
        for &(mode_name, tpl) in &TEMPLATES {
            // Only match lydian when #4 carries substantial energy, or phrygian when b2 does.
            if mode_name == "lydian" && chroma[(tonic_idx + 6) % 12] < 0.06 {
                continue;
            }
            if mode_name == "phrygian" && chroma[(tonic_idx + 1) % 12] < 0.06 {
                continue;
            }
            let mean_t = tpl.iter().sum::<f64>() / 12.0;
            let std_t = tpl
                .iter()
                .map(|&v| (v - mean_t).powi(2))
                .sum::<f64>()
                .sqrt();
            let mut cov = 0.0;
            for (step, &tpl_v) in tpl.iter().enumerate() {
                let pc = (tonic_idx + step) % 12;
                cov += (chroma[pc] - mean_c) * (tpl_v - mean_t);
            }
            let corr = cov / (std_c * std_t);
            if best
                .as_ref()
                .is_none_or(|b: &KeyEstimate| corr > b.correlation)
            {
                best = Some(KeyEstimate {
                    tonic: tonic_name,
                    mode: mode_name,
                    correlation: corr,
                    chroma_flatness,
                });
            }
        }
    }
    best
}

/// Computes L/R Pearson correlation and Side/Mid energy ratio.
pub fn stereo_metrics(interleaved: &[f64], channels: u16) -> StereoMetrics {
    if channels != 2 || interleaved.len() < 2 {
        return StereoMetrics {
            channels,
            correlation: 1.0,
            side_to_mid_ratio: 0.0,
        };
    }
    let (mut ll, mut rr, mut lr, mut mid_e, mut side_e) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for frame in interleaved.as_chunks::<2>().0 {
        let (l, r) = (frame[0], frame[1]);
        let m = 0.5 * (l + r);
        let s = 0.5 * (l - r);
        ll += l * l;
        rr += r * r;
        lr += l * r;
        mid_e += m * m;
        side_e += s * s;
    }
    let denom = (ll * rr).sqrt();
    let correlation = if denom > 0.0 { lr / denom } else { 1.0 };
    let side_to_mid_ratio = if mid_e > 0.0 { side_e / mid_e } else { 1.0 };
    StereoMetrics {
        channels,
        correlation,
        side_to_mid_ratio,
    }
}

/// Returns `(head_abs, tail_abs, wrap_step_abs)` across channels.
pub fn end_steps(interleaved: &[f64], channels: u16) -> (f64, f64, f64) {
    let ch = usize::from(channels);
    if ch == 0 || interleaved.len() < ch {
        return (0.0, 0.0, 0.0);
    }
    let frames = interleaved.len() / ch;
    let mut head = 0.0_f64;
    let mut tail = 0.0_f64;
    let mut wrap = 0.0_f64;
    for c in 0..ch {
        let first = interleaved[c];
        let last = interleaved[(frames - 1) * ch + c];
        head = head.max(first.abs());
        tail = tail.max(last.abs());
        wrap = wrap.max((first - last).abs());
    }
    (head, tail, wrap)
}

/// Returns `(head_max_step, tail_max_step)` within the first and last `2 ms` window across
/// channels, detecting planted clicks immediately inside zeroed edge samples.
pub fn end_edge_jumps(interleaved: &[f64], channels: u16, rate: u32) -> (f64, f64) {
    let ch = usize::from(channels);
    if ch == 0 || interleaved.len() < ch * 2 {
        return (0.0, 0.0);
    }
    let frames = interleaved.len() / ch;
    let win = (rate as usize / 500).max(2).min(frames / 2); // 2 ms
    let mut head_jump = 0.0_f64;
    let mut tail_jump = 0.0_f64;
    for c in 0..ch {
        for f in 1..win {
            let d = (interleaved[f * ch + c] - interleaved[(f - 1) * ch + c]).abs();
            head_jump = head_jump.max(d);
        }
        for f in (frames - win + 1)..frames {
            let d = (interleaved[f * ch + c] - interleaved[(f - 1) * ch + c]).abs();
            tail_jump = tail_jump.max(d);
        }
    }
    (head_jump, tail_jump)
}

/// Measures the minimum 5 ms RMS across the wrapped loop seam vs the average 5 ms RMS on the
/// tail and head edges, in dB (`<= -12 dB` indicates a seam dropout/hole).
pub fn seam_dip_db(interleaved: &[f64], channels: u16, rate: u32) -> f64 {
    let ch = usize::from(channels);
    let frames = interleaved.len() / ch.max(1);
    let win = (rate as usize / 200).max(1); // 5 ms
    if frames < win * 3 || ch == 0 {
        return 0.0;
    }
    let rms_slice = |start: usize, end: usize| -> f64 {
        let mut sq = 0.0;
        let mut count = 0usize;
        for f in start..end {
            for c in 0..ch {
                let s = interleaved[f * ch + c];
                sq += s * s;
                count += 1;
            }
        }
        (sq / count.max(1) as f64).sqrt()
    };
    let tail_ref = rms_slice(frames - win * 2, frames - win);
    let head_ref = rms_slice(win, win * 2);
    let ref_rms = 0.5 * (tail_ref + head_ref);
    if ref_rms <= 1e-9 {
        return 0.0;
    }
    // Concatenate last `win` frames + first `win` frames and slide a full 5 ms (`win`) RMS window.
    let mut seam_buf = Vec::with_capacity(win * 2 * ch);
    seam_buf.extend_from_slice(&interleaved[(frames - win) * ch..]);
    seam_buf.extend_from_slice(&interleaved[..win * ch]);
    let mut min_rms = f64::MAX;
    for offset in 0..=win {
        let mut sq = 0.0;
        for f in offset..offset + win {
            for c in 0..ch {
                let s = seam_buf[f * ch + c];
                sq += s * s;
            }
        }
        let rms = (sq / (win * ch) as f64).sqrt();
        min_rms = min_rms.min(rms);
    }
    if min_rms <= 1e-12 {
        return -120.0;
    }
    20.0 * log10(min_rms / ref_rms)
}
