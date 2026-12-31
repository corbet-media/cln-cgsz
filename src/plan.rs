//! Tool-agnostic plan and result schema shared between `cgsz` and external `cgsz-*` tools.

use std::collections::BTreeMap;

use cgs::descriptions::MadeNotFollowed;
use cgs::noun::Mark;
use cgs::{CONTRACT, Refusal, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::brief::{EffectBrief, JingleBrief, KIND_EFFECT, KIND_JINGLE, SoundPreset};
use crate::facts;
use crate::jingle;
use crate::plot::{self, TakePlot};
use crate::sounds;
use crate::style::ResolvedSoundStyle;
use crate::synth::RATE;

/// Serializable synthesis plan written by `cgsz` and read by any `sound.*` tool (`cgsz-*`).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ZoundsPlan {
    pub contract: u16,
    pub kind: String,
    pub rough: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<SoundPreset>,
    pub brief: Map<String, Value>,
    pub style: ResolvedSoundStyle,
}

/// Output manifest written by any `sound.*` tool to `result.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PlanResult {
    pub wav_paths: Vec<String>,
    pub sheet_path: String,
    pub channels: u16,
    pub duration_ms: u64,
    pub sheet_width: u32,
    pub sheet_height: u32,
    pub marks: Vec<Mark>,
    pub settings: Map<String, Value>,
    pub used_fields: BTreeMap<String, Vec<String>>,
    #[serde(with = "crate::style::serde_nf")]
    pub not_followed: Vec<MadeNotFollowed>,
}

/// In-memory rendered result produced before writing WAV and sheet files.
pub struct RenderedPlan {
    pub wavs: Vec<(String, Vec<u8>)>,
    pub sheet_png: Vec<u8>,
    pub result: PlanResult,
}

/// Executes a [`ZoundsPlan`] deterministically using the built-in Rust synthesizer.
pub fn render_plan(plan: &ZoundsPlan) -> Result<RenderedPlan> {
    if plan.contract != CONTRACT {
        return Err(Refusal::invalid(format!(
            "unsupported zounds plan contract {}",
            plan.contract
        )));
    }
    match plan.kind.as_str() {
        KIND_EFFECT => render_effect_plan(plan),
        KIND_JINGLE => render_jingle_plan(plan),
        other => Err(Refusal::invalid(format!("cgsz makes no kind {other:?}"))),
    }
}

fn render_effect_plan(plan: &ZoundsPlan) -> Result<RenderedPlan> {
    let preset_map = SoundPreset::presets_map();
    let preset_meta = plan.preset.and_then(|p| preset_map.get(p.name()));
    let resolved = EffectBrief::resolve(&plan.brief, preset_meta)?;
    let mut style = plan.style.clone();
    let rendered = sounds::render_effect(&resolved, &mut style, plan.rough, plan.candidate);

    let mut wavs = Vec::with_capacity(rendered.takes.len());
    let mut wav_paths = Vec::with_capacity(rendered.takes.len());
    let mut wav_levels = Vec::with_capacity(rendered.takes.len());
    let mut wav_f64 = Vec::with_capacity(rendered.takes.len());

    for (i, samples) in rendered.takes.iter().enumerate() {
        let f64s: Vec<f64> = samples
            .iter()
            .map(|&s| f64::from(s) / 8_388_608.0)
            .collect();
        let levels = facts::measure_levels_f64(&f64s, rendered.channels, RATE);
        let bytes = facts::encode_pcm24_f64(rendered.channels, &f64s)?;
        let rel = format!("wav-{}.wav", i + 1);
        wav_levels.push(levels);
        wav_f64.push(f64s);
        wav_paths.push(rel.clone());
        wavs.push((rel, bytes));
    }

    let plots: Vec<TakePlot<'_>> = rendered
        .takes
        .iter()
        .enumerate()
        .map(|(i, s)| TakePlot {
            label: match i {
                0 => "take-1",
                1 => "take-2",
                2 => "take-3",
                3 => "take-4",
                4 => "take-5",
                _ => "take-6",
            },
            channels: rendered.channels,
            samples: s,
            is_loop: rendered.is_loop,
            lufs: wav_levels[i].integrated_lufs,
            true_peak_dbtp: wav_levels[i].true_peak_dbtp,
            dc_offset: facts::dc_offset(&wav_f64[i], rendered.channels),
            seam_dip_db: rendered
                .is_loop
                .then(|| facts::seam_dip_db(&wav_f64[i], rendered.channels, RATE)),
        })
        .collect();

    let mode_lbl = if plan.rough { "rough" } else { "finished" };
    let subtitle = format!(
        "sound.effect | {} | {} | {} | {} | 48kHz 24b {}ch",
        resolved.event.name(),
        resolved.material.name(),
        mode_lbl,
        style.description_name,
        rendered.channels
    );
    let (sheet_png, sheet_width, sheet_height) =
        plot::render_picture(&resolved.title, &subtitle, &plots, &rendered.marks)?;

    let mut settings = Map::new();
    settings.insert("event".to_owned(), json!(resolved.event));
    settings.insert("material".to_owned(), json!(resolved.material));
    settings.insert("size".to_owned(), json!(resolved.size));
    settings.insert("force".to_owned(), json!(resolved.force));
    settings.insert("preset".to_owned(), json!(resolved.preset));
    settings.insert("takes".to_owned(), json!(rendered.takes.len()));
    settings.insert("loop".to_owned(), json!(rendered.is_loop));
    settings.insert("channels".to_owned(), json!(rendered.channels));
    settings.insert("durationMs".to_owned(), json!(rendered.duration_ms));
    settings.insert("description".to_owned(), json!(style.description_name));
    settings.insert("rough".to_owned(), json!(plan.rough));

    Ok(RenderedPlan {
        wavs,
        sheet_png,
        result: PlanResult {
            wav_paths,
            sheet_path: "sheet.png".to_owned(),
            channels: rendered.channels,
            duration_ms: rendered.duration_ms,
            sheet_width,
            sheet_height,
            marks: rendered.marks,
            settings,
            used_fields: style.used_fields,
            not_followed: style.not_followed,
        },
    })
}

