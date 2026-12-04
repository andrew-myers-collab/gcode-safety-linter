//! Run a program line by line, track the modal state, and apply the rules.

use crate::arc;
use crate::lex::{self, Word};
use crate::profile::{Profile, Units};
use crate::rules::{self, Finding};
use crate::state::{Comp, Distance, Motion, Spindle, State};

/// Small margin for float compares, in profile units.
const EPS: f64 = 1e-9;

const G_SUPPORTED: &[i64] = &[
    0, 1, 2, 3, 4, 17, 20, 21, 40, 41, 42, 43, 49, 54, 80, 81, 82, 83, 90, 91, 94,
];
const M_SUPPORTED: &[i64] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 30];

/// Check a program. Findings are sorted by line.
pub fn check(text: &str, profile: &Profile) -> Vec<Finding> {
    run(text, profile).0
}

/// Check a program and also return the final state.
pub fn run(text: &str, profile: &Profile) -> (Vec<Finding>, State) {
    let mut c = Checker {
        st: State::new(profile.units),
        p: profile.clone(),
        out: Vec::new(),
        seen090: Vec::new(),
        first_motion: true,
        warned031: false,
        ended: false,
    };
    for (idx, raw) in text.lines().enumerate() {
        c.line(idx + 1, raw);
        if c.ended {
            break;
        }
    }
    if !c.ended {
        let last = text.lines().count();
        c.add("GC040", last, "no M2 or M30 at the end of the program".to_string());
        c.end_checks(last, "program end");
    }
    c.out.sort_by_key(|f| f.line);
    (c.out, c.st)
}

/// Value of the first word with this letter.
fn word(words: &[Word], letter: char) -> Option<f64> {
    words.iter().find(|w| w.letter == letter).map(|w| w.value)
}

struct Checker {
    st: State,
    p: Profile,
    out: Vec<Finding>,
    /// GC090 kinds already reported.
    seen090: Vec<&'static str>,
    first_motion: bool,
    warned031: bool,
    ended: bool,
}

impl Checker {
    /// Add a finding. Each rule fires once per line.
    fn add(&mut self, id: &'static str, line: usize, message: String) {
        if self.out.iter().any(|f| f.id == id && f.line == line) {
            return;
        }
        self.out.push(Finding {
            id,
            severity: rules::severity(id),
            line,
            message,
        });
    }

    /// GC090: report each unsupported kind once.
    fn info090(&mut self, line: usize, kind: &'static str) {
        if self.seen090.contains(&kind) {
            return;
        }
        self.seen090.push(kind);
        self.add(
            "GC090",
            line,
            format!("{kind} is not supported; envelope checks may be wrong from this line on"),
        );
    }

    fn line(&mut self, n: usize, raw: &str) {
        let lx = lex::lex_line(raw);
        for &kind in &lx.unsupported {
            self.info090(n, kind);
        }
        let had_errors = !lx.errors.is_empty();
        for (id, msg) in lx.errors {
            self.add(id, n, msg);
        }
        // A line with a syntax error does not run.
        if had_errors || lx.words.is_empty() {
            return;
        }
        self.exec(n, &lx.words);
    }

