//! `cgsz-own`: built-in sound tool binary answering `facts` and `build --plan <file> --out <dir>`
//! over the shared `cgsz` library.

#![forbid(unsafe_code)]

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};

use cgs::tools::{ToolFacts, ToolSpec};
use cgs::{Refusal, Result};
use cgsz::plan::{ZoundsPlan, render_plan};

const TOOL_NAME: &str = "own";
const OWN_TOOL_TOML: &str = include_str!("tool.toml");

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "x86",
        target_arch = "riscv64",
        target_arch = "riscv32",
        target_arch = "loongarch64",
        target_arch = "s390x"
    )
))]
const O_NOFOLLOW: i32 = 0o0400000;
#[cfg(all(target_os = "linux", any(target_arch = "aarch64", target_arch = "arm")))]
const O_NOFOLLOW: i32 = 0o0100000;
#[cfg(any(
    target_os = "macos",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
const O_NOFOLLOW: i32 = 0x0100;

#[cfg(target_os = "linux")]
const O_NONBLOCK: i32 = 0o0004000;
#[cfg(any(
    target_os = "macos",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
const O_NONBLOCK: i32 = 0x0004;

#[cfg(target_os = "linux")]
const ELOOP: i32 = 40;
#[cfg(any(
    target_os = "macos",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd"
))]
const ELOOP: i32 = 62;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(refusal) => {
            if let Ok(json) = serde_json::to_string(&refusal) {
                eprintln!("{json}");
            } else {
                eprintln!("{refusal}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("facts") if args.len() == 1 => {
            let spec = ToolSpec::from_toml(OWN_TOOL_TOML, Some(TOOL_NAME))?;
            let facts = ToolFacts {
                name: spec.name,
                version: spec.version,
                extra: Default::default(),
            };
            let json = serde_json::to_string_pretty(&facts)
                .map_err(|e| Refusal::unavailable(format!("cannot serialize facts: {e}")))?;
            println!("{json}");
            Ok(())
        }
        Some("build") => {
            let (plan_path, out_dir) = parse_build_args(&args[1..])?;
            build_command(&plan_path, &out_dir)
        }
        _ => Err(Refusal::invalid(
            "usage: cgsz-own <facts | build --plan <plan.json> --out <dir>>",
        )),
    }
}

fn parse_build_args(args: &[String]) -> Result<(PathBuf, PathBuf)> {
    let mut plan = None;
    let mut out = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--plan" if i + 1 < args.len() => {
                plan = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            other => {
                return Err(Refusal::invalid(format!(
                    "unknown cgsz-own argument {other:?}"
                )));
            }
        }
    }
    match (plan, out) {
        (Some(p), Some(o)) => Ok((p, o)),
        _ => Err(Refusal::invalid(
            "usage: cgsz-own build --plan <plan.json> --out <dir>",
        )),
    }
}

fn read_plan_no_link(plan_path: &Path) -> Result<Vec<u8>> {
    match std::fs::symlink_metadata(plan_path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(Refusal::conflict(format!(
                "{}: plan path must not be a symbolic link",
                plan_path.display()
            )));
        }
        Ok(meta) if !meta.is_file() => {
            return Err(Refusal::invalid(format!(
                "{}: plan path must be a regular file",
                plan_path.display()
            )));
        }
        Ok(_) => {}
        Err(e) => {
            return Err(Refusal::invalid(format!(
                "cannot read {}: {e}",
                plan_path.display()
            )));
        }
    }
    #[cfg(unix)]
    let mut file = {
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut open = std::fs::OpenOptions::new();
        open.read(true).custom_flags(O_NOFOLLOW | O_NONBLOCK);
        match open.open(plan_path) {
            Ok(f) => f,
            Err(e)
                if e.raw_os_error() == Some(ELOOP)
                    || std::fs::symlink_metadata(plan_path)
                        .is_ok_and(|m| m.file_type().is_symlink()) =>
            {
                return Err(Refusal::conflict(format!(
                    "{}: plan path must not be a symbolic link",
                    plan_path.display()
                )));
            }
            Err(e) => {
                return Err(Refusal::invalid(format!(
                    "cannot read {}: {e}",
                    plan_path.display()
                )));
            }
        }
    };
    #[cfg(not(unix))]
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .open(plan_path)
        .map_err(|e| Refusal::invalid(format!("cannot read {}: {e}", plan_path.display())))?;
    let meta = file
        .metadata()
        .map_err(|e| Refusal::invalid(format!("cannot stat {}: {e}", plan_path.display())))?;
    if !meta.is_file() {
        return Err(Refusal::conflict(format!(
            "{}: plan path must be a regular file",
            plan_path.display()
        )));
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)
        .map_err(|e| Refusal::invalid(format!("cannot read {}: {e}", plan_path.display())))?;
    Ok(buf)
}

