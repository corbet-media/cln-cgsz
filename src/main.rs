//! The `cgsz` command line: `run` and `declaration` via `cgs::cli::run_generator`,
//! root store/workflow commands via `cgs::cli::run_root`, `schema`, and `sheet`.

#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use cgsz::generator::Zounds;

fn print_usage() {
    eprintln!(
        "usage: cgsz <command> [options]

generator commands:
  declaration
  run --order <file> --store <dir> --door <bundle>
  schema [--write | --check | <kind>]
  sheet --out <file.png>

store & workflow commands (forwarded to cgs):
  info | read | list | find | parts | note | offer | pick | plan | send | approve | manifest | reasons | convert | propose | conform"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["-h"] | ["--help"] | ["help"] => {
            print_usage();
            ExitCode::SUCCESS
        }
        ["sheet", "--out", out] => match cgsz::sheet::draw(Path::new(out)) {
            Ok(list) => {
                print!("{list}");
                ExitCode::SUCCESS
            }
            Err(refusal) => {
                eprintln!("{}", refusal.reason);
                ExitCode::FAILURE
            }
        },
        ["sheet", ..] => {
            eprintln!("usage: cgsz sheet --out <file.png>");
            ExitCode::from(2)
        }
        ["schema", "--write"] => {
            if let Err(e) = std::fs::create_dir_all("schema") {
                eprintln!("schema: {e}");
                return ExitCode::FAILURE;
            }
            for (name, text) in cgsz::brief::schema_files() {
                let path = Path::new("schema").join(name);
                if let Err(e) = std::fs::write(&path, text) {
                    eprintln!("{}: {e}", path.display());
                    return ExitCode::FAILURE;
                }
            }
            ExitCode::SUCCESS
        }
        ["schema", "--check"] => {
            for (name, expected) in cgsz::brief::schema_files() {
                let path = Path::new("schema").join(name);
                match std::fs::read_to_string(&path) {
                    Ok(actual) if actual == expected => {}
                    Ok(_) => {
                        eprintln!("stale schema: {}", path.display());
                        return ExitCode::from(3);
                    }
                    Err(e) => {
                        eprintln!("{}: {e}", path.display());
                        return ExitCode::FAILURE;
                    }
                }
            }
            ExitCode::SUCCESS
        }
        ["schema", kind] => match cgsz::brief::schema_for(kind) {
            Ok(val) => {
                println!("{val:#}");
                ExitCode::SUCCESS
            }
            Err(r) => {
                eprintln!("{}", serde_json::to_string(&r).unwrap_or(r.reason));
                ExitCode::FAILURE
            }
        },
        ["schema", ..] => {
            eprintln!("usage: cgsz schema [--write | --check | <kind>]");
            ExitCode::from(2)
        }
        [
            "info" | "read" | "list" | "find" | "parts" | "note" | "offer" | "pick" | "plan"
            | "send" | "approve" | "manifest" | "reasons" | "convert" | "propose" | "conform",
            ..,
        ] => ExitCode::from(cgs::cli::run_root(
            &args,
            &mut std::io::stdout(),
            &mut std::io::stderr(),
        )),
        _ => cgs::cli::main(Zounds),
    }
}
