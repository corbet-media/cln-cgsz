//! Overview contact sheet of all 15 sound presets, rendered directly by code (zero ffmpeg).

use std::fmt::Write as _;
use std::path::Path;

use cgs::noun::Digest;
use cgs::{Refusal, Result};

use crate::brief::{EffectBrief, SoundPreset};
use crate::facts;
use crate::plot::{self, TakePlot};
use crate::sounds;
use crate::style::ResolvedSoundStyle;

/// Draws take-1 (seed 0, default length) of all 15 presets into `out` (a PNG) without ffmpeg.
/// Returns one summary line per preset: name, duration, and SHA-256 of its WAV bytes.
pub fn draw(out: &Path) -> Result<String> {
    let name = out
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| Refusal::invalid("sheet: --out must name a file"))?;
    let _ = name;
    if let Some(parent) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)
            .map_err(|e| Refusal::unavailable(format!("{}: {e}", parent.display())))?;
    }

    let presets = SoundPreset::presets_map();
    let mut rendered = Vec::with_capacity(SoundPreset::ALL.len());
    let mut list = String::new();
    let rights = serde_json::json!({
        "holder": "Sheet",
        "license": "LicenseRef-Sheet",
        "territories": ["001"],
        "audience": "general"
    });

    for preset in SoundPreset::ALL {
        let mut map = serde_json::Map::new();
        map.insert("title".to_owned(), serde_json::json!(preset.name()));
        map.insert("takes".to_owned(), serde_json::json!(1));
        map.insert("seed".to_owned(), serde_json::json!(0));
        map.insert("rights".to_owned(), rights.clone());
        let eff = EffectBrief::resolve(&map, presets.get(preset.name()))?;
        let mut style = ResolvedSoundStyle::neutral();
        let res = sounds::render_effect(&eff, &mut style, false, None);
        let bytes = facts::encode_pcm24(res.channels, &res.takes[0])?;
        let f64s: Vec<f64> = res.takes[0]
            .iter()
            .map(|&s| f64::from(s) / 8_388_608.0)
            .collect();
        let levels = facts::measure_levels_f64(&f64s, res.channels, crate::synth::RATE);
        let digest = String::from(Digest::of(&bytes));
        let _ = writeln!(list, "{} {} ms {digest}", preset.name(), res.duration_ms);
        rendered.push((preset.name(), res, levels, f64s));
    }

    let plots: Vec<TakePlot<'_>> = rendered
        .iter()
        .map(|(name, res, l, f64s)| TakePlot {
            label: name,
            channels: res.channels,
            samples: &res.takes[0],
            is_loop: false,
            lufs: l.integrated_lufs,
            true_peak_dbtp: l.true_peak_dbtp,
            dc_offset: facts::dc_offset(f64s, res.channels),
            seam_dip_db: None,
        })
        .collect();

    let (png_bytes, _, _) = plot::render_picture(
        "cgsz 15 presets",
        "48 kHz 24-bit mono | waveform + 0..12 kHz spectrogram",
        &plots,
        &[],
    )?;
    std::fs::write(out, &png_bytes)
        .map_err(|e| Refusal::unavailable(format!("{}: {e}", out.display())))?;
    Ok(list)
}
