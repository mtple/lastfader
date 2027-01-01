//! Says what a version did, for the musician. It reads the settings, not what anybody meant to do,
//! because people judge a version by its label.
use lastfader::describe::{clock, list};
use lastfader::recipe::{differences, Band, Eq, Recipe, Ride};
use lastfader::sound::same_part;

/// What a word's filter gives more or less of.
const GIVES: [(&str, &str); 13] = [
    ("warmer", "warmth"),
    ("brighter", "treble"),
    ("darker", "treble"),
    ("airier", "air"),
    ("fuller", "body"),
    ("heavier", "low end"),
    ("leaner", "low end"),
    ("clearer", "mud"),
    ("forward", "presence"),
    ("less-harsh", "bite"),
    ("less-boxy", "boxiness"),
    ("less-nasal", "nasal sound"),
    ("less-hollow", "midrange"),
];
/// A smaller move is too small to name.
const SHOWS_DB: f64 = 0.25;
const LITTLE_DB: f64 = 1.5;

/// Such as "v1 with a little more presence and less bite". `louder` is how much louder it came out.
pub fn in_words(base: &str, old: &Recipe, new: &Recipe, louder: f64) -> String {
    let with = moves(old, new);
    let level = match louder {
        l if l >= 0.5 => ", louder",
        l if l <= -0.5 => ", quieter",
        _ => "",
    };
    let start = format!("{base}{level}");
    if !with.is_empty() {
        let comma = if level.is_empty() { "" } else { "," };
        return format!("{start}{comma} with {}", list(with.into_iter()));
    }
    if !level.is_empty() {
        return format!("{start}, with the same tone");
    }
    if differences(old, new).is_empty() || new.active_effects().is_empty() {
        return format!("{base}, unchanged");
    }
    format!("{base} with a small change")
}

fn moves(old: &Recipe, new: &Recipe) -> Vec<String> {
    let mut all = tone(&old.eq, &new.eq);
    let mut add = |from: f64, to: f64, least: f64, more: &str, less: &str| {
        if (to - from).abs() >= least {
            all.push(if to > from { more } else { less }.to_string());
        }
    };
    let on = |is: bool, v: f64| if is { v } else { 0.0 };
    let gentle = |r: &Recipe| on(r.tame.enabled, r.tame.ranges.iter().sum::<f64>() + r.tame.max_cut_db);
    add(gentle(old), gentle(new), 0.1, "sharp moments softened", "sharp moments softened less");
    let squeeze = |r: &Recipe| on(r.compressor.enabled, 1.0 - 1.0 / r.compressor.ratio);
    let (o, n) = (&old.compressor, &new.compressor);
    if (squeeze(new) - squeeze(old)).abs() < 0.02 && o.enabled && n.enabled {
        // At the same ratio, a lower threshold does more.
        add(n.threshold_db, o.threshold_db, 0.5, "more compression", "less compression");
        let evens = |r: &Recipe| f64::from(u8::from(!r.compressor.keep_sections));
        let apart = "quiet and loud parts further apart again";
        add(evens(old), evens(new), 0.5, "quiet and loud parts closer together", apart);
    }
    add(squeeze(old), squeeze(new), 0.02, "more compression", "less compression");
    let hits = |r: &Recipe| on(r.punch.enabled, r.punch.amount_db);
    add(hits(old), hits(new), 0.5, "more punch", "less punch");
    let sides = |r: &Recipe| on(r.width.enabled, r.width.side_gain_db);
    add(sides(old), sides(new), 0.25, "more width", "less width");
    let rich = |r: &Recipe| on(r.saturation.enabled, r.saturation.drive_db);
    add(rich(old), rich(new), 0.1, "more saturation", "less saturation");
    let clip = |r: &Recipe| on(r.clipper.enabled, r.clipper.drive_db);
    add(clip(old), clip(new), 0.1, "more clipping", "less clipping");
    let fixed = |r: &Recipe| on(r.declip.enabled, 1.0);
    add(fixed(old), fixed(new), 0.5, "its clipped peaks rebuilt", "its clipped peaks left as they were");
    let turned = |r: &Recipe| on(r.flip.enabled, 1.0);
    add(turned(old), turned(new), 0.5, "one side turned over", "no side turned over");

    let empty = Ride::default();
    let place = |r: &Ride| (r.start_seconds, r.end_seconds);
    let find = |rides: &[Ride], at| rides.iter().find(|r| same_part(place(r), at)).cloned();
    let gone = old.rides.iter().filter(|r| find(&new.rides, place(r)).is_none());
    for r in new.rides.iter().chain(gone) {
        let at = place(r);
        let (was, is) = (find(&old.rides, at), find(&new.rides, at));
        let (was, is) = (was.as_ref().unwrap_or(&empty), is.as_ref().unwrap_or(&empty));
        let eq = |r: &Ride| Eq { enabled: true, bands: r.bands.clone(), ..Eq::default() };
        let mut here = tone(&eq(was), &eq(is));
        let level = is.gain_db - was.gain_db;
        if level.abs() >= SHOWS_DB {
            here.push(much(level, "volume"));
        }
        if !here.is_empty() {
            all.push(format!("{} from {} to {}", list(here.into_iter()), clock(at.0), clock(at.1)));
        }
    }
    // Most changes move this a little, only to keep the song as loud as it was.
    let push = new.limiter.drive_db - old.limiter.drive_db;
    if all.is_empty() && old.limiter.enabled && new.limiter.enabled && push.abs() >= 0.5 {
        all.push(if push > 0.0 { "more limiting" } else { "less limiting" }.into());
    }
    all
}

