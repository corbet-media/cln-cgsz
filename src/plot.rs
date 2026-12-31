//! Pure-Rust deterministic waveform + spectrogram PNG renderer (zero ffmpeg, zero external fonts).
//!
//! Produces a crisp visual inspection image for humans, critics, and vision models:
//! - Top telemetry header: title, format, duration, LUFS, true peak, attack/centroid/decay.
//! - Left panel: peak + RMS waveform (L/R split for stereo) with dBFS grid, time ticks, dashed
//!   mark lines, and a zoomed seam inset for loops.
//! - Right panel: 0..12 kHz Hann-windowed STFT spectrogram (Inferno palette, 75 dB dynamic range)
//!   with spectral centroid overlay and mark ticks.

use cgs::noun::{Mark, MarkKind, MarkPosition};
use cgs::{Refusal, Result};
use png::{BitDepth, ColorType, Encoder};

use crate::facts;
use crate::math::{cos_turns, log10};
use crate::synth::RATE;

const IMG_W: u32 = 1280;
const HEADER_H: u32 = 42;
const ROW_H: u32 = 216;
const WAVE_X: u32 = 16;
const WAVE_W: u32 = 580;
const SPEC_X: u32 = 638;
const SPEC_W: u32 = 626;
const PANEL_TOP_OFF: u32 = 24;
const PANEL_H: u32 = 164;

#[derive(Clone, Debug)]
pub struct TakePlot<'a> {
    pub label: &'a str,
    pub channels: u16,
    pub samples: &'a [i32],
    pub is_loop: bool,
    pub lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    pub dc_offset: f64,
    pub seam_dip_db: Option<f64>,
}

