//! Kitchen integration tests: tool catalog validation and dispatching an invented second tool.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cgs::cal::convention::agent::{Context, IdempotencyKey};
use cgs::cal::convention::envelope::{Actor, Cause};
use cgs::cal::convention::external::External;
use cgs::descriptions::Uses;
use cgs::door::FileDoor;
use cgs::kit::{self, Check, Generator, Made, Make};
use cgs::noun::{Declaration, PickBy};
use cgs::operation::{self, Chooser, PickDecision, PickRequest};
use cgs::store::{FsStore, OrderState};
use cgs::tools::{LocalTools, ToolBuilt, ToolCatalog, ToolFacts, ToolSpec};
use cgsz::brief::{KIND_EFFECT, KIND_JINGLE};
use cgsz::facts;
use cgsz::generator::{MISTAKES_MD, TOOL_OWN_TOML, TOOLS_DEFAULT_TOML, USES_TOML, Zounds};
use cgsz::plan::{ZoundsPlan, render_plan};
use serde_json::{Map, json};

use crate::common::{
    StaticDoor, World, bundle_with_entries, entry_from_toml, make_order, read_outputs,
    write_bundle_file,
};

fn rights() -> serde_json::Value {
    json!({
        "holder": "House",
        "license": "CC-BY-4.0",
        "territories": ["001"],
        "audience": "general"
    })
}

const SYNTHBOX_TOML: &str = r#"
contract = 1
name = "synthbox"
version = "0.2.0"
license = "MIT"
state = "ready"
needs = []
kinds = ["sound.effect", "sound.jingle"]

[uses.further]
[uses.less_far]
"#;

