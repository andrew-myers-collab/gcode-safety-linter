//! Read and check a machine profile (`key = value` lines).

/// Length units of a profile or a program.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Units {
    Mm,
    Inch,
}

impl Units {
    pub fn name(self) -> &'static str {
        match self {
            Units::Mm => "mm",
            Units::Inch => "inch",
        }
    }
}

/// Machine limits. All lengths and feeds are in `units`.
#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub units: Units,
    /// X, Y, Z travel limits in program coordinates.
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub safe_z: f64,
    pub max_feed: f64,
    pub min_spindle: f64,
    pub max_spindle: f64,
    pub tool_min: f64,
    pub tool_max: f64,
}

/// Number keys, in this order in the value table.
const NUMBER_KEYS: [&str; 10] = [
    "x_min",
    "x_max",
    "y_min",
    "y_max",
    "z_min",
    "z_max",
    "safe_z",
    "max_feed",
    "min_spindle",
    "max_spindle",
];

impl Profile {
    /// One `key = value` line per key, sorted by key.
    pub fn describe(&self) -> Vec<String> {
        let mut lines = vec![
            format!("max_feed = {}", self.max_feed),
            format!("max_spindle = {}", self.max_spindle),
            format!("min_spindle = {}", self.min_spindle),
            format!("name = {}", self.name),
            format!("safe_z = {}", self.safe_z),
            format!("tools = {}-{}", self.tool_min, self.tool_max),
            format!("units = {}", self.units.name()),
            format!("x_max = {}", self.max[0]),
            format!("x_min = {}", self.min[0]),
            format!("y_max = {}", self.max[1]),
            format!("y_min = {}", self.min[1]),
            format!("z_max = {}", self.max[2]),
            format!("z_min = {}", self.min[2]),
        ];
        lines.sort();
        lines
    }
}

fn line_error(n: usize, msg: &str) -> String {
    format!("GC100 error    line {n}  {msg}")
}

/// Parse profile text. The error string holds one GC100 line per problem.
pub fn parse(text: &str) -> Result<Profile, String> {
    let mut errors: Vec<String> = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    let mut values: [Option<f64>; 10] = [None; 10];
    let mut name = String::from("unnamed");
    let mut units: Option<Units> = None;
    let mut tools: Option<(f64, f64)> = None;

    for (idx, raw) in text.lines().enumerate() {
        let n = idx + 1;
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            errors.push(line_error(n, "expected 'key = value'"));
            continue;
        };
        let (key, val) = (k.trim(), v.trim());
        if seen.contains(&key) {
            errors.push(line_error(n, &format!("duplicate key '{key}'")));
            continue;
        }
        seen.push(key);
        match key {
            "name" => name = val.to_string(),
            "units" => match val {
                "mm" => units = Some(Units::Mm),
                "inch" => units = Some(Units::Inch),
                _ => errors.push(line_error(
                    n,
                    &format!("units must be mm or inch, not '{val}'"),
                )),
            },
            "tools" => match parse_tools(val) {
                Ok(t) => tools = Some(t),
                Err(e) => errors.push(line_error(n, &e)),
            },
            _ => match NUMBER_KEYS.iter().position(|nk| *nk == key) {
                Some(i) => match val.parse::<f64>() {
                    Ok(x) if x.is_finite() => values[i] = Some(x),
                    _ => errors.push(line_error(n, &format!("bad number '{val}' for {key}"))),
                },
                None => errors.push(line_error(n, &format!("unknown key '{key}'"))),
            },
        }
    }

    for nk in NUMBER_KEYS.iter().chain(["units", "tools"].iter()) {
        if !seen.contains(nk) {
            errors.push(format!("GC100 error    missing key '{nk}'"));
        }
    }
    let (Some(units), Some((tool_min, tool_max))) = (units, tools) else {
        return Err(errors.join("\n"));
    };
    if values.iter().any(Option::is_none) {
        return Err(errors.join("\n"));
    }
    let get = |i: usize| values[i].unwrap_or(0.0);
    let p = Profile {
        name,
        units,
        min: [get(0), get(2), get(4)],
        max: [get(1), get(3), get(5)],
        safe_z: get(6),
        max_feed: get(7),
        min_spindle: get(8),
        max_spindle: get(9),
        tool_min,
        tool_max,
    };

    for (a, axis) in ["x", "y", "z"].iter().enumerate() {
        let (lo, hi) = (p.min[a], p.max[a]);
        if lo >= hi {
            errors.push(format!(
                "GC100 error    {axis}_min >= {axis}_max ({lo} >= {hi})"
            ));
        }
    }
    let (lo, hi) = (p.min_spindle, p.max_spindle);
    if lo >= hi {
        errors.push(format!(
            "GC100 error    min_spindle >= max_spindle ({lo} >= {hi})"
        ));
    }
    let feed = p.max_feed;
    if feed <= 0.0 {
        errors.push(format!("GC100 error    max_feed must be above 0 (got {feed})"));
    }
    if errors.is_empty() {
        Ok(p)
    } else {
        Err(errors.join("\n"))
    }
}

