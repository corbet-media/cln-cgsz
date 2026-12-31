use std::path::PathBuf;
use std::process::Command;

use cgs::door::FileDoor;
use cgs::kit;
use cgs::noun::{Declaration, OrderId};
use cgs::store::OrderState;
use cgsz::brief::{self, KIND_EFFECT, KIND_JINGLE, SoundPreset};
use cgsz::generator::Zounds;
use serde_json::{Map, Value, json};

use crate::common::{World, make_order, write_bundle_file};

fn cgsz_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_cgsz"))
}

#[test]
fn skill_examples_validate_and_render_cleanly() {
    let skill_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("skill/README.md");
    let skill = std::fs::read_to_string(&skill_path).unwrap();
    assert!(
        skill.lines().count() <= 140,
        "skill/README.md should be <= 2 pages (got {} lines)",
        skill.lines().count()
    );

    let mut examples: Vec<(String, Value)> = Vec::new();
    let mut current_kind: Option<String> = None;
    let mut lines = skill.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(rest) = line.strip_prefix("### `")
            && let Some(kind) = rest.split('`').next()
            && kind.starts_with("sound.")
        {
            current_kind = Some(kind.to_owned());
        } else if line.trim() == "```json"
            && let Some(kind) = current_kind.clone()
        {
            let mut body = String::new();
            for inner in lines.by_ref() {
                if inner.trim() == "```" {
                    break;
                }
                body.push_str(inner);
                body.push('\n');
            }
            let val: Value = serde_json::from_str(&body)
                .unwrap_or_else(|e| panic!("invalid JSON example for {kind}: {e}\n{body}"));
            examples.push((kind, val));
        }
    }
    assert_eq!(
        examples.len(),
        2,
        "expected one brief example per kind in skill/README.md"
    );

    let world = World::new("skill-examples");
    let bundle_path = world.dir.join("bundle.json");
    write_bundle_file(&bundle_path, Map::new());
    let door = FileDoor::new(&bundle_path);

    for (kind, brief_val) in examples {
        let schema = brief::schema_for(&kind).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        assert!(
            validator.is_valid(&brief_val),
            "schema rejected skill example for {kind}"
        );
        let ord = make_order(&kind, brief_val);
        let out = kit::run(&Zounds, &ord, &world.env(&ord, &door)).unwrap();
        assert_eq!(
            out.state,
            OrderState::Made,
            "skill example {kind} failed: {:?}",
            out.reasons
        );
    }
}