/// Renders one or more takes + marks into an RGBA PNG byte buffer.
pub fn render_picture(
    title: &str,
    subtitle: &str,
    takes: &[TakePlot<'_>],
    marks: &[Mark],
) -> Result<(Vec<u8>, u32, u32)> {
    let rows = takes.len().max(1) as u32;
    let height = HEADER_H + rows * ROW_H + 8;
    let mut canvas = Canvas::new(IMG_W, height, [246, 247, 249, 255]);

    // Header banner.
    canvas.fill_rect(0, 0, IMG_W, HEADER_H, [24, 28, 34, 255]);
    canvas.draw_text(16, 8, &ascii_clean(title), 2, [248, 250, 252, 255]);
    canvas.draw_text(16, 26, &ascii_clean(subtitle), 1, [168, 179, 194, 255]);

    for (idx, take) in takes.iter().enumerate() {
        let y0 = HEADER_H + idx as u32 * ROW_H;
        draw_take_row(&mut canvas, y0, take, marks);
    }

    let bytes = canvas.encode_png()?;
    Ok((bytes, IMG_W, height))
}

fn draw_take_row(c: &mut Canvas, y0: u32, take: &TakePlot<'_>, marks: &[Mark]) {
    let ch = usize::from(take.channels.max(1));
    let frames = take.samples.len() / ch;
    let f64_all: Vec<f64> = take
        .samples
        .iter()
        .map(|&s| f64::from(s) / 8_388_608.0)
        .collect();
    let mono = facts::to_mono(&f64_all, take.channels);
    let dur_ms = (frames as u64 * 1000) / u64::from(RATE);
    let (atk_ms, dec_ms) = facts::attack_and_decay_ms(&mono, RATE);
    let centroid = facts::spectral_centroid_hz(&mono, RATE);

    // Row divider & background card.
    c.fill_rect(8, y0 + 4, IMG_W - 16, ROW_H - 8, [255, 255, 255, 255]);
    c.stroke_rect(8, y0 + 4, IMG_W - 16, ROW_H - 8, [216, 222, 230, 255]);

    // Row title + summary numbers.
    let tp_str = take
        .true_peak_dbtp
        .map_or_else(|| "silent".to_owned(), |v| format!("{v:.1} dBTP"));
    let lufs_str = take
        .lufs
        .map_or_else(|| "unproven".to_owned(), |v| format!("{v:.1} LUFS"));
    let seam_str = take
        .seam_dip_db
        .map_or_else(String::new, |d| format!(" | seam {d:.1} dB"));
    let header_line = format!(
        "{} | {} ch | {} ms | {} | {}{}",
        take.label, take.channels, dur_ms, tp_str, lufs_str, seam_str
    );
    let stats_line = format!(
        "atk {atk_ms:.1} ms | cent {centroid:.0} Hz | dec {dec_ms:.0} ms | DC {:.4}",
        take.dc_offset
    );
    c.draw_text(WAVE_X, y0 + 10, &header_line, 1, [24, 28, 34, 255]);
    c.draw_text(SPEC_X, y0 + 10, &stats_line, 1, [55, 65, 81, 255]);

    let py = y0 + PANEL_TOP_OFF;
    draw_waveform_panel(
        c,
        WAVE_X,
        py,
        WAVE_W,
        PANEL_H,
        &f64_all,
        take.channels,
        frames,
        dur_ms,
        take.is_loop,
        marks,
    );
    draw_spectrogram_panel(c, SPEC_X, py, SPEC_W, PANEL_H, &mono, dur_ms, marks);
}

#[allow(clippy::too_many_arguments)]
fn draw_waveform_panel(
    c: &mut Canvas,
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    interleaved: &[f64],
    channels: u16,
    frames: usize,
    dur_ms: u64,
    is_loop: bool,
    marks: &[Mark],
) {
    // Reserve right 110 px for loop seam zoom inset when `is_loop`.
    let main_w = if is_loop { w - 118 } else { w };
    c.fill_rect(x0, y0, main_w, h, [250, 251, 253, 255]);
    c.stroke_rect(x0, y0, main_w, h, [203, 213, 225, 255]);

    let ch = usize::from(channels.max(1));
    let sub_h = h / ch as u32;
    for chan in 0..ch {
        let cy_top = y0 + chan as u32 * sub_h;
        let mid_y = cy_top + sub_h / 2;
        let half = (sub_h as f64 * 0.44).max(4.0);

        // Zero centerline and +/- 6 dBFS reference lines.
        c.hline(x0 + 1, x0 + main_w - 2, mid_y, [215, 220, 228, 255]);
        let y_6_hi = (mid_y as f64 - 0.501 * half).round() as u32;
        let y_6_lo = (mid_y as f64 + 0.501 * half).round() as u32;
        c.hline_dashed(x0 + 1, x0 + main_w - 2, y_6_hi, [232, 236, 242, 255]);
        c.hline_dashed(x0 + 1, x0 + main_w - 2, y_6_lo, [232, 236, 242, 255]);

        if ch == 2 {
            let lbl = if chan == 0 { "L" } else { "R" };
            c.draw_text(x0 + 4, cy_top + 4, lbl, 1, [100, 116, 139, 255]);
            if chan == 1 {
                c.hline(x0 + 1, x0 + main_w - 2, cy_top, [203, 213, 225, 255]);
            }
        }

        if frames == 0 {
            continue;
        }
        for px in 0..main_w.saturating_sub(2) {
            let f_start = (px as usize * frames) / main_w.saturating_sub(2) as usize;
            let f_end = (((px + 1) as usize * frames) / main_w.saturating_sub(2) as usize)
                .max(f_start + 1)
                .min(frames);
            let mut vmin = 1.0_f64;
            let mut vmax = -1.0_f64;
            let mut sq = 0.0_f64;
            for f in f_start..f_end {
                let s = interleaved[f * ch + chan];
                vmin = vmin.min(s);
                vmax = vmax.max(s);
                sq += s * s;
            }
            let rms = (sq / (f_end - f_start) as f64).sqrt();
            let y_top = (mid_y as f64 - vmax.clamp(-1.0, 1.0) * half).round() as u32;
            let y_bot = (mid_y as f64 - vmin.clamp(-1.0, 1.0) * half).round() as u32;
            let y_r_top = (mid_y as f64 - rms.min(1.0) * half).round() as u32;
            let y_r_bot = (mid_y as f64 + rms.min(1.0) * half).round() as u32;
            let x = x0 + 1 + px;
            c.vline(x, y_top.min(y_bot), y_top.max(y_bot), [30, 41, 59, 255]);
            c.vline(x, y_r_top, y_r_bot, [37, 99, 235, 255]);
        }
    }

    // Time ticks below waveform.
    draw_time_axis(c, x0, y0 + h, main_w, dur_ms);
    draw_marks_overlay(c, x0, y0, main_w, h, dur_ms, marks);

    // Loop seam zoom inset: last 15 ms wrapped into first 15 ms.
    if is_loop && frames > 4 {
        let zx = x0 + main_w + 8;
        let zw = w - main_w - 8;
        c.fill_rect(zx, y0, zw, h, [248, 250, 252, 255]);
        c.stroke_rect(zx, y0, zw, h, [148, 163, 184, 255]);
        c.draw_text(zx + 4, y0 + 3, "SEAM +-15ms", 1, [15, 23, 42, 255]);
        let win = ((RATE as usize * 15) / 1000).min(frames / 2).max(2);
        let mid_y = y0 + h / 2;
        let half = (h as f64 * 0.40).max(4.0);
        c.hline(zx + 1, zx + zw - 2, mid_y, [215, 220, 228, 255]);
        let total_pts = win * 2;
        let plot_w = zw.saturating_sub(2).max(1);
        let mut prev_y: Option<u32> = None;
        for px in 0..plot_w {
            let idx = (px as usize * total_pts) / plot_w as usize;
            let frame = if idx < win {
                frames - win + idx
            } else {
                idx - win
            };
            let s = interleaved[frame * ch];
            let py = (mid_y as f64 - s.clamp(-1.0, 1.0) * half).round() as u32;
            let x = zx + 1 + px;
            if let Some(last_y) = prev_y {
                c.vline(x, last_y.min(py), last_y.max(py), [15, 118, 110, 255]);
            }
            prev_y = Some(py);
        }
        let seam_x = zx + zw / 2;
        c.vline_dashed(seam_x, y0 + 12, y0 + h - 2, [217, 119, 6, 255]);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_spectrogram_panel(
    c: &mut Canvas,
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    mono: &[f64],
    dur_ms: u64,
    marks: &[Mark],
) {
    c.fill_rect(x0, y0, w, h, [13, 8, 24, 255]);
    c.stroke_rect(x0, y0, w, h, [100, 116, 139, 255]);

    const NFFT: usize = 1024;
    const TOP_HZ: f64 = 12_000.0;
    let cols = w.saturating_sub(2).max(1) as usize;
    let rows = h.saturating_sub(2).max(1) as usize;
    let bin_hz = f64::from(RATE) / NFFT as f64;
    let hann: Vec<f64> = (0..NFFT)
        .map(|i| 0.5 * (1.0 - cos_turns(i as f64 / NFFT as f64)))
        .collect();

    let mut mag_db = vec![-120.0_f64; cols * rows];
    let mut centroids = vec![0.0_f64; cols];
    let mut peak_db = -120.0_f64;

    if !mono.is_empty() {
        let mut re = vec![0.0; NFFT];
        let mut im = vec![0.0; NFFT];
        for col in 0..cols {
            let center = if cols > 1 {
                (col * mono.len().saturating_sub(1)) / (cols - 1)
            } else {
                0
            };
            let start = center as isize - (NFFT / 2) as isize;
            re.fill(0.0);
            im.fill(0.0);
            for k in 0..NFFT {
                let idx = start + k as isize;
                if idx >= 0 && (idx as usize) < mono.len() {
                    re[k] = mono[idx as usize] * hann[k];
                }
            }
            facts::fft_radix2(&mut re, &mut im);

            let (mut c_num, mut c_den) = (0.0, 0.0);
            for bin in 1..=(NFFT / 2) {
                let hz = bin as f64 * bin_hz;
                if hz <= TOP_HZ {
                    let p = re[bin] * re[bin] + im[bin] * im[bin];
                    c_num += hz * p;
                    c_den += p;
                }
            }
            if c_den > 1e-18 {
                centroids[col] = c_num / c_den;
            }

            for row in 0..rows {
                let frac_y = 1.0 - (row as f64 + 0.5) / rows as f64;
                let hz = frac_y * TOP_HZ;
                let bin_f = hz / bin_hz;
                let b0 = (bin_f.floor() as usize).min(NFFT / 2);
                let b1 = (b0 + 1).min(NFFT / 2);
                let t = bin_f - b0 as f64;
                let m0 = (re[b0] * re[b0] + im[b0] * im[b0]).sqrt();
                let m1 = (re[b1] * re[b1] + im[b1] * im[b1]).sqrt();
                let mag = m0 * (1.0 - t) + m1 * t;
                let db = if mag > 1e-9 {
                    20.0 * log10(mag)
                } else {
                    -120.0
                };
                peak_db = peak_db.max(db);
                mag_db[col * rows + row] = db;
            }
        }
    }

    let floor_db = (peak_db - 75.0).max(-110.0);
    let span = (peak_db - floor_db).max(1.0);
    for col in 0..cols {
        for row in 0..rows {
            let db = mag_db[col * rows + row];
            let norm = ((db - floor_db) / span).clamp(0.0, 1.0);
            c.set_px(
                x0 + 1 + col as u32,
                y0 + 1 + row as u32,
                inferno_color(norm),
            );
        }
        // Spectral centroid overlay dot (cyan).
        let chz = centroids[col];
        if chz > 0.0 && chz <= TOP_HZ {
            let cy = y0 + 1 + ((1.0 - chz / TOP_HZ) * (rows - 1) as f64).round() as u32;
            c.set_px(x0 + 1 + col as u32, cy, [56, 189, 248, 255]);
        }
    }

    // Frequency ticks along left edge of spectrogram.
    for (khz, lbl) in [(2, "2k"), (4, "4k"), (6, "6k"), (8, "8k"), (10, "10k")] {
        let fy = y0
            + 1
            + ((1.0 - (f64::from(khz) * 1000.0) / TOP_HZ) * (rows - 1) as f64).round() as u32;
        c.hline_dashed(x0 + 1, x0 + w - 2, fy, [255, 255, 255, 45]);
        c.draw_text(x0 + 4, fy.saturating_sub(4), lbl, 1, [226, 232, 240, 255]);
    }
    draw_time_axis(c, x0, y0 + h, w, dur_ms);
    draw_marks_overlay(c, x0, y0, w, h, dur_ms, marks);
}

fn draw_time_axis(c: &mut Canvas, x0: u32, y_bottom: u32, w: u32, dur_ms: u64) {
    let steps = 4u32;
    for s in 0..=steps {
        let x = x0 + (s * (w - 1)) / steps;
        c.vline(x, y_bottom, y_bottom + 3, [100, 116, 139, 255]);
        let ms = (u64::from(s) * dur_ms) / u64::from(steps);
        let txt = format!("{ms}ms");
        let tx = if s == steps {
            x.saturating_sub(txt.len() as u32 * 6)
        } else if s == 0 {
            x
        } else {
            x.saturating_sub((txt.len() as u32 * 6) / 2)
        };
        c.draw_text(tx, y_bottom + 5, &txt, 1, [71, 85, 105, 255]);
    }
}

fn draw_marks_overlay(
    c: &mut Canvas,
    x0: u32,
    y0: u32,
    w: u32,
    h: u32,
    dur_ms: u64,
    marks: &[Mark],
) {
    if dur_ms == 0 {
        return;
    }
    let time_marks: Vec<(u64, &str)> = marks
        .iter()
        .filter(|m| m.kind == MarkKind::Time)
        .filter_map(|m| match m.position {
            MarkPosition::Number(pos_ms) => Some((pos_ms.max(0) as u64, m.id.as_str())),
            _ => None,
        })
        .collect();
    let mut row_ends = [0u32; 3];
    for &(pos_ms, id) in &time_marks {
        let frac = (pos_ms as f64 / dur_ms as f64).clamp(0.0, 1.0);
        let x = x0 + 1 + (frac * (w.saturating_sub(3)) as f64).round() as u32;
        c.vline_dashed(x, y0 + 1, y0 + h - 2, [234, 88, 12, 255]);
        // Keep boundary dashed lines visible, but let specific event/seam labels take priority over generic start/end.
        let shadowed = (id == "start" || id == "end")
            && time_marks
                .iter()
                .any(|&(other_ms, other_id)| other_id != id && other_ms.abs_diff(pos_ms) <= 15);
        if shadowed {
            continue;
        }
        let tag = if id.len() > 8 { &id[..8] } else { id };
        let tag_w = tag.len() as u32 * 6 + 6;
        let lbl_x = x.min(x0 + w.saturating_sub(tag_w));
        let row = (0..3)
            .find(|&r| lbl_x >= row_ends[r])
            .unwrap_or_else(|| (0..3).min_by_key(|&r| row_ends[r]).unwrap_or(0));
        row_ends[row] = lbl_x + tag_w;
        let lbl_y = y0 + 3 + (row as u32) * 10;
        c.draw_text(lbl_x + 2, lbl_y, tag, 1, [234, 88, 12, 255]);
    }
}

fn inferno_color(t: f64) -> [u8; 4] {
    const STOPS: [(f64, [f64; 3]); 5] = [
        (0.00, [13.0, 8.0, 24.0]),
        (0.25, [87.0, 16.0, 110.0]),
        (0.50, [188.0, 55.0, 84.0]),
        (0.75, [249.0, 142.0, 9.0]),
        (1.00, [252.0, 255.0, 164.0]),
    ];
    let t = t.clamp(0.0, 1.0);
    for w in STOPS.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t <= t1 {
            let f = (t - t0) / (t1 - t0);
            return [
                (c0[0] + (c1[0] - c0[0]) * f).round() as u8,
                (c0[1] + (c1[1] - c0[1]) * f).round() as u8,
                (c0[2] + (c1[2] - c0[2]) * f).round() as u8,
                255,
            ];
        }
    }
    [252, 255, 164, 255]
}

fn ascii_clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect()
}

struct Canvas {
    w: u32,
    h: u32,
    buf: Vec<u8>,
}

impl Canvas {
    fn new(w: u32, h: u32, bg: [u8; 4]) -> Self {
        let mut buf = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            buf.extend_from_slice(&bg);
        }
        Self { w, h, buf }
    }

    fn set_px(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        if x >= self.w || y >= self.h {
            return;
        }
        let idx = ((y * self.w + x) * 4) as usize;
        if rgba[3] == 255 {
            self.buf[idx..idx + 4].copy_from_slice(&rgba);
        } else {
            let a = f64::from(rgba[3]) / 255.0;
            for c in 0..3 {
                let bg = f64::from(self.buf[idx + c]);
                let fg = f64::from(rgba[c]);
                self.buf[idx + c] = (bg * (1.0 - a) + fg * a).round() as u8;
            }
            self.buf[idx + 3] = 255;
        }
    }

    fn fill_rect(&mut self, x0: u32, y0: u32, w: u32, h: u32, rgba: [u8; 4]) {
        for y in y0..y0.saturating_add(h).min(self.h) {
            for x in x0..x0.saturating_add(w).min(self.w) {
                self.set_px(x, y, rgba);
            }
        }
    }

    fn stroke_rect(&mut self, x0: u32, y0: u32, w: u32, h: u32, rgba: [u8; 4]) {
        if w == 0 || h == 0 {
            return;
        }
        self.hline(x0, x0 + w - 1, y0, rgba);
        self.hline(x0, x0 + w - 1, y0 + h - 1, rgba);
        self.vline(x0, y0, y0 + h - 1, rgba);
        self.vline(x0 + w - 1, y0, y0 + h - 1, rgba);
    }

    fn hline(&mut self, x0: u32, x1: u32, y: u32, rgba: [u8; 4]) {
        for x in x0.min(x1)..=x0.max(x1) {
            self.set_px(x, y, rgba);
        }
    }

    fn hline_dashed(&mut self, x0: u32, x1: u32, y: u32, rgba: [u8; 4]) {
        for x in x0.min(x1)..=x0.max(x1) {
            if (x - x0.min(x1)) % 6 < 3 {
                self.set_px(x, y, rgba);
            }
        }
    }

    fn vline(&mut self, x: u32, y0: u32, y1: u32, rgba: [u8; 4]) {
        for y in y0.min(y1)..=y0.max(y1) {
            self.set_px(x, y, rgba);
        }
    }

    fn vline_dashed(&mut self, x: u32, y0: u32, y1: u32, rgba: [u8; 4]) {
        for y in y0.min(y1)..=y0.max(y1) {
            if (y - y0.min(y1)) % 6 < 3 {
                self.set_px(x, y, rgba);
            }
        }
    }

    fn draw_text(&mut self, x0: u32, y0: u32, text: &str, scale: u32, rgba: [u8; 4]) {
        let mut cx = x0;
        for ch in text.bytes() {
            let glyph = glyph_5x7(ch);
            for (row, &bits) in glyph.iter().enumerate() {
                for col in 0..5u32 {
                    if (bits >> (4 - col)) & 1 == 1 {
                        self.fill_rect(
                            cx + col * scale,
                            y0 + row as u32 * scale,
                            scale,
                            scale,
                            rgba,
                        );
                    }
                }
            }
            cx += 6 * scale;
        }
    }

    fn encode_png(&self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut enc = Encoder::new(&mut out, self.w, self.h);
        enc.set_color(ColorType::Rgba);
        enc.set_depth(BitDepth::Eight);
        let mut writer = enc
            .write_header()
            .map_err(|e| Refusal::unavailable(format!("png header: {e}")))?;
        writer
            .write_image_data(&self.buf)
            .map_err(|e| Refusal::unavailable(format!("png encode: {e}")))?;
        drop(writer);
        Ok(out)
    }
}

/// Compact deterministic 5x7 ASCII bitmap font for axis labels and telemetry.
fn glyph_5x7(ch: u8) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        b'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        b'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        b'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
        b'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        b'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        b'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
        b'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        b'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        b'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        b'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        b'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        b'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        b'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        b'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        b'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        b'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        b'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        b'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        b'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x1B, 0x11],
        b'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        b'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        b'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        b'0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        b'1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        b'2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        b'3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        b'4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        b'5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        b'6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        b'7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        b'8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        b'9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        b'-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        b'+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
        b'.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
        b',' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x08],
        b':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        b'/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        b'|' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        b'(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        b')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        b'[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        b']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        b'#' => [0x0A, 0x1F, 0x0A, 0x0A, 0x1F, 0x0A, 0x00],
        b'_' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1F],
        b' ' => [0x00; 7],
        _ => [0x00, 0x00, 0x0E, 0x0A, 0x0E, 0x00, 0x00],
    }
}
