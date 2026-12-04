//! Arc geometry in the XY plane (G17).

use std::f64::consts::{FRAC_PI_2, PI, TAU};

/// Distance between two XY points.
pub fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// Arc center from the R word. Negative R gives the arc that is more than 180 degrees.
/// The error is the GC062 message.
pub fn center_from_r(
    start: [f64; 2],
    end: [f64; 2],
    r: f64,
    cw: bool,
    tol: f64,
) -> Result<[f64; 2], String> {
    let d = dist(start, end);
    if d < 1e-9 {
        return Err("R arc with the same start and end point (use I/J for a full circle)".to_string());
    }
    let ra = r.abs();
    let two_r = 2.0 * ra;
    if d > two_r + tol {
        return Err(format!("R arc chord {d:.3} is longer than 2|R| = {two_r:.3}"));
    }
    let half = d / 2.0;
    let h = (ra * ra - half * half).max(0.0).sqrt();
    let mid = [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0];
    // Unit normal on the right side of the travel direction.
    let nx = (end[1] - start[1]) / d;
    let ny = (start[0] - end[0]) / d;
    // CW with positive R puts the center on the right side. Negative R flips the side.
    let mut side = if cw { 1.0 } else { -1.0 };
    if r < 0.0 {
        side = -side;
    }
    Ok([mid[0] + side * h * nx, mid[1] + side * h * ny])
}

/// Axis-extreme points (center +/- r on X and Y) that lie on the swept angle.
/// Start equal to end is a full circle.
pub fn extremes(start: [f64; 2], end: [f64; 2], center: [f64; 2], cw: bool) -> Vec<[f64; 2]> {
    let r = dist(start, center);
    let a0 = (start[1] - center[1]).atan2(start[0] - center[0]);
    let a1 = (end[1] - center[1]).atan2(end[0] - center[0]);
    let mut sweep = if cw {
        (a0 - a1).rem_euclid(TAU)
    } else {
        (a1 - a0).rem_euclid(TAU)
    };
    if sweep < 1e-9 {
        sweep = TAU;
    }
    let mut out = Vec::new();
    for theta in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
        // Angle from the start, in the direction of travel.
        let t = if cw {
            (a0 - theta).rem_euclid(TAU)
        } else {
            (theta - a0).rem_euclid(TAU)
        };
        if t <= sweep + 1e-9 {
            out.push([center[0] + r * theta.cos(), center[1] + r * theta.sin()]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{check, profile};

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        dist(a, b) < 1e-6
    }

    fn ids(prog: &str) -> Vec<&'static str> {
        let p = profile::parse(include_str!("../samples/demo_mill.profile")).unwrap();
        check::check(prog, &p).iter().map(|f| f.id).collect()
    }

    const HEAD: &str = "G21 G90 G17\nT1 M6\nG43 H1 G0 Z25.\nS8000 M3\nG0 X100. Y100.\nG1 Z-1. F500.\n";

    #[test]
    fn ij_quarter_circle() {
        // CCW from (10,0) to (0,10); I-10 J0 gives the center (0,0).
        let s = [10.0, 0.0];
        let e = [0.0, 10.0];
        let c = [s[0] - 10.0, s[1]];
        assert!((dist(s, c) - dist(e, c)).abs() < 1e-9);
        let pts = extremes(s, e, c, false);
        assert_eq!(pts.len(), 2);
        assert!(pts.iter().any(|p| near(*p, [0.0, 10.0])));
        assert!(pts.iter().any(|p| near(*p, [10.0, 0.0])));
    }

    #[test]
    fn full_circle_has_four_extremes() {
        let s = [10.0, 0.0];
        let pts = extremes(s, s, [0.0, 0.0], true);
        assert_eq!(pts.len(), 4);
        assert!(pts.iter().any(|p| near(*p, [-10.0, 0.0])));
        assert!(pts.iter().any(|p| near(*p, [0.0, -10.0])));
    }

    #[test]
    fn r_positive_and_negative() {
        let s = [0.0, 0.0];
        let e = [10.0, 10.0];
        // Positive R: the short arc. Negative R: the long arc.
        let short = center_from_r(s, e, 10.0, false, 0.01).unwrap();
        assert!(near(short, [0.0, 10.0]));
        let long = center_from_r(s, e, -10.0, false, 0.01).unwrap();
        assert!(near(long, [10.0, 0.0]));
        let cw = center_from_r(s, e, 10.0, true, 0.01).unwrap();
        assert!(near(cw, [10.0, 0.0]));
    }

    #[test]
    fn extreme_inside_sweep_is_counted() {
        // CCW half circle over the top.
        let pts = extremes([10.0, 0.0], [-10.0, 0.0], [0.0, 0.0], false);
        assert!(pts.iter().any(|p| near(*p, [0.0, 10.0])));
    }

    #[test]
    fn extreme_outside_sweep_is_not_counted() {
        let pts = extremes([10.0, 0.0], [-10.0, 0.0], [0.0, 0.0], false);
        assert!(!pts.iter().any(|p| near(*p, [0.0, -10.0])));
        // The same points CW go under the bottom.
        let cw = extremes([10.0, 0.0], [-10.0, 0.0], [0.0, 0.0], true);
        assert!(cw.iter().any(|p| near(*p, [0.0, -10.0])));
        assert!(!cw.iter().any(|p| near(*p, [0.0, 10.0])));
    }

    #[test]
    fn arc_extreme_outside_envelope_is_gc030() {
        // Ends are inside Y 0..300, but the top of the arc reaches Y 310.
        let prog = format!("{HEAD}G0 Z25.\nG0 X200. Y250.\nG1 Z-1.\nG3 X160. Y250. I-20. J0.\nG2 X120. Y250. I-20. J0.\nM30\n");
        assert!(!ids(&prog).contains(&"GC030"));
        let prog = format!("{HEAD}G0 Z25.\nG0 X200. Y290.\nG1 Z-1.\nG3 X160. Y290. I-20. J0.\nM30\n");
        assert!(ids(&prog).contains(&"GC030"));
    }

    #[test]
    fn gc060_arc_without_center() {
        assert!(ids(&format!("{HEAD}G2 X120. Y100.\nM30\n")).contains(&"GC060"));
        assert!(ids(&format!("{HEAD}G2 X120. Y100. R0\nM30\n")).contains(&"GC060"));
    }

    #[test]
    fn gc061_radius_mismatch() {
        assert!(ids(&format!("{HEAD}G2 X120. Y100. I5. J0.\nM30\n")).contains(&"GC061"));
        assert!(!ids(&format!("{HEAD}G2 X120. Y100. I10. J0.\nM30\n")).contains(&"GC061"));
    }

    #[test]
    fn gc062_chord_too_long() {
        assert!(center_from_r([0.0, 0.0], [20.0, 0.0], 5.0, true, 0.01).is_err());
        assert!(center_from_r([0.0, 0.0], [20.0, 0.0], 10.0, true, 0.01).is_ok());
        assert!(ids(&format!("{HEAD}G2 X120. Y100. R5.\nM30\n")).contains(&"GC062"));
    }
}