fn render_jingle_plan(plan: &ZoundsPlan) -> Result<RenderedPlan> {
    let brief = JingleBrief::from_map(&plan.brief)?;
    let mut style = plan.style.clone();
    let rendered = jingle::render_jingle(&brief, &mut style, plan.rough, plan.candidate)?;

    let f64s: Vec<f64> = rendered
        .master
        .iter()
        .map(|&s| f64::from(s) / 8_388_608.0)
        .collect();
    let levels = facts::measure_levels_f64(&f64s, rendered.channels, RATE);
    let bytes = facts::encode_pcm24_f64(rendered.channels, &f64s)?;

    let plots = [TakePlot {
        label: "master",
        channels: rendered.channels,
        samples: &rendered.master,
        is_loop: false,
        lufs: levels.integrated_lufs,
        true_peak_dbtp: levels.true_peak_dbtp,
        dc_offset: facts::dc_offset(&f64s, rendered.channels),
        seam_dip_db: None,
    }];
    let key_str = crate::checks::jingle_key_name(&rendered.resolved_key);
    let mode_lbl = if plan.rough { "rough" } else { "finished" };
    let subtitle = format!(
        "sound.jingle | {} | {:.0} BPM | {} | {} | 48kHz 24b {}ch",
        key_str, rendered.resolved_tempo_bpm, mode_lbl, style.description_name, rendered.channels
    );
    let (sheet_png, sheet_width, sheet_height) =
        plot::render_picture(&brief.title, &subtitle, &plots, &rendered.marks)?;

    let mut settings = Map::new();
    settings.insert("key".to_owned(), json!(key_str));
    settings.insert("tempo".to_owned(), json!(rendered.resolved_tempo_bpm));
    settings.insert("channels".to_owned(), json!(rendered.channels));
    settings.insert("durationMs".to_owned(), json!(rendered.duration_ms));
    settings.insert("description".to_owned(), json!(style.description_name));
    settings.insert("rough".to_owned(), json!(plan.rough));

    Ok(RenderedPlan {
        wavs: vec![("wav-1.wav".to_owned(), bytes)],
        sheet_png,
        result: PlanResult {
            wav_paths: vec!["wav-1.wav".to_owned()],
            sheet_path: "sheet.png".to_owned(),
            channels: rendered.channels,
            duration_ms: rendered.duration_ms,
            sheet_width,
            sheet_height,
            marks: rendered.marks,
            settings,
            used_fields: style.used_fields,
            not_followed: style.not_followed,
        },
    })
}