    /// Run one line in this order: units and distance, F S T, M6, spindle,
    /// coolant, G40-G49, motion, program end.
    fn exec(&mut self, n: usize, words: &[Word]) {
        let mut gs: Vec<i64> = Vec::new();
        let mut ms: Vec<i64> = Vec::new();
        for w in words {
            if w.letter != 'G' && w.letter != 'M' {
                continue;
            }
            match (w.letter == 'G', lex::code_number(w.value)) {
                (true, Some(c)) if G_SUPPORTED.contains(&c) => gs.push(c),
                (true, Some(18..=19)) => self.info090(n, "G18/G19 plane selection"),
                (true, Some(93 | 95)) => self.info090(n, "G93/G95 feed mode"),
                (true, Some(55..=59)) => self.info090(n, "work offset G55 to G59"),
                (false, Some(c)) if M_SUPPORTED.contains(&c) => ms.push(c),
                (false, Some(98)) => self.info090(n, "M98 subprogram call"),
                _ => {
                    let code = &w.text;
                    self.add("GC002", n, format!("{code} is not in the supported code list"));
                }
            }
        }
        let has_g = |c: i64| gs.contains(&c);
        let has_m = |c: i64| ms.contains(&c);

        // 1. Units and distance mode.
        if has_g(20) {
            self.st.units = Units::Inch;
            self.st.units_set = true;
        }
        if has_g(21) {
            self.st.units = Units::Mm;
            self.st.units_set = true;
        }
        if has_g(90) {
            self.st.distance = Distance::Absolute;
            self.st.distance_set = true;
        }
        if has_g(91) {
            self.st.distance = Distance::Incremental;
            self.st.distance_set = true;
        }
        let k = self.st.scale(self.p.units);

        // 2. F, S, T (and D).
        if let Some(f) = word(words, 'F') {
            let feed = f * k;
            let max = self.p.max_feed;
            if feed > max + EPS {
                self.add("GC010", n, format!("feed {feed:.3} is above max_feed {max:.3}"));
            }
            self.st.f = Some(feed);
        }
        if let Some(s) = word(words, 'S') {
            let max = self.p.max_spindle;
            if s > max + EPS {
                self.add("GC012", n, format!("spindle speed S{s} is above max_spindle {max}"));
            }
            self.st.s = Some(s);
        }
        if let Some(t) = word(words, 'T') {
            let (lo, hi) = (self.p.tool_min, self.p.tool_max);
            if t.fract() != 0.0 || !(lo..=hi).contains(&t) {
                self.add("GC045", n, format!("tool T{t} is outside the tool range {lo}-{hi}"));
            }
            self.st.tool_next = Some(t);
        }
        if word(words, 'D').is_some() {
            self.st.d_set = true;
        }

        // 3. Tool change.
        if has_m(6) {
            self.tool_change(n);
        }

        // 4. Spindle.
        if has_m(3) || has_m(4) {
            self.st.spindle = if has_m(3) { Spindle::Cw } else { Spindle::Ccw };
            let min = self.p.min_spindle;
            match self.st.s {
                Some(s) if s >= min - EPS => {}
                Some(s) => self.add("GC013", n, format!("spindle on with S{s} below min_spindle {min}")),
                None => self.add("GC013", n, "spindle on with no S word".to_string()),
            }
        }
        if has_m(5) {
            self.st.spindle = Spindle::Off;
        }

        // 5. Coolant (M7, M8, M9) has no rule. Cutter compensation and tool length offset.
        if has_g(40) {
            self.st.comp = Comp::Off;
        }
        if has_g(41) || has_g(42) {
            self.st.comp = if has_g(41) { Comp::Left } else { Comp::Right };
            if !self.st.d_set {
                self.add("GC046", n, "G41/G42 with no D word on this line or before".to_string());
            }
        }
        if has_g(43) {
            self.st.tlo = true;
            if word(words, 'H').is_some() {
                self.st.h_since_m6 = true;
            }
        }
        if has_g(49) {
            self.st.tlo = false;
        }

        // 6. Motion. G4 (dwell) does not move. Motion with no axis word does nothing.
        self.set_motion(n, &gs);
        let has_axis = words.iter().any(|w| matches!(w.letter, 'X' | 'Y' | 'Z'));
        if has_axis && !has_g(4) {
            self.do_move(n, words, k);
        }

        // 7. Program end.
        if has_m(2) || has_m(30) {
            self.end_checks(n, "program end");
            self.ended = true;
        }
    }

    fn tool_change(&mut self, n: usize) {
        if self.st.spindle != Spindle::Off {
            self.add("GC043", n, "M6 with the spindle on (no M5 before it)".to_string());
        }
        if self.st.tool_next.is_none() {
            self.add("GC044", n, "M6 with no T word since the last M6".to_string());
        }
        self.end_checks(n, "M6");
        self.st.tool_loaded = self.st.tool_next;
        self.st.tool_next = None;
        self.st.h_since_m6 = false;
        self.st.m6_pending = true;
    }

