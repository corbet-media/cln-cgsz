//! Pairwise covering matrix over briefs, presets, durations, force, loops, and descriptions,
//! plus invalid-brief refusal checks and "no useless round" verification.

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cgs::door::{Bundle, Door, Query};
use cgs::kit::{self, Check, Fault, Finding, Generator, Made, Make};
use cgs::noun::{Declaration, Order, OrderId};
use cgs::reason::ReasonCode;
use cgs::store::OrderState;
use cgs::tools::{LocalTools, ToolBuilt, ToolCatalog, ToolFacts};
use cgsz::brief::{
    EffectEvent, Force, JingleMood, KIND_EFFECT, KIND_JINGLE, Material, Size, SoundPreset, Voice,
};
use cgsz::generator::Zounds;
use cgsz::plan::{ZoundsPlan, render_plan};
use serde_json::{Map, Value, json};

use crate::common::{World, bundle_with_entries, entry_from_toml, make_order};

fn rights() -> Value {
    json!({
        "holder": "House",
        "license": "CC-BY-4.0",
        "territories": ["001"],
        "audience": "general"
    })
}

#[derive(Clone, Copy)]
enum EffectTarget {
    Event(EffectEvent),
    Preset(SoundPreset),
}

impl EffectTarget {
    fn label(self) -> &'static str {
        match self {
            EffectTarget::Event(e) => e.name(),
            EffectTarget::Preset(p) => p.name(),
        }
    }

    fn is_stretched_or_continuous(self) -> bool {
        match self {
            EffectTarget::Event(e) => e.accepts_seconds(),
            EffectTarget::Preset(p) => p.stretched(),
        }
    }

    fn is_continuous(self) -> bool {
        match self {
            EffectTarget::Event(e) => e.is_continuous(),
            EffectTarget::Preset(p) => p.event().is_continuous(),
        }
    }
}

#[derive(Clone, Copy)]
enum DescKind {
    None,
    Dark,
    Bright,
    Dry,
    WideRoom,
}

impl DescKind {
    const ALL: [DescKind; 5] = [
        DescKind::None,
        DescKind::Dark,
        DescKind::Bright,
        DescKind::Dry,
        DescKind::WideRoom,
    ];

    fn name(self) -> &'static str {
        match self {
            DescKind::None => "none",
            DescKind::Dark => "dark",
            DescKind::Bright => "bright",
            DescKind::Dry => "dry",
            DescKind::WideRoom => "wide_room",
        }
    }

    fn entry_key(self) -> Option<&'static str> {
        match self {
            DescKind::None => None,
            DescKind::Dark => Some("matrix-dark"),
            DescKind::Bright => Some("matrix-bright"),
            DescKind::Dry => Some("matrix-dry"),
            DescKind::WideRoom => Some("matrix-wide-room"),
        }
    }
}

/// Deterministic greedy 2-way (all-pairs) covering array over `domains.len()` factors.
fn all_pairs(domains: &[usize]) -> Vec<Vec<usize>> {
    let k = domains.len();
    let mut uncovered: BTreeSet<(usize, usize, usize, usize)> = BTreeSet::new();
    for i in 0..k {
        for j in (i + 1)..k {
            for vi in 0..domains[i] {
                for vj in 0..domains[j] {
                    uncovered.insert((i, vi, j, vj));
                }
            }
        }
    }
    let mut rows: Vec<Vec<usize>> = Vec::new();
    while !uncovered.is_empty() {
        // Pick the tuple covering the most remaining uncovered pairs, breaking ties toward index 0
        // (unsaid duration / default) so redundant 30 s renders do not inflate matrix runtime.
        let &(fi, fvi, fj, fvj) = uncovered.iter().next().unwrap();
        let mut cand = Vec::with_capacity(k);
        for (d_idx, &dom) in domains.iter().enumerate() {
            let v = if d_idx == fi {
                fvi
            } else if d_idx == fj {
                fvj
            } else {
                (0..dom)
                    .max_by_key(|&x| {
                        let pair_uncovered = |a: usize, va: usize, b: usize, vb: usize| {
                            if a < b {
                                uncovered.contains(&(a, va, b, vb))
                            } else {
                                uncovered.contains(&(b, vb, a, va))
                            }
                        };
                        let mut hits = 0usize;
                        for (p_idx, &pv) in cand.iter().enumerate() {
                            if uncovered.contains(&(p_idx, pv, d_idx, x)) {
                                hits += 1;
                            }
                        }
                        if pair_uncovered(d_idx, x, fi, fvi) {
                            hits += 1;
                        }
                        if pair_uncovered(d_idx, x, fj, fvj) {
                            hits += 1;
                        }
                        (hits, std::cmp::Reverse(x))
                    })
                    .unwrap_or(0)
            };
            cand.push(v);
        }
        for i in 0..k {
            for j in (i + 1)..k {
                uncovered.remove(&(i, cand[i], j, cand[j]));
            }
        }
        rows.push(cand);
    }
    rows
}