fn much(db: f64, what: &str) -> String {
    let way = if db > 0.0 { "more" } else { "less" };
    let size = if db.abs() < LITTLE_DB { "a little " } else { "" };
    format!("{size}{way} {what}")
}

/// What a filter that nobody named does, by where it sits.
fn range(hz: f64) -> &'static str {
    match hz {
        h if h < 250.0 => "low end",
        h if h < 500.0 => "body",
        h if h < 2000.0 => "midrange",
        h if h < 5000.0 => "bite",
        h if h < 10_000.0 => "treble",
        _ => "air",
    }
}

/// How the tone moved, the biggest move first.
fn tone(old: &Eq, new: &Eq) -> Vec<String> {
    let on = |eq: &Eq, db: f64| if eq.enabled { db } else { 0.0 };
    let mut moved: Vec<(&str, f64)> = Vec::new();
    let mut add = |what, db: f64| match moved.iter_mut().find(|m| m.0 == what) {
        Some(m) => m.1 += db,
        None => moved.push((what, db)),
    };
    let mut note = 0.0;
    let mut seen: Vec<&str> = Vec::new();
    let gain = |eq: &Eq, i: usize| on(eq, eq.bands.get(i).map_or(0.0, |b| b.gain_db));
    let longest = if new.bands.len() >= old.bands.len() { &new.bands } else { &old.bands };
    for (i, b) in longest.iter().enumerate() {
        let db = gain(new, i) - gain(old, i);
        match name(b) {
            "evener-bass" => note += db,
            // The first of a word's filters that moved is its main one. The others only keep the balance.
            word if !word.is_empty() && seen.contains(&word) => {}
            word => {
                if db != 0.0 {
                    seen.push(word);
                }
                let gives = GIVES.iter().find(|g| g.0 == word);
                add(gives.map_or(range(b.hz), |g| g.1), db);
            }
        }
    }
    add("low end", on(new, new.low_shelf_gain_db) - on(old, old.low_shelf_gain_db));
    add("body", on(new, new.low_mid_gain_db) - on(old, old.low_mid_gain_db));
    add(range(new.bell_hz), on(new, new.bell_gain_db) - on(old, old.bell_gain_db));
    add("treble", on(new, new.high_shelf_gain_db) - on(old, old.high_shelf_gain_db));
    moved.retain(|m| m.1.abs() >= SHOWS_DB);
    moved.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    let mut said: Vec<String> = moved.into_iter().map(|(what, db)| much(db, what)).collect();
    if note.abs() >= SHOWS_DB {
        said.push(if note < 0.0 { "one bass note turned down" } else { "one bass note back up" }.into());
    }
    match on(new, new.low_cut_hz) - on(old, old.low_cut_hz) {
        up if up > 0.5 => said.push("less deep bass".into()),
        down if down < -0.5 => said.push("more deep bass".into()),
        _ => {}
    }
    said
}

fn name(b: &Band) -> &str {
    b.word.as_deref().unwrap_or("")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn band(word: &str, gain_db: f64) -> Band {
        let shape = lastfader::recipe::Shape::Bell;
        Band { shape, hz: 3000.0, q: 1.0, gain_db, word: Some(word.into()), last_move_db: None }
    }
    fn with(bands: Vec<Band>) -> Recipe {
        let mut r = Recipe::from_toml("schema_version = 1\n[limiter]\nenabled = true\n").unwrap();
        r.eq = Eq { enabled: true, bands, ..Eq::default() };
        r
    }

    #[test]
    fn it_says_what_was_done_and_not_what_was_asked() {
        let (v1, v2) = (with(vec![]), with(vec![band("forward", 1.2), band("less-harsh", 0.0)]));
        // Two words were asked for, and one of them did nothing.
        assert_eq!(in_words("v1", &v1, &v2, 0.0), "v1 with a little more presence");
        assert_eq!(in_words("v2", &v2, &v1, 0.0), "v2 with a little less presence");
        let v3 = with(vec![band("forward", 1.2), band("less-harsh", -2.0)]);
        assert_eq!(in_words("v1", &v1, &v3, 4.0), "v1, louder, with less bite and a little more presence");
        assert_eq!(in_words("v3", &v3, &v3.clone(), 0.0), "v3, unchanged");

        let mut part = v2.clone();
        let ride = Ride {
            start_seconds: 122.0,
            end_seconds: 245.0,
            bands: vec![band("leaner", -1.8)],
            ..Ride::default()
        };
        part.rides.push(ride);
        assert_eq!(in_words("v2", &v2, &part, 0.0), "v2 with less low end from 2:02 to 4:05");

        // The main filter stays, and another one does the work this time.
        let (one, two) =
            (with(vec![band("fuller", 2.0)]), with(vec![band("fuller", 2.0), band("fuller", 2.5)]));
        assert_eq!(in_words("v1", &one, &two, 0.0), "v1 with more body");

        let mut over = v1.clone();
        over.flip.enabled = true;
        assert_eq!(in_words("v1", &v1, &over, 0.0), "v1 with one side turned over");
        assert_eq!(in_words("v2", &over, &v1, 0.0), "v2 with no side turned over");

        let mut tight = v1.clone();
        (tight.compressor.enabled, tight.compressor.threshold_db) = (true, -20.0);
        let mut tighter = tight.clone();
        tighter.compressor.threshold_db = -23.0;
        assert_eq!(in_words("v2", &tight, &tighter, 0.0), "v2 with more compression");

        let mut open = v1.clone();
        open.limiter.drive_db = -1.0;
        assert_eq!(in_words("v1", &v1, &open, -1.0), "v1, quieter, with less limiting");
        assert_eq!(
            in_words("The original", &v1, &v1.clone(), 4.0),
            "The original, louder, with the same tone"
        );
    }
}