#[test]
fn zounds_dispatches_own_and_invented_second_tool_cleanly() {
    struct MultiToolZounds;
    impl Generator for MultiToolZounds {
        fn declaration(&self) -> Declaration {
            Zounds.declaration()
        }
        fn corrects_itself(&self) -> bool {
            false
        }
        fn uses(&self) -> cgs::Result<Option<Uses>> {
            Uses::from_toml(USES_TOML).map(Some)
        }
        fn tools(&self) -> cgs::Result<Option<ToolCatalog>> {
            ToolCatalog::from_texts(
                TOOLS_DEFAULT_TOML,
                &[("own", TOOL_OWN_TOML), ("synthbox", SYNTHBOX_TOML)],
            )
            .map(Some)
        }
        fn mistakes(&self) -> cgs::Result<Option<String>> {
            Ok(Some(MISTAKES_MD.to_owned()))
        }
        fn checks(&self) -> Vec<Box<dyn Check>> {
            Zounds.checks()
        }
        fn assemble(&self, make: &Make<'_>) -> cgs::Result<Made> {
            Zounds.assemble(make)
        }
    }

    fn own_render(plan_val: &serde_json::Value, dir: &std::path::Path) -> cgs::Result<ToolBuilt> {
        let plan: ZoundsPlan = serde_json::from_value(plan_val.clone()).unwrap();
        let rendered = render_plan(&plan)?;
        std::fs::create_dir_all(dir).unwrap();
        for (rel, bytes) in &rendered.wavs {
            std::fs::write(dir.join(rel), bytes).unwrap();
        }
        std::fs::write(dir.join(&rendered.result.sheet_path), &rendered.sheet_png).unwrap();
        Ok(ToolBuilt {
            result: serde_json::to_value(&rendered.result).unwrap(),
            out_dir: dir.to_path_buf(),
        })
    }

    let own_calls = Arc::new(AtomicUsize::new(0));
    let synthbox_calls = Arc::new(AtomicUsize::new(0));
    let own_counter = Arc::clone(&own_calls);
    let synthbox_counter = Arc::clone(&synthbox_calls);

    let port = LocalTools::new()
        .register(
            "own",
            Ok(ToolFacts {
                name: "own".to_owned(),
                version: "0.2.0".to_owned(),
                extra: Map::new(),
            }),
            move |plan_val, dir| {
                own_counter.fetch_add(1, Ordering::SeqCst);
                own_render(plan_val, dir)
            },
        )
        .register(
            "synthbox",
            Ok(ToolFacts {
                name: "synthbox".to_owned(),
                version: "0.2.0".to_owned(),
                extra: Map::new(),
            }),
            move |plan_val, dir| {
                synthbox_counter.fetch_add(1, Ordering::SeqCst);
                let mut varied_plan = plan_val.clone();
                if let Some(obj) = varied_plan.get_mut("brief").and_then(|v| v.as_object_mut()) {
                    let prev = obj.get("seed").and_then(|v| v.as_u64()).unwrap_or(0);
                    obj.insert("seed".to_owned(), json!(prev.wrapping_add(77) + 1));
                }
                let mut built = own_render(&varied_plan, dir)?;
                // Record a distinguishing metadata flag without breaking audio bytes/checks.
                built.result["settings"]["toolMarker"] = json!("synthbox-rendered");
                Ok(built)
            },
        );

    let world = World::new("second-tool");
    let bundle_path = world.dir.join("bundle.json");
    write_bundle_file(&bundle_path, Map::new());
    let door = FileDoor::new(&bundle_path);

    // 1. Explicit `order.tool = "synthbox"` runs cleanly through `src/generator.rs`.
    let mut ord_single = make_order(
        KIND_EFFECT,
        json!({
            "title": "Synthbox wood hit",
            "event": "hit",
            "material": "wood",
            "takes": 2,
            "rights": rights()
        }),
    );
    ord_single.tool = Some("synthbox".to_owned());
    ord_single.work = Some("synthbox-hit".to_owned());
    let mut env_single = world.env(&ord_single, &door);
    env_single.tools = Some(&port);
    let out_single = kit::run(&MultiToolZounds, &ord_single, &env_single).unwrap();
    assert_eq!(
        out_single.state,
        OrderState::Made,
        "{:?}",
        out_single.reasons
    );
    assert_eq!(own_calls.load(Ordering::SeqCst), 0);
    assert_eq!(synthbox_calls.load(Ordering::SeqCst), 1);
    assert_eq!(out_single.tool.as_ref().unwrap().name, "synthbox");
    let chain_path = FsStore::new(world.dir.clone())
        .root()
        .join("works/synthbox-hit/versions/1/chain.toml");
    let chain_text = std::fs::read_to_string(&chain_path).unwrap();
    assert!(
        chain_text.contains("toolMarker = \"synthbox-rendered\""),
        "{chain_text}"
    );
    assert!(chain_text.contains("name = \"synthbox\""), "{chain_text}");
    let files = read_outputs(
        &world.store,
        out_single.creations[0].creation,
        out_single.creations[0].version,
    );
    assert_eq!(files.iter().filter(|(r, _)| r == "wav").count(), 2);
    assert_eq!(files.iter().filter(|(r, _)| r == "sheet").count(), 1);

    // 2. Side-by-side comparison (`tools = ["own", "synthbox"]`, `candidates = 2`) hides tool identity
    //    in `offer` until the person picks.
    let mut ord_cand = make_order(
        KIND_JINGLE,
        json!({
            "title": "Two tool jingle compare",
            "mood": "bright",
            "tempo": 120,
            "seconds": 2.4,
            "voice": "bell",
            "rights": rights()
        }),
    );
    ord_cand.work = Some("compare-z-tools".to_owned());
    ord_cand.candidates = Some(2);
    ord_cand.tools = vec!["own".to_owned(), "synthbox".to_owned()];
    ord_cand.pick = Some(PickBy::Person);
    let mut env_cand = world.env(&ord_cand, &door);
    env_cand.tools = Some(&port);
    let out_cand = kit::run(&MultiToolZounds, &ord_cand, &env_cand).unwrap();
    assert_eq!(
        out_cand.state,
        OrderState::NeedsChoice,
        "{:?}",
        out_cand.reasons
    );
    assert_eq!(own_calls.load(Ordering::SeqCst), 1);
    assert_eq!(synthbox_calls.load(Ordering::SeqCst), 2);
    assert!(out_cand.tool.is_none());

    let offer = operation::offer(&world.store, "compare-z-tools").unwrap();
    assert_eq!(offer.candidates.len(), 2);
    assert_ne!(
        offer.candidates[0].file.as_ref().unwrap().digest,
        offer.candidates[1].file.as_ref().unwrap().digest,
        "own and synthbox candidates must differ in bytes"
    );
    let offer_json = serde_json::to_string(&offer).unwrap();
    assert!(!offer_json.contains("synthbox"), "{offer_json}");

    let picked = operation::pick(
        &world.store,
        &world.sink,
        &Context {
            actor: Actor::rule("cgs.z.test"),
            cause: Cause::Outside(External::new("test", "pick", "compare-z-tools").unwrap()),
            run: None,
            key: IdempotencyKey::new("test/pick/compare-z-tools").unwrap(),
        },
        &PickRequest {
            target: "compare-z-tools".to_owned(),
            decision: PickDecision::Choose("b".to_owned()),
            note: Some("picked candidate b".to_owned()),
            chooser: Chooser::Person("Ada".to_owned()),
        },
    )
    .unwrap();
    assert_eq!(picked.state, OrderState::Made);
    assert!(matches!(
        picked.tool.as_ref().map(|t| t.name.as_str()),
        Some("own" | "synthbox")
    ));
}

