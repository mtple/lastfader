use lastfader::audio::{read_wav, write_wav, Audio, Format};
use lastfader::describe::{
    against_hits, describe, findings, stands_out, starting_point, Finding, Profile, Reductions,
    AVERAGE_HIT_DB,
};
use lastfader::dsp::{mono_below, punch};
use lastfader::meter::{loudest_passage, measure, GainTrace};
use lastfader::preview::{level_difference_db, match_passage, spread_lu};
use lastfader::recipe::{presets, Recipe};
use lastfader::relate::{ending, relate};
use lastfader::{fixtures, Error};
use std::path::PathBuf;

fn temp(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lastfader-lib-{}-{name}", std::process::id()))
}

#[test]
fn float_wav_round_trip_is_exact() {
    let a = fixtures::tone(48_000, 440.0, -3.0, 0.5);
    let p = temp("float.wav");
    write_wav(&p, &a, Format::Float32, 1).unwrap();
    assert_eq!(read_wav(&p).unwrap().0, a);
    std::fs::remove_file(p).unwrap();
}

#[test]
fn pcm_never_clamps_silently() {
    let hot = Audio::new(48_000, vec![0.0, 0.0, 1.2, 0.0]).unwrap();
    let p = temp("hot.wav");
    let e: Error = write_wav(&p, &hot, Format::Pcm24, 1).unwrap_err();
    assert_eq!(e.code, "pcm_overload");
    write_wav(&p, &hot, Format::Float32, 1).unwrap();
    assert_eq!(read_wav(&p).unwrap().0.samples()[2], 1.2);
    std::fs::remove_file(p).unwrap();
}