    /// GC041 and GC042 checks at M6 and at program end.
    fn end_checks(&mut self, n: usize, at: &str) {
        if self.st.comp != Comp::Off {
            self.add("GC041", n, format!("cutter compensation G41/G42 still active at {at}"));
        }
        if self.st.cycle_active {
            self.add("GC042", n, format!("canned cycle still active at {at} (no G80)"));
        }
    }

    fn set_motion(&mut self, n: usize, gs: &[i64]) {
        for &c in gs {
            let m = match c {
                0 => Motion::Rapid,
                1 => Motion::Feed,
                2 => Motion::ArcCw,
                3 => Motion::ArcCcw,
                80 => Motion::Idle,
                81..=83 => Motion::Cycle,
                _ => continue,
            };
            if self.st.cycle_active && m != Motion::Cycle {
                if c <= 1 {
                    self.add("GC042", n, format!("canned cycle still active before G{c} (no G80)"));
                }
                self.st.cycle_active = false;
                self.st.r_plane = None;
                self.st.cycle_z = None;
            }
            if m == Motion::Cycle {
                self.st.cycle_active = true;
            }
            self.st.motion = m;
        }
    }

    fn do_move(&mut self, n: usize, words: &[Word], k: f64) {
        let motion = self.st.motion;
        if motion == Motion::Idle {
            return;
        }
        if self.first_motion {
            self.first_motion = false;
            if !self.st.units_set {
                let u = self.p.units.name();
                self.add("GC050", n, format!("no G20 or G21 before the first motion ({u} assumed)"));
            }
            if !self.st.distance_set {
                self.add("GC051", n, "no G90 or G91 before the first motion (G90 assumed)".to_string());
            }
        }

        let absolute = self.st.distance == Distance::Absolute;
        let start = self.st.pos;
        let start_known = self.st.known;
        let mut end = start;
        let mut known = start_known;
        for (a, &letter) in ['X', 'Y', 'Z'].iter().enumerate() {
            // In a canned cycle the Z word is the hole bottom, not the end point.
            if motion == Motion::Cycle && a == 2 {
                continue;
            }
            let Some(v) = word(words, letter) else {
                continue;
            };
            if absolute {
                end[a] = v * k;
                known[a] = true;
            } else {
                end[a] = start[a] + v * k;
                if !start_known[a] && !self.warned031 {
                    self.warned031 = true;
                    self.add(
                        "GC031",
                        n,
                        format!("incremental {letter} move before any absolute {letter} position"),
                    );
                }
            }
        }
        let xy_moves = (0..2).any(|a| (end[a] - start[a]).abs() > EPS || known[a] != start_known[a]);

        let safe = self.p.safe_z;
        let mut extra_xy: Vec<[f64; 2]> = Vec::new();
        let mut extra_z: Option<f64> = None;
        match motion {
            Motion::Rapid => {
                if xy_moves {
                    let mut low: Option<f64> = None;
                    if start_known[2] && start[2] < safe - EPS {
                        low = Some(start[2]);
                    }
                    if known[2] && end[2] < safe - EPS {
                        low = Some(low.map_or(end[2], |z| z.min(end[2])));
                    }
                    if let Some(z) = low {
                        self.add(
                            "GC020",
                            n,
                            format!("rapid move in XY below safe Z (Z={z:.3} < {safe:.3})"),
                        );
                    }
                }
                if word(words, 'Z').is_some() && known[2] && end[2] < safe - EPS {
                    let z = end[2];
                    self.add(
                        "GC021",
                        n,
                        format!("rapid move ends below safe Z (Z={z:.3} < {safe:.3})"),
                    );
                }
            }
            Motion::Feed | Motion::ArcCw | Motion::ArcCcw => {
                let feed_ok = matches!(self.st.f, Some(f) if f > EPS);
                if !feed_ok {
                    self.add("GC011", n, "G1/G2/G3 move with F unset or F = 0".to_string());
                }
                if self.st.spindle == Spindle::Off {
                    self.add("GC014", n, "G1/G2/G3 move with the spindle off".to_string());
                }
                if self.st.m6_pending {
                    self.st.m6_pending = false;
                    if !(self.st.tlo && self.st.h_since_m6) {
                        let tool = match self.st.tool_loaded {
                            Some(t) => format!("T{t}"),
                            None => "no tool".to_string(),
                        };
                        self.add(
                            "GC047",
                            n,
                            format!("first cutting move after M6 ({tool}) with no G43 H since that M6"),
                        );
                    }
                }
                if motion != Motion::Feed {
                    extra_xy = self.arc(n, words, k, start, end);
                }
            }
            Motion::Cycle => {
                // The move to X/Y happens at the current Z.
                if xy_moves && start_known[2] && start[2] < safe - EPS {
                    let z = start[2];
                    self.add(
                        "GC020",
                        n,
                        format!("rapid move in XY below safe Z (Z={z:.3} < {safe:.3})"),
                    );
                }
                if let Some(r) = word(words, 'R') {
                    self.st.r_plane = Some(if absolute { r * k } else { start[2] + r * k });
                    known[2] = absolute || start_known[2];
                }
                if let Some(z) = word(words, 'Z') {
                    let base = self.st.r_plane.unwrap_or(start[2]);
                    self.st.cycle_z = Some(if absolute { z * k } else { base + z * k });
                }
                // The drill goes to the bottom, then retracts to R.
                if let Some(r) = self.st.r_plane {
                    end[2] = r;
                }
                if known[2] {
                    extra_z = self.st.cycle_z;
                }
            }
            Motion::Idle => {}
        }

        self.envelope(n, end, known, &extra_xy, extra_z);
        self.st.pos = end;
        self.st.known = known;
    }