fn ensure_dir_no_link(dir: &Path, is_target: bool) -> Result<()> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if is_target || !matches!(dir.to_str(), Some("/tmp" | "/var")) {
                return Err(Refusal::conflict(format!(
                    "{}: output path must not be a symbolic link",
                    dir.display()
                )));
            }
            Ok(())
        }
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => Err(Refusal::conflict(format!(
            "{}: output path is not a directory",
            dir.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if let Some(parent) = dir.parent().filter(|p| !p.as_os_str().is_empty()) {
                ensure_dir_no_link(parent, false)?;
            }
            match std::fs::create_dir(dir) {
                Ok(()) => Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                    let meta = std::fs::symlink_metadata(dir)
                        .map_err(|se| Refusal::unavailable(format!("{}: {se}", dir.display())))?;
                    if meta.file_type().is_symlink() || !meta.is_dir() {
                        return Err(Refusal::conflict(format!(
                            "{}: output path must be a real directory",
                            dir.display()
                        )));
                    }
                    Ok(())
                }
                Err(err) => Err(Refusal::unavailable(format!("{}: {err}", dir.display()))),
            }
        }
        Err(e) => Err(Refusal::unavailable(format!("{}: {e}", dir.display()))),
    }
}

fn write_file_no_link(out_dir: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    if Path::new(name)
        .components()
        .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(Refusal::invalid(format!(
            "invalid output relative filename {name:?}"
        )));
    }
    let dst = out_dir.join(name);
    if let Some(parent) = dst.parent()
        && parent != out_dir
    {
        ensure_dir_no_link(parent, false)?;
    }
    match std::fs::symlink_metadata(&dst) {
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
            return Err(Refusal::conflict(format!(
                "{}: target output file must not be a symbolic link",
                dst.display()
            )));
        }
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(Refusal::unavailable(format!("stat {name}: {e}"))),
    }
    let tmp = loop {
        let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let cand = out_dir.join(format!(".tmp-{}-{n}", std::process::id()));
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            open.custom_flags(O_NOFOLLOW).mode(0o644);
        }
        match open.open(&cand) {
            Ok(mut file) => {
                if let Err(e) = file.write_all(bytes).and_then(|()| file.flush()) {
                    let _ = std::fs::remove_file(&cand);
                    return Err(Refusal::unavailable(format!("write {name}: {e}")));
                }
                break cand;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(Refusal::unavailable(format!("create {name}: {e}"))),
        }
    };
    if std::fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_symlink() || !m.is_file()) {
        let _ = std::fs::remove_file(&tmp);
        return Err(Refusal::conflict(format!(
            "{}: target output file must not be a symbolic link",
            dst.display()
        )));
    }
    if let Err(e) = std::fs::rename(&tmp, &dst) {
        let _ = std::fs::remove_file(&tmp);
        return Err(Refusal::unavailable(format!("rename {name}: {e}")));
    }
    Ok(())
}

fn build_command(plan_path: &Path, out_dir: &Path) -> Result<()> {
    let plan_bytes = read_plan_no_link(plan_path)?;
    let plan: ZoundsPlan = serde_json::from_slice(&plan_bytes)
        .map_err(|e| Refusal::invalid(format!("invalid zounds plan JSON: {e}")))?;
    let rendered = render_plan(&plan)?;

    ensure_dir_no_link(out_dir, true)?;
    for (rel, bytes) in &rendered.wavs {
        write_file_no_link(out_dir, rel, bytes)?;
    }
    write_file_no_link(out_dir, &rendered.result.sheet_path, &rendered.sheet_png)?;

    let result_bytes = serde_json::to_vec_pretty(&rendered.result)
        .map_err(|e| Refusal::unavailable(format!("cannot serialize result.json: {e}")))?;
    write_file_no_link(out_dir, "result.json", &result_bytes)?;
    Ok(())
}
