//! gclint: lint 3-axis milling G-code against a machine profile.

mod arc;
mod check;
mod lex;
mod profile;
mod rules;
mod state;

use std::env;
use std::fs;
use std::process::ExitCode;

use profile::Profile;
use rules::{Finding, Severity};

const CLEAN: &str = include_str!("../samples/clean.nc");
const PLANTED: &str = include_str!("../samples/planted.nc");
const DEMO_PROFILE: &str = include_str!("../samples/demo_mill.profile");

const USAGE: &str = "usage:
  gclint check FILE.nc --profile PROFILE.txt [--format text|json] [--min-severity info|warning|error]
  gclint profile PROFILE.txt
  gclint rules
  gclint demo";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("check") => cmd_check(&args[1..]),
        Some("profile") => cmd_profile(&args[1..]),
        Some("rules") => cmd_rules(),
        Some("demo") => cmd_demo(),
        _ => usage_error("give a command"),
    };
    ExitCode::from(code)
}

/// Print the message and the usage text. Exit code 2.
fn usage_error(msg: &str) -> u8 {
    eprintln!("gclint: {msg}\n{USAGE}");
    2
}

fn load_profile(path: &str) -> Result<Profile, String> {
    let text = fs::read_to_string(path)
        .map_err(|e| format!("GC100 error    cannot read profile {path}: {e}"))?;
    profile::parse(&text)
}

/// Exit code 1 when a warning or an error is in the list, else 0.
fn exit_code(findings: &[Finding]) -> u8 {
    u8::from(findings.iter().any(|f| f.severity >= Severity::Warning))
}

fn cmd_check(args: &[String]) -> u8 {
    let mut file: Option<&str> = None;
    let mut profile_path: Option<&str> = None;
    let mut json = false;
    let mut min = Severity::Info;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if a == "--profile" || a == "--format" || a == "--min-severity" {
            let Some(v) = args.get(i + 1) else {
                return usage_error(&format!("{a} needs a value"));
            };
            let v = v.as_str();
            if a == "--profile" {
                profile_path = Some(v);
            } else if a == "--format" {
                match v {
                    "text" => json = false,
                    "json" => json = true,
                    _ => return usage_error(&format!("unknown format '{v}'")),
                }
            } else {
                match Severity::parse(v) {
                    Some(s) => min = s,
                    None => return usage_error(&format!("unknown severity '{v}'")),
                }
            }
            i += 2;
        } else if a.starts_with("--") {
            return usage_error(&format!("unknown option {a}"));
        } else if file.is_some() {
            return usage_error("give only one program file");
        } else {
            file = Some(a);
            i += 1;
        }
    }
    let (Some(file), Some(profile_path)) = (file, profile_path) else {
        return usage_error("check needs FILE.nc and --profile PROFILE.txt");
    };

    let program = match fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("gclint: cannot read {file}: {e}");
            return 2;
        }
    };
    let profile = match load_profile(profile_path) {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("{msg}");
            return 2;
        }
    };
    let findings: Vec<Finding> = check::check(&program, &profile)
        .into_iter()
        .filter(|f| f.severity >= min)
        .collect();
    if json {
        println!("{}", rules::to_json(file, profile_path, &findings));
    } else {
        print!("{}", rules::text_report(&findings));
    }
    exit_code(&findings)
}

fn cmd_profile(args: &[String]) -> u8 {
    let [path] = args else {
        return usage_error("profile needs one PROFILE.txt file");
    };
    match load_profile(path) {
        Ok(p) => {
            for line in p.describe() {
                println!("{line}");
            }
            0
        }
        Err(msg) => {
            println!("{msg}");
            2
        }
    }
}

fn cmd_rules() -> u8 {
    for line in rules::table() {
        println!("{line}");
    }
    0
}

/// Check the built-in samples and print both reports. The demo always exits 0.
fn cmd_demo() -> u8 {
    let profile = match profile::parse(DEMO_PROFILE) {
        Ok(p) => p,
        Err(msg) => {
            eprintln!("{msg}");
            return 2;
        }
    };
    for (name, text) in [("clean.nc", CLEAN), ("planted.nc", PLANTED)] {
        println!("== {name} ==");
        print!("{}", rules::text_report(&check::check(text, &profile)));
        println!();
    }
    0
}