#[test]
fn bad_audio_is_refused() {
    assert_eq!(Audio::new(48_000, vec![0.0, f32::NAN]).unwrap_err().code, "nonfinite_audio");
    let p = temp("mono.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(&p, spec).unwrap();
    w.write_sample(1i16).unwrap();
    w.finalize().unwrap();
    assert_eq!(read_wav(&p).unwrap_err().code, "unsupported_channels");
    std::fs::write(&p, b"not a wav").unwrap();
    assert_eq!(read_wav(&p).unwrap_err().code, "unreadable_wav");
    std::fs::remove_file(p).unwrap();
}

#[test]
fn meter_reads_a_reference_tone() {
    // EBU Tech 3341, case 1: a stereo 1 kHz sine at -23 dBFS reads -23 LUFS.
    let m = measure(&fixtures::tone(48_000, 1000.0, -23.0, 20.0)).unwrap();
    assert!((m.integrated_lufs.unwrap() + 23.0).abs() < 0.1, "{m:?}");
    assert!((m.true_peak_dbtp.unwrap() + 23.0).abs() < 0.1, "{m:?}");
    let silent = measure(&Audio::new(48_000, vec![0.0; 96_000]).unwrap()).unwrap();
    assert_eq!(silent.integrated_lufs, None);
}

#[test]
fn finds_the_loudest_passage() {
    let quiet = fixtures::tone(48_000, 500.0, -30.0, 20.0);
    let loud = fixtures::tone(48_000, 500.0, -12.0, 10.0);
    let mut s = quiet.samples().to_vec();
    s.extend_from_slice(loud.samples());
    s.extend_from_slice(quiet.samples());
    let (start, len) = loudest_passage(&Audio::new(48_000, s).unwrap(), 10.0).unwrap();
    assert_eq!((start, len), (20 * 48_000, 10 * 48_000));
}

#[test]
fn matching_only_turns_down_and_stays_in_tolerance() {
    let a = fixtures::song(48_000, 7);
    let versions = [&a, &a.gained(5.0), &a.gained(-4.0)];
    let m = match_passage(&versions, 20 * 48_000, 10 * 48_000).unwrap();
    assert!(m.gains_db.iter().all(|g| *g <= 1e-9), "{:?}", m.gains_db);
    assert!(spread_lu(&m.clips).unwrap() < 0.01);
    assert!(level_difference_db(&m.clips[0], &m.clips[1]) < 0.01);
}

#[test]
fn gain_trace_recovers_known_reduction() {
    let a = fixtures::tone(48_000, 1000.0, -6.0, 1.0);
    let t = GainTrace::from_stage(&a, &a.gained(-3.0), 0.0);
    assert!((t.summary().average_db.unwrap() - 3.0).abs() < 0.01);
    let idle = GainTrace::from_stage(&a, &a, 0.0).summary();
    assert_eq!((idle.average_db, idle.active_share), (None, 0.0));
}

#[test]
fn recipes_round_trip_and_reject_mistakes() {
    let all = presets();
    assert_eq!(all.len(), 5);
    for r in &all {
        assert_eq!(&Recipe::from_toml(&r.to_toml()).unwrap(), r);
    }
    let mut r = all[1].clone();
    assert_eq!(r.set("compressor.ratio", "1.75").unwrap(), 3.0);
    assert_eq!(r.compressor.ratio, 1.75);
    let same = r.clone();
    for (key, value, code) in [
        ("compressor.ratoi", "2", "unknown_setting"),
        ("compressor.ratio", "0.5", "out_of_range"),
        ("compressor.ratio", "nan", "out_of_range"),
        ("compressor.ratio", "lots", "bad_setting"),
        ("ratio", "2", "bad_setting"),
        ("clipper.drive_db", "2", "effect_is_off"),
        ("provenance.backend", "x", "unknown_setting"),
    ] {
        assert_eq!(r.set(key, value).unwrap_err().code, code, "{key}={value}");
    }
    assert_eq!(r, same, "a refused change must leave the recipe alone");
    assert_eq!(Recipe::from_toml("schema_version = 1\nmystery = 2").unwrap_err().code, "bad_recipe");
    assert_eq!(Recipe::from_toml("schema_version = 9").unwrap_err().code, "unsupported_schema");
}

#[test]
fn finds_where_the_song_changes() {
    // The test song changes level at 20, 50 and 70 seconds.
    let song = fixtures::song(48_000, 42);
    let starts: Vec<f64> = Profile::new(&song).sections().iter().map(|s| s.start_seconds).collect();
    assert_eq!(starts.len(), 4, "{starts:?}");
    for (found, real) in starts.iter().zip([0.0, 20.0, 50.0, 70.0]) {
        assert!((found - real).abs() <= 1.0, "{starts:?}");
    }
    let steady = fixtures::tone(48_000, 300.0, -12.0, 40.0);
    assert_eq!(Profile::new(&steady).sections().len(), 1);
}

#[test]
fn findings_name_real_changes_and_stay_quiet_otherwise() {
    let song = fixtures::song(48_000, 42);
    let sections = Profile::new(&song).sections();
    let read = |a: &Audio| describe(a, &sections, &Reductions::default()).unwrap();
    let before = read(&song);
    let same = findings(&sections, ("the original", &before), ("v1", &read(&song.gained(-3.0))));
    assert!(same.is_empty(), "a volume change alone is not a change in sound: {same:?}");
    let sharp = findings(&sections, ("the original", &before), ("v1", &read(&punch(&song, 6.0))));
    assert!(sharp.iter().any(|f| f.kind == "hits" && f.change_db > 0.0), "{sharp:?}");
}

#[test]
fn mono_below_centers_only_the_bass() {
    let rate = 48_000;
    let side = |hz: f64| {
        let t = fixtures::tone(rate, hz, -12.0, 2.0);
        let s = t.samples().chunks_exact(2).flat_map(|f| [f[0], -f[1]]).collect();
        Audio::new(rate, s).unwrap()
    };
    let kept = |hz: f64| mono_below(&side(hz), 120.0).slice(48_000, 48_000).sample_peak_db() + 12.0;
    assert!(kept(40.0) < -15.0, "{}", kept(40.0));
    assert!(kept(1000.0).abs() < 0.2, "{}", kept(1000.0));
}

#[test]
fn spots_a_file_that_was_already_limited() {
    let song = fixtures::song(48_000, 42);
    let check = |a: &Audio| {
        let m = measure(a).unwrap();
        starting_point(a, m.integrated_lufs, m.true_peak_dbtp).already_mastered
    };
    assert_eq!(check(&song), "no");
    let squashed = song.gained(16.0).samples().iter().map(|s| s.clamp(-0.9, 0.9)).collect();
    assert_eq!(check(&Audio::new(48_000, squashed).unwrap()), "likely");
}

/// The test song with a sustained part added between two times.
fn with_part(hz: f64, level_db: f64, from: f64, to: f64) -> Audio {
    let song = fixtures::song(48_000, 42);
    let part = fixtures::tone(48_000, hz, level_db, song.seconds());
    let mixed = song.samples().iter().zip(part.samples()).enumerate().map(|(i, (s, p))| {
        let t = (i / 2) as f64 / 48_000.0;
        if (from..to).contains(&t) {
            s + p
        } else {
            *s
        }
    });
    Audio::new(48_000, mixed.collect()).unwrap()
}

#[test]
fn tells_a_different_mix_from_a_master_of_the_same_one() {
    let song = fixtures::song(48_000, 42);
    let clipped = song.gained(6.0).samples().iter().map(|s| s.clamp(-0.6, 0.6)).collect();
    let mastered = Audio::new(48_000, clipped).unwrap();
    for same in [song.gained(-7.0), mastered] {
        let r = relate(&song, &same);
        assert_eq!((r.verdict.as_str(), r.changes.len()), ("same mix", 0), "{r:?}");
    }
    let louder_part = relate(&song, &with_part(330.0, -16.0, 0.0, 100.0));
    assert!(louder_part.verdict.contains("different mix"), "{louder_part:?}");
    let unrelated = fixtures::tone(48_000, 700.0, -12.0, 100.0);
    assert_eq!(relate(&song, &unrelated).verdict, "not the same recording");
}

#[test]
fn finds_a_part_that_is_louder_in_one_place() {
    let song = fixtures::song(48_000, 42);
    let found = relate(&song, &with_part(2200.0, -30.0, 70.0, 100.0)).changes;
    let place = found.iter().find(|f| f.change_db > 0.0).expect("should notice the part");
    assert!((place.start_seconds.unwrap() - 70.0).abs() <= 2.0, "{found:?}");
    assert_eq!(place.range, ["upper-mids"], "{found:?}");
}

#[test]
fn lines_up_a_master_with_a_trimmed_start() {
    let song = fixtures::song(48_000, 42);
    let trimmed = song.starting_at(1.25);
    let r = relate(&song, &trimmed);
    assert!((r.starts_later_seconds + 1.25).abs() < 0.001 && r.verdict == "same mix", "{r:?}");
    let back = trimmed.starting_at(r.starts_later_seconds).with_frames(song.frames());
    assert_eq!(back.samples()[200_000..300_000], song.samples()[200_000..300_000]);
}

#[test]
fn says_what_stands_out_in_one_mix() {
    let look = |a: &Audio| -> Vec<Finding> {
        let sections = Profile::new(a).sections();
        stands_out(a, &sections, &describe(a, &sections, &Reductions::default()).unwrap())
    };
    let song = fixtures::song(48_000, 42);
    let kinds = |f: &[Finding]| f.iter().map(|f| f.kind.clone()).collect::<Vec<_>>();
    let before = look(&song);
    assert!(!kinds(&before).iter().any(|k| k == "balance" || k == "peaks"), "{before:?}");

    // One side turned down, and one hit turned up.
    let mut s: Vec<f32> = song.samples().iter().enumerate().map(|(i, v)| v * [0.5, 0.35][i % 2]).collect();
    let peak = s.iter().fold(0f32, |m, v| m.max(v.abs()));
    (s[42 * 96_000], s[42 * 96_000 + 2]) = (peak * 1.8, -peak * 1.8);
    let found = look(&Audio::new(48_000, s).unwrap());
    let balance = found.iter().find(|f| f.kind == "balance").expect("should notice the left side is louder");
    assert!((balance.change_db - 3.1).abs() < 1.0 && balance.text.contains("left"), "{balance:?}");
    let hit = found.iter().find(|f| f.kind == "peaks").expect("should notice the loud hit");
    assert!((hit.start_seconds.unwrap() - 42.0).abs() < 0.3 && hit.text.contains("0:42"), "{hit:?}");

    let bright = look(&with_part(9000.0, -20.0, 80.0, 92.0));
    let highs = bright
        .iter()
        .find(|f| f.range == ["highs"] && f.change_db > 2.0)
        .unwrap_or_else(|| panic!("{bright:?}"));
    assert!((highs.start_seconds.unwrap() - 80.0).abs() <= 2.0, "{bright:?}");
}

#[test]
fn every_record_is_complete() {
    let all = lastfader::records::all().unwrap();
    assert!(all.len() >= 30);
    for r in &all {
        assert!(!r.people.is_empty() && !r.reading.mix.is_empty(), "{}", r.line());
        for word in &r.reading.mastering {
            lastfader::sound::parse(word).unwrap_or_else(|_| panic!("{}: {word}", r.line()));
        }
        assert!(r.facts.len() >= 4, "{} has too few facts", r.line());
        for f in &r.facts {
            assert!(["playing", "recording", "mixing", "mastering"].contains(&f.stage.as_str()), "{f:?}");
            assert!(["yes", "likely", "disputed"].contains(&f.sure.as_str()), "{f:?}");
            assert!(f.source.starts_with("http") && !f.text.contains('"'), "{f:?}");
        }
    }
}

#[test]
fn finds_records_by_any_part_of_the_name() {
    let find =
        |n: &str| lastfader::records::find(n).map(|r| r.iter().map(|r| r.title.clone()).collect::<Vec<_>>());
    for name in ["come together", "Beatles", "abbey road", "beatles come"] {
        assert_eq!(find(name).unwrap(), ["Come Together"], "{name}");
    }
    assert_eq!(find("no such song").unwrap_err().code, "record_not_found");
}

#[test]
fn compares_tone_with_the_average_hit() {
    let mut r = read_all(&fixtures::song(48_000, 42));
    r.tone_db = AVERAGE_HIT_DB;
    assert!(against_hits(&r).is_empty());
    r.tone_db[4] -= 10.0;
    let found = against_hits(&r);
    assert_eq!((found.len(), found[0].range.join(","), found[0].change_db), (1, "highs".into(), -10.0));
}

fn read_all(a: &Audio) -> lastfader::describe::Reading {
    describe(a, &[], &Reductions::default()).unwrap().overall
}

#[test]
fn notices_silence_and_cut_off_endings() {
    let mut s = fixtures::tone(48_000, 300.0, -20.0, 5.0).samples().to_vec();
    assert!(ending(&Audio::new(48_000, s.clone()).unwrap()).cut_off_at_db.is_some());
    s.extend(vec![0.0; 10 * 96_000]);
    let end = ending(&Audio::new(48_000, s).unwrap());
    assert!((end.silence_seconds - 10.0).abs() < 0.1 && end.cut_off_at_db.is_none(), "{end:?}");
}
