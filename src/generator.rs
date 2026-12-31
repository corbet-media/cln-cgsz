//! The `cgsz` implementation of `cgs::kit::Generator`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use cgs::descriptions::Uses;
use cgs::kit::{Check, Generator, Made, MadeOutput, Make};
use cgs::noun::{
    By, CheckDecl, Declaration, Determinism, KindDecl, MarkDecl, MarkKind, Pixels, Rights, Styles,
};
use cgs::tools::ToolCatalog;
use cgs::{CONTRACT, Refusal, Result};

use crate::brief::{
    self, EffectBrief, JingleBrief, KIND_EFFECT, KIND_JINGLE, Rights as BriefRights, SoundPreset,
};
use crate::checks;
use crate::plan::{PlanResult, ZoundsPlan};
use crate::style::ResolvedSoundStyle;

pub const USES_TOML: &str = include_str!("../uses.toml");
pub const MISTAKES_MD: &str = include_str!("../skill/mistakes.md");
pub const TOOLS_DEFAULT_TOML: &str = include_str!("../tools/default.toml");
pub const TOOL_OWN_TOML: &str = include_str!("../tools/own/tool.toml");

struct TempWorkDir(PathBuf);

impl TempWorkDir {
    fn new(label: &str) -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt as _;

        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::temp_dir();
        loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = base.join(format!("cgsz-{label}-{}-{id}", std::process::id()));
            let mut builder = std::fs::DirBuilder::new();
            builder.mode(0o700);
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => {
                    return Err(Refusal::unavailable(format!("{}: {e}", path.display())));
                }
            }
        }
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempWorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Code-made deterministic zounds generator (`sound.effect` and `sound.jingle`).
pub struct Zounds;

impl Generator for Zounds {
    fn declaration(&self) -> Declaration {
        Declaration {
            contract: CONTRACT,
            letter: "z".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            kinds: vec![
                KindDecl {
                    kind: KIND_EFFECT.to_owned(),
                    brief: brief::schema_for(KIND_EFFECT).expect("valid effect schema"),
                    styles: Styles::none(),
                    presets: SoundPreset::presets_map(),
                    determinism: Determinism::Repeatable,
                    needs: Vec::new(),
                    marks: vec![
                        MarkDecl::new("start", MarkKind::Time),
                        MarkDecl::new("end", MarkKind::Time),
                    ],
                    rough: true,
                },
                KindDecl {
                    kind: KIND_JINGLE.to_owned(),
                    brief: brief::schema_for(KIND_JINGLE).expect("valid jingle schema"),
                    styles: Styles::none(),
                    presets: BTreeMap::new(),
                    determinism: Determinism::Repeatable,
                    needs: Vec::new(),
                    marks: vec![
                        MarkDecl::new("start", MarkKind::Time),
                        MarkDecl::new("note", MarkKind::Time).with_sometimes(),
                        MarkDecl::new("end", MarkKind::Time),
                    ],
                    rough: true,
                },
            ],
            checks: checks::CHECKS
                .iter()
                .map(|&(id, code)| CheckDecl {
                    id: id.to_owned(),
                    code,
                    answers: checks::cdsq_answers(id),
                })
                .collect(),
        }
    }

    fn corrects_itself(&self) -> bool {
        false
    }

    fn uses(&self) -> Result<Option<Uses>> {
        Uses::from_toml(USES_TOML).map(Some)
    }

    fn tools(&self) -> Result<Option<ToolCatalog>> {
        ToolCatalog::from_texts(TOOLS_DEFAULT_TOML, &[("own", TOOL_OWN_TOML)]).map(Some)
    }

    fn mistakes(&self) -> Result<Option<String>> {
        Ok(Some(MISTAKES_MD.to_owned()))
    }

