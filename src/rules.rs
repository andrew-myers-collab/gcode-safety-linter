//! Rule table, findings, and the text and JSON reports.

/// Finding severity. The order is used by --min-severity.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    pub fn name(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }

    pub fn parse(s: &str) -> Option<Severity> {
        match s {
            "info" => Some(Severity::Info),
            "warning" => Some(Severity::Warning),
            "error" => Some(Severity::Error),
            _ => None,
        }
    }
}

/// Rule ID, severity, and text.
pub const RULES: &[(&str, Severity, &str)] = &[
    ("GC001", Severity::Error, "bad syntax: unknown text, unclosed comment, or line over 256 characters"),
    ("GC002", Severity::Error, "G or M code not in the supported list"),
    ("GC003", Severity::Error, "duplicate word, or two codes of one modal group on a line"),
    ("GC010", Severity::Error, "F above max_feed (after unit conversion)"),
    ("GC011", Severity::Error, "G1, G2, or G3 move with F unset or F = 0"),
    ("GC012", Severity::Error, "S above max_spindle"),
    ("GC013", Severity::Warning, "spindle on (M3 or M4) with S below min_spindle or unset"),
    ("GC014", Severity::Error, "G1, G2, or G3 move with the spindle off"),
    ("GC020", Severity::Error, "G0 move that changes X or Y while the start or end Z is below safe_z"),
    ("GC021", Severity::Warning, "G0 move whose end Z is below safe_z (rapid plunge)"),
    ("GC030", Severity::Error, "end point or arc extreme outside the machine envelope"),
    ("GC031", Severity::Warning, "incremental move before any absolute move on that axis"),
    ("GC040", Severity::Warning, "no M2 or M30 at the end of the program"),
    ("GC041", Severity::Warning, "cutter compensation (G41 or G42) still active at M6 or at program end"),
    ("GC042", Severity::Warning, "canned cycle still active (no G80) at M6, at program end, or before G0 or G1"),
    ("GC043", Severity::Warning, "M6 with the spindle on (no M5 before it)"),
    ("GC044", Severity::Error, "M6 with no T word since the last M6"),
    ("GC045", Severity::Error, "T outside the profile tool range"),
    ("GC046", Severity::Warning, "G41 or G42 with no D word on that line or before"),
    ("GC047", Severity::Warning, "first G1, G2, or G3 move after M6 with no G43 H since that M6"),
    ("GC050", Severity::Warning, "no G20 or G21 before the first motion (profile units assumed)"),
    ("GC051", Severity::Warning, "no G90 or G91 before the first motion (G90 assumed)"),
    ("GC060", Severity::Error, "G2 or G3 with neither I/J nor R, or with R = 0"),
    ("GC061", Severity::Error, "I/J arc start and end radius differ by more than 0.01 mm (0.0005 inch)"),
    ("GC062", Severity::Error, "R arc whose chord is longer than 2|R|"),
    ("GC090", Severity::Info, "unsupported feature; envelope checks may be wrong from that line on"),
    ("GC100", Severity::Error, "bad machine profile: missing key, bad number, min >= max, or unknown key"),
];

/// Severity of a rule ID. An unknown ID counts as an error.
pub fn severity(id: &str) -> Severity {
    RULES
        .iter()
        .find(|r| r.0 == id)
        .map_or(Severity::Error, |r| r.1)
}

/// One finding on one program line.
#[derive(Clone, Debug)]
pub struct Finding {
    pub id: &'static str,
    pub severity: Severity,
    pub line: usize,
    pub message: String,
}

/// The rule table, one line per rule.
pub fn table() -> Vec<String> {
    RULES
        .iter()
        .map(|(id, sev, text)| format!("{id}  {:<8} {text}", sev.name()))
        .collect()
}

/// Text form: `GC020 error    line 14  message`.
pub fn text_line(f: &Finding) -> String {
    format!("{} {:<8} line {}  {}", f.id, f.severity.name(), f.line, f.message)
}

/// (errors, warnings, infos)
pub fn counts(findings: &[Finding]) -> (usize, usize, usize) {
    let n = |sev: Severity| findings.iter().filter(|f| f.severity == sev).count();
    (n(Severity::Error), n(Severity::Warning), n(Severity::Info))
}

pub fn summary(findings: &[Finding]) -> String {
    let total = findings.len();
    let (e, w, i) = counts(findings);
    format!("{total} finding(s): {e} error(s), {w} warning(s), {i} info")
}

/// Findings, one per line, then the summary line.
pub fn text_report(findings: &[Finding]) -> String {
    let mut s = String::new();
    for f in findings {
        s.push_str(&text_line(f));
        s.push('\n');
    }
    s.push_str(&summary(findings));
    s.push('\n');
    s
}

/// Escape a string for a JSON string value.
pub fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// JSON report, written by hand (no crates).
pub fn to_json(file: &str, profile: &str, findings: &[Finding]) -> String {
    let mut s = format!(
        "{{\"file\":\"{}\",\"profile\":\"{}\",\"findings\":[",
        json_escape(file),
        json_escape(profile)
    );
    for (k, f) in findings.iter().enumerate() {
        if k > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "\n  {{\"id\":\"{}\",\"severity\":\"{}\",\"line\":{},\"message\":\"{}\"}}",
            f.id,
            f.severity.name(),
            f.line,
            json_escape(&f.message)
        ));
    }
    if !findings.is_empty() {
        s.push('\n');
    }
    let (e, w, i) = counts(findings);
    s.push_str(&format!(
        "],\"counts\":{{\"error\":{e},\"warning\":{w},\"info\":{i}}}}}"
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finding() -> Finding {
        Finding {
            id: "GC020",
            severity: Severity::Error,
            line: 14,
            message: "rapid move in XY below safe Z (Z=2.000 < 5.000)".to_string(),
        }
    }

    #[test]
    fn text_line_matches_the_spec_form() {
        assert_eq!(
            text_line(&finding()),
            "GC020 error    line 14  rapid move in XY below safe Z (Z=2.000 < 5.000)"
        );
        assert_eq!(
            summary(&[finding()]),
            "1 finding(s): 1 error(s), 0 warning(s), 0 info"
        );
    }

    #[test]
    fn json_escapes_quote_backslash_and_control() {
        assert_eq!(json_escape("a\"b\\c\nd\u{1}"), "a\\\"b\\\\c\\nd\\u0001");
        let j = to_json("x\\y.nc", "p", &[finding()]);
        assert!(j.starts_with("{\"file\":\"x\\\\y.nc\",\"profile\":\"p\",\"findings\":["));
        assert!(j.ends_with("],\"counts\":{\"error\":1,\"warning\":0,\"info\":0}}"));
        assert_eq!(
            to_json("f", "p", &[]),
            "{\"file\":\"f\",\"profile\":\"p\",\"findings\":[],\"counts\":{\"error\":0,\"warning\":0,\"info\":0}}"
        );
    }

    #[test]
    fn every_rule_has_one_row() {
        assert_eq!(RULES.len(), 27);
        assert_eq!(severity("GC090"), Severity::Info);
        assert_eq!(severity("GC021"), Severity::Warning);
        assert_eq!(table().len(), 27);
    }
}