const ALL_EVENTS: [EffectEvent; 20] = [
    EffectEvent::Hit,
    EffectEvent::Press,
    EffectEvent::Slide,
    EffectEvent::Tear,
    EffectEvent::Whoosh,
    EffectEvent::Pop,
    EffectEvent::Tick,
    EffectEvent::Rise,
    EffectEvent::Fall,
    EffectEvent::Success,
    EffectEvent::Error,
    EffectEvent::Notice,
    EffectEvent::Write,
    EffectEvent::Cut,
    EffectEvent::Knock,
    EffectEvent::Drop,
    EffectEvent::Hum,
    EffectEvent::Rain,
    EffectEvent::Wind,
    EffectEvent::Room,
];

const ALL_MATERIALS: [Material; 10] = [
    Material::Paper,
    Material::Card,
    Material::Wood,
    Material::Metal,
    Material::Glass,
    Material::Stone,
    Material::Plastic,
    Material::Soft,
    Material::Water,
    Material::Air,
];

const ALL_SIZES: [Size; 5] = [
    Size::Tiny,
    Size::Small,
    Size::Medium,
    Size::Large,
    Size::Huge,
];

const ALL_FORCES: [Force; 3] = [Force::Light, Force::Medium, Force::Hard];

const ALL_MOODS: [JingleMood; 8] = [
    JingleMood::Bright,
    JingleMood::Calm,
    JingleMood::Warm,
    JingleMood::Playful,
    JingleMood::Serious,
    JingleMood::Urgent,
    JingleMood::Resolved,
    JingleMood::Curious,
];

const ALL_VOICES: [Voice; 9] = [
    Voice::Bell,
    Voice::Marimba,
    Voice::Pluck,
    Voice::Piano,
    Voice::Brass,
    Voice::Pad,
    Voice::Bass,
    Voice::Chime,
    Voice::Synth,
];

struct MatrixDoor(BTreeMap<String, Value>);

impl Door for MatrixDoor {
    fn bundle(&self, query: &Query) -> cgs::Result<Bundle> {
        let mut entries = Map::new();
        if let Some(name) = query.entries.get("sound")
            && let Some(entry) = self.0.get(name)
        {
            entries.insert("sound".to_owned(), entry.clone());
        }
        Bundle::from_value(bundle_with_entries(entries))
    }
}

fn matrix_entries() -> BTreeMap<String, Value> {
    let mut entries = BTreeMap::new();
    entries.insert(
        "matrix-dark".to_owned(),
        entry_from_toml(
            "cdsz",
            "matrix-dark",
            "contract = 1\n[fields]\norigin = \"acoustic\"\ntimbre = [\"dark\"]\n",
        ),
    );
    entries.insert(
        "matrix-bright".to_owned(),
        entry_from_toml(
            "cdsz",
            "matrix-bright",
            "contract = 1\n[fields]\norigin = \"acoustic\"\ntimbre = [\"bright\"]\n",
        ),
    );
    entries.insert(
        "matrix-dry".to_owned(),
        entry_from_toml(
            "cdsz",
            "matrix-dry",
            "contract = 1\n[fields]\nspace = \"dry\"\nstereo-width = \"mono\"\ndistance = \"close\"\n",
        ),
    );
    entries.insert(
        "matrix-wide-room".to_owned(),
        entry_from_toml(
            "cdsz",
            "matrix-wide-room",
            "contract = 1\n[fields]\nspace = \"vast\"\nstereo-width = \"wide\"\ndistance = \"far\"\n",
        ),
    );
    entries
}

struct EffectCase<'a> {
    title: &'a str,
    target: EffectTarget,
    material: Option<Material>,
    size: Option<Size>,
    force: Option<Force>,
    seconds: Option<f64>,
    loop_seam: bool,
    desc: DescKind,
}