    fn build_commit(&self) -> Option<&'static str> {
        option_env!("CGS_BUILD_COMMIT")
    }

    fn checks(&self) -> Vec<Box<dyn Check>> {
        checks::all()
    }

    fn assemble(&self, make: &Make<'_>) -> Result<Made> {
        let lang = make.order.language.as_deref().unwrap_or("en");
        match make.order.kind.as_str() {
            KIND_EFFECT => assemble_effect(make, lang),
            KIND_JINGLE => assemble_jingle(make, lang),
            other => Err(Refusal::invalid(format!("cgsz makes no kind {other:?}"))),
        }
    }
}

/// A sound sits where its event, its material or its notes put it. A register it does not have
/// cannot be filtered into it without making another sound of it, so the wish gives way and is told.
fn settle_register(style: &mut ResolvedSoundStyle, outputs: &[MadeOutput], rough: bool) {
    if rough || style.register.is_empty() {
        return;
    }
    let Ok(faults) = checks::register_faults(outputs, &style.register) else {
        return; // `z.format` says what is wrong with a take that cannot be read.
    };
    if let Some(fault) = faults.first() {
        style.mark_not_followed(
            "register",
            serde_json::Value::Null,
            format!("this sound sits elsewhere: {}", fault.note),
        );
    }
}

fn assemble_effect(make: &Make<'_>, lang: &str) -> Result<Made> {
    let resolved = EffectBrief::resolve(&make.order.brief, make.preset)?;
    let style = ResolvedSoundStyle::from_make(
        make.entries,
        make.tool,
        false,
        resolved.event.is_continuous(),
        make.design.usual(),
    )?;
    let tc = make
        .tool
        .ok_or_else(|| Refusal::unavailable("no tool selected for sound.effect assembly"))?;
    let plan = ZoundsPlan {
        contract: CONTRACT,
        kind: KIND_EFFECT.to_owned(),
        rough: make.order.rough,
        candidate: make.candidate,
        preset: resolved.preset,
        brief: make.order.brief.clone(),
        style,
    };
    let work_dir = TempWorkDir::new("effect")?;
    let built = tc.build(&plan, work_dir.path())?;
    let res: PlanResult = built.parse_result()?;

    let mut outputs = Vec::with_capacity(res.wav_paths.len() + 1);
    for rel in &res.wav_paths {
        let bytes = built.read_file(rel)?;
        outputs.push(MadeOutput {
            role: "wav".to_owned(),
            bytes,
            media_type: "audio/wav".to_owned(),
            pixels: None,
            duration_ms: Some(res.duration_ms),
        });
    }
    let sheet_bytes = built.read_file(&res.sheet_path)?;
    outputs.push(MadeOutput {
        role: "sheet".to_owned(),
        bytes: sheet_bytes,
        media_type: "image/png".to_owned(),
        pixels: Some(Pixels {
            width: res.sheet_width,
            height: res.sheet_height,
        }),
        duration_ms: None,
    });

    let alt_text = resolved.alt.unwrap_or_else(|| {
        let what = resolved.preset.map_or_else(
            || format!("{} ({})", resolved.event.name(), resolved.material.name()),
            |p| p.heard().to_owned(),
        );
        format!(
            "{}: {}, {} ms, {} takes, plus waveform and spectrogram plot",
            resolved.title,
            what,
            res.duration_ms,
            res.wav_paths.len()
        )
    });

    let mut style_for_checks = plan.style;
    style_for_checks.used_fields = res.used_fields;
    style_for_checks.not_followed = res.not_followed;
    settle_register(&mut style_for_checks, &outputs, make.order.rough);
    let check_results = checks::evaluate_offered_entry_checks(
        make.entry_checks,
        &outputs,
        &style_for_checks,
        make.order.rough,
    );

    Ok(Made {
        outputs,
        alt: BTreeMap::from([(lang.to_owned(), alt_text)]),
        captions: Vec::new(),
        language: make.order.language.clone(),
        rights: to_cgs_rights(resolved.rights),
        people: Vec::new(),
        settings: res.settings,
        prompt: None,
        seed: Some(resolved.seed),
        by: By::CODE,
        used_fields: style_for_checks.used_fields,
        not_followed: style_for_checks.not_followed,
        adjustments: Vec::new(),
        check_results,
        marks: res.marks,
    })
}

