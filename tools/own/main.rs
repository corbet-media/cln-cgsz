//! `cgsz-own`: built-in sound tool binary answering `facts` and `build --plan <file> --out <dir>`
//! over the shared `cgsz` library.

#![forbid(unsafe_code)]

use cgs::tools::program::Out;
use cgs::{Refusal, Result};
use cgsz::plan::{ZoundsPlan, render_plan};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    cgs::tools::program::main("cgsz-own", include_str!("tool.toml"), build)
}

fn build(plan: &[u8], _: &Path, out: &mut Out<'_>) -> Result<()> {
    let plan: ZoundsPlan = serde_json::from_slice(plan)
        .map_err(|e| Refusal::invalid(format!("invalid zounds plan JSON: {e}")))?;
    let rendered = render_plan(&plan)?;

    for (rel, bytes) in &rendered.wavs {
        out.write(rel, bytes)?;
    }
    out.write(&rendered.result.sheet_path, &rendered.sheet_png)?;

    out.result(&rendered.result)
}