fn build_effect_order(c: EffectCase<'_>) -> Order {
    let mut brief = Map::new();
    brief.insert("title".to_owned(), json!(c.title));
    brief.insert("rights".to_owned(), rights());
    if let EffectTarget::Event(e) = c.target {
        brief.insert("event".to_owned(), json!(e));
    }
    if let Some(m) = c.material {
        brief.insert("material".to_owned(), json!(m));
    }
    if let Some(s) = c.size {
        brief.insert("size".to_owned(), json!(s));
    }
    if let Some(f) = c.force {
        brief.insert("force".to_owned(), json!(f));
    }
    if let Some(sec) = c.seconds {
        brief.insert("seconds".to_owned(), json!(sec));
        if sec >= 10.0 {
            // 1 take keeps 30 s extreme-length checks fast while testing full duration rendering.
            brief.insert("takes".to_owned(), json!(1));
        }
    }
    if c.loop_seam {
        brief.insert("loop".to_owned(), json!(true));
    }
    let mut ord = make_order(KIND_EFFECT, Value::Object(brief));
    if let EffectTarget::Preset(p) = c.target {
        ord.preset = Some(p.name().to_owned());
    }
    if let Some(k) = c.desc.entry_key() {
        ord.entries.insert("sound".to_owned(), k.to_owned());
    }
    ord
}

