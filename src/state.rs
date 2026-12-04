//! Modal state of the program, tracked line by line.

use crate::profile::Units;

/// Active motion mode (modal group 1).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Motion {
    /// No motion mode (start, or after G80).
    Idle,
    Rapid,
    Feed,
    ArcCw,
    ArcCcw,
    /// G81, G82, or G83 drill cycle.
    Cycle,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Distance {
    Absolute,
    Incremental,
}

/// Cutter compensation (G40, G41, G42).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Comp {
    Off,
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Spindle {
    Off,
    Cw,
    Ccw,
}

/// The modal state. Positions and feeds are in profile units.
#[derive(Clone, Debug)]
pub struct State {
    /// X, Y, Z position (program coordinates equal machine coordinates).
    pub pos: [f64; 3],
    /// True after the first absolute move on that axis.
    pub known: [bool; 3],
    pub motion: Motion,
    /// Program units (G20 or G21).
    pub units: Units,
    pub distance: Distance,
    pub comp: Comp,
    /// Tool length offset (G43) is active.
    pub tlo: bool,
    pub cycle_active: bool,
    pub spindle: Spindle,
    /// Last S word (rev/min).
    pub s: Option<f64>,
    /// Last F word, in profile units per minute.
    pub f: Option<f64>,
    pub tool_loaded: Option<f64>,
    /// Last T word since the last M6.
    pub tool_next: Option<f64>,
    pub units_set: bool,
    pub distance_set: bool,
    /// A D word was seen on this line or before.
    pub d_set: bool,
    /// A G43 with an H word was seen since the last M6.
    pub h_since_m6: bool,
    /// An M6 was done and no G1, G2, or G3 move came after it yet.
    pub m6_pending: bool,
    /// Canned cycle retract plane (absolute Z).
    pub r_plane: Option<f64>,
    /// Canned cycle hole bottom (absolute Z).
    pub cycle_z: Option<f64>,
}

impl State {
    /// Start state. Program units start equal to the profile units.
    pub fn new(units: Units) -> State {
        State {
            pos: [0.0; 3],
            known: [false; 3],
            motion: Motion::Idle,
            units,
            distance: Distance::Absolute,
            comp: Comp::Off,
            tlo: false,
            cycle_active: false,
            spindle: Spindle::Off,
            s: None,
            f: None,
            tool_loaded: None,
            tool_next: None,
            units_set: false,
            distance_set: false,
            d_set: false,
            h_since_m6: false,
            m6_pending: false,
            r_plane: None,
            cycle_z: None,
        }
    }

    /// Factor that converts program units to profile units.
    pub fn scale(&self, profile_units: Units) -> f64 {
        match (self.units, profile_units) {
            (Units::Inch, Units::Mm) => 25.4,
            (Units::Mm, Units::Inch) => 1.0 / 25.4,
            _ => 1.0,
        }
    }
}
