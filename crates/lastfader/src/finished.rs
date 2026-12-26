//! A song's readings next to the same readings on finished songs. Finished songs differ a lot,
//! so this says how unusual a reading is, never that it's wrong.
use crate::describe::{Description, RANGES};
use serde::Serialize;

/// One reading on finished songs. `at` holds the values that 5, 16, 50, 84 and 95 songs in 100
/// stay under.
struct Usual {
    name: &'static str,
    what: &'static str,
    /// What people tend to call a lot of it, and a little.
    much: &'static str,
    little: &'static str,
    at: [f64; 5],
}

const fn usual(
    name: &'static str,
    what: &'static str,
    much: &'static str,
    little: &'static str,
    at: [f64; 5],
) -> Usual {
    Usual { name, what, much, little, at }
}

/// Measured with this code on 65 finished songs in 13 genres. See docs/m0-notes.md.
const FINISHED: [Usual; 11] = [
    usual(RANGES[0].0, "under 120 Hz", "boomy", "no weight", [-18.6, -7.9, -3.7, -0.9, 0.7]),
    usual(RANGES[1].0, "120 to 300 Hz", "muddy", "thin, cold", [-10.0, -8.8, -5.8, -4.1, -2.7]),
    usual(RANGES[2].0, "300 to 700 Hz", "boxy", "hollow", [-12.6, -10.3, -7.1, -4.3, -3.0]),
    usual(RANGES[3].0, "700 Hz to 2 kHz", "nasal, honky", "distant", [-15.0, -13.0, -9.6, -6.6, -5.3]),
    usual(RANGES[4].0, "2 to 5 kHz", "harsh, piercing", "buried, dull", [-25.7, -17.8, -14.0, -10.3, -9.3]),
    usual(
        RANGES[5].0,
        "5 to 10 kHz",
        "too bright, sharp S",
        "dull, dark",
        [-38.2, -29.3, -21.4, -17.3, -13.5],
    ),
    usual(RANGES[6].0, "over 10 kHz", "fizzy", "no air", [-53.0, -41.2, -29.5, -23.2, -18.9]),
    usual("width", "sides against the middle", "too wide", "narrow, mono", [-14.9, -10.8, -7.2, -4.2, -3.4]),
    usual("spikes", "2 to 6 kHz jumping out", "harsh when loud", "smooth", [2.7, 3.1, 4.9, 6.4, 7.4]),
    usual("swing", "loud against quiet moments", "jumpy, not glued", "flat", [2.9, 3.7, 6.6, 10.4, 13.4]),
    usual("peaks", "peaks above the loudness", "spiky, quiet", "squashed", [7.6, 8.3, 10.1, 11.9, 13.5]),
];
/// How many of the eleven are outside the span on two finished songs in three. The middle one has 4.
const OUTSIDE: [usize; 2] = [1, 6];

/// One reading against finished songs. Zero is the middle song.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Against {
    pub reading: &'static str,
    /// What it measures. The guide has these two for every reading, so JSON leaves them out.
    #[serde(skip)]
    pub what: &'static str,
    /// What people tend to call a lot of it, then a little.
    #[serde(skip)]
    pub words: [&'static str; 2],
    pub this_db: f64,
    /// Two finished songs in three are inside this.
    pub span_db: [f64; 2],
    /// "usual", "1 in 6" or "1 in 20": how many finished songs go at least this far, this way.
    pub how_unusual: &'static str,
}

/// Every reading the description has, in the order of `FINISHED`.
pub fn against_finished(d: &Description) -> Vec<Against> {
    let r1 = |v: f64| (v * 10.0).round() / 10.0 + 0.0;
    let tone = |i: usize| d.overall.ranges_db.map(|r| r[i]);
    let values: Vec<Option<f64>> = (0..RANGES.len())
        .map(tone)
        .chain([
            Some(d.overall.width_db).filter(|w| *w > -50.0),
            d.typical.map(|t| t.upper_mid_spikes_db),
            d.typical.map(|t| t.level_swing_db),
            d.typical.map(|t| t.peaks_over_loudness_db),
        ])
        .collect();
    (FINISHED.iter().zip(values))
        .filter_map(|(u, v)| {
            let (v, [rare_low, low, middle, high, rare_high]) = (v?, u.at);
            let how_unusual = match v {
                v if v < rare_low || v > rare_high => "1 in 20",
                v if v < low || v > high => "1 in 6",
                _ => "usual",
            };
            Some(Against {
                reading: u.name,
                what: u.what,
                words: [u.much, u.little],
                this_db: r1(v - middle),
                span_db: [r1(low - middle), r1(high - middle)],
                how_unusual,
            })
        })
        .collect()
}

/// Says what the number of unusual readings is worth.
pub fn how_much_it_means(rows: &[Against]) -> String {
    let out = rows.iter().filter(|r| r.how_unusual != "usual").count();
    let [few, many] = OUTSIDE;
    format!(
        "{out} of {} readings are outside the span. Most finished songs have {few} to {many}, so that isn't a fault. On songs we spoiled on purpose, the most unusual reading was the real problem only 1 time in 8. Go by what they hear.",
        rows.len()
    )
}