    /// Arc checks (GC060, GC061, GC062). Returns the axis-extreme points on the arc.
    fn arc(&mut self, n: usize, words: &[Word], k: f64, start: [f64; 3], end: [f64; 3]) -> Vec<[f64; 2]> {
        let cw = self.st.motion == Motion::ArcCw;
        let tol = if self.p.units == Units::Inch { 0.0005 } else { 0.01 };
        let s = [start[0], start[1]];
        let e = [end[0], end[1]];
        let i = word(words, 'I');
        let j = word(words, 'J');
        if i.is_some() || j.is_some() {
            let c = [s[0] + i.unwrap_or(0.0) * k, s[1] + j.unwrap_or(0.0) * k];
            let (r0, r1) = (arc::dist(s, c), arc::dist(e, c));
            if (r0 - r1).abs() > tol {
                self.add(
                    "GC061",
                    n,
                    format!("arc start radius {r0:.3} and end radius {r1:.3} differ"),
                );
            }
            return arc::extremes(s, e, c, cw);
        }
        match word(words, 'R') {
            None => {
                self.add("GC060", n, "G2/G3 with neither I/J nor R".to_string());
                Vec::new()
            }
            Some(r) if r.abs() < EPS => {
                self.add("GC060", n, "G2/G3 with R = 0".to_string());
                Vec::new()
            }
            Some(r) => match arc::center_from_r(s, e, r * k, cw, tol) {
                Ok(c) => arc::extremes(s, e, c, cw),
                Err(msg) => {
                    self.add("GC062", n, msg);
                    Vec::new()
                }
            },
        }
    }

