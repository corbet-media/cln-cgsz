//! Optional integration test against the real `cds door` binary when env vars are set.

use std::collections::BTreeMap;
use std::path::PathBuf;

use cgs::door::CommandDoor;
use cgs::kit;
use cgs::store::OrderState;
use cgsz::brief::{KIND_EFFECT, KIND_JINGLE};
use cgsz::generator::Zounds;
use serde_json::json;

use crate::common::{World, make_order};

fn env_path(primary: &str, alias: &str) -> Option<PathBuf> {
    std::env::var_os(primary)
        .or_else(|| std::env::var_os(alias))
        .map(PathBuf::from)
}

#[test]
fn real_cds_door_runs_effect_and_jingle_orders() {
    let Some(cds_bin) = env_path("CDS_BIN", "CGS_CDS_BIN") else {
        eprintln!(
            "skipping real_cds_door_runs_effect_and_jingle_orders: CDS_BIN / CGS_CDS_BIN is not set"
        );
        return;
    };
    let Some(pieces_dir) = env_path("CDS_PIECES", "CGS_CDS_PIECES") else {
        eprintln!(
            "skipping real_cds_door_runs_effect_and_jingle_orders: CDS_PIECES / CGS_CDS_PIECES is not set"
        );
        return;
    };
    if !cds_bin.is_file() || !pieces_dir.is_dir() {
        eprintln!(
            "skipping real_cds_door_runs_effect_and_jingle_orders: cds binary ({}) or pieces ({}) absent",
            cds_bin.display(),
            pieces_dir.display()
        );
        return;
    }

    let door = CommandDoor::new(&cds_bin).with_pieces(&pieces_dir);
    let world = World::new("real-cds-door");
    let rights = json!({
        "holder": "House",
        "license": "CC-BY-4.0",
        "territories": ["001"],
        "audience": "general"
    });

    let mut eff_ord = make_order(
        KIND_EFFECT,
        json!({
            "title": "Real door wood hit",
            "event": "hit",
            "material": "wood",
            "takes": 2,
            "rights": rights
        }),
    );
    eff_ord.entries = BTreeMap::new();
    let eff_out = kit::run(&Zounds, &eff_ord, &world.env(&eff_ord, &door)).unwrap();
    assert_eq!(eff_out.state, OrderState::Made, "{:?}", eff_out.reasons);

    let mut jing_ord = make_order(
        KIND_JINGLE,
        json!({
            "title": "Real door opener mark",
            "mood": "bright",
            "tempo": 112,
            "seconds": 2.4,
            "key": "D major",
            "voice": "marimba",
            "rights": rights
        }),
    );
    jing_ord.entries = BTreeMap::new();
    let jing_out = kit::run(&Zounds, &jing_ord, &world.env(&jing_ord, &door)).unwrap();
    assert_eq!(jing_out.state, OrderState::Made, "{:?}", jing_out.reasons);
}
