use std::path::Path;
use std::process::Command;

use cgs::middle::conform::{GeneratorRun, conform_generator};

#[test]
fn conform_generator_passes_twenty_plus_ordinary_orders() {
    let bin = env!("CARGO_BIN_EXE_cgsz");
    let orders_dir = Path::new("orders");
    let door_path = Path::new("tests/it/fixtures/door.json");

    let count = std::fs::read_dir(orders_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .count();
    assert!(
        count >= 20,
        "expected >= 20 orders in orders/, found {count}"
    );

    let findings = conform_generator(&GeneratorRun {
        program: Path::new(bin),
        orders: orders_dir,
        door: door_path,
        pieces: None,
        clients: None,
        campaigns: None,
        routes: None,
        cai: None,
        tools: Some(Path::new("tools")),
    })
    .unwrap();
    assert!(
        findings.is_empty(),
        "cgs conform --generator findings: {findings:#?}"
    );

    let out = Command::new(bin)
        .args([
            "conform",
            "--generator",
            bin,
            "--door",
            door_path.to_str().unwrap(),
            "--tools",
            "tools",
            orders_dir.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "cgsz conform failed:\n{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
