use crate::audio::Format;
use crate::dsp::WIDTHS;
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

pub const ORDER: [&str; 12] = [
    "declip",
    "trim",
    "eq",
    "tame",
    "width",
    "compressor",
    "punch",
    "rides",
    "saturation",
    "clipper",
    "limiter",
    "output",
];

/// Every setting needed to render a take. Backend-neutral.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub schema_version: u32,
    #[serde(default)]
    pub name: String,
    #[serde(default = "work_rate")]
    pub sample_rate_hz: u32,
    #[serde(default = "seed")]
    pub seed: u64,
    #[serde(default = "order")]
    pub order: Vec<String>,
    /// Not in `ORDER`, and left out when it's off, so every other recipe stays as it was and opens in
    /// older versions. Those refuse one that has it, which beats leaving the song upside down.
    #[serde(default, skip_serializing_if = "Flip::is_off")]
    pub flip: Flip,
    #[serde(default)]
    pub declip: Declip,
    #[serde(default)]
    pub trim: Trim,
    #[serde(default)]
    pub eq: Eq,
    #[serde(default)]
    pub tame: Tame,
    #[serde(default)]
    pub width: Width,
    #[serde(default)]
    pub compressor: Compressor,
    #[serde(default)]
    pub punch: Punch,
    #[serde(default)]
    pub saturation: Saturation,
    #[serde(default)]
    pub clipper: Clipper,
    #[serde(default)]
    pub limiter: Limiter,
    #[serde(default)]
    pub output: Output,
    #[serde(default)]
    pub delivery: Delivery,
    /// Level moves for stretches of the song, such as lifting a chorus.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rides: Vec<Ride>,
    /// Targets a preset uses to fit itself to a mix. Gone once resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapt: Option<Adapt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
}

fn work_rate() -> u32 {
    crate::WORK_RATE
}
fn seed() -> u64 {
    42
}
fn order() -> Vec<String> {
    ORDER.iter().map(|s| s.to_string()).collect()
}

