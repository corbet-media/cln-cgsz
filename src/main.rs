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
        ["schema", what] => cgs::cli::schema_command(what, cgsz::brief::schema_files, |kind| {
            cgsz::brief::schema_for(kind).map_err(|r| serde_json::to_string(&r).unwrap_or(r.reason))
        }),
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