#[test]
fn cli_runs_declaration_schema_sheet_and_candidate_pick() {
    let bin = cgsz_bin();
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    let help_out = Command::new(&bin).arg("--help").output().unwrap();
    assert!(help_out.status.success());
    let help_txt = String::from_utf8_lossy(&help_out.stderr);
    assert!(help_txt.contains("sheet"), "{help_txt}");
    assert!(help_txt.contains("offer"), "{help_txt}");
    assert!(help_txt.contains("pick"), "{help_txt}");

    let schema_check = Command::new(&bin)
        .current_dir(&manifest_dir)
        .args(["schema", "--check"])
        .output()
        .unwrap();
    assert!(
        schema_check.status.success(),
        "schema --check failed: {}",
        String::from_utf8_lossy(&schema_check.stderr)
    );

    let decl_out = Command::new(&bin).arg("declaration").output().unwrap();
    assert!(decl_out.status.success());
    let decl: Declaration = serde_json::from_slice(&decl_out.stdout).unwrap();
    decl.check().unwrap();
    assert_eq!(decl.letter, "z");
    assert_eq!(decl.kinds.len(), 2);

    // Draw overview sheet without ffmpeg!
    let world = World::new("cli-e2e");
    let sheet_png = world.dir.join("out/sheet.png");
    let sheet = Command::new(&bin)
        .args(["sheet", "--out"])
        .arg(&sheet_png)
        .output()
        .unwrap();
    assert!(
        sheet.status.success(),
        "sheet failed: {}",
        String::from_utf8_lossy(&sheet.stderr)
    );
    assert!(sheet_png.is_file());
    let png_bytes = std::fs::read(&sheet_png).unwrap();
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    let lines: Vec<&str> = std::str::from_utf8(&sheet.stdout)
        .unwrap()
        .lines()
        .collect();
    assert_eq!(lines.len(), SoundPreset::ALL.len());

    // Run `sound.jingle` with 3 candidates -> `offer` -> `pick` by ear.
    let bundle_path = world.dir.join("bundle.json");
    write_bundle_file(&bundle_path, Map::new());

    let cand_order_path = world.dir.join("cand-jingle.json");
    let cand_ord = json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_JINGLE,
        "work": "product-mark",
        "candidates": 3,
        "pick": "person",
        "brief": {
            "title": "Product mark",
            "mood": "bright",
            "tempo": 116,
            "seconds": 3.0,
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-29T01:00:00.000Z[UTC]"
    });
    std::fs::write(
        &cand_order_path,
        serde_json::to_string_pretty(&cand_ord).unwrap(),
    )
    .unwrap();
    let run_out = Command::new(&bin)
        .args([
            "run",
            "--order",
            cand_order_path.to_str().unwrap(),
            "--store",
            world.dir.to_str().unwrap(),
            "--door",
            bundle_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_out.status.success(),
        "{}",
        String::from_utf8_lossy(&run_out.stderr)
    );

    let offer_out = Command::new(&bin)
        .args([
            "offer",
            "--store",
            world.dir.to_str().unwrap(),
            "--json",
            "product-mark",
        ])
        .output()
        .unwrap();
    assert!(offer_out.status.success());
    let offer_json: Value = serde_json::from_slice(&offer_out.stdout).unwrap();
    let cands = offer_json["candidates"].as_array().unwrap();
    assert_eq!(cands.len(), 3, "offer={offer_json:#}");
    // Candidates must be pairwise distinct WAVs even when voice="bell" is deterministic.
    let digests: std::collections::BTreeSet<String> = cands
        .iter()
        .map(|c| c["file"]["digest"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(digests.len(), 3, "duplicate candidate WAVs: {offer_json:#}");

    // 4 candidates under origin="electronic" and voice="bell" must produce 4 distinct patterns.
    let elec_bundle = world.dir.join("elec-bundle.json");
    let mut elec_map = Map::new();
    elec_map.insert(
        "sound".to_owned(),
        crate::common::entry_from_toml(
            "cdsz",
            "elec",
            "contract = 1\n[fields]\norigin = \"electronic\"\n",
        ),
    );
    write_bundle_file(&elec_bundle, elec_map);
    let cand4_path = world.dir.join("cand4.json");
    std::fs::write(
        &cand4_path,
        serde_json::to_string_pretty(&json!({
            "contract": 1,
            "order": OrderId::mint().unwrap(),
            "kind": KIND_JINGLE,
            "work": "elec-mark-4",
            "candidates": 4,
            "pick": "person",
            "entries": { "sound": "elec" },
            "brief": {
                "title": "Electronic 4",
                "mood": "bright",
                "tempo": 120,
                "seconds": 2.4,
                "voice": "bell",
                "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
            },
            "requestedAt": "2026-12-29T01:00:00.000Z[UTC]"
        }))
        .unwrap(),
    )
    .unwrap();
    let run4 = Command::new(&bin)
        .args([
            "run",
            "--order",
            cand4_path.to_str().unwrap(),
            "--store",
            world.dir.to_str().unwrap(),
            "--door",
            elec_bundle.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run4.status.success(),
        "{}",
        String::from_utf8_lossy(&run4.stderr)
    );
    let offer4: Value = serde_json::from_slice(
        &Command::new(&bin)
            .args([
                "offer",
                "--store",
                world.dir.to_str().unwrap(),
                "--json",
                "elec-mark-4",
            ])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let d4: std::collections::BTreeSet<String> = offer4["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["file"]["digest"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        d4.len(),
        4,
        "4 electronic bell candidates must not collide: {offer4:#}"
    );

    // 3 explicit-notes candidates preserve exact pitches [C4, G4, E5] and stay distinct under -16 LUFS.
    let notes3_path = world.dir.join("notes3.json");
    std::fs::write(
        &notes3_path,
        serde_json::to_string_pretty(&json!({
            "contract": 1,
            "order": OrderId::mint().unwrap(),
            "kind": KIND_JINGLE,
            "work": "notes-mark-3",
            "candidates": 3,
            "pick": "person",
            "entries": { "sound": "elec" },
            "brief": {
                "title": "Explicit 3",
                "notes": [
                    { "pitch": "C4", "start": 0.0, "length": 0.35, "voice": "bell" },
                    { "pitch": "G4", "start": 0.4, "length": 0.35, "voice": "bell" },
                    { "pitch": "E5", "start": 0.8, "length": 0.60, "voice": "bell" }
                ],
                "key": "C major",
                "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
            },
            "requestedAt": "2026-12-29T01:00:00.000Z[UTC]"
        }))
        .unwrap(),
    )
    .unwrap();
    let run_n3 = Command::new(&bin)
        .args([
            "run",
            "--order",
            notes3_path.to_str().unwrap(),
            "--store",
            world.dir.to_str().unwrap(),
            "--door",
            elec_bundle.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        run_n3.status.success(),
        "{}",
        String::from_utf8_lossy(&run_n3.stderr)
    );
    let offer_n3: Value = serde_json::from_slice(
        &Command::new(&bin)
            .args([
                "offer",
                "--store",
                world.dir.to_str().unwrap(),
                "--json",
                "notes-mark-3",
            ])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let n3_cands = offer_n3["candidates"].as_array().unwrap();
    let dn3: std::collections::BTreeSet<String> = n3_cands
        .iter()
        .map(|c| c["file"]["digest"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        dn3.len(),
        3,
        "explicit notes candidates must differ: {offer_n3:#}"
    );
    let jb =
        cgsz::brief::JingleBrief::from_map(
            serde_json::from_str::<Value>(&std::fs::read_to_string(&notes3_path).unwrap()).unwrap()
                ["brief"]
                .as_object()
                .unwrap(),
        )
        .unwrap();
    for c in 1..=3 {
        let mut st = cgsz::style::ResolvedSoundStyle::neutral();
        let r = cgsz::jingle::render_jingle(&jb, &mut st, false, Some(c)).unwrap();
        let words: Vec<&str> = r.marks.iter().filter_map(|m| m.words.as_deref()).collect();
        assert!(
            words.iter().any(|w| w.starts_with("E5 ")),
            "candidate {c} transposed pitch: {words:?}"
        );
    }

    let pick_out = Command::new(&bin)
        .args([
            "pick",
            "--store",
            world.dir.to_str().unwrap(),
            "--choose",
            "b",
            "--by",
            "ada",
            "product-mark",
        ])
        .output()
        .unwrap();
    assert!(pick_out.status.success());

    // Run `sound.effect` via CLI and verify `list` / `find`.
    let eff_order_path = world.dir.join("eff.json");
    let eff_ord = json!({
        "contract": 1,
        "order": OrderId::mint().unwrap(),
        "kind": KIND_EFFECT,
        "work": "button-click",
        "preset": "click",
        "brief": {
            "title": "Button click",
            "rights": { "holder": "House", "license": "CC-BY-4.0", "territories": ["001"], "audience": "general" }
        },
        "requestedAt": "2026-12-29T01:00:00.000Z[UTC]"
    });
    std::fs::write(
        &eff_order_path,
        serde_json::to_string_pretty(&eff_ord).unwrap(),
    )
    .unwrap();
    let eff_run = Command::new(&bin)
        .args([
            "run",
            "--order",
            eff_order_path.to_str().unwrap(),
            "--store",
            world.dir.to_str().unwrap(),
            "--door",
            bundle_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(eff_run.status.success());
    assert!(world.store.list_works().unwrap().len() >= 2);
}
