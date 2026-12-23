use lastfader::audio::{read_wav, write_wav, Audio, Format};
use lastfader::describe::{describe, findings, starting_point, Profile, Reductions};
use lastfader::dsp::{mono_below, punch};
use lastfader::meter::{loudest_passage, measure, GainTrace};
use lastfader::preview::{level_difference_db, match_passage, spread_lu};
use lastfader::recipe::{presets, Recipe};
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
    assert!(sharp.iter().any(|f| f.starts_with("Hits are sharper")), "{sharp:?}");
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