#[test]
fn tool_uses_less_far_strips_fields_before_assembly_and_checks() {
    const DRYBOX_TOML: &str = r#"
contract = 1
name = "drybox"
version = "0.1.0"
license = "MIT"
state = "ready"
needs = []
kinds = ["sound.effect", "sound.jingle"]

[uses.further]
[uses.less_far]
"sound.space" = "drybox outputs dry close room only"
"sound.stereo-width" = "drybox outputs mono only"
"#;

    struct LessFarZounds;
    impl Generator for LessFarZounds {
        fn declaration(&self) -> Declaration {
            Zounds.declaration()
        }
        fn corrects_itself(&self) -> bool {
            false
        }
        fn uses(&self) -> cgs::Result<Option<Uses>> {
            Uses::from_toml(USES_TOML).map(Some)
        }
        fn tools(&self) -> cgs::Result<Option<ToolCatalog>> {
            ToolCatalog::from_texts(
                TOOLS_DEFAULT_TOML,
                &[("own", TOOL_OWN_TOML), ("drybox", DRYBOX_TOML)],
            )
            .map(Some)
        }
        fn mistakes(&self) -> cgs::Result<Option<String>> {
            Ok(Some(MISTAKES_MD.to_owned()))
        }
        fn checks(&self) -> Vec<Box<dyn Check>> {
            Zounds.checks()
        }
        fn assemble(&self, make: &Make<'_>) -> cgs::Result<Made> {
            Zounds.assemble(make)
        }
    }

    let port = LocalTools::new()
        .register(
            "own",
            Ok(ToolFacts {
                name: "own".to_owned(),
                version: "0.2.0".to_owned(),
                extra: Map::new(),
            }),
            |plan_val, dir| {
                let plan: ZoundsPlan = serde_json::from_value(plan_val.clone()).unwrap();
                let rendered = render_plan(&plan)?;
                std::fs::create_dir_all(dir).unwrap();
                for (rel, bytes) in &rendered.wavs {
                    std::fs::write(dir.join(rel), bytes).unwrap();
                }
                std::fs::write(dir.join(&rendered.result.sheet_path), &rendered.sheet_png).unwrap();
                Ok(ToolBuilt {
                    result: serde_json::to_value(&rendered.result).unwrap(),
                    out_dir: dir.to_path_buf(),
                })
            },
        )
        .register(
            "drybox",
            Ok(ToolFacts {
                name: "drybox".to_owned(),
                version: "0.1.0".to_owned(),
                extra: Map::new(),
            }),
            |plan_val, dir| {
                let plan: ZoundsPlan = serde_json::from_value(plan_val.clone()).unwrap();
                let rendered = render_plan(&plan)?;
                std::fs::create_dir_all(dir).unwrap();
                for (rel, bytes) in &rendered.wavs {
                    std::fs::write(dir.join(rel), bytes).unwrap();
                }
                std::fs::write(dir.join(&rendered.result.sheet_path), &rendered.sheet_png).unwrap();
                Ok(ToolBuilt {
                    result: serde_json::to_value(&rendered.result).unwrap(),
                    out_dir: dir.to_path_buf(),
                })
            },
        );

    let world = World::new("less-far");
    let mut entries = Map::new();
    entries.insert(
        "sound".to_owned(),
        entry_from_toml(
            "cdsz",
            "wide-hall-mark",
            r#"
contract = 1
[fields]
origin = "acoustic"
space = "hall"
stereo-width = "wide"
key = "C major"
tempo = 120
loudness = -16.0
"#,
        ),
    );
    let door = StaticDoor(bundle_with_entries(entries));

    let mut ord = make_order(
        KIND_JINGLE,
        json!({
            "title": "Drybox mono jingle",
            "mood": "bright",
            "tempo": 120,
            "seconds": 2.4,
            "voice": "bell",
            "rights": rights()
        }),
    );
    ord.entries
        .insert("sound".to_owned(), "wide-hall-mark".to_owned());
    ord.tool = Some("drybox".to_owned());
    ord.work = Some("drybox-mono-jingle".to_owned());

    let mut env = world.env(&ord, &door);
    env.tools = Some(&port);
    let out = kit::run(&LessFarZounds, &ord, &env).unwrap();
    assert_eq!(out.state, OrderState::Made, "{:?}", out.reasons);
    assert!(
        out.not_followed
            .iter()
            .any(|nf| nf.category == "sound" && nf.field == "space"),
        "{:?}",
        out.not_followed
    );
    assert!(
        out.not_followed
            .iter()
            .any(|nf| nf.category == "sound" && nf.field == "stereo-width"),
        "{:?}",
        out.not_followed
    );
    let wavs: Vec<Vec<u8>> = read_outputs(
        &world.store,
        out.creations[0].creation,
        out.creations[0].version,
    )
    .into_iter()
    .filter(|(r, _)| r == "wav")
    .map(|(_, b)| b)
    .collect();
    assert_eq!(wavs.len(), 1);
    let measured = facts::measure_wav(&wavs[0]).unwrap();
    assert_eq!(
        measured.channels, 1,
        "drybox strips stereo-width to neutral mono"
    );
}