enum Expected {
    Made,
    Refused(&'static str),
}

#[test]
fn matrix_all_pairs_and_cgsa_metal_hit_never_fail_own_check() {
    let entries_map = matrix_entries();
    let mut fixed_targets = Vec::new();
    let mut stretched_non_cont = Vec::new();
    let mut continuous_targets = Vec::new();
    for t in ALL_EVENTS
        .into_iter()
        .map(EffectTarget::Event)
        .chain(SoundPreset::ALL.into_iter().map(EffectTarget::Preset))
    {
        if t.is_continuous() {
            continuous_targets.push(t);
        } else if t.is_stretched_or_continuous() {
            stretched_non_cont.push(t);
        } else {
            fixed_targets.push(t);
        }
    }
    let materials: Vec<Option<Material>> = std::iter::once(None)
        .chain(ALL_MATERIALS.into_iter().map(Some))
        .collect();
    let sizes: Vec<Option<Size>> = std::iter::once(None)
        .chain(ALL_SIZES.into_iter().map(Some))
        .collect();
    let forces: Vec<Option<Force>> = std::iter::once(None)
        .chain(ALL_FORCES.into_iter().map(Some))
        .collect();
    let durations: [Option<f64>; 3] = [None, Some(0.05), Some(30.0)];

    let mut cases: Vec<(String, Order, Expected)> = Vec::new();

    // 1. Exact neighbour regression from cgsa/orders/10-short-audiobook.json across all descriptions.
    for desc in DescKind::ALL {
        let ord = build_effect_order(EffectCase {
            title: "Regression metal hit",
            target: EffectTarget::Event(EffectEvent::Hit),
            material: Some(Material::Metal),
            size: None,
            force: None,
            seconds: None,
            loop_seam: false,
            desc,
        });
        cases.push((
            format!("metal-hit desc={}", desc.name()),
            ord,
            Expected::Made,
        ));
    }

    // Explicit regression cases from Huge pad/soft/stone hits & slow-tempo 2x jingles.
    for (label, target, mat, force) in [
        (
            "huge-pad",
            EffectTarget::Preset(SoundPreset::Pad),
            None,
            None,
        ),
        (
            "huge-soft-hit",
            EffectTarget::Event(EffectEvent::Hit),
            Some(Material::Soft),
            None,
        ),
        (
            "huge-soft-hit-light",
            EffectTarget::Event(EffectEvent::Hit),
            Some(Material::Soft),
            Some(Force::Light),
        ),
        (
            "huge-stone-hit",
            EffectTarget::Event(EffectEvent::Hit),
            Some(Material::Stone),
            None,
        ),
        (
            "huge-stone-hit-light",
            EffectTarget::Event(EffectEvent::Hit),
            Some(Material::Stone),
            Some(Force::Light),
        ),
    ] {
        let ord = build_effect_order(EffectCase {
            title: label,
            target,
            material: mat,
            size: Some(Size::Huge),
            force,
            seconds: None,
            loop_seam: false,
            desc: DescKind::None,
        });
        cases.push((label.to_owned(), ord, Expected::Made));
    }
    for (tempo, sec) in [(40_u16, 3.4_f64), (50, 2.7), (56, 2.4)] {
        let ord = make_order(
            KIND_JINGLE,
            json!({
                "title": format!("Slow step {tempo}bpm {sec}s"),
                "mood": "bright",
                "tempo": tempo,
                "seconds": sec,
                "rights": rights()
            }),
        );
        cases.push((
            format!("slow-motif tempo={tempo} sec={sec}"),
            ord,
            Expected::Made,
        ));
    }

    // 2. Rendered all-pairs over fixed-length targets (seconds unsaid, never masked by refusals).
    for (idx, row) in all_pairs(&[
        fixed_targets.len(),
        materials.len(),
        sizes.len(),
        forces.len(),
        DescKind::ALL.len(),
    ])
    .into_iter()
    .enumerate()
    {
        let t = fixed_targets[row[0]];
        let m = materials[row[1]];
        let s = sizes[row[2]];
        let f = forces[row[3]];
        let d = DescKind::ALL[row[4]];
        let title = format!("Fixed {idx}");
        let ord = build_effect_order(EffectCase {
            title: &title,
            target: t,
            material: m,
            size: s,
            force: f,
            seconds: None,
            loop_seam: false,
            desc: d,
        });
        cases.push((
            format!(
                "fixed target={} mat={m:?} size={s:?} force={f:?} desc={}",
                t.label(),
                d.name()
            ),
            ord,
            Expected::Made,
        ));
    }

    // 3. Rendered all-pairs over stretched non-continuous targets (with duration unsaid & both ends).
    for (idx, row) in all_pairs(&[
        stretched_non_cont.len(),
        materials.len(),
        sizes.len(),
        forces.len(),
        durations.len(),
        DescKind::ALL.len(),
    ])
    .into_iter()
    .enumerate()
    {
        let t = stretched_non_cont[row[0]];
        let m = materials[row[1]];
        let s = sizes[row[2]];
        let f = forces[row[3]];
        let sec = durations[row[4]];
        let d = DescKind::ALL[row[5]];
        let title = format!("Stretch {idx}");
        let ord = build_effect_order(EffectCase {
            title: &title,
            target: t,
            material: m,
            size: s,
            force: f,
            seconds: sec,
            loop_seam: false,
            desc: d,
        });
        cases.push((
            format!(
                "stretch target={} mat={m:?} size={s:?} force={f:?} sec={sec:?} desc={}",
                t.label(),
                d.name()
            ),
            ord,
            Expected::Made,
        ));
    }

    // 4. Rendered all-pairs over continuous targets (hum, rain, wind, room) with loop in {false, true}.
    for (idx, row) in all_pairs(&[
        continuous_targets.len(),
        materials.len(),
        sizes.len(),
        forces.len(),
        durations.len(),
        2,
        DescKind::ALL.len(),
    ])
    .into_iter()
    .enumerate()
    {
        let t = continuous_targets[row[0]];
        let m = materials[row[1]];
        let s = sizes[row[2]];
        let f = forces[row[3]];
        let sec = durations[row[4]];
        let lp = row[5] == 1;
        let d = DescKind::ALL[row[6]];
        let title = format!("Cont {idx}");
        let ord = build_effect_order(EffectCase {
            title: &title,
            target: t,
            material: m,
            size: s,
            force: f,
            seconds: sec,
            loop_seam: lp,
            desc: d,
        });
        cases.push((
            format!(
                "cont target={} mat={m:?} size={s:?} force={f:?} sec={sec:?} loop={lp} desc={}",
                t.label(),
                d.name()
            ),
            ord,
            Expected::Made,
        ));
    }

    // 5. Separate invalid-effect refusal checks (fixed target with explicit seconds; non-continuous with loop).
    for (t_idx, &t) in fixed_targets.iter().enumerate() {
        let sec = if t_idx % 2 == 0 { 0.05 } else { 30.0 };
        let ord = build_effect_order(EffectCase {
            title: "Invalid fixed seconds",
            target: t,
            material: None,
            size: None,
            force: None,
            seconds: Some(sec),
            loop_seam: false,
            desc: DescKind::None,
        });
        cases.push((
            format!("refuse-fixed-sec target={} sec={sec}", t.label()),
            ord,
            Expected::Refused("brief.seconds"),
        ));
    }
    for &t in fixed_targets.iter().chain(stretched_non_cont.iter()) {
        let ord = build_effect_order(EffectCase {
            title: "Invalid loop",
            target: t,
            material: None,
            size: None,
            force: None,
            seconds: None,
            loop_seam: true,
            desc: DescKind::None,
        });
        cases.push((
            format!("refuse-loop target={}", t.label()),
            ord,
            Expected::Refused("brief.loop"),
        ));
    }

    // 6. Rendered all-pairs over sound.jingle (including key, explicit notes, both duration ends).
    let tempos = [40_u16, 120, 220];
    let j_durations: [Option<f64>; 2] = [Some(1.0), Some(10.0)];
    let j_keys: [Option<&str>; 4] = [None, Some("C major"), Some("D minor"), Some("F# dorian")];
    for (idx, row) in all_pairs(&[
        ALL_MOODS.len() + 1,
        tempos.len(),
        j_durations.len(),
        ALL_VOICES.len(),
        j_keys.len(),
        DescKind::ALL.len(),
    ])
    .into_iter()
    .enumerate()
    {
        let mode_idx = row[0];
        let tempo = tempos[row[1]];
        let seconds = j_durations[row[2]];
        let voice = ALL_VOICES[row[3]];
        let key = j_keys[row[4]];
        let desc = DescKind::ALL[row[5]];

        let mut brief = Map::new();
        brief.insert("title".to_owned(), json!(format!("Jingle matrix {idx}")));
        brief.insert("rights".to_owned(), rights());
        if mode_idx < ALL_MOODS.len() {
            brief.insert("mood".to_owned(), json!(ALL_MOODS[mode_idx]));
            brief.insert("tempo".to_owned(), json!(tempo));
            brief.insert("voice".to_owned(), json!(voice));
            if let Some(sec) = seconds {
                brief.insert("seconds".to_owned(), json!(sec));
            }
            if let Some(k) = key {
                brief.insert("key".to_owned(), json!(k));
            }
        } else {
            let explicit_pitches: [&str; 2] = match key {
                Some("D minor") => ["D4", "A4"],
                Some("F# dorian") => ["F#4", "C#5"],
                _ => ["C4", "G4"],
            };
            let voice_name = serde_json::to_value(voice).unwrap();
            brief.insert(
                "notes".to_owned(),
                json!([
                    { "pitch": explicit_pitches[0], "start": 0.0, "length": 0.35, "voice": voice_name },
                    { "pitch": explicit_pitches[1], "start": 0.35, "length": 0.45, "voice": voice_name }
                ]),
            );
            if let Some(sec) = seconds {
                brief.insert("seconds".to_owned(), json!(sec));
            }
            if let Some(k) = key {
                brief.insert("key".to_owned(), json!(k));
            }
        }
        let mut ord = make_order(KIND_JINGLE, Value::Object(brief));
        if let Some(k) = desc.entry_key() {
            ord.entries.insert("sound".to_owned(), k.to_owned());
        }
        cases.push((
            format!(
                "jingle mode={mode_idx} tempo={tempo} sec={seconds:?} voice={voice:?} key={key:?} desc={}",
                desc.name()
            ),
            ord,
            Expected::Made,
        ));
    }

    // Unsaid seconds coverage for explicit-notes jingles (`JingleBrief::duration_seconds`).
    for (idx, desc) in DescKind::ALL.into_iter().enumerate() {
        let key = j_keys[idx % j_keys.len()];
        let pitches = match key {
            Some("D minor") => ["D4", "F4", "A4"],
            Some("F# dorian") => ["F#4", "A4", "C#5"],
            _ => ["C4", "E4", "G4"],
        };
        let voice = serde_json::to_value(ALL_VOICES[idx]).unwrap();
        let mut brief = json!({
            "title": format!("Explicit auto seconds {idx}"),
            "notes": [
                { "pitch": pitches[0], "start": 0.0, "length": 0.40, "voice": voice },
                { "pitch": pitches[1], "start": 0.40, "length": 0.40, "voice": voice },
                { "pitch": pitches[2], "start": 0.80, "length": 0.55, "voice": voice }
            ],
            "rights": rights()
        });
        if let Some(k) = key {
            brief["key"] = json!(k);
        }
        let mut ord = make_order(KIND_JINGLE, brief);
        if let Some(k) = desc.entry_key() {
            ord.entries.insert("sound".to_owned(), k.to_owned());
        }
        cases.push((
            format!("jingle-explicit-auto-sec key={key:?} desc={}", desc.name()),
            ord,
            Expected::Made,
        ));
    }

    // 7. Unsaid motif jingle seconds / tempo refusal cases (with no cdsz duration/tempo fallback).
    let ord_no_sec = make_order(
        KIND_JINGLE,
        json!({ "title": "Missing seconds", "mood": "bright", "tempo": 120, "rights": rights() }),
    );
    cases.push((
        "refuse-jingle-no-sec".to_owned(),
        ord_no_sec,
        Expected::Refused("brief.seconds"),
    ));
    let ord_no_tempo = make_order(
        KIND_JINGLE,
        json!({ "title": "Missing tempo", "mood": "bright", "seconds": 2.0, "rights": rights() }),
    );
    cases.push((
        "refuse-jingle-no-tempo".to_owned(),
        ord_no_tempo,
        Expected::Refused("brief.tempo"),
    ));
    let ord_bad_notes_key = make_order(
        KIND_JINGLE,
        json!({
            "title": "Off-key explicit notes",
            "notes": [
                { "pitch": "C4", "start": 0.0, "length": 0.35, "voice": "piano" },
                { "pitch": "G4", "start": 0.35, "length": 0.45, "voice": "piano" }
            ],
            "key": "F# dorian",
            "rights": rights()
        }),
    );
    cases.push((
        "refuse-jingle-off-key-notes".to_owned(),
        ord_bad_notes_key,
        Expected::Refused("brief.key"),
    ));

    let threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 8))
        .unwrap_or(4);
    let chunk_size = cases.len().div_ceil(threads);
    let failures: Vec<String> = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for (tid, chunk) in cases.chunks(chunk_size).enumerate() {
            let entries_ref = &entries_map;
            handles.push(s.spawn(move || {
                let mut local_failures = Vec::new();
                let world = World::new(&format!("matrix-t{tid}"));
                let door = MatrixDoor(entries_ref.clone());
                let calls = Arc::new(AtomicUsize::new(0));
                let calls_cb = Arc::clone(&calls);
                let port = LocalTools::new().register(
                    "own",
                    Ok(ToolFacts {
                        name: "own".to_owned(),
                        version: "0.2.0".to_owned(),
                        extra: Map::new(),
                    }),
                    move |plan_val, dir| {
                        calls_cb.fetch_add(1, Ordering::SeqCst);
                        let plan: ZoundsPlan = serde_json::from_value(plan_val.clone()).unwrap();
                        let rendered = render_plan(&plan)?;
                        std::fs::create_dir_all(dir).unwrap();
                        for (rel, bytes) in &rendered.wavs {
                            std::fs::write(dir.join(rel), bytes).unwrap();
                        }
                        std::fs::write(dir.join(&rendered.result.sheet_path), &rendered.sheet_png)
                            .unwrap();
                        Ok(ToolBuilt {
                            result: serde_json::to_value(&rendered.result).unwrap(),
                            out_dir: dir.to_path_buf(),
                        })
                    },
                );

                for (label, ord, expected) in chunk {
                    let before = calls.load(Ordering::SeqCst);
                    let mut env = world.env(ord, &door);
                    env.tools = Some(&port);
                    match (kit::run(&Zounds, ord, &env), expected) {
                        (Ok(out), Expected::Made) => {
                            let ran = calls.load(Ordering::SeqCst) - before;
                            if ran != 1 {
                                local_failures.push(format!(
                                    "{label}: expected 1 tool build, got {ran} rounds"
                                ));
                            }
                            if out.state != OrderState::Made {
                                let detail = out
                                    .work
                                    .as_deref()
                                    .and_then(|w| {
                                        let p = world
                                            .dir
                                            .join("works")
                                            .join(w)
                                            .join("versions/1/chain.toml");
                                        std::fs::read_to_string(p).ok()
                                    })
                                    .and_then(|txt| txt.parse::<toml::Table>().ok())
                                    .and_then(|tbl| {
                                        tbl.get("step")?
                                            .as_array()?
                                            .iter()
                                            .find_map(|st| st.get("checks")?.as_array())
                                            .map(|arr| {
                                                arr.iter()
                                                    .filter(|c| {
                                                        c.get("passed").and_then(|v| v.as_bool())
                                                            == Some(false)
                                                            && c.get("status")
                                                                .and_then(|v| v.as_str())
                                                                == Some("failed")
                                                    })
                                                    .filter_map(|c| {
                                                        Some(format!(
                                                            "{}={}",
                                                            c.get("check")?.as_str()?,
                                                            c.get("said")
                                                                .and_then(|v| v.as_str())
                                                                .unwrap_or("")
                                                        ))
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join(" | ")
                                            })
                                    })
                                    .unwrap_or_default();
                                local_failures.push(format!(
                                    "{label}: state={:?}, reasons={:?}, checks=[{detail}]",
                                    out.state, out.reasons
                                ));
                            }
                        }
                        (Err(refusal), Expected::Refused(field)) => {
                            let ran = calls.load(Ordering::SeqCst) - before;
                            if ran != 0 {
                                local_failures.push(format!(
                                    "{label}: rendered {ran} times before refusing: {refusal:?}"
                                ));
                            }
                            if !refusal.reason.contains(field) {
                                local_failures.push(format!(
                                    "{label}: expected field {field:?} in refusal: {refusal:?}"
                                ));
                            }
                        }
                        (Ok(out), Expected::Refused(field)) => {
                            local_failures.push(format!(
                                "{label}: expected refusal ({field}), got {:?}",
                                out.state
                            ));
                        }
                        (Err(refusal), Expected::Made) => {
                            local_failures
                                .push(format!("{label}: expected Made, got refusal: {refusal:?}"));
                        }
                    }
                }
                let _ = std::fs::remove_dir_all(&world.dir);
                local_failures
            }));
        }
        let mut all = Vec::new();
        for h in handles {
            all.extend(h.join().unwrap());
        }
        all
    });

    assert!(
        failures.is_empty(),
        "{} matrix failures out of {} cases:\n{}",
        failures.len(),
        cases.len(),
        failures
            .into_iter()
            .take(100)
            .collect::<Vec<_>>()
            .join("\n")
    );
}

