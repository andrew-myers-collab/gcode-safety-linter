//! Run the built gclint binary on the samples.

use std::process::Command;

/// Expected (line, rule ID) list for samples/planted.nc, in line order.
const PLANTED: [(usize, &str); 15] = [
    (10, "GC011"),
    (11, "GC010"),
    (13, "GC012"),
    (16, "GC014"),
    (19, "GC020"),
    (20, "GC021"),
    (22, "GC030"),
    (25, "GC061"),
    (26, "GC062"),
    (30, "GC041"),
    (35, "GC042"),
    (37, "GC043"),
    (38, "GC045"),
    (39, "GC090"),
    (40, "GC040"),
];

const PROFILE: &str = "samples/demo_mill.profile";

/// Run gclint from the crate folder. Returns (exit code, stdout, stderr).
fn gclint(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_gclint"))
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("gclint did not start");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// (line, ID) pairs from the text report.
fn pairs(stdout: &str) -> Vec<(usize, String)> {
    stdout
        .lines()
        .filter(|l| l.starts_with("GC"))
        .map(|l| {
            let p: Vec<&str> = l.split_whitespace().collect();
            (p[3].parse().unwrap(), p[0].to_string())
        })
        .collect()
}

#[test]
fn clean_sample_exits_0_with_no_findings() {
    let (code, out, err) = gclint(&["check", "samples/clean.nc", "--profile", PROFILE]);
    assert_eq!(code, 0, "stdout: {out}\nstderr: {err}");
    assert_eq!(out.trim(), "0 finding(s): 0 error(s), 0 warning(s), 0 info");
}

#[test]
fn planted_sample_exits_1_with_the_exact_list() {
    let (code, out, _) = gclint(&["check", "samples/planted.nc", "--profile", PROFILE]);
    assert_eq!(code, 1, "stdout: {out}");
    let want: Vec<(usize, String)> = PLANTED.iter().map(|(n, id)| (*n, id.to_string())).collect();
    assert_eq!(pairs(&out), want, "stdout: {out}");
    assert!(out.contains("15 finding(s): 9 error(s), 5 warning(s), 1 info"));
}

#[test]
fn bad_profile_exits_2_with_gc100() {
    let (code, _, err) = gclint(&["check", "samples/clean.nc", "--profile", "samples/bad.profile"]);
    assert_eq!(code, 2);
    assert!(err.contains("GC100"));
    assert!(err.contains("unknown key 'spindle_max'"));
    assert!(err.contains("x_min >= x_max"));
    let (code, out, _) = gclint(&["profile", "samples/bad.profile"]);
    assert_eq!(code, 2);
    assert!(out.contains("GC100"));
    let (code, out, _) = gclint(&["profile", PROFILE]);
    assert_eq!(code, 0);
    assert!(out.contains("safe_z = 5"));
    let (code, _, _) = gclint(&["check", "samples/no-such-file.nc", "--profile", PROFILE]);
    assert_eq!(code, 2);
    let (code, _, _) = gclint(&["check", "samples/clean.nc"]);
    assert_eq!(code, 2);
}

#[test]
fn json_report_shape() {
    let (code, out, _) = gclint(&["check", "--format", "json", "samples/planted.nc", "--profile", PROFILE]);
    assert_eq!(code, 1);
    let j = out.trim();
    assert!(j.starts_with(
        "{\"file\":\"samples/planted.nc\",\"profile\":\"samples/demo_mill.profile\",\"findings\":["
    ));
    assert!(j.ends_with("],\"counts\":{\"error\":9,\"warning\":5,\"info\":1}}"));
    assert_eq!(j.matches("{\"id\":").count(), 15);
    assert!(j.contains("{\"id\":\"GC020\",\"severity\":\"error\",\"line\":19,\"message\":\"rapid move in XY below safe Z (Z=2.000 < 5.000)\"}"));
    assert_eq!(j.matches('{').count(), j.matches('}').count());
}

#[test]
fn min_severity_error_hides_warnings_and_info() {
    let (code, out, _) = gclint(&[
        "check",
        "samples/planted.nc",
        "--profile",
        PROFILE,
        "--min-severity",
        "error",
    ]);
    assert_eq!(code, 1);
    let got = pairs(&out);
    assert_eq!(got.len(), 9);
    assert!(out.lines().filter(|l| l.starts_with("GC")).all(|l| l.contains(" error ")));
    assert!(out.contains("9 finding(s): 9 error(s), 0 warning(s), 0 info"));
}

#[test]
fn demo_and_rules_run() {
    let (code, out, _) = gclint(&["demo"]);
    assert_eq!(code, 0);
    assert!(out.contains("== clean.nc ==\n0 finding(s)"));
    assert!(out.contains("== planted.nc =="));
    let (code, out, _) = gclint(&["rules"]);
    assert_eq!(code, 0);
    assert_eq!(out.lines().count(), 27);
}