fn assemble_jingle(make: &Make<'_>, lang: &str) -> Result<Made> {
    let brief = JingleBrief::from_map(&make.order.brief)?;
    let style =
        ResolvedSoundStyle::from_make(make.entries, make.tool, true, false, make.design.usual())?;
    if brief.notes.is_none() {
        let mut missing = Vec::new();
        if brief.tempo.is_none() && style.tempo_bpm.is_none() {
            missing.push(
                "brief.tempo: required when brief.notes and cdsz tempo are omitted (40..=220 BPM)",
            );
        }
        if brief.seconds.is_none() && style.duration_range.is_none() {
            missing.push(
                "brief.seconds: required when brief.notes and cdsz duration are omitted (1.0..=10.0 seconds)",
            );
        }
        if !missing.is_empty() {
            return Err(Refusal::invalid(missing.join("; ")));
        }
    }
    let tc = make
        .tool
        .ok_or_else(|| Refusal::unavailable("no tool selected for sound.jingle assembly"))?;
    let plan = ZoundsPlan {
        contract: CONTRACT,
        kind: KIND_JINGLE.to_owned(),
        rough: make.order.rough,
        candidate: make.candidate,
        preset: None,
        brief: make.order.brief.clone(),
        style,
    };
    let work_dir = TempWorkDir::new("jingle")?;
    let built = tc.build(&plan, work_dir.path())?;
    let res: PlanResult = built.parse_result()?;

    let mut outputs = Vec::with_capacity(res.wav_paths.len() + 1);
    for rel in &res.wav_paths {
        let bytes = built.read_file(rel)?;
        outputs.push(MadeOutput {
            role: "wav".to_owned(),
            bytes,
            media_type: "audio/wav".to_owned(),
            pixels: None,
            duration_ms: Some(res.duration_ms),
        });
    }
    let sheet_bytes = built.read_file(&res.sheet_path)?;
    outputs.push(MadeOutput {
        role: "sheet".to_owned(),
        bytes: sheet_bytes,
        media_type: "image/png".to_owned(),
        pixels: Some(Pixels {
            width: res.sheet_width,
            height: res.sheet_height,
        }),
        duration_ms: None,
    });

    let key_str = res
        .settings
        .get("key")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");
    let tempo_bpm = res
        .settings
        .get("tempo")
        .and_then(|v| v.as_f64())
        .unwrap_or(120.0);
    let alt_text = brief.alt.unwrap_or_else(|| {
        format!(
            "{}: {} jingle at {:.0} BPM, {} ms, plus waveform and spectrogram plot",
            brief.title, key_str, tempo_bpm, res.duration_ms
        )
    });

    let mut style_for_checks = plan.style;
    style_for_checks.used_fields = res.used_fields;
    style_for_checks.not_followed = res.not_followed;
    settle_register(&mut style_for_checks, &outputs, make.order.rough);
    let check_results = checks::evaluate_offered_entry_checks(
        make.entry_checks,
        &outputs,
        &style_for_checks,
        make.order.rough,
    );

    Ok(Made {
        outputs,
        alt: BTreeMap::from([(lang.to_owned(), alt_text)]),
        captions: Vec::new(),
        language: make.order.language.clone(),
        rights: to_cgs_rights(brief.rights),
        people: Vec::new(),
        settings: res.settings,
        prompt: None,
        seed: brief.seed,
        by: By::CODE,
        used_fields: style_for_checks.used_fields,
        not_followed: style_for_checks.not_followed,
        adjustments: Vec::new(),
        check_results,
        marks: res.marks,
    })
}

fn to_cgs_rights(rights: BriefRights) -> Rights {
    Rights {
        holder: rights.holder,
        license: rights.license,
        territories: rights.territories,
        audience: rights.audience,
        third_party: Vec::new(),
    }
}