#[test]
fn zounds_never_runs_a_second_round_even_when_checks_fail_and_round_limit_allows() {
    struct AlwaysFailCheck;
    impl Check for AlwaysFailCheck {
        fn id(&self) -> &str {
            "z.forced_fail_probe"
        }
        fn code(&self) -> ReasonCode {
            ReasonCode::Defect
        }
        fn run(&self, _made: &Made, _make: &Make<'_>) -> Finding {
            Finding::Faults(vec![Fault::new("forced failure probe", "do not retry")])
        }
    }

    struct ProbeZounds {
        calls: Arc<AtomicUsize>,
    }
    impl Generator for ProbeZounds {
        fn declaration(&self) -> Declaration {
            let mut decl = Zounds.declaration();
            decl.checks.push(cgs::noun::CheckDecl {
                id: "z.forced_fail_probe".to_owned(),
                code: ReasonCode::Defect,
                answers: Vec::new(),
            });
            decl
        }
        fn corrects_itself(&self) -> bool {
            Zounds.corrects_itself()
        }
        fn tools(&self) -> cgs::Result<Option<ToolCatalog>> {
            Zounds.tools()
        }
        fn checks(&self) -> Vec<Box<dyn Check>> {
            let mut c = Zounds.checks();
            c.push(Box::new(AlwaysFailCheck));
            c
        }
        fn assemble(&self, make: &Make<'_>) -> cgs::Result<Made> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Zounds.assemble(make)
        }
    }

    let world = World::new("no-second-round");
    let door = MatrixDoor(BTreeMap::new());
    let mut ord: Order = serde_json::from_value(json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_EFFECT,
        "brief": {
            "title": "Round limit probe",
            "event": "hit",
            "material": "wood",
            "takes": 1,
            "rights": rights()
        },
        "limits": { "rounds": 3 },
        "requestedAt": "2026-12-29T01:00:00.000Z[UTC]"
    }))
    .unwrap();
    ord.work = Some("round-limit-probe".to_owned());

    let probe = ProbeZounds {
        calls: Arc::new(AtomicUsize::new(0)),
    };
    let out = kit::run(&probe, &ord, &world.env(&ord, &door)).unwrap();
    assert_eq!(out.state, OrderState::Abandoned);
    assert_eq!(
        probe.calls.load(Ordering::SeqCst),
        1,
        "repeatable code generator must run 1 round even when checks fail and limits.rounds == 3"
    );
}