macro_rules! stage {
    ($(#[$m:meta])* $name:ident { $($(#[$fm:meta])* $f:ident : $t:ty = $d:expr),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name { $($(#[$fm])* pub $f: $t),* }
        impl Default for $name { fn default() -> Self { Self { $($f: $d),* } } }
    };
}

stage!(
    /// Rebuilds clipped wave tops. It needs the file's own samples, so run `declip::declip` on them
    /// before `prepare`. `render` starts after that and doesn't do it.
    Declip { enabled: bool = false }
);
stage!(
    /// Turns one side over when it's upside down against the other. `render` starts after that and
    /// doesn't do it. See `Audio::flipped`.
    Flip { enabled: bool = false }
);
impl Flip {
    fn is_off(&self) -> bool {
        !self.enabled
    }
}
stage!(Trim { enabled: bool = false, gain_db: f64 = 0.0 });
stage!(Eq {
    enabled: bool = false,
    bell_hz: f64 = 2500.0,
    bell_q: f64 = 0.8,
    bell_gain_db: f64 = 0.0,
    low_mid_hz: f64 = 300.0,
    low_mid_q: f64 = 0.9,
    low_mid_gain_db: f64 = 0.0,
    low_shelf_hz: f64 = 180.0,
    low_shelf_gain_db: f64 = 0.0,
    high_shelf_hz: f64 = 7000.0,
    high_shelf_gain_db: f64 = 0.0,
    /// Takes away the deep bass: 6 dB down here, and another 24 for each octave below. 0 is off.
    low_cut_hz: f64 = 0.0,
    /// More filters, each at its own place. Tone words without a number make these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    bands: Vec<Band> = Vec::new(),
});
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Bell,
    LowShelf,
    HighShelf,
}
/// One filter of an EQ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    pub shape: Shape,
    pub hz: f64,
    pub q: f64,
    pub gain_db: f64,
    /// The sound word that made it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<String>,
    /// How far the last plain word moved it, so the next one knows how far to go.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_move_db: Option<f64>,
}
stage!(
/// Turns down moments when part of the upper range jumps out. The rest is left alone.
Tame {
    enabled: bool = false,
    /// The most it takes off any moment.
    max_cut_db: f64 = 2.0,
    /// How far over its usual loud level a range has to jump first.
    margin_db: f64 = 1.0,
    /// How much of a jump each range gives up, from 0 to 1, for the ranges in `tame.rs`.
    /// Worked out from the song. Empty is the older way, which treats every range alike.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ranges: Vec<f64> = Vec::new(),
});
stage!(Width {
    enabled: bool = false,
    side_gain_db: f64 = 0.0,
    /// How much of that each range above 150 Hz gets, from 0 to 1. The bass gets none. Worked out
    /// from the song. Empty changes the sides everywhere.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ranges: Vec<f64> = Vec::new(),
    /// Narrow everything below this toward mono. 0 leaves the bass alone.
    mono_below_hz: f64 = 0.0,
});
stage!(Compressor {
    enabled: bool = false,
    threshold_db: f64 = -18.0,
    ratio: f64 = 2.0,
    knee_db: f64 = 6.0,
    attack_ms: f64 = 25.0,
    release_ms: f64 = 120.0,
    makeup_db: f64 = 0.0,
    link_channels: bool = true,
    /// Even out moments, but give every section back the level it lost, so a chorus still lifts.
    keep_sections: bool = false,
    /// What each section gets back. Worked out for the mix when `keep_sections` is on.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    restore: Vec<Ride> = Vec::new(),
});
stage!(
    /// Lifts the start of each hit. Negative values soften it.
    Punch { enabled: bool = false, amount_db: f64 = 0.0 }
);
stage!(Saturation { enabled: bool = false, drive_db: f64 = 0.0 });
stage!(
    /// Hard clipper. The signal is raised by `drive_db`, clipped at full scale,
    /// then lowered by `compensation_db`.
    Clipper { enabled: bool = false, drive_db: f64 = 0.0, compensation_db: f64 = 0.0 }
);
stage!(Limiter {
    enabled: bool = false,
    drive_db: f64 = 0.0, attack_ms: f64 = 1.0, release_ms: f64 = 10.0,
    /// Peaks up to this far over the limit are reshaped where the music covers it. Only what's
    /// above that turns the level down.
    hide_db: f64 = 3.0,
    link_channels: bool = true,
    /// Where the limiter itself stops, below the ceiling to leave room for
    /// peaks between samples. Set while rendering.
    #[serde(skip_serializing_if = "Option::is_none")]
    internal_limit_db: Option<f64> = None,
});
/// Changes the level or the tone of one stretch of the song.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ride {
    pub start_seconds: f64,
    pub end_seconds: f64,
    pub gain_db: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<Band>,
    /// Keeps the part as loud as it was without these filters. Measured by `keep_level`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub level_db: f64,
    /// Hands over to a part that starts soon after, so two fades never add up. Off in older songs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hands_over: bool,
}
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}
stage!(
    /// Plain gain after everything else.
    Output { enabled: bool = false, gain_db: f64 = 0.0 }
);
stage!(Delivery {
    ceiling: bool = true,
    ceiling_dbtp: f64 = -1.0,
    format: Format = Format::Pcm24,
    sample_rate_hz: u32 = crate::WORK_RATE,
    /// Aim for this integrated loudness. `None` leaves the level alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    target_lufs: Option<f64> = None,
    /// What the musician asked for on top of the target.
    loudness_offset_lu: f64 = 0.0,
    raise_only: bool = false,
    /// Stop short of the target rather than limit the busiest moments more than this.
    max_limiting_db: f64 = 6.0,
    /// Or rather than let the limiter be heard more than this. See `harm`.
    max_heard: f64 = 0.03,
    /// Go this loud when it costs nothing anyone would hear.
    #[serde(skip_serializing_if = "Option::is_none")]
    free_to_lufs: Option<f64> = None,
});

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Adapt {
    /// Set the threshold so reduction reaches this level 5% of the time in the busiest passage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compressor_p95_reduction_db: Option<f64>,
    /// Drive the limiter until the busiest passage's peak is this far above the ceiling.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limiter_push_db: Option<f64>,
    /// Drive the clipper until it shaves this much off the busiest passage's peak.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipper_shave_db: Option<f64>,
    /// Sound words whose size comes from the song. See `fit.rs`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Provenance {
    pub source_sha256: String,
    pub backend: String,
    pub backend_version: String,
    pub engine_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapted_with: Option<Adapted>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Adapted {
    pub rule_version: u32,
    pub passage_start_seconds: f64,
    pub passage_seconds: f64,
    pub targets: Adapt,
}

/// The five starting sounds, in their stable order.
pub fn presets() -> Vec<Recipe> {
    [
        include_str!("../recipes/limiter-alone.toml"),
        include_str!("../recipes/forward.toml"),
        include_str!("../recipes/warm.toml"),
        include_str!("../recipes/wider.toml"),
        include_str!("../recipes/clipped.toml"),
    ]
    .iter()
    .map(|t| Recipe::from_toml(t).expect("built-in recipes are valid"))
    .collect()
}

impl Recipe {
    pub fn from_toml(text: &str) -> Result<Recipe> {
        let mut r: Recipe = toml::from_str(text)
            .map_err(|e| Error::invalid("bad_recipe", format!("recipe: {}", e.message())))?;
        // Before `hide_db`, recipes held FFmpeg's times. They'd make this limiter pump.
        let now = Limiter::default();
        if !text.contains("hide_db") && (r.limiter.attack_ms, r.limiter.release_ms) == (5.0, 120.0) {
            (r.limiter.attack_ms, r.limiter.release_ms) = (now.attack_ms, now.release_ms);
        }
        r.validate()?;
        Ok(r)
    }
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("recipes always serialize")
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema_version != crate::SCHEMA_VERSION {
            return Err(Error::invalid(
                "unsupported_schema",
                format!("recipe schema {} is not supported by this version", self.schema_version),
            ));
        }
        if self.sample_rate_hz != crate::WORK_RATE {
            return Err(Error::invalid("unsupported_rate", "recipes run at 48000 Hz"));
        }
        // Recipes from older versions leave out effects that didn't exist yet. Those are off.
        let mut known = ORDER.iter();
        if !self.order.iter().all(|o| known.any(|k| k == o)) {
            return Err(Error::invalid(
                "unsupported_order",
                format!("effect order must be {}", ORDER.join(", ")),
            ));
        }
        let range = |key: &str, v: f64, lo: f64, hi: f64| {
            if v.is_finite() && (lo..=hi).contains(&v) {
                Ok(())
            } else {
                Err(Error::invalid("out_of_range", format!("{key} is {v}; it must be between {lo} and {hi}")))
            }
        };
        range("trim.gain_db", self.trim.gain_db, -24.0, 24.0)?;
        range("eq.bell_hz", self.eq.bell_hz, 20.0, 20000.0)?;
        range("eq.bell_q", self.eq.bell_q, 0.1, 10.0)?;
        range("eq.bell_gain_db", self.eq.bell_gain_db, -12.0, 12.0)?;
        range("eq.low_mid_hz", self.eq.low_mid_hz, 100.0, 1000.0)?;
        range("eq.low_mid_q", self.eq.low_mid_q, 0.1, 10.0)?;
        range("eq.low_mid_gain_db", self.eq.low_mid_gain_db, -12.0, 12.0)?;
        range("eq.low_shelf_hz", self.eq.low_shelf_hz, 20.0, 1000.0)?;
        range("eq.low_shelf_gain_db", self.eq.low_shelf_gain_db, -12.0, 12.0)?;
        range("eq.high_shelf_hz", self.eq.high_shelf_hz, 1000.0, 20000.0)?;
        range("eq.high_shelf_gain_db", self.eq.high_shelf_gain_db, -12.0, 12.0)?;
        range("eq.low_cut_hz", self.eq.low_cut_hz, 0.0, 80.0)?;
        for b in self.eq.bands.iter().chain(self.rides.iter().flat_map(|r| &r.bands)) {
            range("eq.bands.hz", b.hz, 20.0, 20000.0)?;
            range("eq.bands.q", b.q, 0.1, 10.0)?;
            range("eq.bands.gain_db", b.gain_db, -12.0, 12.0)?;
        }
        range("tame.max_cut_db", self.tame.max_cut_db, 0.0, 9.0)?;
        range("tame.margin_db", self.tame.margin_db, 0.0, 12.0)?;
        let (tame, width) = (&self.tame.ranges, &self.width.ranges);
        if ![0, crate::tame::RANGES.len()].contains(&tame.len()) || ![0, WIDTHS.len()].contains(&width.len())
        {
            return Err(Error::invalid(
                "bad_recipe",
                "tame.ranges and width.ranges need a number for each range",
            ));
        }
        tame.iter().chain(width).try_for_each(|r| range("ranges", *r, 0.0, 1.0))?;
        range("width.side_gain_db", self.width.side_gain_db, -24.0, 6.0)?;
        range("width.mono_below_hz", self.width.mono_below_hz, 0.0, 300.0)?;
        range("compressor.threshold_db", self.compressor.threshold_db, -60.0, 0.0)?;
        range("compressor.ratio", self.compressor.ratio, 1.0, 20.0)?;
        range("compressor.knee_db", self.compressor.knee_db, 0.0, 18.0)?;
        range("compressor.attack_ms", self.compressor.attack_ms, 0.1, 500.0)?;
        range("compressor.release_ms", self.compressor.release_ms, 5.0, 5000.0)?;
        range("compressor.makeup_db", self.compressor.makeup_db, 0.0, 24.0)?;
        range("punch.amount_db", self.punch.amount_db, -9.0, 9.0)?;
        range("clipper.drive_db", self.clipper.drive_db, -24.0, 48.0)?;
        range("clipper.compensation_db", self.clipper.compensation_db, -48.0, 24.0)?;
        // A float file can sit far over full scale, so this may have to turn it down a long way.
        range("limiter.drive_db", self.limiter.drive_db, -250.0, 48.0)?;
        range("limiter.attack_ms", self.limiter.attack_ms, 0.1, 80.0)?;
        range("limiter.release_ms", self.limiter.release_ms, 1.0, 5000.0)?;
        range("limiter.hide_db", self.limiter.hide_db, 0.0, 6.0)?;
        for r in &self.rides {
            range("rides.gain_db", r.gain_db, -6.0, 6.0)?;
            range("rides.level_db", r.level_db, -24.0, 24.0)?;
            range("rides.start_seconds", r.start_seconds, 0.0, r.end_seconds)?;
        }
        range("output.gain_db", self.output.gain_db, -60.0, 24.0)?;
        range("delivery.ceiling_dbtp", self.delivery.ceiling_dbtp, -20.0, 0.0)?;
        range("delivery.target_lufs", self.delivery.target_lufs.unwrap_or(-14.0), -40.0, -4.0)?;
        range("delivery.loudness_offset_lu", self.delivery.loudness_offset_lu, -12.0, 8.0)?;
        range("delivery.max_heard", self.delivery.max_heard, 0.0, 1.0)?;
        range("delivery.free_to_lufs", self.delivery.free_to_lufs.unwrap_or(-14.0), -40.0, -4.0)?;
        range("delivery.max_limiting_db", self.delivery.max_limiting_db, 0.0, 15.0)?;
        if ![44_100, 48_000].contains(&self.delivery.sample_rate_hz) {
            return Err(Error::invalid("unsupported_rate", "files are written at 44100 or 48000 Hz"));
        }
        if self.saturation.enabled {
            return Err(Error::invalid("unsupported_effect", "saturation is not available yet"));
        }
        if !self.compressor.link_channels || !self.limiter.link_channels {
            return Err(Error::invalid("unsupported_effect", "unlinked channels are not available yet"));
        }
        if self.limiter.enabled && !self.delivery.ceiling && self.limiter.internal_limit_db.is_none() {
            return Err(Error::invalid(
                "limiter_needs_ceiling",
                "the limiter works to the ceiling, so turning the ceiling off means turning the limiter off too",
            ));
        }
        Ok(())
    }

    /// Changes one creative setting, such as `compressor.ratio`. Returns the old value.
    pub fn set(&mut self, key: &str, value: &str) -> Result<serde_json::Value> {
        let (stage, field) = key.split_once('.').ok_or_else(|| {
            Error::invalid("bad_setting", format!("'{key}' should look like compressor.ratio"))
        })?;
        let stages =
            ["flip", "declip", "trim", "eq", "tame", "width", "compressor", "punch", "clipper", "limiter"];
        if !stages.contains(&stage) || field == "internal_limit_db" {
            return Err(Error::invalid(
                "unknown_setting",
                format!("'{key}' is not a setting you can change"),
            ));
        }
        // A filter that a sound word made goes by that word, such as eq.less-boxy.
        let made = |b: &Band| stage == "eq" && b.word.as_deref() == Some(field);
        if let Some(i) = self.eq.bands.iter().position(made) {
            let mut next = self.clone();
            let gain_db = value.parse().map_err(|_| {
                Error::invalid("bad_setting", format!("'{value}' is not a valid value for {key}"))
            })?;
            (next.eq.bands[i].gain_db, next.eq.bands[i].last_move_db) = (gain_db, None);
            next.validate()?;
            let old = std::mem::replace(self, next).eq.bands[i].gain_db;
            return Ok(old.into());
        }
        let mut doc = toml::Value::try_from(&*self).expect("recipes always serialize");
        let off = || toml::Value::try_from(Flip::default()).expect("plain value");
        let all = doc.as_table_mut().expect("a recipe is a table");
        let table = all.entry(stage).or_insert_with(off).as_table_mut().expect("stages are tables");
        let old = table.get(field).filter(|_| !["restore", "bands"].contains(&field)).cloned().ok_or_else(
            || {
                let known: Vec<_> = table.keys().map(|k| format!("{stage}.{k}")).collect();
                Error::invalid("unknown_setting", format!("'{key}' is not a setting"))
                    .hint(format!("Available: {}", known.join(", ")))
            },
        )?;
        let bad = || Error::invalid("bad_setting", format!("'{value}' is not a valid value for {key}"));
        let new = match old {
            toml::Value::Boolean(_) => toml::Value::Boolean(value.parse().map_err(|_| bad())?),
            _ => toml::Value::Float(value.parse().map_err(|_| bad())?),
        };
        if field != "enabled" && table.get("enabled") == Some(&toml::Value::Boolean(false)) {
            return Err(Error::invalid(
                "effect_is_off",
                format!("{stage} is off in this take, so changing {key} would do nothing"),
            )
            .hint(format!("Add --set {stage}.enabled=true first.")));
        }
        table.insert(field.into(), new);
        let next: Recipe = doc.try_into().map_err(|_| bad())?;
        next.validate()?;
        *self = next;
        Ok(serde_json::to_value(old).expect("plain value"))
    }

    /// The EQ a moment gets: the whole song's, and that of the parts it's in.
    pub fn eq_at(&self, seconds: f64) -> Eq {
        let mut eq = self.eq.clone();
        for r in self.rides.iter().filter(|r| (r.start_seconds..r.end_seconds).contains(&seconds)) {
            eq.enabled |= !r.bands.is_empty();
            eq.bands.extend(r.bands.iter().cloned());
        }
        eq
    }

    pub fn active_effects(&self) -> Vec<&'static str> {
        let on = [
            ("flip", self.flip.enabled),
            ("declip", self.declip.enabled),
            ("trim", self.trim.enabled),
            ("eq", self.eq.enabled),
            ("tame", self.tame.enabled),
            ("width", self.width.enabled),
            ("compressor", self.compressor.enabled),
            ("punch", self.punch.enabled),
            ("rides", !self.rides.is_empty()),
            ("clipper", self.clipper.enabled),
            ("limiter", self.limiter.enabled),
        ];
        on.iter().filter(|(_, e)| *e).map(|(n, _)| *n).collect()
    }
}

/// Every setting that differs between two recipes, as (setting, from, to).
pub fn differences(a: &Recipe, b: &Recipe) -> Vec<(String, serde_json::Value, serde_json::Value)> {
    let mut out = Vec::new();
    if a.flip != b.flip {
        out.push(("flip.enabled".into(), a.flip.enabled.into(), b.flip.enabled.into()));
    }
    let (a, b) = (serde_json::to_value(a).expect("plain data"), serde_json::to_value(b).expect("plain data"));
    if a["rides"] != b["rides"] {
        out.push(("rides".into(), a["rides"].clone(), b["rides"].clone()));
    }
    for stage in ORDER.iter().chain(&["delivery"]) {
        let (Some(x), Some(y)) = (a[*stage].as_object(), b[*stage].as_object()) else { continue };
        let keys: std::collections::BTreeSet<_> = x.keys().chain(y.keys()).collect();
        for k in keys {
            let null = serde_json::Value::Null;
            let (f, t) = (x.get(k).unwrap_or(&null), y.get(k).unwrap_or(&null));
            if f != t && k != "restore" && k != "ranges" {
                out.push((format!("{stage}.{k}"), f.clone(), t.clone()));
            }
        }
    }
    out
}