    /// GC030: end point, arc extremes, and hole bottom must be inside the envelope.
    /// An axis whose position is not known is not checked.
    fn envelope(&mut self, n: usize, end: [f64; 3], known: [bool; 3], extra_xy: &[[f64; 2]], extra_z: Option<f64>) {
        let mut pts: Vec<(usize, f64)> = Vec::new();
        for (a, &v) in end.iter().enumerate() {
            if known[a] {
                pts.push((a, v));
            }
        }
        for p in extra_xy {
            if known[0] {
                pts.push((0, p[0]));
            }
            if known[1] {
                pts.push((1, p[1]));
            }
        }
        if let Some(z) = extra_z {
            pts.push((2, z));
        }
        let mut msgs: Vec<String> = Vec::new();
        for (a, v) in pts {
            let (lo, hi) = (self.p.min[a], self.p.max[a]);
            if !(lo - EPS..=hi + EPS).contains(&v) {
                let axis = ['X', 'Y', 'Z'][a];
                let msg = format!("{axis}={v:.3} is outside the envelope {lo:.3} to {hi:.3}");
                if !msgs.contains(&msg) {
                    msgs.push(msg);
                }
            }
        }
        if !msgs.is_empty() {
            self.add("GC030", n, msgs.join("; "));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile;
    use crate::rules::Severity;

    const HEAD: &str = "G21 G90 G17\nT1 M6\nG43 H1 G0 Z25.\nS8000 M3\n";

    fn prof() -> Profile {
        profile::parse(include_str!("../samples/demo_mill.profile")).unwrap()
    }

    fn ids(prog: &str) -> Vec<&'static str> {
        check(prog, &prof()).iter().map(|f| f.id).collect()
    }

    /// HEAD + body + M30.
    fn body(b: &str) -> Vec<&'static str> {
        ids(&format!("{HEAD}{b}\nM30\n"))
    }