/// Parse a tool range such as `1-20`.
fn parse_tools(val: &str) -> Result<(f64, f64), String> {
    let bad = || format!("tools must be 'first-last' with whole numbers, not '{val}'");
    let (a, b) = val.split_once('-').ok_or_else(bad)?;
    let lo: u32 = a.trim().parse().map_err(|_| bad())?;
    let hi: u32 = b.trim().parse().map_err(|_| bad())?;
    if lo > hi {
        return Err(format!("tools first number is above the last ({lo} > {hi})"));
    }
    Ok((f64::from(lo), f64::from(hi)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = include_str!("../samples/demo_mill.profile");

    #[test]
    fn sample_profile_parses() {
        let p = parse(SAMPLE).unwrap();
        assert_eq!(p.name, "DEMO-MILL-3AX");
        assert_eq!(p.max, [500.0, 300.0, 100.0]);
        assert_eq!(p.min, [0.0, 0.0, -150.0]);
        assert_eq!(p.safe_z, 5.0);
        assert_eq!(p.max_feed, 5000.0);
        assert_eq!(p.max_spindle, 12000.0);
        let lines = p.describe();
        assert_eq!(lines[0], "max_feed = 5000");
        assert!(lines.contains(&"tools = 1-20".to_string()));
    }

    #[test]
    fn units_are_mm_or_inch() {
        assert_eq!(parse(SAMPLE).unwrap().units, Units::Mm);
        let inch = SAMPLE.replace("units = mm", "units = inch");
        assert_eq!(parse(&inch).unwrap().units, Units::Inch);
        let bad = SAMPLE.replace("units = mm", "units = cm");
        assert!(parse(&bad).unwrap_err().contains("units must be mm or inch"));
    }

    #[test]
    fn unknown_key_is_gc100() {
        let text = format!("{SAMPLE}\nspindle_max = 9000\n");
        let err = parse(&text).unwrap_err();
        assert!(err.starts_with("GC100"));
        assert!(err.contains("unknown key 'spindle_max'"));
    }

    #[test]
    fn min_not_below_max_is_gc100() {
        let text = SAMPLE.replace("x_min = 0.0", "x_min = 600.0");
        assert!(parse(&text).unwrap_err().contains("x_min >= x_max"));
    }

    #[test]
    fn tools_range() {
        let p = parse(SAMPLE).unwrap();
        assert_eq!((p.tool_min, p.tool_max), (1.0, 20.0));
        assert_eq!(parse_tools("5-5"), Ok((5.0, 5.0)));
        assert!(parse_tools("20-1").is_err());
        assert!(parse_tools("1 to 20").is_err());
        assert!(parse_tools("1.5-3").is_err());
    }

    #[test]
    fn missing_key_is_gc100() {
        let text = SAMPLE.replace("safe_z = 5.0", "");
        assert!(parse(&text).unwrap_err().contains("missing key 'safe_z'"));
    }
}