#[cfg(unix)]
#[test]
fn own_binary_reports_tool_toml_version_and_rejects_symlinks() {
    let bin = std::path::PathBuf::from(env!("CARGO_BIN_EXE_cgsz-own"));
    let facts_out = std::process::Command::new(&bin)
        .arg("facts")
        .output()
        .unwrap();
    assert!(facts_out.status.success());
    let facts: ToolFacts = serde_json::from_slice(&facts_out.stdout).unwrap();
    let spec = ToolSpec::from_toml(TOOL_OWN_TOML, Some("own")).unwrap();
    assert_eq!(facts.name, spec.name);
    assert_eq!(facts.version, spec.version);

    let world = World::new("own-symlinks");
    let plan = json!({
        "contract": 1,
        "kind": KIND_EFFECT,
        "rough": true,
        "candidate": null,
        "preset": "click",
        "brief": {
            "title": "Click",
            "rights": rights()
        },
        "style": cgsz::style::ResolvedSoundStyle::neutral()
    });
    let real_plan = world.dir.join("plan.json");
    std::fs::write(&real_plan, serde_json::to_vec(&plan).unwrap()).unwrap();

    // 1. Symlinked `--plan` must fail.
    let link_plan = world.dir.join("plan-link.json");
    std::os::unix::fs::symlink(&real_plan, &link_plan).unwrap();
    let out_1 = world.dir.join("out-1");
    let res_1 = std::process::Command::new(&bin)
        .args([
            "build",
            "--plan",
            link_plan.to_str().unwrap(),
            "--out",
            out_1.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        !res_1.status.success(),
        "cgsz-own followed symlinked --plan"
    );

    // 2. Symlinked `--out` directory must fail.
    let real_target_dir = world.dir.join("real-target");
    std::fs::create_dir_all(&real_target_dir).unwrap();
    let link_out = world.dir.join("out-link");
    std::os::unix::fs::symlink(&real_target_dir, &link_out).unwrap();
    let res_2 = std::process::Command::new(&bin)
        .args([
            "build",
            "--plan",
            real_plan.to_str().unwrap(),
            "--out",
            link_out.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!res_2.status.success(), "cgsz-own followed symlinked --out");

    // 3. Pre-planted symlink `result.json` inside real `--out` must fail and never overwrite outside target.
    let out_3 = world.dir.join("out-3");
    std::fs::create_dir_all(&out_3).unwrap();
    let outside_secret = world.dir.join("outside.txt");
    std::fs::write(&outside_secret, b"keep").unwrap();
    std::os::unix::fs::symlink(&outside_secret, out_3.join("result.json")).unwrap();
    let res_3 = std::process::Command::new(&bin)
        .args([
            "build",
            "--plan",
            real_plan.to_str().unwrap(),
            "--out",
            out_3.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        !res_3.status.success(),
        "cgsz-own followed symlinked result.json"
    );
    assert_eq!(std::fs::read(&outside_secret).unwrap(), b"keep");
}