    fn state(prog: &str) -> State {
        run(prog, &prof()).1
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    // ---- state and motion ----

    #[test]
    fn absolute_and_incremental() {
        let st = state("G21 G90\nG0 X10. Y20. Z30.\nG91\nG0 X5. Z-10.\n");
        assert!(near(st.pos[0], 15.0) && near(st.pos[1], 20.0) && near(st.pos[2], 20.0));
        assert_eq!(st.distance, Distance::Incremental);
    }

    #[test]
    fn inch_program_converts_to_mm() {
        let st = state("G20 G90\nG0 X1. Y2. Z3.\n");
        assert!(near(st.pos[0], 25.4) && near(st.pos[1], 50.8) && near(st.pos[2], 76.2));
        let (f, _) = run("G20 G90\nG0 X1. Y1. Z1.\nF250.\n", &prof());
        // 250 in/min = 6350 mm/min, above max_feed 5000.
        assert!(f.iter().any(|x| x.id == "GC010"));
    }

    #[test]
    fn unknown_position_is_gc031() {
        let (f, st) = run("G21 G91\nG0 X5.\nG0 X5.\n", &prof());
        assert_eq!(f.iter().filter(|x| x.id == "GC031").count(), 1);
        assert!(!st.known[0]);
        assert!(!ids("G21 G90\nG0 X5.\nG91\nG0 X5.\nM30\n").contains(&"GC031"));
    }

    #[test]
    fn g80_cancels_the_cycle() {
        let prog = format!("{HEAD}G81 X10. Y10. Z-5. R5. F100.\nG80\nG0 Z25.\nM30\n");
        let (f, st) = run(&prog, &prof());
        assert!(!st.cycle_active);
        assert_eq!(st.motion, Motion::Rapid);
        assert!(!f.iter().any(|x| x.id == "GC042"));
    }

    #[test]
    fn g40_cancels_compensation() {
        let prog = format!("{HEAD}G41 D1\nG40\nM5\nT2 M6\nM30\n");
        let (f, st) = run(&prog, &prof());
        assert_eq!(st.comp, Comp::Off);
        assert!(!f.iter().any(|x| x.id == "GC041"));
    }

    #[test]
    fn m5_stops_the_spindle() {
        assert_eq!(state(HEAD).spindle, Spindle::Cw);
        assert_eq!(state(&format!("{HEAD}M5\n")).spindle, Spindle::Off);
        assert_eq!(state("G21 G90\nS500 M4\n").spindle, Spindle::Ccw);
    }

    #[test]
    fn m6_swaps_the_tool() {
        let st = state(&format!("{HEAD}M5\nT3\nM6\n"));
        assert_eq!(st.tool_loaded, Some(3.0));
        assert_eq!(st.tool_next, None);
        assert!(st.m6_pending);
    }

    #[test]
    fn motion_mode_is_modal() {
        let st = state(&format!("{HEAD}G1 X10. F100.\nX20.\nY30.\n"));
        assert_eq!(st.motion, Motion::Feed);
        assert!(near(st.pos[0], 20.0) && near(st.pos[1], 30.0));
    }

    #[test]
    fn dwell_does_not_move() {
        let st = state(&format!("{HEAD}G0 X10. Y10.\nG4 P1. X50.\n"));
        assert!(near(st.pos[0], 10.0));
        // G4 is not modal: the next line still moves in G0.
        let st = state(&format!("{HEAD}G0 X10. Y10.\nG4 P1.\nX30.\n"));
        assert_eq!(st.motion, Motion::Rapid);
        assert!(near(st.pos[0], 30.0));
    }

    #[test]
    fn canned_cycle_retracts_to_r() {
        let prog = format!("{HEAD}G0 X10. Y10.\nG81 X20. Y20. Z-5. R3. F100.\n");
        let (f, st) = run(&prog, &prof());
        assert!(near(st.pos[2], 3.0) && near(st.pos[0], 20.0));
        assert!(st.cycle_active);
        assert_eq!(st.cycle_z, Some(-5.0));
        // R3 is below safe Z 5, so the next hole move is GC020.
        let (f2, _) = run(&format!("{prog}X30.\n"), &prof());
        assert!(!f.iter().any(|x| x.id == "GC020"));
        assert!(f2.iter().any(|x| x.id == "GC020" && x.line == 7));
    }

    // ---- rules: one firing case per rule ----

    #[test]
    fn gc010_feed_above_max() {
        assert!(body("G1 Z-1. F6000.").contains(&"GC010"));
        assert!(!body("G1 Z-1. F5000.").contains(&"GC010"));
    }

    #[test]
    fn gc011_feed_unset_or_zero() {
        assert!(body("G1 Z-1.").contains(&"GC011"));
        assert!(body("G1 Z-1. F0").contains(&"GC011"));
    }

    #[test]
    fn gc012_spindle_above_max() {
        assert!(body("S20000").contains(&"GC012"));
    }

    #[test]
    fn gc013_spindle_on_without_speed() {
        assert!(ids("G21 G90\nM3\nM30\n").contains(&"GC013"));
        assert!(ids("G21 G90\nS50 M3\nM30\n").contains(&"GC013"));
        assert!(!ids("G21 G90\nS500 M3\nM30\n").contains(&"GC013"));
    }

    #[test]
    fn gc014_feed_with_spindle_off() {
        assert!(body("M5\nG1 Z-1. F100.").contains(&"GC014"));
    }

    #[test]
    fn gc020_rapid_xy_below_safe_z() {
        let f = check(&format!("{HEAD}G0 X10. Y10.\nG1 Z2. F100.\nG0 X20.\nM30\n"), &prof());
        let hit = f.iter().find(|x| x.id == "GC020").unwrap();
        assert_eq!(hit.line, 7);
        assert_eq!(hit.message, "rapid move in XY below safe Z (Z=2.000 < 5.000)");
    }

    #[test]
    fn gc020_quiet_for_z_only_rapid() {
        let got = body("G0 X10. Y10.\nG0 Z-1.");
        assert!(!got.contains(&"GC020"));
        assert!(got.contains(&"GC021"));
    }

    #[test]
    fn gc021_rapid_plunge() {
        assert!(body("G0 X10. Y10.\nG0 Z-3.").contains(&"GC021"));
    }

    #[test]
    fn gc030_outside_envelope() {
        let f = check(&format!("{HEAD}G0 X600. Y10.\nM30\n"), &prof());
        let hit = f.iter().find(|x| x.id == "GC030").unwrap();
        assert!(hit.message.contains("X=600.000"));
    }

    #[test]
    fn gc030_quiet_on_the_boundary() {
        let got = body("G0 X500. Y300.\nG1 Z-150. F100.\nG0 Z25.\nG0 X0. Y0.");
        assert!(!got.contains(&"GC030"));
    }

    #[test]
    fn gc031_incremental_before_absolute() {
        assert!(body("G91\nG0 X10.").contains(&"GC031"));
    }

    #[test]
    fn gc040_no_program_end() {
        assert!(ids(HEAD).contains(&"GC040"));
        assert!(!body("").contains(&"GC040"));
    }

    #[test]
    fn gc041_compensation_on_at_m6() {
        assert!(body("G41 D1\nM5\nT2 M6").contains(&"GC041"));
    }

    #[test]
    fn gc042_cycle_not_cancelled() {
        assert!(body("G81 X10. Y10. Z-5. R5. F100.\nG0 Z25.").contains(&"GC042"));
        // At program end too.
        assert!(body("G81 X10. Y10. Z-5. R5. F100.").contains(&"GC042"));
    }

    #[test]
    fn gc043_m6_with_spindle_on() {
        assert!(body("T2 M6").contains(&"GC043"));
    }

    #[test]
    fn gc044_m6_without_t() {
        assert!(body("M5\nM6").contains(&"GC044"));
    }

    #[test]
    fn gc045_tool_out_of_range() {
        assert!(body("T25").contains(&"GC045"));
        assert!(!body("T20").contains(&"GC045"));
    }

    #[test]
    fn gc046_comp_without_d() {
        assert!(body("G41").contains(&"GC046"));
        assert!(!body("G41 D1\nG40").contains(&"GC046"));
    }

    #[test]
    fn gc047_no_g43_h_after_m6() {
        let prog = "G21 G90\nT1 M6\nS1000 M3\nG0 X10. Y10. Z5.\nG1 Z-1. F100.\nM30\n";
        assert!(ids(prog).contains(&"GC047"));
        assert!(!body("G0 X10. Y10.\nG1 Z-1. F100.").contains(&"GC047"));
    }

    #[test]
    fn gc050_no_units_before_motion() {
        let got = ids("G90\nG0 X10. Y10. Z25.\nM30\n");
        assert!(got.contains(&"GC050"));
        assert!(!got.contains(&"GC051"));
    }

    #[test]
    fn gc051_no_distance_mode_before_motion() {
        let got = ids("G21\nG0 X10. Y10. Z25.\nM30\n");
        assert!(got.contains(&"GC051"));
        assert!(!got.contains(&"GC050"));
    }

    #[test]
    fn gc060_arc_without_center() {
        assert!(body("G0 X10. Y10.\nG1 Z-1. F100.\nG2 X20. Y10.").contains(&"GC060"));
    }

    #[test]
    fn gc061_ij_radius_mismatch() {
        assert!(body("G0 X10. Y10.\nG1 Z-1. F100.\nG2 X30. Y10. I5. J0.").contains(&"GC061"));
    }

    #[test]
    fn gc062_r_arc_chord_too_long() {
        assert!(body("G0 X10. Y10.\nG1 Z-1. F100.\nG2 X30. Y10. R5.").contains(&"GC062"));
    }

    #[test]
    fn gc090_unsupported_feature_once_per_kind() {
        let f = check(&format!("{HEAD}G18\nG18\nM98 P100\nM30\n"), &prof());
        let hits: Vec<&Finding> = f.iter().filter(|x| x.id == "GC090").collect();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].severity, Severity::Info);
        assert!(hits[0].message.contains("envelope checks may be wrong"));
    }

    #[test]
    fn gc002_unsupported_code() {
        assert!(body("G43.1").contains(&"GC002"));
        assert!(body("M99").contains(&"GC002"));
        assert!(body("G28").contains(&"GC002"));
    }

    #[test]
    fn lines_after_m30_are_not_read() {
        assert!(ids("G21 G90\nM30\nG0 X999.\n").is_empty());
    }
}
