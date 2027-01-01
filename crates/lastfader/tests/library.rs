use lastfader::audio::{encode_wav, read_wav, write_wav, Audio, Format, Rng};
use lastfader::deep::{cut_for, deep_bass, MOST_DB};
use lastfader::describe::{
    describe, findings, stands_out, starting_point_in, Description, Finding, Profile, Reading, Reductions,
    AVERAGE_HIT_DB,
};
use lastfader::dsp::{eq_filters, filtered, low_cut, mono_below, punch, Biquad};
use lastfader::faults::{faults, upside_down};
use lastfader::finished::{against_finished, how_much_it_means};
use lastfader::meter::{loudest_passage, measure, GainTrace};
use lastfader::phrases::means;
use lastfader::preview::{level_difference_db, match_passage, spread_lu};
use lastfader::recipe::{differences, presets, Eq, Recipe};
use lastfader::records::{all, find, sounding, Record};
use lastfader::relate::{ending, relate};
use lastfader::sound::{apply, ask, big_move, eq_gain_db, parse, take_back, Use, WORDS};
use lastfader::tone::{fits, Curve};
use lastfader::{fixtures, styles, Error};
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
fn files_get_the_plain_header_and_nothing_after_the_audio() {
    let a = fixtures::tone(44_100, 440.0, -3.0, 0.1);
    for (format, tag, bits) in [(Format::Pcm16, 1, 16), (Format::Pcm24, 1, 24), (Format::Float32, 3, 32)] {
        let bytes = encode_wav(&a, format, 1).unwrap();
        let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        assert_eq!((word(20), word(22), word(34)), (tag, 2, bits), "{format:?}");
        assert_eq!(&bytes[36..40], b"data");
        let size = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
        assert_eq!((size, size + 44), (a.frames() * 2 * bits as usize / 8, bytes.len()), "{format:?}");
    }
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
    let p = temp("bad.wav");
    for (channels, rate, code) in [(6, 48_000, "unsupported_channels"), (2, 22_050, "unsupported_rate")] {
        write_small(&p, channels, rate);
        assert_eq!(read_wav(&p).unwrap_err().code, code);
    }
    std::fs::write(&p, b"not a wav").unwrap();
    assert_eq!(read_wav(&p).unwrap_err().code, "unreadable_wav");
    std::fs::remove_file(p).unwrap();
}

fn write_small(path: &std::path::Path, channels: u16, sample_rate: u32) {
    let sample_format = hound::SampleFormat::Int;
    let spec = hound::WavSpec { channels, sample_rate, bits_per_sample: 16, sample_format };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    (0..12i16).for_each(|i| w.write_sample(i * 1000).unwrap());
    w.finalize().unwrap();
}

/// One part of a WAV, with the spare byte that odd sizes need.
fn part(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let spare = &[0][..body.len() % 2];
    [name, &(body.len() as u32).to_le_bytes()[..], body, spare].concat()
}

/// The start of a 48 kHz stereo WAV: the kind, its bits, the bytes they're in, and how many of the
/// bits count, for the longer header.
fn kind(tag: u16, bits: u16, bytes: u16, used: Option<u16>) -> Vec<u8> {
    let frame = bytes * 2;
    let mut b = [if used.is_some() { 0xFFFEu16 } else { tag }, 2].map(u16::to_le_bytes).concat();
    b.extend([48_000, 48_000 * frame as u32].map(u32::to_le_bytes).concat());
    b.extend([frame, bits].map(u16::to_le_bytes).concat());
    if let Some(used) = used {
        b.extend([22, used, 3, 0, tag].map(u16::to_le_bytes).concat());
        b.extend(b"\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71");
    }
    part(b"fmt ", &b)
}

fn riff(parts: &[&[u8]]) -> Vec<u8> {
    let body = parts.concat();
    [b"RIFF", &(body.len() as u32 + 4).to_le_bytes()[..], b"WAVE", &body].concat()
}

/// Audio that says it's `size` bytes long, whatever it is.
fn sized(size: u32, body: &[u8]) -> Vec<u8> {
    [b"data", &size.to_le_bytes()[..], body].concat()
}

/// Each sample as whole numbers of `bytes` bytes, with full scale at `bits` bits.
fn whole(audio: &[f32], bits: u32, bytes: usize) -> Vec<u8> {
    let number = |s: &f32| (*s as f64 * (1i64 << (bits - 1)) as f64) as i64;
    audio.iter().flat_map(|s| number(s).to_le_bytes()[..bytes].to_vec()).collect()
}

/// 200 frames that use all 24 bits.
fn steps() -> Vec<f32> {
    (0..400).map(|i| ((i * 7919) % 1000 - 500) as f32 / 1024.0 + 2f32.powi(-23)).collect()
}

#[test]
fn wavs_from_every_kind_of_program_open_the_same() {
    let want = steps();
    let (plain, data) = (kind(1, 24, 3, None), part(b"data", &whole(&want, 24, 3)));
    let float: Vec<u8> = want.iter().flat_map(|s| s.to_le_bytes()).collect();
    let double: Vec<u8> = want.iter().flat_map(|s| (*s as f64).to_le_bytes()).collect();
    let old_float: Vec<u8> = want.iter().flat_map(|s| (s * 32768.0).to_le_bytes()).collect();
    let boxed = |body: &[u8]| riff(&[&kind(1, 32, 4, Some(24)), &part(b"data", body)]);
    let called = |bits, bytes, body: &[u8]| riff(&[&kind(1, bits, bytes, None), &part(b"data", body)]);
    let bottom = whole(&want, 24, 4);
    let mut no_sign = bottom.clone();
    no_sign.iter_mut().skip(3).step_by(4).for_each(|top| *top = 0);
    // Peaks at full scale or over it, from a program that doesn't stop them.
    let mut peaks = bottom.clone();
    peaks[..4].copy_from_slice(&(1i32 << 23).to_le_bytes());
    let mut peaked = want.clone();
    peaked[0] = -1.0;
    let mut over = bottom.clone();
    over[..4].copy_from_slice(&(1i32 << 23 | 512).to_le_bytes());
    let long_kind = part(b"fmt ", &[&kind(3, 32, 4, None)[8..], &[0; 24]].concat());
    let big = |size: u64| {
        let sizes = part(b"ds64", &[0, size, 200].map(u64::to_le_bytes).concat());
        let mut b = riff(&[&sizes, &plain, &sized(u32::MAX, &whole(&want, 24, 3))]);
        b[..8].copy_from_slice(b"RF64\xFF\xFF\xFF\xFF");
        b
    };
    let piped = |size: u32| riff(&[&plain, &sized(size, &whole(&want, 24, 3))]);
    let note = |spare: &[u8]| riff(&[&plain, &[&part(b"LIST", b"INFOx")[..13], spare].concat(), &data]);
    // The length of these parts can be wrong, but what they hold always has the same one.
    let mut wrong_kind = kind(1, 24, 3, Some(24));
    wrong_kind[4] = 24;
    let wrong_fact = [&b"fact\xC8\0\0\0"[..], &[200, 0, 0, 0]].concat();
    let files: Vec<(&str, u16, Vec<u8>)> = vec![
        ("a wrong length for the kind", 24, riff(&[&wrong_kind, &data])),
        ("a wrong length for the fact", 24, riff(&[&plain, &wrong_fact, &part(b"PEAK", &[1; 24]), &data])),
        ("plain", 24, riff(&[&plain, &data])),
        ("an odd note before the audio", 24, note(b"\0")),
        ("another spare byte", 24, note(b" ")),
        ("no spare byte", 24, note(b"")),
        ("notes everywhere", 24, riff(&[&part(b"bext", &[7; 603]), &plain, &data, &part(b"cue ", b"x")])),
        ("24 bits in 32", 24, boxed(&whole(&want, 32, 4))),
        ("24 bits in 32, short header", 24, called(24, 4, &whole(&want, 32, 4))),
        ("24 bits at the bottom of 32", 24, boxed(&bottom)),
        ("24 bits at the bottom, with no sign above", 24, boxed(&no_sign)),
        ("24 bits at the bottom, short header", 24, called(24, 4, &no_sign)),
        ("Cool Edit's float", 32, called(24, 4, &old_float)),
        ("20 bits in 24", 20, riff(&[&kind(1, 24, 3, Some(20)), &data])),
        ("20 bits in 32", 20, called(20, 4, &whole(&want, 32, 4))),
        ("called 16-bit, in 24", 16, called(16, 3, &whole(&want, 24, 3))),
        ("called 16-bit, in 32", 16, called(16, 4, &whole(&want, 32, 4))),
        ("64-bit float", 64, riff(&[&kind(3, 64, 8, None), &part(b"data", &double)])),
        ("float with a long header", 32, riff(&[&long_kind, &part(b"data", &float)])),
        ("RF64", 24, big(1200)),
        ("RF64 made in a pipe", 24, big(0)),
        ("made in a pipe", 24, piped(u32::MAX)),
        ("made in another pipe", 24, piped(0x8000_0000)),
        ("the header counted as audio", 24, piped(1200 + 36)),
    ];
    let p = temp("kinds.wav");
    let check = |name: &str, want: &[f32], bits: u16, bytes: Vec<u8>| {
        std::fs::write(&p, bytes).unwrap();
        let (audio, info) = read_wav(&p).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(audio.samples() == want, "{name}: starts {:?}", &audio.samples()[..4]);
        assert_eq!((info.bits, info.note), (bits, None), "{name}");
    };
    for (name, bits, bytes) in files {
        check(name, &want, bits, bytes);
    }

    // What the bits say about themselves isn't always enough, so these have to come out as before.
    let coarse: Vec<f32> = want.iter().map(|s| (s * 1024.0).floor() / 1024.0).collect();
    check("16-bit audio at the bottom of 32", &coarse, 24, boxed(&whole(&coarse, 24, 4)));
    let quiet: Vec<f32> = want.iter().map(|s| (s * 8192.0).floor() / 2f32.powi(30)).collect();
    check("very quiet, all 32 bits", &quiet, 32, called(32, 4, &whole(&quiet, 32, 4)));
    check("a peak at full scale, at the bottom of 32", &peaked, 24, boxed(&peaks));
    let mut coarse_peak = whole(&coarse, 24, 4);
    coarse_peak[..4].copy_from_slice(&(1i32 << 23).to_le_bytes());
    let peaked = [&[-1.0], &coarse[1..]].concat();
    check("a peak at full scale in 16-bit audio at the bottom", &peaked, 24, boxed(&coarse_peak));
    let peaked = [&[-1.0 + 2f32.powi(-14)], &want[1..]].concat();
    check("a peak over full scale, at the bottom of 32", &peaked, 24, boxed(&over));
    // A quiet recording with one loud moment, in all 32 bits.
    let mut quiet: Vec<f32> = want.iter().map(|s| (s * 1e6).floor() / 2f32.powi(31)).collect();
    quiet[200] = 0.5;
    check("quiet with a loud moment, 32 bits called 24", &quiet, 24, boxed(&whole(&quiet, 32, 4)));
    let loud: Vec<f32> = want.iter().map(|s| s * 32768.0).collect();
    let as_float: Vec<u8> = loud.iter().flat_map(|s| s.to_le_bytes()).collect();
    check(
        "float at the scale of 16-bit",
        &loud,
        32,
        riff(&[&kind(3, 32, 4, None), &part(b"data", &as_float)]),
    );
    // Quiet audio at the top of the box reaches past what the bottom can hold.
    let quiet: Vec<f32> = want.iter().map(|s| (s * 131_072.0).floor() / 2f32.powi(23)).collect();
    check("quiet, 24 bits in 32", &quiet, 24, boxed(&whole(&quiet, 32, 4)));
    std::fs::remove_file(p).unwrap();
}

#[test]
fn wavs_that_cannot_be_used_say_why() {
    let p = temp("why.wav");
    let (plain, audio) = (kind(1, 24, 3, None), whole(&steps(), 24, 3));
    let floats = |all: &[f32]| {
        let bytes: Vec<u8> = all.iter().flat_map(|s| s.to_le_bytes()).collect();
        riff(&[&kind(3, 32, 4, None), &part(b"data", &bytes)])
    };
    let mut spike = vec![0.1f32; 100_000];
    spike[96_000] = 5000.0;
    for (says, bytes) in [
        ("is an MP3 file", b"ID3\x04\0\0\0\0\0\0\0\0\0\0".to_vec()),
        ("is an AIFF file", b"FORM\0\0\0\0AIFFCOMM".to_vec()),
        ("is empty", vec![]),
        ("stops early: 50%", riff(&[&plain, &sized(2400, &audio)])),
        ("has no audio in it", riff(&[&plain])),
        ("never got its length filled in", riff(&[&plain, &sized(0, &audio)])),
        ("doesn't add up", riff(&[&kind(1, 32, 2, None), &part(b"data", &audio)])),
        ("doesn't add up", riff(&[&kind(3, 32, 8, None), &part(b"data", &audio)])),
        ("compressed", riff(&[&kind(7, 8, 1, None), &part(b"data", &audio)])),
        ("at 1.0 seconds: a sample there is over 60 dB too loud", floats(&spike)),
        ("at 0.0 seconds: a sample there is over 60 dB too loud", floats(&[1e30; 4])),
        ("at 0.0 seconds: a sample there is not a number", floats(&[f32::NAN; 4])),
    ] {
        std::fs::write(&p, bytes).unwrap();
        let e = read_wav(&p).unwrap_err();
        assert!(e.message.contains(says) && e.hint.is_some(), "{says}: {e}");
    }

    // Audio that isn't used gets a note, and other things after it don't.
    let data = part(b"data", &audio);
    let after = |what: &[u8]| [&data, what].concat();
    let tone: Vec<f32> = (0..96_000).map(|i| (i as f32 * 0.02).sin() * 0.3).collect();
    // Bytes as in a picture.
    let mut x = 1u32;
    let mut byte = || {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (x >> 24) as u8
    };
    let picture: Vec<u8> = (0..400_000).map(|_| byte()).collect();
    for (name, says, rest) in [
        ("two pieces", "a second piece of audio", after(&data)),
        (
            "two pieces with a note between",
            "a second piece of audio",
            after(&[part(b"LIST", b"INFOx"), data.clone()].concat()),
        ),
        ("a short size", "1 more seconds", after(&whole(&tone, 24, 3))),
        ("a tag", "", after(&[b"ID3", &picture[..]].concat())),
        ("a picture that was cut off", "", after(&sized(500_000, &picture))),
        ("a picture with its size backwards", "", after(&[b"id3 \0\x06\x1A\x80", &picture[..]].concat())),
        ("a part with an odd name", "", after(&[b"\x01\x02\x03\x04\x80\x1A\x06\0", &picture[..]].concat())),
        ("silence", "", after(&[0; 400_000])),
    ] {
        std::fs::write(&p, riff(&[&plain, &rest])).unwrap();
        let (a, info) = read_wav(&p).unwrap();
        let note = info.note.unwrap_or_default();
        assert_eq!(a.samples(), steps(), "{name}");
        assert!(note.contains(says) && note.is_empty() == says.is_empty(), "{name}: {note}");
    }
    // An odd length of audio, with a spare byte that isn't zero before the next part.
    let mono = |more: &[u8]| {
        let mut one = kind(1, 24, 3, None);
        one[10] = 1;
        one[20] = 3;
        riff(&[&one, &sized(1197, &audio[..1197]), b"\xFF", more])
    };
    for (says, more) in [("", part(b"id3 ", &picture)), ("a second piece of audio", data.clone())] {
        std::fs::write(&p, mono(&more)).unwrap();
        let note = read_wav(&p).unwrap().1.note.unwrap_or_default();
        assert!(note.contains(says) && note.is_empty() == says.is_empty(), "{note}");
    }

    // Peaks over full scale at the bottom of 32, or quiet audio in all of it. Nothing can tell, so it says so.
    let mut peaks = whole(&steps(), 24, 4);
    peaks.chunks_exact_mut(4).take(12).for_each(|b| b.copy_from_slice(&9_000_001i32.to_le_bytes()));
    std::fs::write(&p, riff(&[&kind(1, 32, 4, Some(24)), &part(b"data", &peaks)])).unwrap();
    let note = read_wav(&p).unwrap().1.note.unwrap_or_default();
    assert!(note.contains("48 dB louder"), "{note}");

    // A terabyte that's nearly all holes. It has to stop before asking for the memory.
    std::fs::write(&p, riff(&[&plain, &sized(u32::MAX, &audio)])).unwrap();
    std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(1 << 40).unwrap();
    let e = read_wav(&p).unwrap_err();
    assert!(e.message.contains("hours long"), "{e}");
    std::fs::remove_file(p).unwrap();
}

#[test]
fn opens_mono_and_high_rate_files() {
    let p = temp("mono.wav");
    write_small(&p, 1, 96_000);
    let (a, info) = read_wav(&p).unwrap();
    assert_eq!((a.rate(), a.frames(), info.frames, info.channels), (96_000, 12, 12, 1));
    assert!(a.samples().chunks_exact(2).all(|f| f[0] == f[1]), "mono plays from both sides");
    assert_eq!(a.samples()[4], 2000.0 / 32768.0);
    assert!(faults(&a, 1).is_empty(), "a tiny file is no trouble");
    let saved = r#"{"sample_rate_hz":48000,"bits":24,"float":false,"frames":1}"#;
    let saved: lastfader::WavInfo = serde_json::from_str(saved).unwrap();
    assert_eq!(saved.channels, 2, "songs saved by older builds still open");
    write_small(&p, 2, 176_400);
    assert_eq!(read_wav(&p).unwrap().1.channels, 2);
    std::fs::remove_file(p).unwrap();
}

#[test]
fn finished_files_keep_the_rate_of_the_mix() {
    let rate = |key: &str, mix: u32| lastfader::destination::find(key).unwrap().rate_for(mix);
    for key in ["streaming", "vinyl", "download", "club"] {
        assert_eq!([44_100, 48_000, 96_000].map(|r| rate(key, r)), [44_100, 48_000, 48_000], "{key}");
    }
    assert_eq!([44_100, 96_000].map(|r| rate("social", r)), [48_000; 2]);
    assert_eq!([48_000, 192_000].map(|r| rate("cd", r)), [44_100; 2]);
}

const RATE: usize = 48_000;

/// The first seconds of the test song's louder part, changed one frame at a time.
fn changed(mut f: impl FnMut(usize, f32, f32) -> [f32; 2]) -> Audio {
    static SONG: std::sync::OnceLock<Audio> = std::sync::OnceLock::new();
    let song = SONG.get_or_init(|| fixtures::song(48_000, 42).slice(14 * RATE, 24 * RATE));
    let out = song.samples().chunks_exact(2).enumerate().flat_map(|(i, s)| f(i, s[0], s[1])).collect();
    Audio::new(48_000, out).unwrap()
}

fn names(a: &Audio) -> Vec<String> {
    faults(a, 2).into_iter().map(|f| f.fault.unwrap()).collect()
}

/// Everything above `hz` gone at once, the way a lossy encoder does it.
fn brick_wall(a: &Audio, hz: f64) -> Audio {
    use rustfft::{num_complex::Complex, FftPlanner};
    let n = a.frames();
    let mut v: Vec<Complex<f32>> = a.samples().chunks_exact(2).map(|s| Complex::new(s[0], s[1])).collect();
    let mut plan = FftPlanner::new();
    plan.plan_fft_forward(n).process(&mut v);
    for (k, c) in v.iter_mut().enumerate() {
        if k.min(n - k) as f64 * 48_000.0 / n as f64 > hz {
            *c = Complex::default();
        }
    }
    plan.plan_fft_inverse(n).process(&mut v);
    Audio::new(48_000, v.iter().flat_map(|c| [c.re / n as f32, c.im / n as f32]).collect()).unwrap()
}

#[test]
fn a_short_gap_on_one_side_says_how_long_it_is() {
    let gone = |from: f64, to: f64| {
        let within = move |i: usize| (from..to).contains(&(i as f64 / RATE as f64));
        faults(&changed(|i, l, r| [l, if within(i) { 0.0 } else { r }]), 2)[0].text.clone()
    };
    assert!(gone(10.1, 10.8).contains("the right side at 0:10, for 0.7 seconds"), "{}", gone(10.1, 10.8));
    assert!(gone(10.1, 13.0).contains("the right side from 0:10 to 0:13"));
}

#[test]
fn finds_each_fault_and_says_where() {
    let at = |i: usize, t: f64| i == (t * RATE as f64) as usize;
    let within = |i: usize, a: f64, b: f64| (a..b).contains(&(i as f64 / RATE as f64));
    let cut = |x: f32, gone: bool| if gone { 0.0 } else { x };
    let hot = |x: f32| (x * 4.0).clamp(-0.9, 0.9);
    for (name, audio) in [
        ("upside down", changed(|_, l, r| [l, -r])),
        ("identical sides", changed(|_, l, _| [l, l])),
        ("silent side", changed(|_, l, _| [l, 0.0])),
        ("missing side", changed(|i, l, r| [l, cut(r, within(i, 10.1, 13.0))])),
        ("dropout", changed(|i, l, r| [l, r].map(|x| cut(x, within(i, 10.1, 10.12))))),
        ("click", changed(|i, l, r| [l + if at(i, 10.7) { 0.4 } else { 0.0 }, r])),
        ("clipping", changed(|_, l, r| [hot(l), hot(r)])),
        ("constant offset", changed(|_, l, r| [l + 0.03, r])),
        ("silence at the start", changed(|_, l, r| [l, r]).starting_at(-5.0)),
        ("lossy copy", brick_wall(&changed(|_, l, r| [l, r]), 16_300.0)),
    ] {
        assert_eq!(names(&audio), [name]);
        let f = &faults(&audio, 2)[0];
        assert_eq!(f.kind, "fault");
        if ["missing side", "dropout", "click"].contains(&name) {
            assert!(f.text.contains("0:10"), "{}", f.text);
            assert!((f.start_seconds.unwrap() - 10.4).abs() < 0.4, "{f:?}");
        }
    }
    // A mono file is meant to have one side, but it can still be clipped.
    let mono = changed(|_, l, _| [hot(l); 2]);
    assert_eq!(faults(&mono, 1)[0].fault.as_deref(), Some("clipping"));
    let bass = changed(|i, l, r| {
        let b = 0.3 * (std::f32::consts::TAU * 50.0 * i as f32 / RATE as f32).sin();
        [l + b, r - b]
    });
    assert_eq!(faults(&bass, 2)[0].range, ["low end"], "only the bass is upside down");
    // Flipping a whole side would only move that problem to the rest of the song.
    assert!(!faults(&bass, 2)[0].text.contains("flip.enabled") && !upside_down(&bass));
}

#[test]
fn a_flipped_side_comes_back_exactly() {
    let song = changed(|i, l, r| if i < 100 { [0.0, 0.0] } else { [l, r] });
    let over = changed(|i, l, r| if i < 100 { [0.0, -0.0] } else { [l, -r] });
    assert!(faults(&over, 2)[0].text.contains("--set flip.enabled=true"));
    assert!(upside_down(&over) && !upside_down(&song));
    assert_eq!(over.flipped().pcm_sha256(), song.pcm_sha256());
    assert_eq!(names(&over.flipped()), Vec::<String>::new());
}

#[test]
fn rebuilds_clipped_tops_and_leaves_the_rest_alone() {
    use lastfader::declip::declip;
    // How far the error is under the song, in dB.
    let under = |song: &Audio, other: &Audio| {
        let power = |x: &mut dyn Iterator<Item = f32>| x.map(|v| (v as f64).powi(2)).sum::<f64>();
        let off = power(&mut song.samples().iter().zip(other.samples()).map(|(a, b)| a - b));
        10.0 * (power(&mut song.samples().iter().copied()) / off).log10()
    };
    let song = changed(|_, l, r| [l, r]);
    let top = 0.6 * song.samples().iter().fold(0f32, |m, v| m.max(v.abs()));
    let cut = |x: f32| x.clamp(-top, top);
    let clipped = changed(|_, l, r| [cut(l), cut(r)]);
    // Turned down afterwards too, because clipping doesn't have to end at full scale.
    for db in [0.0, -7.0] {
        let (song, clipped) = (song.gained(db), clipped.gained(db));
        let top = clipped.sample_peak_db();
        let repaired = declip(&clipped).expect("it's clipped");
        let (was, now) = (under(&song, &clipped), under(&song, &repaired));
        assert!(now > was + 5.0, "{was:.1} dB before, {now:.1} dB after");
        for (a, b) in clipped.samples().iter().zip(repaired.samples()) {
            let at_the_top = 20.0 * (a.abs().max(1e-9) as f64).log10() > top - 0.01;
            assert!(if at_the_top { b.abs() >= a.abs() && a * b > 0.0 } else { a == b }, "{a} {b}");
        }
        assert_eq!(declip(&clipped), Some(repaired), "it always comes out the same");
    }
    // Only the side that's clipped.
    let left = changed(|_, l, r| [cut(l), r]);
    let [_, right] = declip(&left).unwrap().channels();
    assert_eq!(right, left.channels()[1]);
    // Nothing wrong, and a limiter.
    for (what, fine) in [("clean", song.clone()), ("limited", limited(&song, 14.0))] {
        assert_eq!(declip(&fine), None, "{what}");
    }
    assert_eq!(declip(&Audio::new(48_000, vec![0.0; 960]).unwrap()), None);
}

#[test]
fn healthy_songs_have_no_faults() {
    let tau = std::f64::consts::TAU;
    let song = changed(|_, l, r| [l, r]);
    let mut slope = [[(); 4]; 2].map(|s| s.map(|_| lastfader::dsp::Biquad::low_pass(3000.0, 48_000)));
    let mut dull = |c: usize, x: f32| slope[c].iter_mut().fold(x as f64, |v, f| f.run(v)) as f32;
    let dark = changed(|_, l, r| [dull(0, l), dull(1, r)]);
    let wide = changed(|_, l, r| {
        let (m, s) = ((l + r) / 2.0 * 0.6, (l - r) / 2.0 * 3.0);
        [m + s, m - s]
    });
    // One plucked string that moves from side to side, with silence between the notes.
    let sparse = (0..20 * RATE)
        .flat_map(|i| {
            let t = i as f64 / RATE as f64;
            let v = (0.5 * (-6.0 * (t % 2.0)).exp() * (tau * 220.0 * t).sin()) as f32;
            if t % 4.0 < 2.0 {
                [v, 0.0]
            } else {
                [0.0, v]
            }
        })
        .collect();
    let sparse = Audio::new(48_000, sparse).unwrap();
    // Naive synths jump all the time, and that's their sound.
    let buzz = |i: usize, hz: f64| ((i as f64 * hz / RATE as f64) % 1.0 - 0.5) as f32;
    let synth = changed(|i, l, r| [0.3 * l + buzz(i, 110.0), 0.3 * r + buzz(i, 110.4)]);
    let square = (0..10 * RATE).flat_map(|i| [if i / 400 % 2 == 0 { 0.9 } else { -0.9 }; 2]);
    let square = Audio::new(48_000, square.collect()).unwrap();
    let sine = fixtures::tone(48_000, 40.0, 0.0, 10.0);
    for (what, audio) in [
        ("plain", song.clone()),
        ("limited", limited(&song, 14.0)),
        ("dark", dark),
        ("wide", wide),
        ("sparse", sparse),
        ("synth", synth),
    ] {
        assert_eq!(names(&audio), [""; 0], "{what}");
    }
    for audio in [square, sine] {
        assert_eq!(names(&audio), ["identical sides"]);
    }
}

/// A simple limiter that sees peaks coming, 5 ms ahead.
fn limited(a: &Audio, drive_db: f64) -> Audio {
    const AHEAD: usize = 240;
    let x = a.gained(drive_db);
    let peaks: Vec<f32> = x.samples().chunks_exact(2).map(|s| s[0].abs().max(s[1].abs())).collect();
    let need: Vec<f32> = peaks.chunks(AHEAD).map(|w| 0.9 / w.iter().fold(0.9f32, |m, v| m.max(*v))).collect();
    // The lowest of the blocks around each point, joined by straight lines.
    let low =
        |b: usize| need[b.saturating_sub(1)..(b + 1).min(need.len())].iter().copied().fold(1.0, f32::min);
    let out = x.samples().chunks_exact(2).enumerate().flat_map(|(i, s)| {
        let (b, t) = (i / AHEAD, (i % AHEAD) as f32 / AHEAD as f32);
        let g = low(b) * (1.0 - t) + low(b + 1) * t;
        [s[0] * g, s[1] * g]
    });
    Audio::new(a.rate(), out.collect()).unwrap()
}

#[test]
fn vinyl_minds_bass_that_cancels_and_not_bass_that_is_wide() {
    use lastfader::vinyl::{bass_out_of_phase, s_sounds};
    let bass = |i: usize, hz: f64| (0.3 * (std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin()) as f32;
    assert_eq!(bass_out_of_phase(&changed(|_, l, r| [l, r])), None);
    let wide = changed(|i, l, r| [l + bass(i, 60.0), r + 0.3 * bass(i, 60.0)]);
    assert_eq!(bass_out_of_phase(&wide), None);
    let flipped = changed(|i, l, r| {
        let b = if (5 * RATE..9 * RATE).contains(&i) { bass(i, 60.0) } else { 0.0 };
        [l + b, r - b]
    });
    let found = bass_out_of_phase(&flipped).unwrap();
    let (first, last) = (found.places[0].0, found.places[found.places.len() - 1].1);
    assert!((first - 5.0).abs() <= 0.5 && (last - 9.0).abs() <= 0.5, "{found:?}");
    assert_eq!(bass_out_of_phase(&mono_below(&flipped, 200.0)), None, "centering fixes it");

    // Three hisses over the song.
    let mut rng = lastfader::audio::Rng::new(5);
    let hiss = changed(|i, l, r| {
        let on = [3.0, 9.0, 16.0].iter().any(|t| (0.0..0.1).contains(&(i as f64 / RATE as f64 - t)));
        let h = if on { (rng.unit() - 0.5) as f32 } else { 0.0 };
        [l + h, r + h]
    });
    let times = s_sounds(&hiss);
    assert_eq!(times.len(), 3, "{times:?}");
    assert!(times.iter().zip([3.0, 9.0, 16.0]).all(|(a, b)| (a - b).abs() <= 0.1), "{times:?}");
    assert!(s_sounds(&fixtures::tone(48_000, 300.0, -12.0, 5.0)).is_empty());
}

#[test]
fn knows_what_players_do_to_the_level() {
    use lastfader::destination::playback_change;
    assert_eq!(playback_change(-9.0, -2.0), (-5.0, -5.0));
    // Spotify's own example: -20 LUFS with peaks at -5 dB is raised to -16.
    assert_eq!(playback_change(-20.0, -5.0), (4.0, 0.0));
    assert_eq!(playback_change(-15.0, -5.0), (1.0, 0.0));
    assert_eq!(playback_change(-16.0, -0.3), (0.0, 0.0));
}

#[test]
fn finds_the_band_that_cancels_in_mono() {
    use lastfader::mono::lost_in_mono;
    let song = lost_in_mono(&changed(|_, l, r| [l, r]));
    assert!(!song.is_empty() && song.iter().all(|b| b.1 <= 3.0), "{song:?}");
    // A 1 kHz part that's upside down on one side.
    let part = |i: usize| 0.2 * (std::f32::consts::TAU * 1000.0 * (i % RATE) as f32 / RATE as f32).sin();
    let lost = lost_in_mono(&changed(|i, l, r| [l + part(i), r - part(i)]));
    let worst: Vec<_> = lost.iter().filter(|b| b.1 >= 6.0).map(|b| b.0).collect();
    assert_eq!(worst, ["mids"], "{lost:?}");
}

#[test]
fn loud_streaming_files_get_more_room() {
    let down = |key: &str, lufs, peak| lastfader::destination::find(key).unwrap().turn_down(lufs, peak);
    assert_eq!(down("streaming", -9.0, -1.0), 1.0);
    assert_eq!(down("streaming", -13.5, -1.0), 0.5, "quiet enough once it's down to -14");
    assert_eq!([down("streaming", -14.0, -1.0), down("streaming", -9.0, -2.5)], [0.0; 2]);
    assert_eq!(down("download", -9.0, -1.0), 0.0);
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
    // Songs saved before there was a repair keep their clipping.
    let old = all[1].to_toml().replace("[declip]\nenabled = false\n", "").replace("\"declip\",", "");
    assert!(!old.contains("declip") && !Recipe::from_toml(&old).unwrap().declip.enabled, "{old}");
    // A recipe only mentions the flip when it's on. An older version refuses one that does.
    let mut r = all[1].clone();
    let plain = r.to_toml();
    assert!(!plain.contains("flip") && Recipe::from_toml(&plain).unwrap().to_toml() == plain);
    assert_eq!(r.set("flip.enabled", "true").unwrap(), false);
    assert!(r.to_toml().contains("[flip]\nenabled = true") && r.active_effects()[0] == "flip");
    assert_eq!(Recipe::from_toml(&r.to_toml()).unwrap(), r);
    assert_eq!(differences(&all[1], &r), [("flip.enabled".into(), false.into(), true.into())]);
    assert_eq!(r.set("flip.enabled", "false").unwrap(), true);
    assert_eq!(r.to_toml(), plain);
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

/// What some sound words do to each of the five bands, on average.
fn heard_as(words: &str) -> [f64; 5] {
    let mut r = Recipe::from_toml("schema_version = 1").unwrap();
    for w in words.split(',') {
        let (word, steps) = parse(w).unwrap();
        apply(&mut r, word, steps, None).unwrap();
    }
    [(30.0, 120.0), (120.0, 500.0), (500.0, 2000.0), (2000.0, 6000.0), (6000.0, 16000.0)].map(|(lo, hi)| {
        (0..=20).map(|i| eq_gain_db(&r.eq, lo * f64::powf(hi / lo, i as f64 / 20.0))).sum::<f64>() / 21.0
    })
}

#[test]
fn tone_words_do_what_people_mean_by_them() {
    let [low, low_mid, _, upper, high] = heard_as("warmer");
    assert!(low_mid > 0.5 && low.abs() < 0.15 && upper < -0.1 && high < -0.3);
    let [low, low_mid, _, upper, high] = heard_as("brighter");
    assert!(upper > 0.5 && high > 0.5 && low < -0.2 && low_mid < 0.0);
    let [low, _, mid, upper, high] = heard_as("airier");
    assert!(high > 0.8 && upper < 0.3 && mid.abs() < 0.1 && (-0.3..0.0).contains(&low));
    let [low, low_mid, _, upper, _] = heard_as("clearer");
    assert!(low_mid < -0.5 && upper > 0.1 && low.abs() < 0.15);
    let [low, low_mid, ..] = heard_as("fuller");
    assert!(low > 0.5 && low_mid > 0.5 && (low - low_mid).abs() < 0.2);
    let [low, low_mid, ..] = heard_as("heavier");
    assert!(low > low_mid + 0.3 && low_mid > 0.3);
    for word in ["warmer", "brighter", "airier", "darker", "fuller", "heavier", "leaner", "clearer"] {
        let moved = heard_as(word);
        let most = moved.iter().fold(0f64, |m, d| m.max(d.abs()));
        assert!((0.5..1.2).contains(&most), "{word}: one step should be modest, not {moved:?}");
        // How much louder it makes a song with the tone of the average hit.
        let energy = |d: &dyn Fn(usize) -> f64| -> f64 {
            (0..5).map(|b| 10f64.powf((AVERAGE_HIT_DB[b] + d(b)) / 10.0)).sum()
        };
        let louder = 10.0 * (energy(&|b| moved[b]) / energy(&|_| 0.0)).log10();
        assert!(louder.abs() < 0.7, "{word} changes the level by {louder:.2} dB");
    }
}

/// Noise that falls off the way finished songs do, with a bump or dip of `db` at `hz`.
fn noise_with(hz: f64, db: f64) -> Audio {
    let mut rng = Rng::new(7);
    let noise: Vec<f32> = (0..48_000 * 12).map(|_| (rng.unit() - 0.5) as f32 * 0.1).collect();
    // White noise rises 3 dB an octave in equal parts of an octave. These bring it to about -3.
    let mut shape: Vec<Biquad> =
        [100.0, 400.0, 1600.0, 6400.0].iter().map(|f| Biquad::high_shelf(*f, -11.0, 48_000)).collect();
    shape.push(Biquad::bell(hz, 1.0, db, 48_000));
    filtered(&Audio::new(48_000, noise).unwrap(), &shape)
}

/// A tone curve for words that don't need one.
fn silence() -> Curve {
    Curve::read(&Audio::new(48_000, vec![0.0; 9_600]).unwrap())
}

fn asked(words: &str, song: &Curve) -> Recipe {
    let mut r = Recipe::from_toml("schema_version = 1").unwrap();
    words.split(',').for_each(|w| ask(&mut r, w, song, None).unwrap());
    r
}

#[test]
fn opposite_words_in_one_change_each_get_a_filter() {
    use lastfader::sound::ask_with;
    let song = Curve::read(&noise_with(3000.0, 0.0));
    let together = |words: &[&str]| {
        let mut r = Recipe::from_toml("schema_version = 1").unwrap();
        let all: Vec<String> = words.iter().map(|w| w.to_string()).collect();
        all.iter().for_each(|w| ask_with(&mut r, w, &all, &song, None).unwrap());
        r.eq.bands
    };
    for (a, b) in [
        ("forward", "less-harsh"),
        ("warmer", "clearer"),
        ("fuller", "leaner"),
        ("heavier", "leaner"),
        ("airier", "darker"),
        ("brighter", "darker"),
        ("less-hollow", "less-boxy"),
        ("less-hollow", "less-nasal"),
    ] {
        for (a, b) in [(a, b), (b, a)] {
            let both = together(&[a, b]);
            let of = |w: &str| both.iter().find(|x| x.word.as_deref() == Some(w)).map_or(0.0, |x| x.gain_db);
            let first = asked(a, &song).eq.bands[0].gain_db;
            assert_eq!(of(a), first, "{a},{b}: {both:?}");
            assert!(of(b) * first < 0.0 && of(b).abs() > 1.5, "{a},{b}: {both:?}");
        }
    }
    // A word on its own, and words that don't pull against each other, do what they did.
    for words in [vec!["forward"], vec!["warmer", "brighter"], vec!["fuller", "less-harsh", "airier"]] {
        assert_eq!(together(&words), asked(&words.join(","), &song).eq.bands, "{words:?}");
    }
}

#[test]
fn a_plain_tone_word_fits_the_song() {
    let one = |word: &str, song: &Curve| {
        let bands = asked(word, song).eq.bands;
        (bands[0].hz, bands[0].gain_db)
    };
    let even = Curve::read(&noise_with(3000.0, 0.0));
    let (low, high) = (Curve::read(&noise_with(2300.0, 7.0)), Curve::read(&noise_with(4200.0, 7.0)));
    let dip = Curve::read(&noise_with(3000.0, -7.0));
    let cut = |song: &Curve| -one("less-harsh", song).1;
    assert!(cut(&low) > cut(&even) && cut(&even) > cut(&dip), "a bigger bump gets a bigger cut");
    assert!(one("less-harsh", &low).0 + 300.0 < one("less-harsh", &high).0, "the cut goes to the bump");
    let deaf = silence();
    for (word, _) in WORDS.iter().filter(|w| fits(w.0)) {
        for song in [&even, &low, &high, &dip, &deaf] {
            let size = one(word, song).1.abs();
            assert!((1.5..=3.0).contains(&size), "{word} moved {size} dB");
        }
    }
    let size = |word: &str| one(word, &even);
    let (whole, little, lot) = (size("less-boxy"), size("less-boxy=little"), size("less-boxy=lot"));
    let some = size("less-boxy=some");
    assert!(some.0 == whole.0 && (some.1 - 0.75 * whole.1).abs() < 0.02, "{some:?}");
    assert_eq!(whole.0, little.0, "a little goes to the same place");
    assert!((little.1 - 0.5 * whole.1).abs() < 0.02 && (lot.1 - 1.5 * whole.1).abs() < 0.02);
}

#[test]
fn tone_words_go_on_from_each_other() {
    let song = Curve::read(&noise_with(3000.0, 0.0));
    let gains = |words: &str| asked(words, &song).eq.bands.iter().map(|b| b.gain_db).collect::<Vec<_>>();
    let first = gains("brighter")[0];
    // The same again goes further on the same filter, a bit less each time.
    let (one, two, three) = (gains("fuller")[0], gains("fuller,fuller"), gains("fuller,fuller,fuller"));
    assert!((two[0] - 1.7 * one).abs() < 0.02 && (three[0] - 2.19 * one).abs() < 0.02, "{three:?}");
    // More top is a whole move every time, even after "just a little".
    for word in ["brighter", "airier"] {
        for from in
            [word.to_string(), format!("{word}=little"), format!("{word}=some"), format!("{word},{word}")]
        {
            let (before, after) = (gains(&from), gains(&format!("{from},{word}")));
            assert!(after.len() == 1 && (1.5..=3.0).contains(&(after[0] - before[0])), "{from}: {after:?}");
        }
    }
    // The opposite takes back half, and turning again lands between the two.
    let (back, between) = (gains("brighter,darker"), gains("brighter,darker,brighter"));
    assert!(back.len() == 1 && (back[0] - first / 2.0).abs() < 0.02, "{back:?}");
    assert!(back[0] < between[0] && between[0] < first && between.len() == 1, "{between:?}");
    assert!((gains("forward,less-harsh")[0] - gains("forward")[0] / 2.0).abs() < 0.02);
    // Another complaint gets its own filter and leaves the first alone.
    let both = asked("less-boxy,warmer,less-nasal", &song).eq.bands;
    let made: Vec<_> = both.iter().map(|b| b.word.as_deref().unwrap()).collect();
    assert_eq!(made, ["less-boxy", "warmer", "warmer", "less-nasal"]);
    assert_eq!(both[0], asked("less-boxy", &song).eq.bands[0]);
    assert_eq!(gains("brighter,warmer")[0], first, "warmer adds body and leaves the top they asked for");
}

#[test]
fn less_hollow_fills_in_the_middle() {
    let song = Curve::read(&noise_with(3000.0, 0.0));
    let made = |words: &str| asked(words, &song).eq.bands;
    let first = &made("less-hollow")[0];
    assert!((400.0..=1400.0).contains(&first.hz) && (1.5..=3.0).contains(&first.gain_db), "{first:?}");
    let ends = |hz| eq_gain_db(&asked("less-hollow", &song).eq, hz);
    assert!(ends(100.0) < 0.3 && ends(6000.0) < 0.3, "the low end and the top stay");
    assert!((made("less-hollow=little")[0].gain_db - 0.5 * first.gain_db).abs() < 0.02);
    assert_eq!((made("less-hollow=1")[0].gain_db, made("less-hollow,less-hollow").len()), (1.0, 1));
    // In the same place, a cut takes back half of it, and the other way round.
    for (words, whole) in
        [("less-hollow,less-boxy", first.gain_db), ("less-boxy,less-hollow", made("less-boxy")[0].gain_db)]
    {
        let both = made(words);
        assert!(both.len() == 1 && (both[0].gain_db - whole / 2.0).abs() < 0.02, "{words}: {both:?}");
    }
    assert_eq!(made("less-hollow,warmer,forward").len(), 4, "its neighbours leave it alone");
}

#[test]
fn fuller_adds_body_even_when_the_bass_takes_up_the_level() {
    use lastfader::recipe::Shape;
    let with_bass = |db| filtered(&noise_with(3000.0, 0.0), &[Biquad::low_shelf(90.0, db, 48_000)]);
    let (even, boomy) = (with_bass(-9.0), with_bass(6.0));
    let loud = |a: &Audio| measure(a).unwrap().integrated_lufs.unwrap();
    // How much of the loudness is body.
    let body = |a: &Audio| {
        let ends = [Biquad::high_pass(120.0, 48_000), Biquad::low_pass(300.0, 48_000)];
        loud(&filtered(a, &ends)) - loud(a)
    };
    let made = |words: &str, song: &Audio| asked(words, &Curve::read(song)).eq;
    let rise = |eq: &Eq, song: &Audio| body(&filtered(song, &eq_filters(eq, 48_000))) - body(song);

    let usual = made("fuller", &even);
    assert_eq!((usual.bands.len(), usual.bands[0].shape), (1, Shape::LowShelf));
    assert!(rise(&usual, &even) > 0.0 && rise(&usual, &boomy) < 0.0, "the usual filter backfires there");
    let (once, twice) = (made("fuller", &boomy), made("fuller,fuller", &boomy));
    assert_eq!((once.bands.len(), once.bands[0].shape), (1, Shape::Bell));
    assert!(rise(&once, &boomy) > 0.5 && rise(&twice, &boomy) > rise(&once, &boomy) + 0.5);
    assert_eq!((twice.bands.len(), twice.bands[0].hz), (1, once.bands[0].hz), "again goes on from there");
    let little = made("fuller=little", &boomy).bands[0].gain_db;
    assert!((little - 0.5 * once.bands[0].gain_db).abs() < 0.02);

    // "Too far" finds the filter it used, and other words keep adding bass when they're asked to.
    let recipe = |eq: &Eq| Recipe { eq: eq.clone(), ..Recipe::from_toml("schema_version = 1").unwrap() };
    let (before, after) = (recipe(&Eq::default()), recipe(&once));
    let mut back = after.clone();
    take_back(&mut back, "fuller", 0.67, &[Use { before, after, sound: vec!["fuller".into()] }]).unwrap();
    assert!((back.eq.bands[0].gain_db - 0.33 * once.bands[0].gain_db).abs() < 0.02);
    let heavier = made("heavier", &boomy).bands;
    assert_eq!((heavier.len(), heavier[0].shape), (1, Shape::LowShelf));
}

#[test]
fn asking_for_something_new_is_always_a_clear_move() {
    let song = Curve::read(&noise_with(3000.0, 0.0));
    let top = |words: &str| eq_gain_db(&asked(words, &song).eq, 14_000.0);
    for word in ["airier", "brighter"] {
        // The softer top that comes with "warmer" isn't a bright song's cut, so it isn't just taken back.
        let both = top(&format!("warmer,{word}"));
        assert!(both > 0.5 && both - top("warmer") > 1.5, "{word}: {both}");
    }
    let more = asked("warmer,airier,warmer", &song).eq.bands;
    assert_eq!(more[1], asked("warmer", &song).eq.bands[1], "more warmth leaves the air they asked for");
}

#[test]
fn a_fitted_filter_is_saved_and_can_be_set() {
    let song = Curve::read(&noise_with(3000.0, 0.0));
    let mut r = asked("less-boxy,less-harsh", &song);
    let saved = Recipe::from_toml(&r.to_toml()).unwrap();
    assert_eq!(saved, r, "the recipe holds the sound, not the word");
    let at = |r: &Recipe| eq_gain_db(&r.eq, r.eq.bands[0].hz);
    assert_eq!(at(&saved), at(&r));
    assert!(r.set("eq.less-boxy", "-1.2").unwrap().as_f64().unwrap() < -1.4);
    assert_eq!((r.eq.bands[0].gain_db, r.eq.bands.len()), (-1.2, 2));
    assert_eq!(r.set("eq.less-boxy", "-40").unwrap_err().code, "out_of_range");
    assert_eq!(r.set("eq.less-nasal", "-1").unwrap_err().code, "unknown_setting");
    // Recipes from before these filters existed say nothing about them, and still don't.
    let old = "schema_version = 1\n[eq]\nenabled = true\nbell_gain_db = 1.0\n";
    assert!(!Recipe::from_toml(old).unwrap().to_toml().contains("bands"));
}

#[test]
fn a_number_keeps_the_fixed_step() {
    let song = Curve::read(&noise_with(3000.0, 7.0));
    let mut fixed = Recipe::from_toml("schema_version = 1").unwrap();
    apply(&mut fixed, "brighter", 1.0, None).unwrap();
    assert_eq!(asked("brighter=1", &song), fixed);
    assert_eq!((fixed.eq.bell_gain_db, fixed.eq.high_shelf_gain_db, fixed.eq.bands.len()), (0.8, 0.8, 0));
    let exact = asked("less-harsh=1,less-harsh=0.5", &song).eq.bands;
    assert_eq!((exact.len(), exact[0].gain_db), (1, -1.5));
    assert_eq!(parse("Less harsh").unwrap().0, "less-harsh");
}

#[test]
fn says_when_an_eq_move_belongs_in_the_mix() {
    let note = |set: &[(&str, &str)]| {
        let mut r = Recipe::from_toml("schema_version = 1").unwrap();
        r.eq.enabled = true;
        set.iter().for_each(|(k, v)| drop(r.set(k, v).unwrap()));
        big_move(&r.eq)
    };
    assert_eq!(note(&[]), None);
    assert_eq!(note(&[("eq.low_mid_gain_db", "2.5"), ("eq.high_shelf_gain_db", "-0.6")]), None);
    let cut = note(&[("eq.low_mid_gain_db", "-4")]).unwrap();
    assert!(cut.contains("cuts the low-mids by up to 4.0 dB") && cut.contains("mix"), "{cut}");
    let adds_up = note(&[("eq.low_shelf_gain_db", "-2.5"), ("eq.high_shelf_gain_db", "2.5")]).unwrap();
    assert!(adds_up.contains("the highs gained 4") && adds_up.contains("on the low end"), "{adds_up}");
}

#[test]
fn a_recipe_saved_before_the_words_changed_still_sounds_the_same() {
    // What "warmer,clearer" used to save. Recipes hold settings, so nothing reads the words again.
    let saved = "schema_version = 1\n[eq]\nenabled = true\nlow_shelf_gain_db = 0.8\nlow_mid_gain_db = -1.2\nhigh_shelf_gain_db = -0.6\n";
    let r = Recipe::from_toml(saved).unwrap();
    assert_eq!((r.eq.low_shelf_gain_db, r.eq.low_mid_gain_db, r.eq.high_shelf_gain_db), (0.8, -1.2, -0.6));
    assert_eq!((r.eq.low_shelf_hz, r.eq.low_mid_hz, r.eq.high_shelf_hz), (180.0, 300.0, 7000.0));
    assert_eq!((r.eq.bell_hz, r.eq.bell_gain_db), (2500.0, 0.0));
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
    let look = |style: &str, a: &Audio| {
        let m = measure(a).unwrap();
        starting_point_in(&styles::find(style).unwrap(), a, m.integrated_lufs, m.true_peak_dbtp)
    };
    let check = |a: &Audio| look("all styles", a).already_mastered;
    let advice = |a: &Audio| look("all styles", a).advice;
    assert_eq!(check(&song), "no");
    let squashed = song.gained(16.0).samples().iter().map(|s| s.clamp(-0.9, 0.9)).collect();
    assert_eq!(check(&Audio::new(48_000, squashed).unwrap()), "likely");
    assert_eq!(advice(&song), None);

    // Flatter than nine in ten records, so more level would only cost more.
    let crushed = song.gained(40.0).samples().iter().map(|s| s.clamp(-0.9, 0.9)).collect();
    let crushed = Audio::new(48_000, crushed).unwrap();
    let point = look("rock", &crushed);
    assert!(point.evidence.iter().any(|e| e.contains("denser than nine in ten rock records")), "{point:?}");
    assert!(advice(&crushed).unwrap().contains("without the limiter"));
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
        .find(|f| f.range == ["sizzle"] && f.change_db > 2.0)
        .unwrap_or_else(|| panic!("{bright:?}"));
    assert!((highs.start_seconds.unwrap() - 80.0).abs() <= 2.0, "{bright:?}");
}

#[test]
fn looks_up_what_people_mean() {
    let first = |said: &str| means(said).unwrap().remove(0);
    for (said, word) in [
        ("the chorus feels small", "`open`"),
        ("The chorus feels smaller now!", "`open`"),
        ("it's kinda muddy", "`clearer`"),
        ("its mudy", "`clearer`"),
        ("there's too much bass", "`leaner`"),
        ("there isn't enough bass", "`heavier`"),
        ("the vocal is too quiet", "`forward`"),
        ("que suene mas calido", "`warmer`"),
        ("c'est trop agressif", "`smoother`"),
        ("está muito abafado", "`brighter`"),
        ("the whole thing is harsh", "`less-harsh`"),
        ("it's harsh when it gets loud", "`smoother`"),
        ("the guitars get harsh in the chorus", "`--at`"),
        ("sounds a bit boxy", "`less-boxy`"),
        ("it sounds thin", "`fuller`"),
    ] {
        assert!(first(said).phrase.first.contains(word), "{said}: {:?}", first(said));
    }
    assert!(means("too much reverb").unwrap().len() <= 3);
    for said in ["", "what time is it", "it sounds like it was recorded in a bathroom"] {
        assert_eq!(means(said).unwrap_err().code, "nothing_close", "{said}");
    }
}

#[test]
fn a_complaint_and_a_wish_point_opposite_ways() {
    use lastfader::heard::heard;
    for (said, problem) in [
        ("it's dim and dark", "dull"),
        ("make it a little darker", "bright"),
        ("it's brighter than the reference", "bright"),
        ("the reference is brighter", "dull"),
        ("the treble is gone", "dull"),
        ("someone turned the bass down", "light"),
        ("turn the bass down", "boomy"),
        ("the bass is drowning out the singer", "boomy"),
        ("it's not wide enough", "narrow"),
        ("open it out left and right", "narrow"),
        ("it's murky in the middle", "muddy"),
        ("it's shrill when it gets loud", "spiky"),
        ("the volume jumps about", "uneven"),
    ] {
        assert_eq!(heard(said).problems.first(), Some(&problem), "{said}");
    }
    for said in ["it isn't muddy anymore", "I don't want it brighter", "I love how warm it is"] {
        assert_eq!(means(said).unwrap_err().code, "no_complaint", "{said}");
    }
    // Real words aren't typos of sound words.
    for said in ["it could be the whole thing", "a blur"] {
        assert!(heard(said).problems.is_empty(), "{said}");
    }
}

#[test]
fn two_complaints_at_once_are_both_answered() {
    for (said, moves) in [
        ("the vocal's kinda buried and it's a bit harsh when the guitars come in", "forward less-harsh=some"),
        ("the vocal is buried and it's harsh", "forward less-harsh"),
        ("it's harsh and the vocal is buried", "less-harsh forward"),
        ("it's thin and boomy", "fuller leaner"),
        ("it's cold and muddy", "warmer clearer"),
        // It can't be both dull and bright, so one of them was misread.
        ("it's dull and bright", "brighter"),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
}

#[test]
fn a_part_never_takes_back_what_the_whole_song_got() {
    let whole = tried(&[("fuller", "it's thin")]);
    let n = lastfader::reply::next("better, but now the bass is a bit much in the second half", &whole);
    assert_eq!(
        (n.moves.join(" ").as_str(), n.not_read.join(" ").as_str()),
        ("leaner=little", "the second half")
    );
    assert!(n.because.contains("use --at"), "{n:?}");
    // Without a part it goes back, and so does a word that only works on the whole song.
    let n = lastfader::reply::next("better, but now the bass is a bit much", &whole);
    assert_eq!(n.moves, ["fuller=back-little"], "{n:?}");
    let n = lastfader::reply::next("it's too wide in the chorus", &tried(&[("wider", "it's narrow")]));
    assert_eq!(n.moves, ["wider=back"], "{n:?}");
    // "Too far" names no sound, so it's about the whole change, also when they say when.
    for said in ["too far now from 0:10 to 0:20", "ease that back a little in the chorus"] {
        let n = lastfader::reply::next(said, &whole);
        assert!(n.moves[0].starts_with("fuller=back") && n.at.is_empty() && n.not_read.len() == 1, "{n:?}");
        assert!(n.because.contains("That was for the whole song"), "{n:?}");
    }
    // What can't go along on that part waits for a version of its own.
    let bright = tried(&[("brighter", "it's dull")]);
    for said in ["harsh in the chorus and it's too bright", "harsh in the chorus and it's narrow"] {
        let n = lastfader::reply::next(said, &bright);
        assert!(
            n.because.contains("a version of its own with --at and --sound less-harsh."),
            "{said}: {n:?}"
        );
    }
}

#[test]
fn another_song_with_more_of_it_is_a_wish_for_more() {
    let moves = |said: &str| lastfader::reply::next(said, &[]).moves;
    let others = [
        "my friends song",
        "my friend's song",
        "my mates track",
        "my brother's tune",
        "the other band",
        "that one",
        "the reference",
        "everyone else's",
        "drake",
    ];
    for other in others {
        for this in ["this", "mine", "ours", "this one", "my song"] {
            for (word, more, less) in [
                ("louder", "louder", "quieter"),
                ("brighter", "brighter", "darker"),
                ("bassier", "heavier", "leaner"),
                ("wider", "wider", "narrower"),
            ] {
                let said = format!("{other} is way {word} than {this}");
                assert_eq!(moves(&said), [format!("{more}=lot")], "{said}");
                let said = format!("{this} is {word} than {other}");
                assert_eq!(moves(&said), [less], "{said}");
            }
            let said = format!("{other} is punchier than {this}");
            assert_eq!(moves(&said), ["punchier"], "{said}");
            let said = format!("{other} has more bass than {this}");
            assert_eq!(moves(&said), ["heavier"], "{said}");
        }
    }
    for (said, word) in [
        ("can we go louder? my friends song is way louder than this", "louder=lot"),
        ("it was brighter than this before", "brighter"),
        ("this is quieter than my friends song", "louder"),
        ("my friends song is less harsh than this", "less-harsh"),
        // The version against their mix.
        ("it's brighter than my mix", "darker"),
        ("this is louder than this other song", "quieter"),
    ] {
        assert_eq!(moves(said), [word], "{said}");
    }
    // Nobody wants more of a fault, and this one isn't short of anything.
    for said in ["my friends song is harsher than this", "my friends song isn't louder than this"] {
        assert!(moves(said).is_empty(), "{said}: {:?}", moves(said));
    }
}

/// Versions as (words used, what they'd said), each made from the one before.
fn tried(versions: &[(&str, &str)]) -> Vec<lastfader::reply::Tried> {
    let one = |(i, (sound, said)): (usize, &(&str, &str))| lastfader::reply::Tried {
        name: format!("v{}", i + 1),
        from: if i == 0 { "original".into() } else { format!("v{i}") },
        said: said.to_string(),
        sound: sound.split(',').map(String::from).collect(),
        at: vec![],
        picked: false,
    };
    versions.iter().enumerate().map(one).collect()
}

#[test]
fn a_word_goes_on_for_the_complaint_it_was_used_for() {
    use lastfader::reply::next;
    // `forward` is listed first and helps a dull song a little, but `brighter` was the one for the air.
    for sounds in ["forward,brighter=little", "brighter,forward"] {
        let before = tried(&[(sounds, "not enough air and not enough presence")]);
        assert_eq!(next("better, but there's not enough air", &before).moves, ["brighter"], "{sounds}");
        assert_eq!(next("better, but there's not enough presence", &before).moves, ["forward"], "{sounds}");
    }
}

#[test]
fn a_hollow_song_gets_its_middle_back() {
    use lastfader::reply::next;
    let answer = |said: &str, versions: &[(&str, &str)]| next(said, &tried(versions)).moves.join(" ");
    for (said, moves) in [
        ("it sounds hollow", "less-hollow"),
        ("it's a bit hollow", "less-hollow=some"),
        ("the mids are way too scooped", "less-hollow=lot"),
        ("there's not enough midrange", "less-hollow"),
        ("the vocal is buried", "forward"),
    ] {
        assert_eq!(answer(said, &[]), moves, "{said}");
    }
    // Our own cut made it hollow, so that comes back first. If it's still hollow, the middle is what's missing.
    for cut in ["less-boxy", "less-nasal"] {
        let back = format!("{cut}=back");
        assert_eq!(answer("now it's hollow", &[(cut, "it's honky")]), back);
        let since = [(cut, "it's honky"), ("less-hollow", "it's hollow")];
        assert_eq!(answer("still hollow", &since), "less-hollow", "{cut}");
    }
    // `forward` was for a buried voice, and doesn't reach the middle.
    assert_eq!(answer("better, but it's still hollow", &[("forward", "it's hollow")]), "less-hollow");
    let before = [("less-hollow", "it's hollow")];
    assert_eq!(answer("better, but still hollow", &before), "less-hollow");
    assert_eq!(answer("too far", &before), "less-hollow=back");
    assert_eq!(answer("now it's nasal", &before), "less-hollow=back");
    assert_eq!(answer("now it's a bit boxy", &before), "less-hollow=back-little");
}

#[test]
fn what_they_hear_now_is_not_a_wish() {
    use lastfader::reply::next;
    let fuller = tried(&[("fuller", "it's thin")]);
    for said in [
        "way fuller now",
        "way warmer now, nice",
        "it's way fuller now",
        "a lot more punch now",
        "way fuller and way brighter now",
        "the low end is way fuller now, love that",
    ] {
        for before in [&[][..], &fuller] {
            let n = next(said, before);
            assert!(n.moves.is_empty() && ["better", "happy"].contains(&n.follow), "{said}: {n:?}");
        }
    }
    // "Way darker now" can be good or bad, so nothing is made darker.
    assert_eq!(next("way darker now", &[]).follow, "unsure");
    for (said, moves) in [
        ("make it way fuller now", "fuller=lot"),
        ("it has to be warmer now", "warmer"),
        ("can we go way warmer now", "warmer=lot"),
        ("way too bright now", "darker=lot"),
        ("now it's way harsher", "less-harsh=lot"),
        ("theirs is way louder now", "louder=lot"),
        ("his mix is way brighter now", "brighter=lot"),
        ("way more punch now please", "punchier=lot"),
        ("it's way fuller now but boomy", "leaner"),
    ] {
        assert_eq!(next(said, &[]).moves.join(" "), moves, "{said}");
    }
    let warmer = tried(&[("warmer", "it's cold")]);
    assert_eq!(next("it has to be warmer now", &warmer).moves, ["warmer"]);
    // What they're glad about stays, and both complaints get a move.
    let all = "Way fuller now, nice. A bit too much going on down low though, and the hats are sharp";
    for (before, moves) in [(&[][..], ["darker", "leaner=some"]), (&fuller, ["darker", "leaner=little"])] {
        let n = next(all, before);
        assert_eq!((n.moves.as_slice(), n.keep[0].as_str()), (&moves.map(String::from)[..], "fuller"));
        assert!(n.not_read.is_empty(), "{n:?}");
    }
}

#[test]
fn versions_they_cant_tell_apart_need_a_bigger_step() {
    use lastfader::reply::next;
    let four = versions(
        &[
            (1, 0, "", ""),
            (2, 1, "brighter", "behind a curtain"),
            (3, 2, "warmer", "it lost warmth"),
            (4, 1, "airier", "it lost warmth"),
        ],
        0,
    );
    for said in [
        "can't tell 2 and 3 apart honestly",
        "v2 and v3 sound the same to me",
        "no difference between 2 and 3",
        "I can't hear a difference between v2 and v3",
        "I can't tell 2 from 3",
    ] {
        let n = next(said, &four[..3]);
        assert_eq!((n.follow, n.moves.join(" ").as_str(), n.from), ("same", "warmer", None), "{said}");
        // With a newer one around, it's still about those two.
        let n = next(said, &four);
        assert_eq!((n.follow, n.moves.join(" ").as_str()), ("same", "warmer"), "{said}");
        assert_eq!(n.from.as_deref(), Some("v3"), "{said}");
    }
    assert_eq!(next("I can't tell them apart", &four).follow, "same");
    for said in [
        "I can't tell the vocals and the guitar apart",
        "I can tell 2 and 3 apart easily",
        "can't tell if it's too bright",
        "I can't decide between 2 and 3",
        "big difference between 2 and 3",
    ] {
        assert_ne!(next(said, &four).follow, "same", "{said}");
    }
}

#[test]
fn still_a_bit_is_not_lost() {
    use lastfader::reply::next;
    let before = tried(&[("brighter", "it's behind a curtain")]);
    let said = "still a bit, and it lost some of the warmth i think";
    assert_eq!(next(said, &before).moves, ["warmer", "brighter=little"]);
    assert_eq!(next(said, &[]).not_read, ["still a bit"]);
    assert_eq!(next("yeah still a bit", &before).moves, ["brighter=little"]);
    // More treble and softer hats don't go together.
    let n = next("still a little, and the hats are sharp", &before);
    assert_eq!((n.moves.join(" ").as_str(), n.not_read.join(" ").as_str()), ("darker", "still a little"));
    assert_eq!(next("still a bit cold", &before).moves, ["warmer=little"]);
    assert!(next("still good", &before).moves.is_empty());
}

#[test]
fn what_goes_missing_in_mono_gets_no_sound_word() {
    use lastfader::reply::next;
    for said in [
        "on his phone in mono it sounds empty",
        "it sounds thin in mono",
        "the guitars disappear in mono",
        "I played it in mono and it sounds hollow",
        "mono sounds thin",
    ] {
        let n = next(said, &[]);
        assert!(n.moves.is_empty() && n.because.contains("lost in mono"), "{said}: {n:?}");
    }
    for (said, moves) in [
        ("it's too mono", "wider"),
        ("it sounds empty on my phone", "fuller"),
        ("it's fine in mono but thin in stereo", "fuller"),
        ("it's boomy, and the vocals disappear in mono", "leaner"),
    ] {
        assert!(next(said, &[]).moves.iter().any(|m| m == moves), "{said}");
    }
}

#[test]
fn a_part_that_jumps_out_gets_quieter_there() {
    use lastfader::reply::next;
    for (said, part) in [
        ("the loud part at the end jumps out at me, can it be a bit calmer there", "the end"),
        ("the last chorus is too loud", "the last chorus"),
        ("the loud part jumps out", "the loud part"),
    ] {
        let n = next(said, &[]);
        assert_eq!(n.moves, ["quieter=little"], "{said}");
        assert_eq!(n.not_read, [part], "{said}");
    }
    let n = next("that loud section at 1:50 jumps out at me", &[]);
    assert_eq!((n.moves, n.at), (vec!["quieter=little".to_string()], vec!["1:49-1:53".to_string()]));
    for said in [
        "the vocal jumps out at me",
        "the kick jumps out in the chorus",
        "I love how the chorus jumps out",
        "the chorus should jump out at me",
        "the vocal is lost in the verse and too loud in the chorus",
        "is the chorus too loud?",
    ] {
        assert!(!next(said, &[]).moves.iter().any(|m| m.starts_with("quieter")), "{said}");
    }
}

#[test]
fn one_fader_never_goes_both_ways() {
    use lastfader::reply::next;
    let n = next("the vocal is kinda buried but when she goes loud it gets harsh, both at once lol", &[]);
    assert_eq!(n.moves, ["forward", "smoother"]);
    assert_eq!(n.in_the_mix, ["turn the vocal up 1 to 2 dB", "soften the vocal where it gets loud"]);
    for (said, moves) in [
        ("the vocal is harsh when it gets loud", "smoother"),
        ("it's harsh but only when it gets loud", "smoother"),
        ("the vocal is harsh", "less-harsh"),
        ("it's harsh when I turn it up loud", "less-harsh"),
    ] {
        assert_eq!(next(said, &[]).moves[0], moves, "{said}");
    }
    let n = next("the vocal is too quiet in the verse, and the vocal is too loud in the chorus", &[]);
    assert_eq!(n.in_the_mix, ["even out how loud the vocal is"]);
}

#[test]
fn every_complaint_gets_a_move_with_its_size() {
    for (said, moves) in [
        ("it's a bit muddy", "clearer=some"),
        ("way too boomy and a bit dull", "leaner=lot brighter=some"),
        ("it's bright and lightweight", "darker fuller"),
        ("not enough low end and not enough stereo", "heavier wider"),
        ("it's slightly muddy, and the bottom is overpowering", "leaner clearer=some"),
        ("it's not muddy anymore, just a little harsh", "less-harsh=little"),
        ("it's thin and there's no bass", "fuller"),
        ("boxy, like a cardboard box", "less-boxy"),
        ("not enough air", "airier"),
        ("too much bass and way too little treble", "brighter=lot leaner"),
        // "Bit" isn't "bite", so this isn't harsh.
        ("there's a bit too much low end", "leaner=some"),
        ("está muy oscuro y le falta un poco de grave", "brighter heavier=some"),
        ("c'est un peu trop brillant", "darker=some"),
        ("a voz está muito atrás", "forward"),
    ] {
        assert_eq!(lastfader::reply::next(said, &[]).moves.join(" "), moves, "{said}");
    }
    let careful = lastfader::reply::next("it's too harsh, but don't lose the snare", &[]);
    assert_eq!(
        (careful.moves.as_slice(), careful.keep.as_slice()),
        (&["less-harsh".into()][..], &["snare".into()][..])
    );
}

#[test]
fn replies_are_read_against_what_was_tried() {
    let muddy: &[(&str, &str)] = &[("clearer", "it's muddy")];
    let two: &[(&str, &str)] = &[("clearer", "it's muddy"), ("smoother", "the esses spit")];
    let eased: &[(&str, &str)] = &[("clearer", "it's muddy"), ("clearer=back", "too thin now")];
    for (said, versions, follow, moves, from) in [
        ("better, but still a little muddy", muddy, "better", "clearer=little", None),
        ("still the same", muddy, "same", "clearer", None),
        ("ok now you went too far", muddy, "toofar", "clearer=back", None),
        ("a bit too far", muddy, "toofar", "clearer=back-little", None),
        ("way too far", two, "toofar", "smoother=back-lot", None),
        ("almost, just a bit more", muddy, "better", "clearer=little", None),
        ("go back", two, "back", "", Some("v1")),
        ("I liked the last one more", two, "back", "", Some("v1")),
        ("yes, but the bass is gone now", muddy, "new", "heavier", None),
        ("perfect, love it", muddy, "happy", "", None),
        // An earlier move of ours brought it on, so that one is taken back.
        ("it's thin now", two, "toofar", "clearer=back", None),
        // The same reply after a step back asks for more of that, not for the word itself.
        ("almost, just a bit more", eased, "better", "clearer=back-little", None),
        ("better, but still a bit thin", eased, "better", "clearer=back-little", None),
        ("I hear no change", eased, "same", "clearer=back", None),
        ("too far", eased, "toofar", "clearer", None),
        ("a little muddy again", eased, "better", "clearer=little", None),
        ("I hear no change", muddy, "same", "clearer", None),
        ("lovely, only the hats are still sharp", muddy, "better", "darker", None),
        ("v1 is my favourite", two, "back", "", Some("v1")),
        ("v2 is my favourite", two, "happy", "", Some("v2")),
        ("the bottom is overpowering now", &[("heavier", "no weight")], "toofar", "heavier=back", None),
        // "Take it back" and "darker" would be the same wish twice.
        (
            "too bright, and the highs are harsh",
            &[("brighter", "it's dull")],
            "toofar",
            "brighter=back",
            None,
        ),
    ] {
        let n = lastfader::reply::next(said, &tried(versions));
        assert_eq!(
            (n.follow, n.moves.join(" ").as_str(), n.from.as_deref()),
            (follow, moves, from),
            "{said}: {n:?}"
        );
    }
}

#[test]
fn a_version_they_choose_is_named_and_its_own_boost_is_eased() {
    use lastfader::reply::next;
    // v1 and v2 were made from the mix, for them to choose from.
    let pair = |a: &'static str, b: &'static str| {
        let mut t = tried(&[(a, ""), (b, "")]);
        t[1].from = "original".into();
        t
    };
    for (said, versions, moves, or, from) in [
        // `fuller` lifts the low end more than `heavier` does.
        (
            "number 2 wins, but it's a bit boomy",
            pair("warmer", "heavier,fuller"),
            "fuller=back-little",
            Some("heavier=back-little"),
            "v2",
        ),
        ("I prefer number 1, it's just too bright", pair("brighter", "wider"), "brighter=back", None, "v1"),
        ("number 1 is nicer but kinda muddy", pair("warmer", "open"), "warmer=back", None, "v1"),
        // Nothing of ours made it wide.
        ("the second one is better, but it's too wide", pair("brighter", "warmer"), "narrower", None, "v2"),
        // More air is a wish.
        ("go back to v1 with a bit more air", pair("darker", "warmer"), "airier=little", None, "v1"),
    ] {
        let n = next(said, &versions);
        assert_eq!(
            (n.moves.join(" ").as_str(), n.or.as_deref(), n.from.as_deref()),
            (moves, or, Some(from)),
            "{said}: {n:?}"
        );
    }
    for (said, version) in [
        ("number 1 is better. yes, that's it", "v1"),
        ("I like number 2 better", "v2"),
        ("v2 is the one, save it", "v2"),
    ] {
        let n = next(said, &pair("warmer", "brighter"));
        assert!(n.follow == "happy" && n.from.as_deref() == Some(version), "{said}: {n:?}");
        assert!(n.because.contains(&format!("chose {version}")) && !n.because.contains("back"), "{n:?}");
    }
    let mut later = tried(&[("open", ""), ("wider", ""), ("brighter", "")]);
    later[2].from = "v1".into();
    let n = next("number 1 is better, but a little harsh", &later);
    assert!(
        n.from.as_deref() == Some("v2") && n.moves == ["less-harsh=little"] && n.because.contains("not v1"),
        "{n:?}"
    );
}

/// Versions as (number, made from, sound words, what they'd said). With a pick, that one comes last.
fn versions(all: &[(usize, usize, &str, &str)], picked: usize) -> Vec<lastfader::reply::Tried> {
    let one = |&(n, from, sound, said): &(usize, usize, &str, &str)| lastfader::reply::Tried {
        name: format!("v{n}"),
        from: if from == 0 { "original".into() } else { format!("v{from}") },
        said: said.into(),
        sound: sound.split(',').filter(|s| !s.is_empty()).map(String::from).collect(),
        at: vec![],
        picked: n == picked,
    };
    let mut all: Vec<_> = all.iter().map(one).collect();
    all.sort_by_key(|t| t.picked);
    all
}

#[test]
fn after_a_pick_number_one_is_the_one_they_picked() {
    use lastfader::reply::next;
    // v1 was heard first. Then came four from v1, and two of those were played.
    let four = [
        (1, 0, "brighter", "it's dull"),
        (2, 1, "forward", "the voice is buried"),
        (3, 1, "clearer", "the voice is buried"),
        (4, 1, "", "the voice is buried"),
        (5, 1, "forward=lot", "the voice is buried"),
    ];
    for (picked, said, follow, moves) in [
        (2, "number 1 is better, but it's a bit boomy", "new", "leaner=little"),
        (4, "number 1 is better, but it's a bit boomy", "new", "leaner=little"),
        (4, "number 2 is better, but it's a bit boomy", "new", "leaner=little"),
        (5, "I like number 2 better. it's too wide", "new", "narrower"),
        (3, "I like number 1 better. too far", "toofar", "clearer=back"),
        // Happy is happy, whatever its number.
        (4, "I like number 1 better. that's the one, I love it", "happy", ""),
        (4, "number 1 wins", "happy", ""),
    ] {
        let n = next(said, &versions(&four, picked));
        let name = format!("v{picked}");
        assert_eq!(
            (n.follow, n.moves.join(" ").as_str(), n.from.as_deref()),
            (follow, moves, Some(name.as_str())),
            "{said}: {n:?}"
        );
        assert!(n.because.contains(&format!("They chose {name}")), "{n:?}");
    }
    // The newest of them can't be number 1, and the first can't be number 2. So it asks.
    for (picked, said, other) in
        [(5, "number 1 is better", "v4"), (2, "number 2 is better. it's harsh", "v5")]
    {
        let n = next(said, &versions(&four, picked));
        assert!(n.follow == "back" && n.from.is_none(), "{said}: {n:?}");
        assert!(n.because.contains(&format!("picked v{picked}")) && n.because.contains(other), "{n:?}");
    }
    // One after the other, where they heard the change and what it was made from.
    let line = [(1, 0, "warmer", "it's cold"), (2, 1, "wider", "it's narrow"), (3, 2, "open", "it's flat")];
    assert_eq!(next("number 1 is better", &versions(&line, 2)).from.as_deref(), Some("v2"));
    assert_eq!(next("number 2 is better", &versions(&line, 3)).from.as_deref(), Some("v3"));
    assert_eq!(next("number 1 is better", &versions(&line, 3)).from, None);
    // What was wrong with the other one says nothing about this one.
    let n = next("I like number 1 better. number 2 is harsh", &versions(&line, 2));
    assert!(n.moves.is_empty() && n.not_read == ["number 2 is harsh"], "{n:?}");
}

#[test]
fn a_pick_changes_no_other_reply() {
    use lastfader::reply::next;
    // The same song with v3 picked, and with only v1 and v3 in it.
    let all = [
        (1, 0, "warmer", "it's cold"),
        (2, 1, "less-harsh", "it's harsh"),
        (3, 1, "less-harsh=lot", "it's harsh"),
    ];
    for (said, follow, moves, from) in [
        ("still the same", "same", "less-harsh", None),
        ("too far", "toofar", "less-harsh=back", None),
        ("better, but still a bit harsh", "better", "less-harsh=little", None),
        ("I can't hear a difference", "same", "less-harsh", None),
        ("perfect, love it", "happy", "", None),
        ("go back", "back", "", Some("v1")),
        ("go back to v1", "back", "", Some("v1")),
        ("the original was better", "back", "", Some("original")),
        ("v2 is better", "back", "", Some("v2")),
        ("number 3 is better", "happy", "", Some("v3")),
    ] {
        for picked in [0, 3] {
            let n = next(said, &versions(&all, picked));
            assert_eq!(
                (n.follow, n.moves.join(" ").as_str(), n.from.as_deref()),
                (follow, moves, from),
                "{said}, {picked}: {n:?}"
            );
        }
    }
    // "Go back to number 1" can still be v1.
    for picked in [2, 3] {
        let n = next("go back to number 1", &versions(&all, picked));
        assert!(n.from.is_none() && n.because.contains("v2 or v1"), "{n:?}");
    }
    assert_eq!(next("number 9 was better", &versions(&all, 2)).from, None);
    let n = next("I like them about the same", &versions(&all, 0));
    assert!(n.follow == "happy" && n.because.contains("pick v2 --tie v3"), "{n:?}");
}

#[test]
fn two_versions_for_the_same_reply_are_a_pair() {
    use lastfader::reply::next;
    // Easing it from both v3 and v1.
    let far = "a bit too far now";
    let mut all = vec![
        (1, 0, "forward", "it's distant"),
        (2, 0, "clearer", "it's distant"),
        (3, 1, "wider", "it's narrow"),
        (4, 3, "wider=back-little", far),
        (5, 1, "wider=little", far),
    ];
    for (said, from) in [
        ("I like number 2 better", "v5"),
        ("number 1 is better", "v4"),
        ("the other one is better", "v4"),
        ("v2 is better", "v2"),
        ("go back", "v1"),
    ] {
        let n = next(said, &versions(&all, 0));
        assert_eq!(n.from.as_deref(), Some(from), "{said}: {n:?}");
    }
    let n = next("I like number 2 better. too far", &versions(&all, 0));
    assert_eq!(n.moves, ["wider=back"], "{n:?}");
    assert!(next("I like them both", &versions(&all, 0)).because.contains("pick v4 --tie v5"));
    // Without the same words, or without any, they aren't.
    for said in ["it's harsh", ""] {
        all[3].3 = said;
        let n = next("number 1 is better", &versions(&all, 0));
        assert_ne!(n.from.as_deref(), Some("v4"), "{n:?}");
    }
    // v3 goes on from v1, so v1 can be the first of the two they heard.
    let on = [(1, 0, "forward", far), (2, 0, "clearer", far), (3, 1, "forward", far)];
    assert_eq!(next("number 1 is better", &versions(&on, 0)).from.as_deref(), Some("v1"));
}

#[test]
fn only_what_the_version_has_can_be_not_enough() {
    use lastfader::reply::next;
    let dull = "it's dull. and the voice is buried";
    // v2 had `clearer`, and they went on from v1.
    let all = [
        (1, 0, "brighter,forward", dull),
        (2, 0, "clearer,forward", dull),
        (3, 1, "warmer", "not enough warmth"),
        (4, 1, "warmer", "not enough warmth"),
    ];
    for (said, picked) in
        [("it's dull", 0), ("it's dull", 4), ("I like number 2 better. it's dull", 0), ("it's still dull", 3)]
    {
        let n = next(said, &versions(&all, picked));
        assert!(n.moves == ["brighter"] && n.because.contains("Brighter wasn't enough."), "{said}: {n:?}");
    }
    // While they're still choosing, both count. The newest goes first.
    let two = [all[0], (2, 0, "wider", dull)];
    let n = next("it's still dull", &versions(&two, 0));
    assert!(n.moves == ["brighter"] && n.because == "Brighter wasn't enough.", "{n:?}");
    // Chosen without it, it's a new complaint.
    let n =
        next("it's muddy", &versions(&[(1, 0, "clearer", "it's muddy"), (2, 0, "open", "it's muddy")], 2));
    assert!((n.follow, n.moves[0].as_str()) == ("new", "clearer") && !n.because.contains("enough"), "{n:?}");
}

#[test]
fn a_hollow_middle_is_filled_next_to_the_rest() {
    use lastfader::reply::next;
    let used = versions(&[(1, 0, "brighter,forward", "it's dull. and the voice is buried")], 1);
    for (said, moves) in [
        ("it's hollow", "less-hollow"),
        ("the middle is a little scooped out", "less-hollow=little"),
        ("suena hueco", "less-hollow"),
        ("it's a little hollow. and not quite enough presence", "less-hollow=little forward=little"),
    ] {
        let n = next(said, &used);
        assert!(n.moves.join(" ") == moves && n.not_read.is_empty(), "{said}: {n:?}");
    }
    let n = next("go back to v1, but it's a bit hollow", &tried(&[("warmer", ""), ("open", "")]));
    assert!(n.from.as_deref() == Some("v1") && n.moves == ["less-hollow=little"], "{n:?}");
    // A cut of ours can be why, and less of it is good news.
    let cut = tried(&[("less-boxy", "it's boxy")]);
    assert_eq!(next("now it's hollow", &cut).moves, ["less-boxy=back"]);
    let filled = tried(&[("less-hollow", "it's hollow")]);
    assert_eq!(next("it's less hollow, thanks", &filled).follow, "happy");
    assert_eq!(next("not enough midrange, still", &filled).moves, ["less-hollow"]);
}

#[test]
fn nothing_is_said_twice_in_because() {
    use lastfader::reply::next;
    for (said, sound, because) in [
        ("it's thin. and there's no bass", "fuller", "Fuller wasn't enough."),
        ("it's muddy now, and the bass is boomy", "fuller", "Fuller went too far."),
    ] {
        assert_eq!(next(said, &tried(&[(sound, "")])).because, because, "{said}");
    }
    let n =
        next("go back to v1, but it's a bit muddy and a bit boomy", &tried(&[("fuller", ""), ("open", "")]));
    assert!(n.moves == ["fuller=back-little"] && n.because.matches("Fuller").count() == 1, "{n:?}");
}

#[test]
fn warmer_can_be_why_it_is_muffled() {
    use lastfader::reply::next;
    let cold = "it's cold";
    for (said, all, moves) in [
        ("now it's muffled", vec![(1, 0, "warmer", cold)], "warmer=back"),
        ("it's a bit dull", vec![(1, 0, "open", "it's flat"), (2, 1, "warmer", cold)], "warmer=back-little"),
        // It was dull before, or they want more warmth too, or it was longer ago.
        ("it's still dull", vec![(1, 0, "warmer", cold)], "brighter"),
        ("it's muffled", vec![(1, 0, "warmer", "it's cold and dull")], "brighter"),
        ("it's muffled", vec![(1, 0, "brighter", ""), (2, 1, "warmer", cold)], "brighter"),
        ("it's muffled", vec![(1, 0, "warmer", cold), (2, 1, "open", "it's flat")], "brighter"),
        ("it's muffled", vec![(1, 0, "darker", "it's bright"), (2, 1, "warmer", cold)], "darker=back"),
        ("it's muffled", vec![(1, 0, "warmer", cold), (2, 1, "warmer=back", "too much")], "brighter"),
        ("it's dull. and not enough warmth", vec![(1, 0, "warmer", cold)], "brighter warmer"),
    ] {
        assert_eq!(next(said, &versions(&all, 0)).moves.join(" "), moves, "{said}: {all:?}");
    }
}

#[test]
fn liking_both_and_wanting_a_real_record_move_nothing() {
    use lastfader::reply::next;
    let two = tried(&[("warmer", ""), ("wider", "")]);
    for said in ["I like them both just as much", "both are great, can't pick", "me gustan las dos"] {
        let n = next(said, &two);
        assert!(
            n.follow == "happy" && n.moves.is_empty() && n.because.contains("pick v1 --tie v2"),
            "{said}: {n:?}"
        );
    }
    let n = next("could you get it to sound like a proper record?", &[]);
    assert!(n.follow == "unsure" && n.moves.is_empty() && n.because.contains("no sound words"), "{n:?}");
}

#[test]
fn easing_the_last_change_goes_with_a_new_wish() {
    use lastfader::reply::next;
    for (said, sound, moves, not_read) in [
        ("it needs some air. and pull that back a little", "fuller", "airier fuller=back-little", 0),
        ("ease that back a little, and it's a bit thin", "brighter", "fuller=little brighter=back-little", 0),
        // What to ease is the mud, not the highs.
        ("it's muddy. ease that back a little", "brighter", "clearer=little", 0),
        // More of it and less of it can't both be right.
        ("it's still dull. and ease that back a little", "brighter", "brighter", 1),
    ] {
        let n = next(said, &tried(&[(sound, "")]));
        let mut got = n.moves.clone();
        got.sort_by_key(|m| m.contains("back"));
        assert_eq!((got.join(" ").as_str(), n.not_read.len()), (moves, not_read), "{said}: {n:?}");
    }
}

#[test]
fn soft_words_are_read_but_say_no_size() {
    use lastfader::reply::next;
    // "Kinda" softens what they say, where "a bit" says how much.
    let sayings = [
        "it's kinda dark",
        "it's sort of dark",
        "está medio oscuro",
        "c'est plutôt sombre",
        "está meio escuro",
    ];
    for said in sayings {
        let n = next(said, &[]);
        assert!(n.moves == ["brighter"] && n.not_read.is_empty(), "{said}: {n:?}");
    }
    assert_eq!(next("it's a bit dark", &[]).moves, ["brighter=some"]);
    let n = next("now it's kinda boomy", &tried(&[("fuller", "thin")]));
    assert!(n.moves == ["fuller=back"] && n.not_read.is_empty(), "{n:?}");
}

#[test]
fn praise_never_hides_a_problem_they_name() {
    use lastfader::reply::next;
    let one = tried(&[("warmer", "")]);
    for (said, moves) in [
        ("beautiful and still a little harsh", "less-harsh=little"),
        ("it's still dark and I love it", "brighter"),
        ("adoro e ainda tá abafado", "brighter"),
        ("it's nasal and it's perfect", "less-nasal"),
    ] {
        assert_eq!(next(said, &one).moves.join(" "), moves, "{said}");
    }
    // Run together, it can't tell where one ends, so it asks.
    let n = next("love this so much still boxy", &one);
    assert!(n.follow != "happy" || !n.moves.is_empty() || !n.not_read.is_empty(), "{n:?}");
    for said in [
        "it isn't dark anymore, I love it",
        "no more mud and it's gorgeous",
        "it was thin and now it's perfect",
    ] {
        let n = next(said, &one);
        assert!(n.follow == "happy" && n.moves.is_empty() && n.not_read.is_empty(), "{said}: {n:?}");
    }
    // They said it was dark, so that's what's gone. Nobody said it was too warm.
    let dark = tried(&[("brighter", "it's dark")]);
    assert_eq!(next("it's no longer dark", &dark).follow, "happy");
    assert_eq!(next("it isn't warm anymore", &dark).moves, ["warmer"]);
    let two = tried(&[("darker", ""), ("warmer", "")]);
    for (said, from, moves) in [
        ("2 sounds nicer", "v2", ""),
        ("I like 1 more", "v1", ""),
        ("v1 is better, but it lost some air", "v1", "darker=back"),
    ] {
        let n = next(said, &two);
        assert_eq!((n.from.as_deref(), n.moves.join(" ").as_str()), (Some(from), moves), "{said}: {n:?}");
    }
    assert_eq!(next("2 dB more bass", &two).from, None);
}

/// "Dial that back and give me more bass": the "back" belongs to the last change and never to the bass.
#[test]
fn easing_one_thing_never_takes_from_another() {
    use lastfader::reply::next;
    let eases = [
        "dial that back a bit",
        "ease off",
        "a little less of that",
        "undo some of that",
        "that was too much",
    ];
    let wishes = [
        ("give me more bass", "heavier"),
        ("turn up the warmth", "warmer"),
        ("it needs more air", "airier"),
        ("could use more clarity", "clearer"),
    ];
    let last = tried(&[("punchier", "")]);
    for (ease, (wish, word)) in eases.iter().flat_map(|e| wishes.iter().map(move |w| (e, w))) {
        for join in [" and ", ", ", ". ", " but ", ", and also "] {
            for said in [format!("{ease}{join}{wish}"), format!("{wish}{join}{ease}")] {
                let n = next(&said, &last);
                let words: Vec<&str> = n.moves.iter().map(|m| m.split('=').next().unwrap()).collect();
                let back = n.moves.iter().any(|m| m.starts_with("punchier=back"));
                assert!(words.contains(word) && back && n.moves.len() == 2, "{said}: {n:?}");
            }
        }
    }
    for (said, moves) in [
        // What they hear too much of is what has to go, and punchier can't bring that on.
        ("it's muddy, ease off", "clearer"),
        ("back off a little, it's boomy", "leaner=little"),
        // "Turn it down" is about how loud it is.
        ("turn it down and give me more bass", "heavier quieter"),
    ] {
        assert_eq!(next(said, &last).moves.join(" "), moves, "{said}");
    }
    // These blame the last change, so the mud is passed on.
    for said in ["ease off, it's muddy now", "that's too much and it's muddy"] {
        let n = next(said, &last);
        assert_eq!((n.moves.join(" ").as_str(), n.not_read.len()), ("punchier=back", 1), "{said}: {n:?}");
    }
    // Nothing says where the first wish ends, so it asks.
    let n = next("bass down highs up", &last);
    assert!(n.moves.is_empty() && !n.not_read.is_empty(), "{n:?}");
    let n = next("the highs need to come down a bit", &last);
    assert_eq!(n.moves, ["darker=little"]);
}

/// Votes, habits and favourites choose a version. Naming one in passing doesn't.
#[test]
fn a_version_is_chosen_in_many_ways() {
    use lastfader::reply::next;
    let two = tried(&[("warmer", ""), ("wider", "")]);
    for (said, from) in [
        ("1 for me", "v1"),
        ("team v1", "v1"),
        ("I keep going back to the first one", "v1"),
        ("I'd keep the first", "v1"),
        ("2 is my favorite", "v2"),
        ("2", "v2"),
    ] {
        let n = next(said, &two);
        assert_eq!((n.from.as_deref(), n.moves.len()), (Some(from), 0), "{said}: {n:?}");
    }
    for said in [
        "I sent v1 to the label",
        "I heard v1 in the car",
        "v1 was for the video",
        "I like parts of v1",
        "neither v1 nor v2",
        "v1 has less punch",
        "I hear a difference between v1 and v2",
        "torn between v1 and v2",
    ] {
        let n = next(said, &two);
        assert!(n.from.is_none() && n.moves.is_empty(), "{said}: {n:?}");
    }
}

/// "It isn't dark anymore" can be good news or a loss.
#[test]
fn something_gone_is_good_news_or_a_question() {
    use lastfader::reply::next;
    let one = tried(&[("wider", "")]);
    for said in ["it isn't dark anymore", "it's no longer dark", "it isn't loud anymore"] {
        for before in [&one[..], &[]] {
            let n = next(said, before);
            assert!(n.follow == "unsure" && n.moves.is_empty() && !n.not_read.is_empty(), "{said}: {n:?}");
        }
    }
    let muffled = tried(&[("brighter", "it's muffled")]);
    assert_eq!(next("it isn't dark anymore", &muffled).follow, "happy");
}

/// "It got dull" can be what warmer did. "More top" is a wish of its own, and the size belongs to the warmth.
#[test]
fn a_wish_for_more_top_is_not_blamed_on_warmer() {
    use lastfader::reply::next;
    let last = tried(&[("warmer", "it's cold")]);
    for (said, moves) in [
        ("add some shimmer and ease the warmth slightly", "brighter warmer=back-little"),
        ("ease the warmth slightly and add some air", "airier warmer=back-little"),
        ("a little less warmth and more sparkle please", "brighter warmer=back-little"),
        ("they want more top", "brighter"),
        ("I'd love some more air", "airier"),
        ("it got dull", "warmer=back"),
        ("it's too dark now", "warmer=back"),
        ("the highs are gone", "warmer=back"),
        ("it got dull, so ease the warmth a little", "warmer=back-little"),
    ] {
        assert_eq!(next(said, &last).moves.join(" "), moves, "{said}");
    }
}

/// Asking for a louder voice is never "forward went too far", with or without a choice next to it.
#[test]
fn a_louder_voice_next_to_a_choice_goes_forward() {
    use lastfader::reply::next;
    let said = "more of it, and it's a bit harsh";
    let all = versions(
        &[(1, 0, "forward", "bring the voice up"), (2, 1, "forward=lot", said), (3, 1, "less-harsh", said)],
        2,
    );
    let wishes = [
        "can the vocalist come up",
        "could the lead singer be louder",
        "a louder singer",
        "bring the voice out more",
        "the lead has to be louder",
        "vocals louder than the guitars",
    ];
    for wish in wishes {
        for choice in ["number 1 it is", "1 it is", "going with number 1", "1 for me"] {
            for said in [format!("{choice}. {wish}"), format!("{wish}, {choice}"), wish.into()] {
                let n = next(&said, &all);
                let up = n.moves.iter().any(|m| m.starts_with("forward") && !m.contains("back"));
                assert!(up && n.not_read.is_empty(), "{said}: {n:?}");
            }
        }
    }
    for said in ["the vocals are louder than the guitars", "the voice is too loud"] {
        assert_eq!(next(said, &all).moves, ["forward=back"], "{said}");
    }
}

/// "Version 2 felt alive, go on from there" chooses it, whatever else they say about it.
#[test]
fn starting_from_a_version_they_named_chooses_it() {
    use lastfader::reply::next;
    let three = tried(&[("punchier", ""), ("brighter", ""), ("wider", "")]);
    for (said, from, moves) in [
        (
            "version 2 felt the most alive, let's go on from there, with the voice a little more in front",
            "v2",
            "forward=little",
        ),
        ("v2 was cleaner, start from there and give me half as much", "v2", ""),
        ("v1 had something special, continue from there but with more bass", "v1", "heavier"),
        ("v2 made me dance, use that as the base and add some air", "v2", "airier"),
        ("la versión 2 respiraba mejor, sigamos desde ahí con más graves", "v2", "heavier"),
        ("la version 2 était plus vivante, on repart de là", "v2", ""),
        ("carry on from v2, it breathes", "v2", ""),
        ("la v1 tenía alma, sigamos desde ahí", "v1", ""),
        ("a versão 2 estava mais viva, continua a partir daí", "v2", ""),
    ] {
        let n = next(said, &three);
        let got = (n.follow, n.from.as_deref(), n.moves.join(" "));
        assert_eq!(got, ("back", Some(from), moves.into()), "{said}: {n:?}");
    }
    // A wish that nothing here can read is passed on.
    let n = next("go back to v2 with the crowd noise a bit nearer", &three);
    assert_eq!(n.not_read, ["with the crowd noise a bit nearer"], "{n:?}");
    for said in ["v2 was cleaner, start from here", "v2 felt alive, don't start from there though"] {
        assert_eq!(next(said, &three).from, None, "{said}");
    }
}

/// When they only talk about an earlier version, nothing takes back or repeats what the newest one did.
#[test]
fn a_version_they_only_mention_is_asked_about() {
    use lastfader::reply::next;
    let three = tried(&[("punchier", ""), ("brighter", ""), ("wider", "")]);
    for (said, about) in [
        ("we danced to version 1 all night. a bit less", "v1"),
        ("there was a certain thing about v1, more of that", "v1"),
        ("my sister cried at v2", "v2"),
        ("v1 is great, half as much", "v1"),
        ("v1 was for the video. a bit wider", "v1"),
        ("mi hermana bailó con la v1, un poco menos", "v1"),
        ("ma mère a pleuré sur la v1, un peu moins", "v1"),
        ("minha mãe chorou na v1, um pouco menos", "v1"),
    ] {
        let n = next(said, &three);
        let asks = n.because.contains(&format!("Ask if they mean {about} or v3"));
        assert!(asks && n.moves.is_empty() && !n.not_read.is_empty(), "{said}: {n:?}");
    }
    let n = next("v1 was for the video, and I want more bass", &three);
    assert!(n.moves == ["heavier"] && n.because.contains("Ask if they mean v1 or v3"), "{n:?}");
    // These say what they think of the newest one.
    for said in ["v1 was a demo. this is better, a bit more", "better than v1, a bit more"] {
        assert_eq!(next(said, &three).moves, ["wider=little"], "{said}");
    }
}

#[test]
fn praise_for_an_older_version_chooses_it() {
    use lastfader::reply::next;
    let two = tried(&[("warmer", ""), ("brighter", "")]);
    for said in [
        "I love v1",
        "v1 is great",
        "v1 is perfect",
        "v1 sounds amazing, thanks",
        "the first one is great",
        "me encanta la v1",
        "j'adore la v1",
        "adoro a v1",
    ] {
        let n = next(said, &two);
        assert!(n.follow == "back" && n.from.as_deref() == Some("v1") && n.moves.is_empty(), "{said}: {n:?}");
    }
    let n = next("I love v1, it's perfect", &two);
    assert!(n.follow == "happy" && n.from.as_deref() == Some("v1"), "{n:?}");
    for said in
        ["I love the bass in v1", "v1 is great for the video", "v1 is great?", "I don't love v1", "I love v2"]
    {
        assert_ne!(next(said, &two).from.as_deref(), Some("v1"), "{said}");
    }
    // The two they name, and not the two newest.
    let three = tried(&[("punchier", ""), ("brighter", ""), ("wider", "")]);
    for said in ["I like v1 and v2", "I love v2 and v1"] {
        assert!(next(said, &three).because.contains("`pick v1 --tie v2`"), "{said}");
    }
}

/// "Extra", "back" and "down" next to a sound don't say which way by themselves. The words around them do.
#[test]
fn the_words_around_a_wish_can_turn_it_round() {
    use lastfader::reply::next;
    for (last, said, moves) in [
        ("heavier", "cut the extra bass", "heavier=back"),
        ("warmer", "a little less of the extra warmth", "warmer=back-little"),
        ("heavier", "less noticeable bass", "heavier=back"),
        ("heavier", "I'd like some extra bass", "heavier"),
        ("darker", "turn the highs back up", "darker=back"),
        ("punchier", "that's too much of the bass for me", "leaner"),
        ("warmer", "take the edge off it", "less-harsh"),
        ("airier", "take the air back down. apart from that I'm happy", "airier=back"),
        ("warmer", "ease that back the air feels lacking", "warmer=back"),
    ] {
        let n = next(said, &tried(&[(last, "")]));
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
    // What not to do is nothing to do.
    for said in [
        "we shouldn't cut the bass",
        "I wouldn't lower the highs",
        "never turn the bass down",
        "no need for more bass",
    ] {
        assert!(next(said, &tried(&[("heavier", "")])).moves.is_empty(), "{said}");
    }
}

/// Which version they mean, when what they say about it turns it round or adds a wish.
#[test]
fn a_version_is_not_chosen_by_a_word_that_turns_it_down() {
    use lastfader::reply::next;
    let two = tried(&[("warmer", ""), ("wider", "")]);
    for (said, from, moves) in [
        ("v1 was fine until v2 ruined it", Some("v1"), ""),
        ("v2 instead of v1", Some("v2"), ""),
        ("v1 didn't work, let's move on from that", None, ""),
        ("not v1, let's stick with it", None, ""),
        ("I love v1, just needs more bass", Some("v1"), "heavier"),
        ("v1 needs more bass", Some("v1"), "heavier"),
        ("v2 is cool, could use a little more bass", Some("v2"), "heavier=little"),
        ("v1 is better, but it needs air", Some("v1"), "airier"),
        ("v2 lacks punch, it's soft", None, "punchier"),
        ("v2 has less bass", None, ""),
        ("I like the original and v1", None, ""),
        ("I like one or two things about this", None, ""),
        ("1 or 2 dB is fine", None, ""),
    ] {
        let n = next(said, &two);
        assert_eq!((n.from.as_deref(), n.moves.join(" ").as_str()), (from, moves), "{said}: {n:?}");
        assert!(!n.because.contains("--tie"), "{said}: {n:?}");
    }
    // They picked v1, and v2 and v3 came from it. Number 2 can't be v1.
    let made =
        [(1, 0, "warmer", "it's cold"), (2, 1, "brighter", "it's dull"), (3, 1, "wider", "it's narrow")];
    assert_eq!(next("number 2 is better", &versions(&made, 1)).from.as_deref(), Some("v2"));
    assert_eq!(next("number 1 is better", &versions(&made, 1)).from.as_deref(), Some("v1"));
}

/// An order to go back wins over the reason for it, and a wish next to praise for a version is for that version.
#[test]
fn a_wish_or_a_reason_goes_with_the_right_version() {
    use lastfader::reply::next;
    let two = tried(&[("punchier", ""), ("heavier", "")]);
    for (said, from, moves) in [
        ("restore v1. the bass was hurting", Some("v1"), ""),
        ("can you bring the original back? it got too boomy", Some("original"), ""),
        ("scrap v2 and go back to v1, the bass was too loud", Some("v1"), ""),
        ("restore my mix but with more air", Some("original"), "airier"),
        ("v1 was great until v2 made it boomy, less of that boom", Some("v1"), ""),
        ("v1 sounded fine before v2 made it boomy, less boomy please", Some("v1"), ""),
        ("v2 undid the point of v1, it's boomy again", None, "heavier=back"),
        ("why did the song lose its punch when you made it wider", None, "punchier"),
        ("how come it lost its air when you turned it up", None, "airier"),
        ("don't restore v1, just more air", None, "airier"),
    ] {
        let n = next(said, &two);
        assert_eq!((n.from.as_deref(), n.moves.join(" ").as_str()), (from, moves), "{said}: {n:?}");
    }
    let picked = versions(&[(1, 0, "punchier", "it's soft"), (2, 1, "wider", "it's narrow")], 1);
    for (said, moves) in [
        ("I'm fond of the sides on v2, though the top is a bit dull", "brighter=little"),
        ("v2 won me over, just needs more bass", "heavier"),
        ("me tira más la 2, pero con más graves", "heavier"),
        ("je craque pour la v2, mais un peu plus chaud", "warmer=little"),
        ("ich nehme doch lieber v2, aber etwas wärmer", "warmer"),
    ] {
        let n = next(said, &picked);
        assert_eq!((n.from.as_deref(), n.moves.join(" ").as_str()), (Some("v2"), moves), "{said}: {n:?}");
    }
    // They picked v1 before, so what bothered them was in the one they heard since.
    for said in ["take me back to v1, the bass was hurting", "can we go back to v1? too much bass"] {
        let n = next(said, &picked);
        assert!(n.follow == "back" && n.from.as_deref() == Some("v1") && n.moves.is_empty(), "{said}: {n:?}");
    }
    assert_eq!(next("go back to v1, less bass please", &picked).moves, ["leaner"]);
    // It may be a wish for either one, so they get asked and nothing changes.
    for said in
        ["v2 sounded weird in a good way, but a bit louder", "v2 was a big step, but it's still harsh"]
    {
        let n = next(said, &picked);
        assert!(n.because.contains("Ask if they mean v2 or v1") && n.moves.is_empty(), "{said}: {n:?}");
    }
}

/// "I like the extra low end" is no wish for more of it, and "the bass got huge" is too much.
#[test]
fn what_they_like_is_not_asked_for_again() {
    use lastfader::reply::next;
    for (last, said, moves) in [
        ("heavier", "I like the extra low end but now it booms when he hits the low E", "evener-bass"),
        ("wider", "love the extra width but the vocal got lost", "forward"),
        ("punchier", "the extra punch feels good, but it needs more air", "airier"),
        ("heavier", "the bass has become massive", "heavier=back"),
        ("punchier", "the bass got too big", "leaner"),
        ("punchier", "make the bass huge", "heavier"),
        ("warmer", "too much middle and not enough of the rest", "less-nasal"),
    ] {
        let n = next(said, &tried(&[(last, "")]));
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
}

/// Whatever is said around it, a complaint gets a move, is passed on, or is undone by going back.
#[test]
fn no_complaint_is_lost() {
    // The words that can answer each one. Easing the word that caused it counts too.
    let complaints = [
        ("harsh", "less-harsh smoother darker forward brighter"),
        ("boomy", "leaner evener-bass fuller heavier clearer"),
        ("muddy", "clearer less-boxy leaner warmer fuller"),
        ("nasal", "less-nasal"),
        ("too wide", "narrower wider"),
        ("too squashed", "open looser punchier louder tighter"),
    ];
    let around = [
        "I like number 1 better",
        "number 2 is better",
        "number 9 was better",
        "I prefer the first one",
        "go back to v1",
        "the original was better",
        "the last one was better",
        "that's worse",
        "undo that",
        "yes, perfect",
        "much better",
        "thanks",
        "too far",
        "ease it off a bit",
        "more of that",
        "I like them both",
        "make it better",
        "no change",
    ];
    let shapes = ["it's a little {}", "it's {} now", "it sounds {}", "but it's still {} though"];
    let sounds =
        ["brighter", "warmer", "fuller,heavier", "forward", "open", "wider", "tighter", "clearer", "darker"];
    // The same mixed order every time.
    let mut seed = 7usize;
    let mut roll = |n: usize| {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345) % (1 << 31);
        (seed >> 8) % n
    };
    for _ in 0..1500 {
        let (problem, answers) = complaints[roll(complaints.len())];
        let complaint = shapes[roll(shapes.len())].replace("{}", problem);
        let other = around[roll(around.len())];
        let said = match roll(4) {
            0 => format!("{other}. {complaint}"),
            1 => format!("{other}, {complaint}"),
            2 => format!("{other} and {complaint}"),
            _ => format!("{complaint}. {other}"),
        };
        let mut versions =
            tried(&(0..1 + roll(4)).map(|_| (sounds[roll(sounds.len())], "")).collect::<Vec<_>>());
        for i in 1..versions.len() {
            if roll(2) == 0 {
                versions[i].from = versions[i - 1].from.clone();
            }
        }
        let n = lastfader::reply::next(&said, &versions);
        let answered =
            n.moves.iter().chain(&n.or).any(|m| answers.split(' ').any(|w| m.split('=').next() == Some(w)));
        let last = problem.rsplit(' ').next().unwrap();
        let passed_on =
            [&n.not_read, &n.in_the_mix, &n.keep].iter().any(|l| l.iter().any(|s| s.contains(last)));
        let undone = n.follow == "back" && n.because.contains(last);
        assert!(answered || passed_on || undone, "{said}: {versions:?} {n:?}");
    }
}

#[test]
fn a_winner_is_saved_and_never_guessed() {
    let mut versions = tried(&[("open", ""), ("wider", ""), ("narrower", "")]);
    let n = lastfader::reply::next("v1 is my favourite", &versions);
    assert!(n.from.as_deref() == Some("v1") && n.because.contains("pick"), "{n:?}");
    // They were choosing between v2 and v3, so "number 1" is the first of those.
    versions[2].from = "v1".into();
    for (said, from) in [
        ("number 1 is better", Some("v2")),
        ("I liked the first one more", Some("v2")),
        ("I liked the last one more", None),
        ("the other one is better", Some("v2")),
        ("v2 is better", Some("v2")),
        ("go back", Some("v1")),
    ] {
        let n = lastfader::reply::next(said, &versions);
        assert_eq!((n.follow, n.from.as_deref()), ("back", from), "{said}: {n:?}");
        assert!(from.is_some() || n.because.contains(" or "), "{n:?}");
    }
    // A change to one part can't be taken back, so it starts again with less.
    versions[2].at = vec!["4".into()];
    versions[2].sound = vec!["louder=2".into()];
    let n = lastfader::reply::next("too far", &versions);
    assert_eq!((n.moves.join(" ").as_str(), n.from.as_deref()), ("louder=1", Some("v1")), "{n:?}");
}

#[test]
fn wishes_versions_and_praise_are_read_as_what_they_are() {
    let one = |word: &'static str| tried(&[(word, "")]);
    let two = tried(&[("wider", ""), ("darker", "")]);
    for (said, versions, follow, moves, from) in [
        // What they're after, and what they liked, isn't a complaint.
        ("I want a late night feeling, nothing shiny about it", vec![], "new", "darker", None),
        ("nothing bright about this", vec![], "unsure", "", None),
        ("I liked it dark", one("brighter"), "toofar", "brighter=back", None),
        // The mix they sent is the original.
        ("the mix I sent you was nicer", two.clone(), "back", "", Some("original")),
        ("the first one still had it", two.clone(), "back", "", Some("v1")),
        ("not the first one", two.clone(), "unsure", "", None),
        ("can you make it brighter than version one?", one("brighter"), "better", "brighter", None),
        ("that's brighter than I wanted", one("brighter"), "toofar", "brighter=back", None),
        // Naming our word isn't asking for it.
        ("if that's what warmer does, give me loads more", one("warmer"), "better", "warmer=lot", None),
        ("so that's what warmer does. too much", one("warmer"), "toofar", "warmer=back", None),
        ("if that's what warmer does, no thanks", one("warmer"), "toofar", "warmer=back", None),
        ("warmer", one("warmer"), "better", "warmer", None),
        ("still not warm", one("warmer"), "same", "warmer", None),
        ("is this warmer?", one("warmer"), "unsure", "", None),
        ("aucune diff\u{e9}rence", one("warmer"), "same", "warmer", None),
        ("d\u{e9}jalo as\u{ed}", one("warmer"), "happy", "", None),
        ("fica assim", one("warmer"), "happy", "", None),
        ("la voz se pierde", vec![], "new", "forward", None),
    ] {
        let n = lastfader::reply::next(said, &versions);
        assert_eq!(
            (n.follow, n.moves.join(" ").as_str(), n.from.as_deref()),
            (follow, moves, from),
            "{said}: {n:?}"
        );
    }
    let n = lastfader::reply::next("the vocal is great, please keep that. more bass", &[]);
    assert_eq!((n.keep.join(" ").as_str(), n.moves.join(" ").as_str()), ("vocal", "heavier"), "{n:?}");
    let n = lastfader::reply::next("that's perfect, don't touch it", &one("wider"));
    assert_eq!((n.follow, n.keep.len(), n.moves.len()), ("happy", 0, 0), "{n:?}");
}

#[test]
fn one_word_in_a_story_is_not_a_request() {
    for said in [
        "my aunt's loud kitchen, everyone talking over the radio while the soup burned",
        "it reminds me of a cold barn",
        "he told us a heavier story about his brother and the boat",
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!((n.follow, n.moves.len()), ("unsure", 0), "{said}: {n:?}");
    }
    // A picture that says the same thing again doesn't make it less clear.
    let n = lastfader::reply::next("it's cold, like a hospital corridor at four in the morning", &[]);
    assert_eq!(n.moves, ["warmer"], "{n:?}");
}

#[test]
fn a_worry_is_not_a_second_request() {
    for (said, moves) in [
        ("push the level, I'm scared it's too quiet beside the others", "louder"),
        ("warmer please, but I'm worried it gets muddy", "warmer"),
        ("I'm worried it's too bright", "darker"),
    ] {
        assert_eq!(lastfader::reply::next(said, &[]).moves.join(" "), moves, "{said}");
    }
}

#[test]
fn a_small_flaw_gets_more_than_a_small_wish() {
    use lastfader::reply::next;
    for (said, moves) in [
        ("slightly harsh", "less-harsh=some"),
        ("the bass is a bit much", "leaner=some"),
        ("it's lacking a bit of air", "airier=some"),
        ("not quite enough low end", "heavier=some"),
        ("it's muddy, just a bit", "clearer=some"),
        ("it's a bit weak", "fuller=some"),
        ("suena un poco apagado", "brighter=some"),
        ("um pouco grave demais", "leaner=some"),
        ("c'est un peu sourd", "brighter=some"),
        ("it's a bit muddy, can you turn the bass down a little", "clearer=some leaner=little"),
        // What they want is small.
        ("a bit brighter", "brighter=little"),
        ("a touch more air", "airier=little"),
        ("needs a little more bass", "heavier=little"),
        ("turn the bass down a bit", "leaner=little"),
        ("less bass, just a bit", "leaner=little"),
        ("it's too dark, brighten it up a bit", "brighter=little"),
        ("it's a bit dull, make it a bit brighter", "brighter=little"),
        ("un poco más de graves", "heavier=little"),
        ("um pouco mais de brilho", "brighter=little"),
        ("un peu plus de chaleur", "warmer=little"),
        // This can be either.
        ("a bit of air", "airier=little"),
        ("it's kinda muddy", "clearer"),
        // A reply, whatever it's about.
        ("better, but a bit dull", "brighter=little"),
        ("still a bit harsh", "less-harsh=little"),
    ] {
        assert_eq!(next(said, &[]).moves.join(" "), moves, "{said}");
    }
    for said in ["it's a bit dull", "slightly harsh", "there's not quite enough bass", "it's a bit weak"] {
        let n = next(said, &tried(&[("wider", "make it wide")]));
        assert!(n.moves.len() == 1 && n.moves[0].ends_with("=little"), "{said}: {n:?}");
    }
    // What comes after it.
    let some = tried(&[("clearer=some", "it's a bit muddy")]);
    for (said, moves) in [
        ("too far", "clearer=back"),
        ("a bit too far", "clearer=back-little"),
        ("better, but still a bit muddy", "clearer=little"),
        ("better, more", "clearer"),
        ("still muddy", "clearer"),
    ] {
        assert_eq!(next(said, &some).moves, [moves], "{said}");
    }
    // One part starts again from before it, with less.
    let mut part = tried(&[("clearer=some", "it's a bit muddy")]);
    part[0].at = vec!["4".into()];
    let n = next("too far", &part);
    assert!(n.moves == ["clearer=little"] && n.from.as_deref() == Some("original"), "{n:?}");
    // A first version with only its volume set still sounds like their mix.
    let mut plain = tried(&[("", "")]);
    plain[0].sound.clear();
    assert_eq!(lastfader::reply::next("it's a bit muddy", &plain).moves, ["clearer=some"]);
    let warm = tried(&[("warmer", "it's cold")]);
    assert_eq!(lastfader::reply::next("it's a bit nasal", &warm).moves, ["less-nasal=little"]);
}

#[test]
fn every_move_it_gives_is_one_the_program_takes() {
    let sizes = ["", "=little", "=some", "=lot", "=2", "=0.5", "=back", "=back-little", "=back-lot"];
    for (word, _) in lastfader::sound::WORDS {
        for size in sizes {
            let used = format!("{word}{size}");
            let history = tried(&[(&used, ""), ("open", "")]);
            let last = tried(&[(&used, "")]);
            for said in
                ["too far", "a bit too far", "way too far", "better, a bit more", "same", "go back a little"]
            {
                for versions in [&last, &history] {
                    for m in lastfader::reply::next(said, versions).moves {
                        let back = lastfader::sound::parse_back(&m);
                        let read = back.unwrap_or_else(|| lastfader::sound::parse(&m));
                        assert!(read.is_ok(), "{said} after {used}: {m}");
                    }
                }
            }
        }
    }
}

#[test]
fn one_instrument_is_for_the_mix_first() {
    // It still helps, but says that the move changes everything that plays there.
    for (said, sound, part) in [
        ("the guitars are harsh", "less-harsh", "guitars"),
        ("piano sounds thin", "fuller", "piano"),
        ("the vocal is buried", "forward", "vocal"),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!((n.moves.join(" ").as_str(), n.parts.join(" ").as_str()), (sound, part), "{said}: {n:?}");
    }
    assert!(lastfader::reply::next("the whole thing is harsh", &[]).parts.is_empty());
    // The mix comes first.
    assert!(lastfader::reply::next("the vocal is buried", &[])
        .because
        .starts_with("In the mix, turn the vocal up"));
    assert!(lastfader::reply::next("it's harsh, but the guitars are great", &[]).in_the_mix.is_empty());
    // How loud one part is can't be changed in a master at all.
    for said in ["the guitar is too high", "keys could be lower", "the balance is off", "too much delay"] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!((n.moves.len(), n.in_the_mix.len()), (0, 1), "{said}: {n:?}");
    }
    for (said, fix) in [
        ("the vocal is buried", "turn the vocal up 1 to 2 dB"),
        ("the guitars are too loud", "turn the guitars down 1 to 2 dB"),
        ("way too much reverb", "use less reverb"),
        ("gtrs are harsh", "change only the guitars"),
        ("too much low end in the guitars", "change only the guitars"),
        ("piano: a bit thin", "change only the piano"),
        ("the guitars and vocals are harsh", "change only the guitars and the vocals"),
        ("the drums are great, but the trumpet is piercing", "change only the trumpet"),
    ] {
        assert_eq!(lastfader::reply::next(said, &[]).in_the_mix, [fix], "{said}");
    }
}

#[test]
fn ranges_levels_and_praise_are_read_the_way_people_write_them() {
    for (said, moves) in [
        ("excessive low end", "leaner"),
        ("low frequencies are too strong", "leaner"),
        ("lacking high frequencies", "brighter"),
        ("too much low mid", "clearer"),
        ("bass a little high in the chorus", "leaner=some"),
        ("bassy", "leaner"),
        ("way too little up top", "brighter=lot"),
        ("not bassy enough", "heavier"),
        ("the width is missing", "wider"),
        ("vocals aren't present enough", "forward"),
        ("the voice is drowning", "forward"),
        ("the words are hard to make out", "forward"),
        ("the singer sinks under the synths", "forward"),
        ("the cymbals should calm down", "darker"),
        ("way too spread", "narrower=lot"),
        ("brighten it up a bit", "brighter=little"),
        ("the peaks could be more even", "tighter"),
        ("the voice is drowning in reverb", "forward"),
        ("even more bass please", "heavier"),
        ("really happy with this", ""),
        ("warm and clear", ""),
        ("solid bass, great punch", ""),
    ] {
        assert_eq!(lastfader::reply::next(said, &[]).moves.join(" "), moves, "{said}");
    }
}

#[test]
fn a_not_or_a_question_in_a_reply_changes_nothing() {
    let one = tried(&[("brighter", "it's dull")]);
    let two = tried(&[("brighter", "it's dull"), ("warmer", "it's cold")]);
    for (said, follow) in [
        // Asked, each next to the same words as a statement below.
        ("is this closer?", "unsure"),
        ("has it improved?", "unsure"),
        ("did you go too far?", "unsure"),
        ("would you say it's worse?", "unsure"),
        ("I can't tell if it's better", "unsure"),
        ("so is that brighter?", "unsure"),
        ("what have you changed?", "unsure"),
        ("that's an improvement, right?", "unsure"),
        ("¿está mejor?", "unsure"),
        ("c'est mieux ?", "unsure"),
        // Denied
        ("it's not any worse", "unsure"),
        ("that wasn't too far", "unsure"),
        ("no need to go back", "unsure"),
        ("I'm not sure it's closer", "unsure"),
        ("it could be worse", "unsure"),
        ("I doubt it's any better", "unsure"),
        ("if it gets any brighter my dog will howl", "unsure"),
        ("não está pior", "unsure"),
        // These are plain.
        ("it's no better", "same"),
        ("not that much better", "same"),
        ("you haven't sorted out the dullness", "same"),
        ("why isn't it brighter?", "same"),
        ("that hasn't helped", "same"),
        ("did you change anything?", "same"),
        ("please don't push it any further", "happy"),
        ("don't touch a thing", "happy"),
        ("no more changes", "happy"),
        ("it couldn't be better", "happy"),
        ("no cambies nada", "happy"),
        ("not so dull now, thanks", "happy"),
        // Said the plain way round, they still count.
        ("this is closer", "better"),
        ("push it further", "better"),
        ("can you push it further?", "better"),
        ("you went too far", "toofar"),
        ("that's too much, no?", "toofar"),
        ("it's worse", "back"),
        ("no, it's worse", "back"),
        ("could we go back?", "back"),
    ] {
        let n = lastfader::reply::next(said, &one);
        assert_eq!(n.follow, follow, "{said}: {n:?}");
        assert_eq!(n.moves.is_empty(), !["same", "better", "toofar"].contains(&follow), "{said}: {n:?}");
    }
    for (said, follow, from) in [
        ("v1 is worse", "unsure", None),
        ("is v1 any better?", "unsure", None),
        ("I don't want v1 back", "unsure", None),
        ("this is worse than v1", "back", Some("v1")),
        ("v2 isn't as nice as v1", "back", Some("v1")),
        ("v1 didn't have this problem", "back", Some("v1")),
        ("v2 is worse", "back", Some("v1")),
    ] {
        let n = lastfader::reply::next(said, &two);
        assert_eq!((n.follow, n.from.as_deref()), (follow, from), "{said}: {n:?}");
    }
}

#[test]
fn back_is_only_a_step_back_when_it_says_so() {
    let one = tried(&[("brighter", "it's dull")]);
    for (said, moves) in [
        ("just back from lunch, love it", ""),
        ("I'll get back to you on Friday", ""),
        ("can you send it back to me", ""),
        ("we drove to the coast and back", ""),
        ("I'll take it back to the band", ""),
        ("pull it back", "brighter=back"),
        ("back it off a bit", "brighter=back-little"),
        ("bring that back down", "brighter=back"),
    ] {
        assert_eq!(lastfader::reply::next(said, &one).moves.join(" "), moves, "{said}");
    }
    // What went wrong with the last version goes away with it. What they want besides doesn't.
    let two = tried(&[("warmer", "it's cold"), ("heavier,brighter", "no bass, and it's dull")]);
    for (said, moves) in [
        ("too far, go back", ""),
        ("go back, it's too bright", ""),
        ("it's boomy now, go back", ""),
        ("go back to v1 because this is harsh", ""),
        ("v2 is worse, it's too bright", ""),
        ("go back to v1 but warmer", "warmer"),
        ("go back to v1 and make it wider", "wider"),
        ("go back to v1 and tame the harshness", "less-harsh"),
        ("go back to v1, less harsh", "less-harsh"),
        // It was dull before `brighter` too.
        ("v1 is better, it's just too dark", "brighter"),
        ("v1 is better, a bit harsh though", "less-harsh=little"),
        ("go back to v1 but it's still dull", "brighter"),
        ("la version uno, pero más cálida", "warmer"),
    ] {
        let n = lastfader::reply::next(said, &two);
        assert_eq!((n.follow, n.from.as_deref()), ("back", Some("v1")), "{said}: {n:?}");
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
}

#[test]
fn going_back_leaves_the_complaint_behind() {
    let two = tried(&[("warmer", "it's cold"), ("heavier,brighter", "no bass, and it's dull")]);
    // What went wrong is with the newest version, in any words they like. It's passed on, not acted on.
    for (said, passed_on) in [
        ("you pushed it over the edge, put it back", ""),
        ("ease off, v1 was closer", ""),
        ("make it wider, no, go back to v1", "wider"),
        ("I prefer v1, this one is too narrow", "too narrow"),
        ("it's a bit boxy, undo that", "boxy"),
        ("revert it, now the vocal is buried", "buried"),
        ("it's worse, just too muddy", "too muddy"),
    ] {
        let n = lastfader::reply::next(said, &two);
        assert_eq!((n.follow, n.from.as_deref()), ("back", Some("v1")), "{said}: {n:?}");
        assert!(n.moves.is_empty(), "{said}: {n:?}");
        assert_eq!(n.because.contains("They also said"), !passed_on.is_empty(), "{said}: {n:?}");
        assert!(n.because.contains(passed_on), "{said}: {n:?}");
    }
    let n = lastfader::reply::next("go back, and I could do without the mud", &two);
    assert_eq!((n.moves.len(), n.not_read.len()), (0, 1), "{n:?}");
    // These are about the older version, whatever was tried since.
    let three = tried(&[("brighter", "it's dull"), ("warmer", "it's cold"), ("heavier", "no bass")]);
    for (said, from, moves) in [
        ("v1 was nicer, just a bit cold", "v1", "warmer=little"),
        ("v2 is the one, still not loud enough", "v2", "louder"),
        ("I'd go with v1, only it's slightly harsh", "v1", "less-harsh=little"),
        ("back to v2 and pull it back a little", "v2", "warmer=back-little"),
        ("v1 again, with more punch", "v1", "punchier"),
        ("go back two versions", "v1", ""),
        ("undo the last two changes", "v1", ""),
        ("undo the last one", "v2", ""),
        ("go back to version two", "v2", ""),
        ("go back three", "original", ""),
        ("undo the last nine", "original", ""),
    ] {
        let n = lastfader::reply::next(said, &three);
        assert_eq!((n.follow, n.from.as_deref()), ("back", Some(from)), "{said}: {n:?}");
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
}

#[test]
fn barely_enough_is_not_enough() {
    for (said, moves) in [
        ("there's not quite enough bass", "heavier=some"),
        ("there's barely enough bass", "heavier=some"),
        ("hardly enough air up there", "airier=some"),
        ("scarcely enough body", "fuller=some"),
        ("it's barely loud enough", "louder=some"),
        ("barely even enough punch", "punchier=some"),
        ("there's enough bass", ""),
        ("it's hardly harsh enough to notice", ""),
        ("I can hardly get enough of the bass", ""),
        ("there's hardly any mud", ""),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
    let one = tried(&[("brighter", "it's dull")]);
    let n = lastfader::reply::next("it's hardly enough", &one);
    assert_eq!((n.follow, n.moves.join(" ").as_str()), ("better", "brighter"), "{n:?}");
}

#[test]
fn one_loud_bass_note_is_not_all_of_the_bass() {
    let first = |said: &str| lastfader::reply::next(said, &[]);
    for (said, moves) in [
        ("one bass note is way too loud", "evener-bass=lot"),
        ("a couple of the bass notes are a bit too loud", "evener-bass=some"),
        ("the bass booms on a certain note", "evener-bass"),
        ("one of the low notes pokes out", "evener-bass"),
        ("the low G sharp is too strong", "evener-bass"),
        ("it gets boomy on the C", "evener-bass"),
        ("it booms every time the bass plays an E", "evener-bass"),
        ("the open A string is booming", "evener-bass"),
        ("the bass is boomy, mostly on one note", "evener-bass"),
        ("there's a single note in the bass, it's too loud", "evener-bass"),
        ("one bass note covers the piano", "evener-bass"),
        ("the low D booms and it's a bit dull", "evener-bass brighter=some"),
        ("una nota del bajo retumba", "evener-bass"),
        // All of the bass
        ("the bass booms", "leaner"),
        ("the bass notes are too loud", "leaner"),
        ("the bass booms on every note", "leaner"),
        ("the low notes are too loud", "leaner"),
        ("it's not just one note, all of the bass booms", "leaner"),
        ("the bass is uneven", "tighter"),
        // A letter isn't always a note.
        ("it's in the key of A and the bass is too loud", "leaner"),
        ("the song is in G minor and the bass booms", "leaner"),
        ("the A section is boomy", "leaner"),
        ("the bass is too loud in part B", "leaner"),
        ("turn the bass down a notch", "leaner=little"),
        ("a flat sound with a boomy low end", "leaner"),
        ("on a side note, the bass is too loud", "leaner"),
        // Something else, or nothing at all
        ("one note on the piano sticks out", ""),
        ("one bass note is distorted", "open"),
        ("some notes are harsh", "smoother"),
        ("no bass note sticks out", ""),
        ("I love the low E", ""),
    ] {
        let n = first(said);
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
    for (said, at) in [
        ("one bass note booms at 0:42", "0:41-0:45"),
        ("the bass note at 1:00 is too loud", "0:59-1:03"),
        ("the low F jumps out from 0:58 to 1:04", "0:58-1:04"),
        ("one bass note booms in the chorus", ""),
        ("the bass is too loud at 0:42", "0:41-0:45"),
        ("one bass note booms at 0:42, and it's dull", "0:41-0:45"),
    ] {
        let n = first(said);
        assert_eq!(n.at.join(" "), at, "{said}: {n:?}");
    }
    let mut one = tried(&[("evener-bass", "one bass note booms at 0:42")]);
    one[0].at = vec!["0:41-0:45".into()];
    for (said, follow, moves, at) in [
        ("that note is still too loud", "same", "evener-bass", "0:41-0:45"),
        ("still booms", "same", "evener-bass", "0:41-0:45"),
        ("better, but that note still sticks out a bit", "better", "evener-bass=little", "0:41-0:45"),
        ("that note still booms at 1:30", "same", "evener-bass", "1:29-1:33"),
        ("you didn't turn that note down enough", "same", "evener-bass", "0:41-0:45"),
        ("too far", "toofar", "evener-bass=back", ""),
        ("now that note is a bit too quiet", "toofar", "evener-bass=back-little", ""),
        ("you cut that note too much", "toofar", "evener-bass=back", ""),
        ("now the bass got thin", "toofar", "evener-bass=back", ""),
        ("more bass", "new", "heavier", ""),
        ("the bass booms", "new", "leaner", ""),
        ("no bass note sticks out anymore", "happy", "", ""),
        ("that note is less boomy, thanks", "happy", "", ""),
    ] {
        let n = lastfader::reply::next(said, &one);
        let got = (n.follow, n.moves.join(" "), n.at.join(" "));
        assert_eq!((got.0, got.1.as_str(), got.2.as_str()), (follow, moves, at), "{said}: {n:?}");
    }
    let both = tried(&[("evener-bass", "one bass note booms"), ("leaner", "the bass is boomy")]);
    let n = lastfader::reply::next("still boomy", &both);
    assert_eq!(n.moves, ["leaner"], "the last one for the bass is what's left to do: {n:?}");
}

#[test]
fn a_reply_that_says_it_worked_asks_for_nothing_more() {
    for (sound, before, said) in [
        ("brighter", "it's dull", "so much brighter, that's what I was after"),
        ("brighter", "it's dull", "that did the trick, thank you so much"),
        ("brighter", "it's dull", "the highs sound so much better, lovely"),
        ("warmer", "it's cold", "super warm now, I love it"),
        ("warmer", "it's cold", "way warmer, thanks"),
        ("warmer", "it's cold", "warmer and wider, beautiful"),
        ("warmer", "it's cold", "mucho más cálido, gracias"),
        ("warmer", "it's cold", "bien plus chaud, c'est ce que je voulais"),
        ("warmer", "it's cold", "ficou bom demais, obrigado"),
        ("less-harsh", "it's harsh", "no more harshness, thanks"),
        ("louder", "it's quiet", "the loudness is spot on"),
    ] {
        let n = lastfader::reply::next(said, &tried(&[(sound, before)]));
        assert!(n.moves.is_empty() && n.follow == "happy", "{said}: {n:?}");
    }
    // It changed, but they don't say if that's enough.
    for said in ["it's warmer now", "so much warmer", "the synths sound a lot warmer now"] {
        let n = lastfader::reply::next(said, &tried(&[("warmer", "it's cold")]));
        assert!(n.moves.is_empty() && n.follow == "better" && n.because.contains("Ask"), "{said}: {n:?}");
    }
    for (said, moves) in [
        ("it's warmer now, keep pushing", "warmer"),
        ("love it, a touch warmer and it's done", "warmer=little"),
        ("warmer, but still cold", "warmer"),
        ("much warmer please", "warmer=lot"),
        ("nice, one more step", "warmer"),
        ("tá bom, mais um pouco", "warmer=little"),
        ("great, but it's so warm now", "warmer=back-lot"),
        ("I love the drums, it's so warm now", "warmer=back-lot"),
    ] {
        let n = lastfader::reply::next(said, &tried(&[("warmer", "it's cold")]));
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
}

#[test]
fn make_it_better_does_not_say_how() {
    for said in [
        "make it sound better",
        "can you make my track sound great?",
        "I want it to be better",
        "it could sound better",
        "haz que suene mejor",
        "je veux que ça sonne mieux",
        "quero que soe melhor",
    ] {
        for before in [tried(&[]), tried(&[("brighter", "it's dull")])] {
            let n = lastfader::reply::next(said, &before);
            assert!(n.moves.is_empty() && n.follow == "unsure", "{said}: {n:?}");
            assert!(n.because.contains("Ask what bothers them"), "{said}: {n:?}");
        }
    }
    let n = lastfader::reply::next("make it better, it's too harsh", &[]);
    assert_eq!((n.follow, n.moves.join(" ").as_str()), ("new", "less-harsh"), "{n:?}");
    let n = lastfader::reply::next("you made it better", &tried(&[("brighter", "it's dull")]));
    assert_eq!(n.follow, "better", "{n:?}");
}

#[test]
fn too_much_of_something_is_not_a_wish_for_more() {
    for (said, moves) in [
        ("I see no reason for this much treble", "darker"),
        ("I don't understand why it has this much bass", "leaner"),
        ("I'm not thrilled with how dark it is", "brighter"),
        ("not comfortable with how loud it is", "quieter"),
        ("I'm not happy with how little bass there is", "heavier=little"),
        ("I'm not sold on how muddy it got", "clearer"),
        ("there isn't that much bass", "heavier"),
        // They could mean anything.
        ("I'm not bothered by how dark it is", ""),
        ("I can't tell how loud it is", ""),
        ("it's not this bright in the car", ""),
        ("my speakers don't have this much bass", ""),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
        assert!(!moves.is_empty() || n.follow == "unsure", "{said}: {n:?}");
    }
}

#[test]
fn another_bass_note_is_a_new_problem() {
    let mut before = tried(&[("evener-bass", "the low A booms at 0:42")]);
    before[0].at = vec!["0:41-0:45".into()];
    for (said, follow, at) in [
        ("the A still booms", "same", "0:41-0:45"),
        ("now the D sticks out", "new", ""),
        ("now a different note booms", "new", ""),
        ("now the D booms at 2:10", "new", "2:09-2:13"),
    ] {
        let n = lastfader::reply::next(said, &before);
        let got = (n.follow, n.moves.join(" "), n.at.join(" "));
        assert_eq!((got.0, got.1.as_str(), got.2.as_str()), (follow, "evener-bass", at), "{said}: {n:?}");
    }
    // A note can rumble too.
    for (said, moves) in [
        ("the Eb rumbles a lot", "evener-bass=lot"),
        ("the low D rumbles", "evener-bass"),
        ("the low D rumbles nicely", ""),
        ("the bass rumbles a lot", "leaner=lot"),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
}

#[test]
fn a_time_or_a_section_goes_to_at() {
    for (said, moves, at) in [
        ("the synths are harsh from 1:05 to 1:20", "less-harsh", "1:05-1:20"),
        ("make 1:05 to 1:20 warmer", "warmer", "1:05-1:20"),
        ("between 1:05 and 1:20 it's a bit boomy", "leaner=some", "1:05-1:20"),
        ("it's too bright at 2:10", "darker", "2:09-2:13"),
        ("too bright at 2:10 and 3:00", "darker", "2:09-2:13 2:59-3:03"),
        ("it's thin until 0:20", "fuller", "0:00-0:20"),
        ("It's muddy. From 1:05 to 1:20", "clearer", "1:05-1:20"),
        ("section 3 is muddy", "clearer", "3"),
        ("sections 2-3 are too quiet", "louder", "2-3"),
        ("section 2 and section 5 are dull", "brighter", "2 5"),
        ("section two's too dark", "brighter", "2"),
        ("harsh and thin at 2:10", "less-harsh fuller", "2:09-2:13"),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!((n.moves.join(" ").as_str(), n.at.join(" ").as_str()), (moves, at), "{said}: {n:?}");
        assert!(n.not_read.is_empty(), "{said}: {n:?}");
    }
    // Two places are two changes, a song's length isn't a place, and some words can't change one part.
    for (said, moves, at, why) in [
        ("thin at 0:30 and harsh at 2:10", "fuller", "0:29-0:33", "--at 2:09-2:13 --sound less-harsh"),
        ("it's dull, and it's harsh in section 4", "brighter", "", "--at 4 --sound less-harsh"),
        ("section 3 is too wide", "narrower", "", "Narrower always changes the whole song"),
        ("from 2:30 on it's too dark", "brighter", "", "where that starts and stops (from 2:30 on)"),
        ("the song is 3:20 long and it's muddy", "clearer", "", "They hear muddy."),
        // A place without a time
        ("the chorus is boomy", "leaner", "", "where that starts and stops (the chorus)"),
        ("it gets thin in the second verse", "fuller", "", "(the second verse)"),
        ("the drop is too bright", "darker", "", "(the drop)"),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!((n.moves.join(" ").as_str(), n.at.join(" ").as_str()), (moves, at), "{said}: {n:?}");
        assert!(n.because.contains(why) && !n.not_read.is_empty(), "{said}: {n:?}");
    }
    for said in ["drop the bass a little more", "at the end of the day it's too bright", "it's too dark"] {
        assert!(!lastfader::reply::next(said, &[]).because.contains("--at"), "{said}");
    }
    let n = lastfader::reply::next("is section 4 too harsh?", &[]);
    assert_eq!(
        (n.follow, n.moves.len(), n.not_read.join(" ").as_str()),
        ("unsure", 0, "is section 4 too harsh")
    );
}

#[test]
fn a_reply_about_one_part_stays_on_that_part() {
    let on = |sound: &str, said: &str, at: &str| {
        let mut one = tried(&[(sound, said)]);
        one[0].at = vec![at.into()];
        one
    };
    let harsh = on("less-harsh", "the brass is harsh in the chorus", "4");
    for (said, follow, moves, at) in [
        ("still harsh", "same", "less-harsh", "4"),
        ("better, but still harsh", "better", "less-harsh", "4"),
        ("still a bit harsh in the chorus", "better", "less-harsh=little", "4"),
        ("still harsh in section 4", "same", "less-harsh", "4"),
        ("too far", "toofar", "less-harsh=little", "4"),
        ("the whole song is still harsh", "same", "less-harsh", ""),
        ("still harsh in section 6", "new", "less-harsh", "6"),
        ("a bit more in section 6", "better", "less-harsh=little", "6"),
        ("it's boomy", "new", "leaner", ""),
        ("still harsh, and it's boomy", "same", "less-harsh", "4"),
        ("now it's harsh in the verse", "new", "less-harsh", ""),
        ("the rest of the song is still harsh", "new", "less-harsh", ""),
    ] {
        let n = lastfader::reply::next(said, &harsh);
        let got = (n.follow, n.moves.join(" "), n.at.join(" "));
        assert_eq!((got.0, got.1.as_str(), got.2.as_str()), (follow, moves, at), "{said}: {n:?}");
        let unclear =
            said.contains("verse") || said.contains("rest") || said.contains("boomy") && moves != "leaner";
        assert_eq!(!n.not_read.is_empty(), unclear, "{said}: {n:?}");
    }
    let quiet = on("louder", "bring section 2 up", "2");
    let n = lastfader::reply::next("better, but still too quiet", &quiet);
    assert_eq!(
        (n.follow, n.moves.join(" "), n.at.join(" ")),
        ("better", "louder".into(), "2".into()),
        "{n:?}"
    );
    // It works for a small step and for one that was taken back too.
    for (sound, moves) in [("less-harsh=little", "less-harsh=back"), ("louder=0.5", "louder=back")] {
        let n = lastfader::reply::next("too far", &on(sound, "x", "0:42-0:50"));
        assert_eq!((n.moves.join(" ").as_str(), n.at.join(" ").as_str()), (moves, "0:42-0:50"), "{n:?}");
    }
    let mut back = tried(&[("less-harsh", "it's harsh"), ("less-harsh=back", "too far")]);
    back.iter_mut().for_each(|t| t.at = vec!["4".into()]);
    let n = lastfader::reply::next("too far", &back);
    assert_eq!(
        (n.from.as_deref(), n.moves.join(" "), n.at.join(" ")),
        (None, "less-harsh".into(), "4".into())
    );
    // What the whole song got can't be taken back on one part.
    let n = lastfader::reply::next("too far in the chorus", &tried(&[("less-harsh", "it's harsh")]));
    assert_eq!(
        (n.moves.join(" ").as_str(), n.not_read.join(" ").as_str()),
        ("less-harsh=back", "the chorus")
    );
}

#[test]
fn only_clear_praise_is_happy() {
    let one = tried(&[("wider", "it's narrow")]);
    for (said, happy) in [
        ("I can't get behind this muddy low end", false),
        ("the harshness isn't my thing", false),
        ("it'd be lovely if it weren't so harsh", false),
        ("nothing nice about that boxiness", false),
        ("it doesn't need all this bass", false),
        ("no mud, please", false),
        ("v1 is best, but I could live without the boom", false),
        ("it isn't harsh any more", true),
        ("nothing muddy about that", true),
        ("don't touch the vocals", true),
        ("it doesn't need more bass", true),
        ("I love how it isn't boomy", true),
        ("the mud is gone, lovely", true),
        ("that's the one", true),
    ] {
        let n = lastfader::reply::next(said, &one);
        assert_eq!(n.follow == "happy", happy, "{said}: {n:?}");
        assert!(happy || !n.moves.is_empty() || !n.not_read.is_empty(), "{said}: {n:?}");
    }
}

#[test]
fn wishes_for_less_are_complaints() {
    for (said, moves) in [
        ("I don't want so much treble", "darker"),
        ("we don't need so much bass", "leaner"),
        ("we don't need more bass", ""),
        ("it won't stop booming", "leaner"),
        ("the low end keeps rumbling", "leaner"),
        ("I never liked how harsh it was", "less-harsh"),
        ("I don't enjoy the mud", "clearer"),
        ("not as warm please", "clearer"),
        ("not as harsh please", "less-harsh"),
        ("ça manque pas un peu de basses ?", "heavier=some"),
        ("ça manque pas de basses", ""),
        ("stop making it louder", ""),
        ("the bass isn't loud, it's boomy", "leaner"),
        ("the harshness is no longer there", ""),
        ("the punch is no longer there", "punchier"),
        // "Longe" is Portuguese for far away, and "longer" isn't.
        ("it needs to be longer", ""),
        ("a voz está longe", "forward"),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
    let one = tried(&[("brighter", "it's dull")]);
    for (said, follow, moves) in [
        ("stop making it brighter", "happy", ""),
        ("no brighter", "happy", ""),
        ("no, brighter", "better", "brighter"),
        ("it's no brighter", "same", "brighter"),
        // Asking for less of our own word isn't good news about it.
        ("make it less bright", "toofar", "brighter=back"),
        ("could it be less dull?", "same", "brighter"),
        ("it's less dull", "happy", ""),
        ("that isn't enough", "better", "brighter"),
    ] {
        let n = lastfader::reply::next(said, &one);
        assert_eq!((n.follow, n.moves.join(" ").as_str()), (follow, moves), "{said}: {n:?}");
    }
}

#[test]
fn a_known_wording_has_to_agree_about_the_not() {
    for (said, moves) in
        [("the chorus doesn't lift", "open"), ("the chorus lifts", ""), ("the chorus really does lift", "")]
    {
        assert_eq!(lastfader::reply::next(said, &[]).moves.join(" "), moves, "{said}");
    }
}

#[test]
fn a_not_turns_a_complaint_round() {
    for (said, moves) in [
        ("it's nowhere near wide enough", "wider=lot"),
        ("there's no longer any mud", ""),
        ("it's hardly boomy", ""),
        ("it's far from harsh", ""),
        ("the treble isn't too loud", ""),
        ("the treble isn't loud", "brighter"),
        ("the treble is too loud", "darker"),
        ("it's not that it's thin, it's just dull", "brighter"),
        ("not so wide please", "narrower"),
        ("don't make it so wide", "narrower"),
        ("don't make it wider", ""),
        ("it doesn't lack warmth", ""),
        ("it lacks warmth", "warmer"),
        ("it hasn't lost its punch", ""),
        // Two wishes without a comma
        ("more bass less treble", "heavier darker"),
        ("less mud more punch", "clearer punchier"),
        ("not enough bass too much treble", "heavier darker"),
        // How it was, how they feared it would be, and how they like it
        ("it used to be wide", "wider"),
        ("it used to be too wide", ""),
        ("it used to be muddy", ""),
        ("I was afraid it would be harsh but it isn't", ""),
        ("I like how wide it is", ""),
        ("I don't like how wide it is", "narrower"),
        ("I wish it wasn't so wide", "narrower"),
        ("it would sound better if it weren't so muddy", "clearer"),
        ("I'd like it more if it was a bit wider", "wider=little"),
        ("there's no need for so much bass", "leaner"),
        ("it was too wide, now it's fine", ""),
        ("it was wide, now it's narrow", "wider"),
        ("it's a bit dark, but that's how I want it", ""),
        ("not a fan of how wide it is", "narrower"),
        ("don't let the bass get too heavy", ""),
        ("no le falta brillo", ""),
        ("nothing's muddy", ""),
        // Asked
        ("shouldn't it be wider?", "wider"),
        ("is it too bright?", ""),
        ("do the highs sound harsh?", ""),
        ("isn't it too bright?", "darker"),
        ("why is it so bright?", "darker=lot"),
        ("could you make it less bright?", "darker"),
        // Only whole words are swapped for ours.
        ("le faltan bajos", "heavier"),
        ("no mastering", ""),
    ] {
        let n = lastfader::reply::next(said, &[]);
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
}

#[test]
fn long_messages_are_read_in_step_with_their_length() {
    let song = tried(&[("clearer", "it's muddy"), ("brighter", "it's dull")]);
    let piled = "not too much bass and less mud but more warm air with no punch or vocals ";
    for said in
        ["muddy ".repeat(330), "muddy, ".repeat(330), piled.repeat(26), "better, but still ".repeat(130)]
    {
        let start = std::time::Instant::now();
        lastfader::reply::next(&said, &song);
        let _ = means(&said);
        assert!(start.elapsed().as_secs_f64() < 5.0, "{:?} for {}", start.elapsed(), &said[..20]);
    }
    // Nobody types this much about a mix, so it says it didn't read it.
    let n = lastfader::reply::next(&"muddy ".repeat(2000), &song);
    assert_eq!((n.follow, n.moves.len()), ("unsure", 0), "{n:?}");
    assert!(means(&"muddy ".repeat(2000)).is_err());
}

#[test]
fn a_damaged_history_still_gets_an_answer() {
    let mut song = tried(&[("clearer", "it's muddy"), ("clearer", "still muddy")]);
    for from in ["v1", "v2"] {
        song[0].from = from.into();
        for said in ["go back", "better, but still muddy", "it's back to how it was", "go back two versions"]
        {
            lastfader::reply::next(said, &song);
        }
    }
}

#[test]
fn a_reply_says_what_it_could_not_read() {
    // Little of a long story is about the sound, and that comes back in their own words.
    let story = "we drove to the coast for my cousin's birthday, the car broke down twice near the bridge, my phone died, nobody could find the keys, my brother slept through all of it, \
        and in the end somebody said make it darker";
    let n = lastfader::reply::next(story, &[]);
    assert_eq!((n.moves.len(), n.understood.join("|").as_str()), (0, "make it darker"), "{n:?}");
    let n = lastfader::reply::next("it's muddy and the vibe is weird", &[]);
    assert_eq!((n.moves.as_slice(), n.not_read.len()), (&["clearer".to_string()][..], 1), "{n:?}");
    // Fog could be in two places, so it names both.
    let n = lastfader::reply::next("it's a bit foggy", &[]);
    assert_eq!((n.moves.join(" ").as_str(), n.or.as_deref()), ("clearer=some", Some("less-boxy=some")));
    // Without a move there's nothing to try by mistake.
    for said in ["what time is it", "hmm, not sure", "it reminds me of my uncle"] {
        let n = lastfader::reply::next(said, &tried(&[("clearer", "it's muddy")]));
        assert_eq!((n.follow, n.moves.len()), ("unsure", 0), "{said}: {n:?}");
    }
}

#[test]
fn not_enough_air_goes_lower_when_more_than_the_very_top_is_missing() {
    use lastfader::reply::{lower_than_air, next};
    let mut song = describe(&noise_with(3000.0, 0.0), &[], &Reductions::default()).unwrap();
    // 5 to 10 kHz and over 10 kHz. The middle finished song has -21.4 and -29.5.
    let mut answer = |said: &str, versions: &[(&str, &str)], under: f64, over: f64| {
        song.overall.ranges_db = Some([-3.7, -5.8, -7.1, -9.6, -14.0, under, over]);
        let versions = tried(versions);
        let mut n = next(said, &versions);
        let lower = lower_than_air(&mut n, &song, &versions);
        assert_eq!(lower, n.because.contains("won't be enough"), "{}", n.because);
        n.moves.join(" ")
    };
    let said = "not enough air";
    assert_eq!(answer(said, &[], -27.0, -33.0), "brighter");
    assert_eq!(answer("it needs a bit more air", &[], -27.0, -33.0), "brighter=little");
    // Only the very top is missing, or nothing is.
    assert_eq!(answer(said, &[], -22.5, -42.0), "airier");
    assert_eq!(answer(said, &[], -20.0, -29.0), "airier");
    // Other words, and taking it back, stay as they are.
    assert_eq!(answer("it's boomy", &[], -27.0, -33.0), "leaner");
    assert_eq!(answer("too far", &[("airier", said)], -27.0, -33.0), "airier=back");
    // It wasn't enough, so the next one starts lower down, whatever the song reads. Some of the lift is there
    // already, so it starts with half.
    for reply in ["still not enough air", "better, but it still needs more air"] {
        assert_eq!(answer(reply, &[("airier", said)], -20.0, -29.0), "brighter=little", "{reply}");
    }
    assert_eq!(answer("still nowhere near enough air", &[("airier", said)], -20.0, -29.0), "brighter");
    assert_eq!(answer("yes, more of that", &[("airier", said)], -27.0, -33.0), "brighter=little");
    assert_eq!(next("I want a bit more air", &tried(&[("airier", said)])).follow, "better");
    assert_eq!(
        answer("still not enough air", &[("airier", said), ("brighter", said)], -20.0, -29.0),
        "brighter"
    );
}

#[test]
fn the_words_pick_the_move_and_the_song_only_backs_it_up() {
    use lastfader::phrases::settle;
    let settled = |said: &str, sizzle: f64| {
        let overall =
            Reading { ranges_db: Some([-3.7, -5.8, -7.1, -9.6, -14.0, sizzle, -29.5]), ..Reading::default() };
        let song = Description { overall, sections: vec![], typical: None };
        settle(said, &means(said).unwrap(), &song).unwrap()
    };
    for (highs, verdict) in [(-31.0, "backs it up"), (-21.0, "can't tell"), (-14.0, "points the other way")] {
        let s = settled("it's dull", highs);
        assert_eq!((s.recommend.as_deref(), s.meanings[0].reads.verdict), (Some("brighter"), verdict));
    }
    assert!(settled("it's dull", -14.0).because.contains("`clearer`"), "offers the other meaning too");
    // With one complaint, the second is what they might mean instead. With two, both are theirs.
    let heard = |said: &str| -> Vec<(&str, bool)> {
        settled(said, -21.0).meanings.iter().map(|m| (m.reads.problem, m.instead)).collect()
    };
    assert_eq!(heard("it's dull"), [("dull", false), ("muddy", true)]);
    assert_eq!(heard("it's dull and too wide"), [("dull", false), ("wide", false)]);
}

#[test]
fn every_phrase_can_be_acted_on() {
    let everything_on =
        "schema_version = 1\n[eq]\nenabled = true\n[width]\nenabled = true\n[punch]\nenabled = true\n";
    for p in lastfader::phrases::all() {
        assert!(["yes", "partly", "no"].contains(&p.fix.as_str()), "{p:?}");
        assert!(["yes", "likely", "guess"].contains(&p.sure.as_str()), "{p:?}");
        assert!(p.fix == "yes" || p.mix.is_some(), "say what the mix needs: {p:?}");
        assert!(p.source.starts_with("http") && !p.says.is_empty(), "{p:?}");
        // Whatever is in backticks has to be something the tool can do.
        for todo in [&p.first, &p.or_else, &p.check].iter().flat_map(|t| t.split('`').skip(1).step_by(2)) {
            if ["--at", "limiter", "streaming_playback"].contains(&todo) {
                continue;
            }
            if let Some(set) = todo.strip_prefix("--set ") {
                let (key, value) = set.split_once('=').unwrap();
                Recipe::from_toml(everything_on).unwrap().set(key, value).unwrap();
            } else if !todo.starts_with("--") && !todo.starts_with("lastfader ") {
                parse(todo).unwrap_or_else(|_| panic!("{todo}: {p:?}"));
            }
        }
    }
}

#[test]
fn styles_forgive_how_they_are_named() {
    for (asked, name) in [
        ("psychedelic rock", "psychedelic rock"),
        ("Psych", "psychedelic rock"),
        ("psycadelic rock", "psychedelic rock"),
        ("hip hop", "hip-hop"),
        ("HipHop", "hip-hop"),
        ("dnb", "drum and bass"),
        ("Drum & Bass", "drum and bass"),
        ("raggae", "reggae and dub"),
        ("melodic deep house", "house"),
        ("90s hip hop", "hip-hop"),
        ("70s rock", "classic rock"),
        ("r&b", "R&B"),
        ("1994", "1991 to 1994"),
        ("80s", "1983 to 1990"),
        ("1983 to 1990", "1983 to 1990"),
    ] {
        assert_eq!(styles::find(asked).unwrap().name, name, "{asked}");
    }
    for asked in ["", "sandwiches", "1969"] {
        assert_eq!(styles::find(asked).unwrap_err().code, "style_not_found", "{asked}");
    }
}

#[test]
fn every_style_has_numbers_and_advice() {
    let listed = styles::all();
    let names: Vec<&str> = listed.iter().map(|s| s.name.as_str()).collect();
    assert!(names.len() > 50);
    for s in &listed {
        assert!(s.like.iter().all(|l| names.contains(&l.as_str())), "{} is like nothing here", s.name);
        assert!(s.sources.iter().all(|u| u.starts_with("http")));
        assert!(s.protect.is_none() || !s.sources.is_empty(), "{} needs a source", s.name);
        let full = styles::find(&s.name).unwrap();
        assert_eq!(full.name, s.name);
        for r in [full.loudness.as_ref().unwrap(), full.density.as_ref().unwrap()] {
            let order = [r.p10, r.p25, r.p50, r.p75, r.p90];
            assert!(order.is_sorted() && r.tracks >= 80, "{} {r:?}", s.name);
        }
        let years = s.name.starts_with(char::is_numeric) || s.name == "all styles";
        assert!(years || (full.protect.is_some() && full.avoid.is_some()), "{} has no advice", s.name);
    }
}

#[test]
fn compares_a_song_with_its_style() {
    let metal = styles::find("metal").unwrap();
    let mut song =
        Reading { loudness_lufs: Some(-8.5), peaks_over_loudness_db: Some(8.4), ..Reading::default() };
    let inside = metal.compare(&song);
    assert!(inside.iter().all(|f| f.change_db == 0.0 && f.text.contains("in the middle half")), "{inside:?}");
    (song.loudness_lufs, song.peaks_over_loudness_db) = (Some(-14.0), Some(5.0));
    let outside = metal.compare(&song);
    assert!(outside[0].text.contains("quieter than nine in ten metal records"), "{outside:?}");
    assert!(outside[1].text.contains("denser than nine in ten metal records"), "{outside:?}");
    // A style with too few tracks of its own says whose numbers it uses.
    let shoegaze = styles::find("shoegaze").unwrap().compare(&song);
    assert!(shoegaze[0].text.contains("indie rock records"), "{shoegaze:?}");
}

#[test]
fn every_record_is_complete() {
    let all = all().unwrap();
    assert_eq!(all.len(), 112);
    for r in &all {
        assert!(!r.people.is_empty() && !r.reading.mix.is_empty(), "{}", r.line());
        for word in &r.reading.mastering {
            parse(word).unwrap_or_else(|_| panic!("{}: {word}", r.line()));
        }
        assert!(r.facts.len() >= 4, "{} has too few facts", r.line());
        for f in &r.facts {
            assert!(["playing", "recording", "mixing", "mastering"].contains(&f.stage.as_str()), "{f:?}");
            assert!(["yes", "likely", "disputed"].contains(&f.sure.as_str()), "{f:?}");
            assert!(f.source.starts_with("http") && !f.text.contains('"'), "{f:?}");
        }
    }
}

fn titles(found: lastfader::Result<Vec<Record>>) -> Vec<String> {
    found.unwrap().into_iter().map(|r| r.title).collect()
}

#[test]
fn finds_records_by_any_part_of_the_name() {
    for name in ["come together", "abbey road", "beatles come", "Come Togehter", "the beatles 1969"] {
        assert_eq!(titles(find(name)), ["Come Together"], "{name}");
    }
    assert_eq!(titles(find("Beatles")).len(), 3);
    assert_eq!(titles(find("bjork")), ["Jóga"]);
    assert_eq!(titles(find("zombie")), ["Zombie"]);
    assert_eq!(titles(find("1977")).len(), all().unwrap().iter().filter(|r| r.year == 1977).count());
    assert_eq!(titles(find("80s")).len(), all().unwrap().iter().filter(|r| r.year / 10 == 198).count());
    assert_eq!(titles(find("")).len(), all().unwrap().len());
    assert_eq!(find("no such song").unwrap_err().code, "record_not_found");
}

#[test]
fn finds_records_by_how_they_sound() {
    let search = |s: &str| sounding(all().unwrap(), s);
    let first = search("dry, warm").unwrap().remove(0).sound.to_lowercase();
    assert!(first.contains("dry") && first.contains("warm"), "{first}");
    assert!(titles(search("cold and murky")).contains(&"Shook Ones, Pt. II".into()));
    // "Smooth on top, never harsh" is not a harsh record.
    assert!(!titles(search("harsh").or(Ok(vec![]))).contains(&"Hotel California".into()));
    assert_eq!(search("zzz").unwrap_err().code, "record_not_found");
}

#[test]
fn says_how_unusual_a_song_is_and_not_what_is_wrong() {
    let song = fixtures::song(48_000, 42);
    let table = |a: &Audio| against_finished(&describe(a, &[], &Reductions::default()).unwrap());
    let plain = table(&song);
    assert_eq!(plain.len(), 11);
    for r in &plain {
        assert!(r.span_db[0] < 0.0 && r.span_db[1] > 0.0, "zero is the middle song: {r:?}");
        let inside = (r.span_db[0]..=r.span_db[1]).contains(&r.this_db);
        assert!(inside == (r.how_unusual == "usual") || (r.this_db - r.span_db[0]).abs() < 0.11, "{r:?}");
    }
    // Volume alone changes nothing, and silence at the end doesn't make a song look dull.
    let mut longer = song.gained(-6.0).samples().to_vec();
    longer.extend(vec![0.0; 40 * 96_000]);
    for (a, b) in plain.iter().zip(table(&Audio::new(48_000, longer).unwrap())) {
        assert!((a.this_db - b.this_db).abs() < 0.35, "{a:?} {b:?}");
    }
    // Each range moves when something is added inside it, more than any other.
    for (i, hz) in [60.0, 190.0, 450.0, 1200.0, 3200.0, 7000.0, 13_000.0].into_iter().enumerate() {
        let lifted = lastfader::dsp::filtered(&song, &[Biquad::bell(hz, 1.0, 8.0, 48_000)]);
        let moved: Vec<f64> = table(&lifted).iter().zip(&plain).map(|(a, b)| a.this_db - b.this_db).collect();
        let most = (0..7).max_by(|a, b| moved[*a].total_cmp(&moved[*b])).unwrap();
        assert_eq!(most, i, "{hz} Hz moved {moved:?}");
    }
    let text = how_much_it_means(&plain);
    assert!(text.contains("isn't a fault"), "{text}");
    // Mono has no width to compare.
    assert!(table(&fixtures::tone(48_000, 300.0, -12.0, 8.0)).iter().all(|r| r.reading != "width"));
}

#[test]
fn readings_saved_by_an_earlier_version_still_compare() {
    let song = fixtures::song(48_000, 42);
    let now = describe(&song, &[], &Reductions::default()).unwrap();
    let mut saved = serde_json::to_value(&now).unwrap();
    saved.as_object_mut().unwrap().remove("typical");
    for key in ["ranges_db", "usual_ranges_db"] {
        saved["overall"].as_object_mut().unwrap().remove(key);
    }
    let old: lastfader::describe::Description = serde_json::from_value(saved).unwrap();
    assert!(old.typical.is_none() && old.overall.ranges_db.is_none());
    let darker = lastfader::dsp::filtered(&song, &[Biquad::high_shelf(6000.0, -4.0, 48_000)]);
    let after = describe(&darker, &[], &Reductions::default()).unwrap();
    let tone = |before| -> Vec<String> {
        let found = findings(&[], ("v1", before), ("v2", &after));
        found.into_iter().filter(|f| f.kind == "tone").flat_map(|f| f.range).collect()
    };
    assert!(tone(&old).contains(&"highs".to_string()), "{:?}", tone(&old));
    assert!(tone(&now).contains(&"sizzle".to_string()), "{:?}", tone(&now));
}

#[test]
fn notices_silence_and_cut_off_endings() {
    let mut s = fixtures::tone(48_000, 300.0, -20.0, 5.0).samples().to_vec();
    assert!(ending(&Audio::new(48_000, s.clone()).unwrap()).cut_off_at_db.is_some());
    s.extend(vec![0.0; 10 * 96_000]);
    let end = ending(&Audio::new(48_000, s).unwrap());
    assert!((end.silence_seconds - 10.0).abs() < 0.1 && end.cut_off_at_db.is_none(), "{end:?}");
}

mod native {
    use super::*;
    use lastfader::harm::harm;
    use lastfader::limiter::{draft, limit};
    use lastfader::recipe::{Limiter, Ride, Tame};
    use lastfader::{Backend, Native};

    fn song() -> Audio {
        fixtures::song(48_000, 42).slice(48_000 * 15, 48_000 * 12)
    }

    fn tone(hz: f64, level: f64, seconds: usize) -> Audio {
        let s = (0..48_000 * seconds)
            .flat_map(|i| [(level * (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin()) as f32; 2]);
        Audio::new(48_000, s.collect()).unwrap()
    }
    /// How loud the difference is, against the first one.
    fn apart_db(a: &Audio, b: &Audio) -> f64 {
        assert_eq!(a.frames(), b.frames());
        let d = a.samples().iter().zip(b.samples()).map(|(x, y)| x - y).collect();
        rms_db(&Audio::new(a.rate(), d).unwrap()) - rms_db(a)
    }
    fn rms_db(a: &Audio) -> f64 {
        let n = a.samples().len() as f64;
        10.0 * (a.samples().iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / n).log10()
    }

    #[test]
    fn resampling_there_and_back_changes_nothing_you_can_hear() {
        for hz in [60.0, 1000.0, 15_000.0, 20_000.0] {
            let a = tone(hz, 0.5, 1);
            let there = lastfader::resample::resample(&a, 44_100).unwrap();
            assert_eq!(there.frames(), 44_100);
            let back = lastfader::resample::resample(&there, 48_000).unwrap();
            let left = a.samples().iter().zip(back.samples()).map(|(x, y)| x - y).collect::<Vec<f32>>();
            let left = Audio::new(48_000, left).unwrap().slice(2400, 48_000 - 4800);
            assert!(rms_db(&left) < -100.0, "{hz} Hz comes back {:.0} dB off", rms_db(&left));
        }
        // Too high for 44.1 kHz, so it has to go rather than turn into another note.
        let gone = lastfader::resample::resample(&tone(23_000.0, 0.5, 1), 44_100).unwrap();
        assert!(rms_db(&gone.slice(2400, 38_000)) < -90.0);
    }

    #[test]
    fn the_limiter_holds_the_ceiling_and_leaves_the_rest_alone() {
        let mix = song();
        let room = -1.0 - measure(&mix).unwrap().true_peak_dbtp.unwrap();
        let l = |drive_db: f64| Limiter { enabled: true, drive_db, ..Limiter::default() };
        let out = limit(&mix, &l(room + 6.0), -1.0);
        assert_eq!(out.frames(), mix.frames());
        let peak = measure(&out).unwrap().true_peak_dbtp.unwrap();
        // The fixture is full of noise right up to 24 kHz, where peak meters disagree the most.
        assert!(peak < -0.6, "{peak}");
        assert!(out == limit(&mix, &l(room + 6.0), -1.0), "the same input must give the same output");
        // The rough version is only used to find the level, so its level has to be right.
        let rough = draft(&mix, &l(room + 6.0), -1.0);
        let gap = measure(&rough).unwrap().integrated_lufs.unwrap()
            - measure(&out).unwrap().integrated_lufs.unwrap();
        assert!(gap.abs() < 0.25, "{gap}");
        // Nothing over the limit, nothing changed.
        assert!(limit(&mix, &l(room - 1.0), -1.0) == mix.gained(room - 1.0));
    }

    #[test]
    fn the_damage_estimate_ignores_eq_and_level_but_not_limiting() {
        let mix = song();
        assert!(harm(&mix, &mix.gained(-6.0)).heard < 1e-4);
        let r = Recipe::from_toml(
            "schema_version = 1\n[eq]\nenabled = true\nlow_shelf_gain_db = 2.0\nhigh_shelf_gain_db = -3.0\n",
        )
        .unwrap();
        assert!(harm(&mix, &Native.shape(&mix, &r).unwrap()).heard < 1e-3);
        let peak = mix.sample_peak_db();
        let score = |db: f64| {
            let l = Limiter { enabled: true, drive_db: db - peak, ..Limiter::default() };
            harm(&mix, &limit(&mix, &l, 0.0)).heard
        };
        let (light, hard) = (score(1.0), score(12.0));
        assert!(light < hard && hard > 0.01, "{light} {hard}");
        // Clipped bass hits buzz over a quiet chord. The limiter has to do better than that.
        let bass: Vec<f32> = (0..48_000 * 4)
            .flat_map(|i| {
                let sine = |hz: f64| (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin();
                let hit = 0.8 * (-6.0 * ((i % 24_000) as f64 / 48_000.0)).exp();
                [(hit * sine(55.0) + 0.05 * (sine(440.0) + sine(554.4) + sine(659.3))) as f32; 2]
            })
            .collect();
        let bass = Audio::new(48_000, bass).unwrap();
        let l = Limiter { enabled: true, drive_db: 3.0, ..Limiter::default() };
        let (clipped, ours) =
            (harm(&bass, &draft(&bass, &l, -1.0)).heard, harm(&bass, &limit(&bass, &l, -1.0)).heard);
        assert!(clipped > 1.5 * ours, "{clipped} {ours}");
    }

    #[test]
    fn taming_only_touches_what_jumps_out() {
        // A steady hiss with one harsh burst every second.
        let mut rng = lastfader::audio::Rng::new(1);
        let burst = |i: usize| if (i % 48_000) < 4_800 { 0.4 } else { 0.0 };
        let s: Vec<f32> = (0..48_000 * 6)
            .flat_map(|i| {
                let t = std::f64::consts::TAU * i as f64 / 48_000.0;
                let v = 0.2 * (220.0 * t).sin() + 0.02 * (rng.unit() - 0.5) + burst(i) * (4000.0 * t).sin();
                [v as f32; 2]
            })
            .collect();
        let a = Audio::new(48_000, s).unwrap();
        let out = lastfader::tame::tame(
            &a,
            &Tame { enabled: true, max_cut_db: 4.0, margin_db: 3.0, ..Tame::default() },
        );
        let level = |x: &Audio, from: usize, len: usize| {
            let part = x.slice(from, len);
            let mut f = lastfader::dsp::Biquad::bell(4000.0, 8.0, 40.0, 48_000);
            let v = part.samples().iter().step_by(2).map(|s| f.run(*s as f64).powi(2)).sum::<f64>();
            10.0 * (v / len as f64).log10()
        };
        let drop = level(&a, 97_000, 3_000) - level(&out, 97_000, 3_000);
        assert!((2.5..4.6).contains(&drop), "the burst dropped {drop:.1} dB");
        // Away from a burst, next to nothing changes.
        let away = apart_db(&a.slice(130_000, 8_000), &out.slice(130_000, 8_000));
        assert!(away < -45.0, "{away:.0} dB");
    }

    #[test]
    fn a_ride_lifts_its_part_and_nothing_else() {
        let a = tone(500.0, 0.1, 10);
        let out = lastfader::dsp::ridden(
            &a,
            &[Ride { start_seconds: 4.0, end_seconds: 6.0, gain_db: 2.0, ..Ride::default() }],
        );
        let lift = |from: usize| rms_db(&out.slice(from, 4800)) - rms_db(&a.slice(from, 4800));
        assert!((lift(4 * 48_000) - 2.0).abs() < 0.01 && (lift(48_000 * 59 / 10) - 2.0).abs() < 0.01);
        assert!(a.slice(0, 48_000 * 35 / 10) == out.slice(0, 48_000 * 35 / 10));
        assert!(a.slice(48_000 * 7, 48_000) == out.slice(48_000 * 7, 48_000));
    }

    #[test]
    fn a_tone_word_can_change_one_part_only() {
        use lastfader::{sound::ask_at, tone::Curve};
        let (low, high) = (tone(200.0, 0.1, 10), tone(3100.0, 0.05, 10));
        let both = Audio::new(48_000, low.samples().iter().zip(high.samples()).map(|(a, b)| a + b).collect());
        let (a, mut r) = (both.unwrap(), Recipe::from_toml("schema_version = 1").unwrap());
        let song = Curve::read(&a);
        ask_at(&mut r, "less-harsh", &[], &song, (4.0, 6.0)).unwrap();
        ask_at(&mut r, "less-harsh=2", &[], &song, (4.0, 6.0)).unwrap();
        ask_at(&mut r, "louder", &[], &song, (4.0, 6.0)).unwrap();
        assert!(ask_at(&mut r, "smoother", &[], &song, (4.0, 6.0)).is_err());
        assert!((r.rides.len(), r.rides[0].bands.len(), r.eq.bands.len()) == (1, 1, 0));
        assert_eq!(Recipe::from_toml(&r.to_toml()).unwrap().rides, r.rides);
        // Asked again it goes less far, on the same filter, and nobody names the same moment twice.
        let first = |size: &str, times: usize| {
            let mut r = Recipe::from_toml("schema_version = 1").unwrap();
            for i in 0..times {
                let word = format!("less-harsh{size}");
                ask_at(&mut r, &word, &[], &song, (4.0 + 0.2 * i as f64, 6.0)).unwrap();
            }
            assert!(r.rides.len() == 1 && r.rides[0].bands.len() == 1);
            r.rides[0].bands[0].gain_db
        };
        let (one, close) = (first("", 1), |a: f64, b: f64| (a - b).abs() < 0.02);
        assert!(close(first("", 2), 1.7 * one) && close(first("=little", 1), 0.5 * one));
        assert!(close(first("=lot", 1), 1.5 * one));
        let out = lastfader::dsp::ridden(&a, &r.rides);
        let high_at = |x: &Audio, from| rms_db(&lastfader::dsp::high_passed(&x.slice(from, 48_000), 2000.0));
        let moved = high_at(&out, 48_000 * 9 / 2) - high_at(&a, 48_000 * 9 / 2);
        assert!((-4.0..-2.0).contains(&moved), "{moved}");
        assert!(a.slice(0, 48_000 * 35 / 10) == out.slice(0, 48_000 * 35 / 10));
        assert!(a.slice(48_000 * 7, 48_000) == out.slice(48_000 * 7, 48_000));
    }
}

#[test]
fn a_lifted_part_and_softer_spikes_are_named() {
    use lastfader::recipe::{Ride, Tame};
    let song = fixtures::song(48_000, 42);
    let sections = Profile::new(&song).sections();
    let read = |a: &Audio| describe(a, &sections, &Reductions::default()).unwrap();
    let before = read(&song);
    let says = |a: &Audio| {
        let found = findings(&sections, ("v1", &before), ("v2", &read(a)));
        found.iter().map(|f| f.kind.clone()).collect::<Vec<_>>()
    };
    let s = &sections[1];
    let ride =
        Ride { start_seconds: s.start_seconds, end_seconds: s.end_seconds, gain_db: 1.5, ..Ride::default() };
    assert!(says(&lastfader::dsp::ridden(&song, &[ride])).contains(&"section_level".to_string()));
    // Softer spikes aren't the same as a darker song.
    let tamed = lastfader::tame::tame(
        &song,
        &Tame { enabled: true, max_cut_db: 4.0, margin_db: 3.0, ..Tame::default() },
    );
    let kinds = says(&tamed);
    assert!(kinds.contains(&"spikes".to_string()) && !kinds.contains(&"tone".to_string()), "{kinds:?}");
}

#[test]
fn facts_are_found_by_subject_and_have_sources() {
    use lastfader::facts;
    let all = facts::all();
    assert!(all.len() > 700, "{}", all.len());
    for f in &all {
        assert!(f.source.starts_with("http") && !f.says.is_empty() && !f.about.is_empty(), "{f:?}");
        assert!(["yes", "likely", "disputed"].contains(&f.sure.as_str()), "{}", f.sure);
    }
    let first = |q: &str| facts::about(q, 3).unwrap();
    assert!(first("Bob Ludwig").iter().all(|f| f.who.contains("Ludwig") || f.says.contains("Ludwig")));
    assert!(first("motown").iter().all(|f| format!("{f:?}").contains("Motown")));
    let s = first("s sounds on vinyl");
    assert!(s.iter().any(|f| format!("{f:?}").to_lowercase().contains("sibilan")), "{s:?}");
    assert!(facts::about("sandwich", 3).is_err());
}

#[test]
fn rides_with_a_small_gap_never_add_up() {
    use lastfader::recipe::Ride;
    let flat = Audio::new(48_000, vec![0.1; 48_000 * 20]).unwrap();
    let most = |gap: f64, hands_over: bool| {
        let ride = |start_seconds, end_seconds| Ride {
            start_seconds,
            end_seconds,
            gain_db: 2.0,
            hands_over,
            ..Ride::default()
        };
        let out = lastfader::dsp::ridden(&flat, &[ride(2.0, 5.0), ride(5.0 + gap, 9.0)]);
        20.0 * (out.samples().iter().fold(0.0f32, |m, s| m.max(*s)) as f64 / 0.1).log10()
    };
    for gap in [0.02, 0.3, 0.8, 1.1] {
        assert!(most(gap, true) < 2.01, "{gap}");
    }
    // Songs saved before that keep their sound.
    assert!(most(0.3, false) > 2.5);
}

#[test]
fn neighbouring_rides_meet_without_a_bump() {
    use lastfader::recipe::Ride;
    let flat = Audio::new(48_000, vec![0.1; 48_000 * 20]).unwrap();
    let ride =
        |start_seconds, end_seconds| Ride { start_seconds, end_seconds, gain_db: 2.0, ..Ride::default() };
    let out = lastfader::dsp::ridden(&flat, &[ride(2.0, 5.0), ride(5.0, 8.0)]);
    let most = out.sample_peak_db() - flat.sample_peak_db();
    assert!((most - 2.0).abs() < 0.01, "{most}");
}

#[test]
fn dense_clipping_has_no_seams() {
    use lastfader::recipe::Clipper;
    // Over the top all the way through, so it's worked on in pieces.
    let wave = |i: usize| (std::f64::consts::TAU * 200.0 * i as f64 / 48_000.0).sin() as f32;
    let tone = Audio::new(48_000, (0..48_000 * 10).flat_map(|i| [wave(i); 2]).collect()).unwrap();
    let c = Clipper { enabled: true, drive_db: 6.0, compensation_db: 0.0 };
    let out = lastfader::dsp::clipped(&tone, &c);
    let tops: Vec<f32> = (out.samples()[9600..out.samples().len() - 9600].chunks(960))
        .map(|w| w.iter().fold(0f32, |m, s| m.max(s.abs())))
        .collect();
    let (low, high) = tops.iter().fold((9f32, 0f32), |(l, h), t| (l.min(*t), h.max(*t)));
    assert!(high - low < 0.02, "{low} to {high}");
}

#[test]
fn the_limiter_and_the_peak_meter_agree() {
    use lastfader::limiter::limit;
    use lastfader::recipe::Limiter;
    // Starting on a loud sample, which rings before the file begins.
    let mix = fixtures::song(48_000, 42).slice(48_000 * 21, 48_000 * 6);
    let peak = measure(&mix).unwrap().true_peak_dbtp.unwrap();
    let l = Limiter { enabled: true, drive_db: 5.0 - peak, ..Limiter::default() };
    let out = measure(&limit(&mix, &l, -1.0)).unwrap().true_peak_dbtp.unwrap();
    assert!((-1.6..-0.9).contains(&out), "{out}");
}

#[test]
fn old_recipes_get_the_new_limiter_timing() {
    let old = "schema_version = 1\n[limiter]\nenabled = true\nattack_ms = 5.0\nrelease_ms = 120.0\n";
    let r = Recipe::from_toml(old).unwrap();
    assert_eq!((r.limiter.attack_ms, r.limiter.release_ms), (1.0, 10.0));
    let chosen = Recipe::from_toml(&format!("{old}hide_db = 3.0\n")).unwrap();
    assert_eq!(chosen.limiter.release_ms, 120.0, "someone picked this one");
}

#[test]
fn asking_for_too_much_is_remembered_as_what_was_reached() {
    use lastfader::render::fit_level;
    let mix = fixtures::song(48_000, 42).slice(48_000 * 20, 48_000 * 25);
    let club = lastfader::destination::find("club").unwrap();
    let mut r = club.apply(&Recipe::from_toml("schema_version = 1\n").unwrap(), false, None, 48_000);
    r.delivery.loudness_offset_lu = 3.0;
    let (loud, stopped) = fit_level(&lastfader::Native, &mix, &r).unwrap();
    assert!(stopped.is_some() && loud.delivery.loudness_offset_lu < 2.7, "{:?}", loud.delivery);
    let mut less = loud.clone();
    less.delivery.loudness_offset_lu -= 1.0;
    let (less, _) = fit_level(&lastfader::Native, &mix, &less).unwrap();
    assert!(less.limiter.drive_db < loud.limiter.drive_db - 0.4, "quieter has to be quieter");
}

#[test]
fn tighter_evens_out_moments_and_keeps_the_sections_apart() {
    use lastfader::render::{fit_level, render, resolve};
    let mix = fixtures::song(48_000, 42);
    let sections = Profile::new(&mix).sections();
    let place = temp("tighter.wav");
    let made = |word: Option<&str>| {
        let mut r = Recipe::from_toml("schema_version = 1\n[limiter]\nenabled = true\n").unwrap();
        r.delivery.target_lufs = Some(-16.0);
        if let Some(w) = word {
            apply(&mut r, w, 2.0, None).unwrap();
        }
        let r = resolve(&lastfader::Native, &mix, &r).unwrap().0;
        let r = fit_level(&lastfader::Native, &mix, &r).unwrap().0;
        let out = render(&lastfader::Native, &mix, &r, &place).unwrap();
        (r, describe(&out.audio, &sections, &Reductions::default()).unwrap())
    };
    let (plain, tight) = (made(None).1, made(Some("tighter")));
    std::fs::remove_file(&place).unwrap();
    let found = findings(&sections, ("v1", &plain), ("v2", &tight.1));
    let has = |kind: &str| found.iter().find(|f| f.kind == kind);
    assert!(has("evenness").is_some_and(|f| f.change_db < 0.0), "{found:?}");
    assert!(has("contrast").is_none() && has("section_level").is_none(), "{found:?}");
    // What each section gets back is saved, and changing it by hand isn't offered.
    let mut saved = Recipe::from_toml(&tight.0.to_toml()).unwrap();
    assert_eq!(saved.compressor.restore, tight.0.compressor.restore);
    assert!(!saved.compressor.restore.is_empty() && saved.set("compressor.restore", "1").is_err());
}

/// A chord over a bass note, with the sides `side_db` down and a burst every second at `burst_hz`.
fn bursts(side_db: f64, burst_hz: f64, burst: f64, seconds: f64) -> Audio {
    let mut rng = lastfader::audio::Rng::new(5);
    let side = 10f64.powf(side_db / 20.0);
    let s = (0..48_000 * 12)
        .flat_map(|i| {
            let sine = |hz: f64| (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin();
            let swell = 0.6 + 0.4 * (std::f64::consts::TAU * i as f64 / 24_000.0).sin();
            let hit = if ((i % 48_000) as f64) < seconds * 48_000.0 { burst * sine(burst_hz) } else { 0.0 };
            let middle = 0.2 * sine(60.0) + 0.1 * swell * (sine(330.0) + sine(1100.0) + sine(4200.0)) + hit;
            let middle = middle + 0.02 * (rng.unit() - 0.5);
            let apart = side * (0.1 * sine(70.0) + 0.1 * (sine(440.0) + sine(1500.0) + sine(3300.0)));
            [(middle + apart) as f32, (middle - apart) as f32]
        })
        .collect();
    Audio::new(48_000, s).unwrap()
}

fn level(a: &Audio, from: usize) -> f64 {
    let part = a.slice(from, 3_000);
    10.0 * (part.samples().iter().map(|s| (*s as f64).powi(2)).sum::<f64>()).log10()
}

/// The recipe that a word ends up as on this mix.
fn fitted(mix: &Audio, words: &[&str]) -> Recipe {
    let mut r = Recipe::from_toml("schema_version = 1\n").unwrap();
    for w in words {
        ask(&mut r, w, &silence(), None).unwrap();
        r = lastfader::render::resolve(&lastfader::Native, mix, &r).unwrap().0;
    }
    assert_eq!(Recipe::from_toml(&r.to_toml()).unwrap(), r, "what was decided is saved");
    r
}

#[test]
fn a_word_with_a_number_does_what_it_always_did() {
    for (text, word, steps) in
        [("smoother=1", "smoother", 1.0), ("tighter=2", "tighter", 2.0), ("wider=0.5", "wider", 0.5)]
    {
        let fresh = || Recipe::from_toml("schema_version = 1\n").unwrap();
        let (mut a, mut b) = (fresh(), fresh());
        ask(&mut a, text, &silence(), None).unwrap();
        apply(&mut b, word, steps, None).unwrap();
        assert_eq!(a, b);
        assert!(
            a.adapt.is_none_or(|t| t.words.is_empty())
                && a.tame.ranges.is_empty()
                && a.width.ranges.is_empty()
        );
    }
}

#[test]
fn smoother_works_where_the_song_jumps_out() {
    let watched = lastfader::tame::RANGES;
    let most = |hz: f64| {
        let r = fitted(&bursts(-6.0, hz, 0.2, 0.2), &["smoother"]).tame.ranges;
        watched[(0..r.len()).max_by(|a, b| r[*a].total_cmp(&r[*b])).unwrap()]
    };
    let (low, high) = (most(3175.0), most(8000.0));
    assert!((2000.0..=4000.0).contains(&low) && (6350.0..=10_080.0).contains(&high), "{low} {high}");
    // The burst comes down, by less than the most it may, and the music between bursts stays put.
    let mix = bursts(-6.0, 4000.0, 0.2, 0.08);
    let r = fitted(&mix, &["smoother"]);
    let out = lastfader::tame::tame(&mix, &r.tame);
    let change = |from: usize| level(&out, from) - level(&mix, from);
    assert!((-4.0..-0.5).contains(&change(48_500)), "{}", change(48_500));
    assert!(change(70_000).abs() < 0.05, "{}", change(70_000));
    // Asking again goes further. So does a number.
    let sum = |r: &Recipe| r.tame.ranges.iter().sum::<f64>();
    let twice = fitted(&mix, &["smoother", "smoother"]);
    assert!(sum(&twice) > 1.5 * sum(&r) && twice.tame.max_cut_db > r.tame.max_cut_db);
    assert!(sum(&fitted(&mix, &["smoother", "smoother=1"])) > 1.5 * sum(&r));
}

/// A bass line at 0.3 seconds a note. Each note is its pitch in Hz and its level in dB.
fn bass_line(notes: &[(f64, f64)]) -> Audio {
    let one = |(hz, db): &(f64, f64)| {
        let (hz, gain) = (*hz, 0.1 * 10f64.powf(db / 20.0));
        (0..14_400).map(move |i| {
            let t = i as f64 / 48_000.0;
            let fade = (t / 0.02).min((0.3 - t) / 0.05).min(1.0);
            (gain * fade * (std::f64::consts::TAU * hz * t).sin()) as f32
        })
    };
    let s = notes.iter().flat_map(one).flat_map(|v| [v, v]).collect();
    Audio::new(48_000, s).unwrap()
}

/// A, C and D by turns, and an E that's 8 dB louder.
const LOUD_E: [(f64, f64); 40] = {
    let mut line = [(110.0, 0.0); 40];
    let mut i = 0;
    while i < 40 {
        line[i] = [(110.0, 0.0), (65.4, 0.0), (82.4, 8.0), (73.4, 0.0)][i % 4];
        i += 1;
    }
    line
};

#[test]
fn the_loud_note_keeps_its_filter_to_itself() {
    use lastfader::sound::{take_back, Use, WORDS};
    let mix = bass_line(&LOUD_E);
    let start = fitted(&mix, &[]);
    let once = fitted(&mix, &["evener-bass"]);
    let note = once.eq.bands[0].clone();
    assert!((note.hz / 82.4).log2().abs() < 0.05 && note.gain_db < -2.0, "{note:?}");
    let tone = lastfader::tone::Curve::read(&noise_with(3000.0, 0.0));
    for (word, _) in WORDS.iter().filter(|w| lastfader::tone::fits(w.0)) {
        // Wherever the note is, a tone word makes a filter of its own and takes back only that.
        for hz in [55.0, 82.4, 110.0, 160.0, 205.0] {
            let mut before = once.clone();
            before.eq.bands[0].hz = hz;
            let mut now = before.clone();
            ask(&mut now, word, &tone, None).unwrap();
            assert_eq!(now.eq.bands[0], before.eq.bands[0], "{word} at {hz} Hz");
            let used = Use { before: before.clone(), after: now.clone(), sound: vec![word.to_string()] };
            take_back(&mut now, word, 1.0, &[used]).unwrap();
            assert_eq!(now.eq.bands[0], before.eq.bands[0], "{word}=back at {hz} Hz");
        }
    }
    // Taking it back lifts the note again, and asking again after that turns it down again.
    let used = Use { before: start, after: once.clone(), sound: vec!["evener-bass".into()] };
    let mut back = once.clone();
    take_back(&mut back, "evener-bass", 0.67, &[used]).unwrap();
    let left = back.eq.bands[0].gain_db;
    assert!((left - 0.33 * note.gain_db).abs() < 0.02, "{left}");
    lastfader::fit::evener_bass(&mix, &mut back, 1.0, None);
    let again = back.eq.bands[0].gain_db;
    assert!(back.eq.bands.len() == 1 && again < left && again > note.gain_db, "{again}");
}

#[test]
fn evener_bass_never_makes_a_cut_too_small_to_hear() {
    use lastfader::fit::loud_note;
    let (mut none, mut some) = (0, 0);
    for db in [2.0, 3.0, 3.4, 3.8, 4.4, 4.8, 5.4, 7.0] {
        let mix = bass_line(&LOUD_E.map(|(hz, up)| (hz, up * db / 8.0)));
        let found = loud_note(&mix, None);
        // When they've said where it booms, it goes on with less, and still makes a cut they can hear.
        if let Some((_, db)) = loud_note(&mix, Some((0.8, 1.7))) {
            assert!(db >= 0.5, "{db}");
        } else {
            assert!(found.is_none(), "{found:?}");
        }
        if found.is_some() {
            some += 1
        } else {
            none += 1
        }
        for word in ["evener-bass", "evener-bass=little"] {
            let mut r = fitted(&mix, &[word]);
            // Whoever asks if there's a loud note gets the same answer as the filter.
            assert_eq!(r.eq.bands.len(), found.iter().len(), "{word} at {db} dB: {found:?}");
            let Some(first) = r.eq.bands.first().map(|b| b.gain_db) else { continue };
            assert!(first <= -0.5, "{word} at {db} dB: {first}");
            lastfader::fit::evener_bass(&mix, &mut r, 0.5, None);
            assert!(r.eq.bands[0].gain_db < first - 0.49, "{word} again at {db} dB");
        }
    }
    assert!(none >= 2 && some >= 2, "{none} without a loud note, {some} with one");
}

#[test]
fn evener_bass_finds_the_loud_note_and_not_the_one_that_plays_most() {
    use lastfader::note::loudest;
    // A plays half of the time, but no louder than C, D and E.
    let line = [110.0, 65.4, 110.0, 73.4, 110.0, 82.4];
    let song = |loud: &[(f64, f64)]| {
        let up = |hz: f64| loud.iter().find(|l| l.0 == hz).map_or(0.0, |l| l.1);
        bass_line(&(0..48).map(|i| line[i % 6]).map(|hz| (hz, up(hz))).collect::<Vec<_>>())
    };
    let even = song(&[]);
    assert!(loudest(&even, None).unwrap().over_db < 2.0, "{:?}", loudest(&even, None));
    assert!(fitted(&even, &["evener-bass"]).eq.bands.is_empty(), "nothing stands out, so nothing moves");

    let mix = song(&[(82.4, 8.0)]);
    let note = loudest(&mix, None).unwrap();
    assert!((note.hz / 82.4).log2().abs() < 0.05 && note.name() == "E", "{note:?}");
    assert!((5.0..9.0).contains(&note.over_db), "{note:?}");
    let at = note.at_seconds % 1.8;
    assert!((1.4..1.9).contains(&at), "E is the sixth note of each round: {note:?}");
    let r = fitted(&mix, &["evener-bass"]);
    let (band, less) = (&r.eq.bands[0], &fitted(&mix, &["evener-bass=little"]).eq.bands[0]);
    assert!((-6.0..=-2.0).contains(&band.gain_db) && less.gain_db > band.gain_db / 1.8, "{band:?} {less:?}");
    let more = fitted(&mix, &["evener-bass", "evener-bass"]);
    assert!(
        more.eq.bands.len() == 1 && more.eq.bands[0].gain_db < band.gain_db,
        "the same note goes further"
    );

    // Two loud notes: the time says which one they mean.
    let both = song(&[(82.4, 8.0), (65.4, 6.0)]);
    let near = loudest(&both, Some((0.35, 0.5))).unwrap();
    assert_eq!(near.name(), "C", "{near:?}");
    // A low E is under the notes it looks at. It says so, and only when there's a lot of it.
    let low_e = |db: f64| bass_line(&[(110.0, 0.0), (41.2, db), (73.4, 0.0), (82.4, 0.0)].repeat(10));
    assert!((lastfader::note::under(&low_e(4.0)).unwrap() / 41.2).log2().abs() < 0.05);
    assert_eq!((lastfader::note::under(&low_e(-12.0)), lastfader::note::under(&mix)), (None, None));
    let low_g = bass_line(&[(110.0, 0.0), (49.0, 6.0), (73.4, 0.0), (82.4, 0.0)].repeat(10));
    assert_eq!(lastfader::note::under(&low_g), None);
    // One note alone has nothing to stand out from.
    assert_eq!(loudest(&bass_line(&[(55.0, 0.0); 20]), None), None);
}

#[test]
fn wider_leaves_the_bass_and_stops_before_mono_suffers() {
    // How far each range moves, from the low-mids to the highs.
    let moves = |side_db: f64| {
        let w = fitted(&bursts(side_db, 4000.0, 0.0, 0.0), &["wider"]).width;
        w.ranges.iter().map(|r| r * w.side_gain_db).collect::<Vec<_>>()
    };
    let (narrow, usual, wide) = (moves(-16.0)[1], moves(-6.0)[1], moves(4.0));
    assert!(narrow > usual + 0.5 && usual > 0.4 && narrow <= 4.0, "{narrow} {usual}");
    assert_eq!(wide[..3], [0.0; 3], "the sides are louder than the middle already");
    let mix = bursts(-16.0, 4000.0, 0.0, 0.0);
    let r = fitted(&mix, &["wider"]);
    let out = lastfader::Backend::shape(&lastfader::Native, &mix, &r).unwrap();
    let sides = |a: &Audio, low: bool| {
        let f = if low { lastfader::dsp::Biquad::low_pass } else { lastfader::dsp::Biquad::high_pass };
        let mut f = vec![f(if low { 80.0 } else { 300.0 }, 48_000); 3];
        let all = a.samples().chunks_exact(2).map(|s| (s[0] - s[1]) as f64);
        10.0 * all.map(|v| f.iter_mut().fold(v, |v, q| q.run(v)).powi(2)).sum::<f64>().log10()
    };
    assert!((sides(&out, false) - sides(&mix, false) - r.width.side_gain_db).abs() < 0.2);
    assert!(sides(&out, true) - sides(&mix, true) < 0.4 * r.width.side_gain_db);
    // A range that's already wide is left alone while the others open up.
    let one_wide = Audio::new(
        48_000,
        mix.samples()
            .chunks_exact(2)
            .enumerate()
            .flat_map(|(i, s)| {
                let v = 0.1 * (std::f64::consts::TAU * 9000.0 * i as f64 / 48_000.0).sin() as f32;
                [s[0] + v, s[1] - v]
            })
            .collect(),
    )
    .unwrap();
    let ranges = fitted(&one_wide, &["wider"]).width.ranges;
    assert!(ranges[1] > 0.9 && ranges[3] == 0.0, "{ranges:?}");
    // Narrower goes the other way, and more so for a wide song.
    let less = |side_db: f64| fitted(&bursts(side_db, 4000.0, 0.0, 0.0), &["narrower"]).width.side_gain_db;
    assert!(less(0.0) < less(-12.0) && less(-12.0) < 0.0);
}

#[test]
fn tighter_by_itself_works_under_the_quiet_moments() {
    let mix = fixtures::song(48_000, 42);
    let r = fitted(&mix, &["tighter"]);
    let c = &r.compressor;
    assert!(c.enabled && c.keep_sections && c.ratio == 1.2 && c.threshold_db < -25.0, "{c:?}");
    let more = fitted(&mix, &["tighter", "tighter"]);
    assert!(more.compressor.ratio > 1.4 && more.compressor.threshold_db == c.threshold_db);
    // Silence has nothing to go by, and says so.
    let silent = Audio::new(48_000, vec![0.0; 48_000 * 4]).unwrap();
    let mut r = Recipe::from_toml("schema_version = 1\n").unwrap();
    ["smoother", "wider", "tighter"].iter().for_each(|w| ask(&mut r, w, &silence(), None).unwrap());
    let e = lastfader::render::resolve(&lastfader::Native, &silent, &r).unwrap_err();
    assert_eq!(e.code, "silent_audio");
}

/// The test song with a deep tone under it, so loud against the rest.
fn rumbling(db: f64) -> Audio {
    let song = fixtures::song(48_000, 42);
    let low = fixtures::tone(48_000, 28.0, db, song.seconds());
    Audio::new(48_000, song.samples().iter().zip(low.samples()).map(|(a, b)| a + b).collect()).unwrap()
}

#[test]
fn only_a_song_with_more_deep_bass_than_finished_ones_gets_a_low_cut() {
    assert_eq!(cut_for(&fixtures::song(48_000, 42)).unwrap(), None);
    assert_eq!(cut_for(&fixtures::tone(48_000, 60.0, -10.0, 5.0)).unwrap(), None, "a bass note isn't rumble");
    assert_eq!(cut_for(&Audio::new(48_000, vec![0.0; 96_000]).unwrap()).unwrap(), None);
    let mut last = 0.0;
    for db in [-30.0, -20.0, -14.0] {
        let song = rumbling(db);
        assert!(deep_bass(&song).unwrap().unwrap() > MOST_DB);
        let hz = cut_for(&song).unwrap().unwrap();
        assert!(hz >= last && hz <= 50.0, "more of it takes a higher cut: {hz} after {last}");
        let left = deep_bass(&filtered(&song, &low_cut(hz, 48_000))).unwrap().unwrap();
        assert!(left < MOST_DB + 0.3 && (hz == 50.0 || left > MOST_DB - 3.0), "{db}: {left} at {hz} Hz");
        last = hz;
    }
}

#[test]
fn a_low_cut_leaves_the_bass_line_alone_and_old_recipes_have_none() {
    let old = Recipe::from_toml("schema_version = 1\n[eq]\nenabled = true\n").unwrap();
    assert!(old.eq.low_cut_hz == 0.0 && eq_filters(&old.eq, 48_000).is_empty());
    let mut r = old.clone();
    r.set("eq.low_cut_hz", "30").unwrap();
    assert!(eq_gain_db(&r.eq, 60.0) > -1.0, "a 60 Hz note stays");
    assert!((eq_gain_db(&r.eq, 30.0) + 6.0).abs() < 0.1 && eq_gain_db(&r.eq, 15.0) < -24.0);
    assert_eq!(Recipe::from_toml(&r.to_toml()).unwrap(), r);
    assert_eq!(r.set("eq.low_cut_hz", "200").unwrap_err().code, "out_of_range");
}

#[test]
fn every_word_can_be_taken_back() {
    let song = Curve::read(&noise_with(3000.0, 0.0));
    let mut start = Recipe::from_toml("schema_version = 1").unwrap();
    (start.limiter.enabled, start.delivery.target_lufs) = (true, Some(-12.0));
    (start.compressor.enabled, start.compressor.ratio) = (true, 1.5);
    let numbered = WORDS.iter().map(|w| format!("{}=1", w.0));
    let plain = WORDS.iter().filter(|w| fits(w.0)).map(|w| w.0.to_string());
    // Those two need a finished version to work from.
    for text in numbered.chain(plain).filter(|t| !t.starts_with("open") && !t.starts_with("tighter")) {
        let word = text.trim_end_matches("=1");
        let mut after = start.clone();
        ask(&mut after, &text, &song, None).unwrap();
        if word == "smoother" {
            after.tame.ranges = vec![0.5; 9];
        }
        if word == "evener-bass" {
            // Only the song can say which note it is.
            after = fitted(&bass_line(&LOUD_E), &["evener-bass"]);
            after.eq.bands[0].hz = 250.0;
            after = Recipe { eq: after.eq, ..start.clone() };
        }
        // Another word came after it, and stays. Not an opposite one, because those share a filter.
        let other = if ["forward", "less-harsh"].contains(&word) { "less-boxy" } else { "forward" };
        let (mut now, mut want) = (after.clone(), start.clone());
        ask(&mut now, other, &song, None).unwrap();
        ask(&mut want, other, &song, None).unwrap();
        let used = Use { before: start.clone(), after, sound: vec![text.clone()] };
        take_back(&mut now, word, 1.0, &[used]).unwrap_or_else(|e| panic!("{text}: {}", e.message));
        for hz in [60.0, 250.0, 700.0, 2500.0, 12_000.0] {
            let (is, was) = (eq_gain_db(&now.eq, hz), eq_gain_db(&want.eq, hz));
            assert!((is - was).abs() < 0.5, "{text} at {hz}: {is} and {was}");
        }
        assert!(now.tame.ranges.iter().all(|s| *s == 0.0), "{text}");
        assert!((now.width.side_gain_db, now.punch.amount_db) == (0.0, 0.0), "{text}");
        assert!((now.compressor.ratio - 1.5).abs() < 0.011, "{text}: {}", now.compressor.ratio);
        assert_eq!(now.delivery, want.delivery, "{text}");
        assert!(take_back(&mut start.clone(), word, 0.67, &[]).is_err(), "{text}");
    }
}

#[test]
fn taking_a_word_back_lands_after_the_version_that_wasnt_enough() {
    use lastfader::sound::{ask, take_back, Use};
    let song = Curve::read(&noise_with(3000.0, 0.0));
    let mut start = Recipe::from_toml("schema_version = 1").unwrap();
    (start.limiter.enabled, start.delivery.target_lufs) = (true, Some(-12.0));
    (start.compressor.enabled, start.compressor.ratio) = (true, 1.5);
    let words = [
        "brighter",
        "brighter=1",
        "less-boxy",
        "wider=1",
        "smoother=1",
        "tighter=1",
        "louder=1",
        "punchier=1",
    ];
    for text in words {
        let word = text.trim_end_matches("=1");
        let far = |r: &Recipe| match word {
            "wider" => r.width.side_gain_db,
            "smoother" if !r.tame.enabled => 0.0,
            "smoother" => r.tame.max_cut_db,
            "tighter" => 1.0 / 1.5 - 1.0 / r.compressor.ratio,
            "louder" => r.delivery.loudness_offset_lu,
            "punchier" => r.punch.amount_db,
            _ => r.eq.bands.first().map_or(r.eq.high_shelf_gain_db, |b| b.gain_db).abs(),
        };
        // The word once, twice and three times, with another word after each.
        let mut versions = vec![start.clone()];
        let mut uses = vec![];
        for times in 1..=3 {
            let before = versions.last().unwrap().clone();
            let mut after = before.clone();
            ask(&mut after, text, &song, None).unwrap();
            if word == "tighter" {
                // A finished version holds the ratio that did what was asked.
                (after.compressor.ratio, after.adapt) = (before.compressor.ratio + 0.5, None);
            }
            uses.push(Use { before: before.clone(), after: after.clone(), sound: vec![text.into()] });
            ask(&mut after, "forward=1", &song, None).unwrap();
            versions.push(after.clone());

            let mut back = after.clone();
            take_back(&mut back, word, 0.67, &uses).unwrap();
            let (last, now) = (far(&before), far(&after));
            assert!(last < far(&back) && far(&back) < now, "{text} x{times}: {last}, {}, {now}", far(&back));
            if text != "brighter=1" {
                assert_eq!(back.eq.bell_gain_db, after.eq.bell_gain_db, "{text}: forward stays");
            }

            // Too far again: the versions before were too much as well. And never past nothing.
            let took = Use { before: after, after: back.clone(), sound: vec![format!("{word}=back")] };
            uses.push(took);
            let mut less = back.clone();
            take_back(&mut less, word, 0.67, &uses).unwrap();
            assert!((far(&less) - far(&back) * 0.33).abs() < 0.03, "{text} x{times}: {}", far(&less));
            uses.pop();
        }
    }
    // A fourth step does nothing at the limit, so it's the third one that gets taken back.
    let (mut now, mut uses) = (start, vec![]);
    for _ in 0..4 {
        let before = now.clone();
        ask(&mut now, "smoother=1", &song, None).unwrap();
        uses.push(Use { before, after: now.clone(), sound: vec!["smoother=1".into()] });
    }
    assert_eq!(uses[3].before, uses[3].after);
    take_back(&mut now, "smoother", 0.67, &uses).unwrap();
    assert!((4.0..6.0).contains(&now.tame.max_cut_db), "{}", now.tame.max_cut_db);
}

#[test]
fn asking_again_after_too_far_lands_in_between() {
    use lastfader::sound::{ask, take_back, Use};
    let song = Curve::read(&noise_with(3000.0, 0.0));
    for word in ["brighter", "less-boxy"] {
        let start = Recipe::from_toml("schema_version = 1").unwrap();
        let gain = |r: &Recipe| r.eq.bands[0].gain_db.abs();
        let mut far = start.clone();
        ask(&mut far, word, &song, None).unwrap();
        let first = Use { before: start, after: far.clone(), sound: vec![word.into()] };
        let mut back = far.clone();
        take_back(&mut back, word, 0.67, &[first]).unwrap();
        let mut again = back.clone();
        ask(&mut again, word, &song, None).unwrap();
        assert!(gain(&back) < gain(&again) && gain(&again) < gain(&far), "{word}: {}", gain(&again));
    }
}

#[test]
fn better_on_its_own_does_not_ask_for_more() {
    use lastfader::reply::next;
    let one = tried(&[("brighter", "it's too dark")]);
    let read = |said: &str| next(said, &one);
    for said in [
        "much better, love it",
        "better, thanks",
        "that's better, I like it",
        "yes, much better, let's keep it",
        "a lot better, I really like this",
        "mucho mejor, me encanta",
        "bien mieux, on garde",
    ] {
        let n = read(said);
        assert_eq!((n.follow, n.moves.len()), ("happy", 0), "{said}: {}", n.because);
    }
    // It can be the end, or a step on the way. Only they know.
    for said in [
        "better",
        "much better",
        "I think it's better",
        "c'est mieux",
        "love it, much better, except the highs",
    ] {
        let n = read(said);
        assert_eq!((n.follow, n.moves.len()), ("better", 0), "{said}: {}", n.because);
    }
    for said in [
        "better, but still",
        "better, keep going",
        "closer",
        "getting there",
        "better, not perfect",
        "that helped",
    ] {
        let n = read(said);
        assert_eq!((n.follow, n.moves), ("better", vec!["brighter".to_string()]), "{said}");
    }
    assert_eq!(read("much better, a bit more").moves, ["brighter=little"]);
}

#[test]
fn a_reading_that_misses_a_word_leaves_it_to_the_plain_one() {
    use lastfader::reply::next;
    // Each has a pattern that something in here looks for, and one word more that says otherwise.
    for (last, said, moves) in [
        ("brighter", "why is it a little bright?", "brighter=back-little"),
        ("brighter", "how come it's a little bright?", "brighter=back-little"),
        ("punchier", "why is there a little too much bass?", "leaner=little"),
        ("heavier", "I could take less bass", "heavier=back"),
        ("heavier", "cut a lot more bass", "heavier=back-lot"),
        ("heavier", "turn some extra bass down", "heavier=back"),
        ("warmer", "you brought back too much warmth", "warmer=back"),
        ("darker", "turn the highs way back up", "darker=back"),
        ("punchier", "that's too much in the low end now", "leaner"),
        ("punchier", "that's too much of the deep bass", "leaner"),
    ] {
        let n = next(said, &tried(&[(last, "")]));
        assert_eq!(n.moves.join(" "), moves, "{said}: {n:?}");
    }
    let two = tried(&[("warmer", ""), ("clearer", "")]);
    for (said, from) in [
        ("v1 was fine until I heard v2 ruin it", Some("v1")),
        ("going back to v1 sounds worse", None),
        ("going back to v1 doesn't work", None),
        ("I put v1 back on and it's worse", None),
        ("v1 has more mud than v2", None),
        ("v1 is too boomy, let's keep going with it", None),
        ("I like v1 over v2", Some("v1")),
        ("I like v2 over v1", Some("v2")),
        ("v1 worked, but stick with v2", Some("v2")),
    ] {
        let n = next(said, &two);
        assert_eq!(n.from.as_deref(), from, "{said}: {n:?}");
        assert!(!n.because.contains("--tie"), "{said}: {n:?}");
    }
}

#[test]
fn a_filter_that_was_turned_the_other_way_gets_the_word_for_that() {
    use lastfader::tone::{ask, says_now, Curve};
    let song = Curve::read(&fixtures::song(48_000, 42).slice(0, 10 * 48_000));
    let mut r = Recipe::from_toml("schema_version = 1\n").unwrap();
    ask(&mut r, "brighter", 1.0, &song, &[]);
    assert_eq!(says_now(&r.eq.bands[0]), Some("brighter"));
    ask(&mut r, "darker", 3.0, &song, &[]);
    assert!(r.eq.bands[0].gain_db < 0.0, "{:?}", r.eq.bands);
    assert_eq!(says_now(&r.eq.bands[0]), Some("darker"));
}

#[test]
fn what_changed_is_not_always_good_news() {
    let next = |said: &str| lastfader::reply::next(said, &[]);
    for said in ["now it's way louder", "now it's way brighter", "now it's way heavier"] {
        assert_eq!(next(said).follow, "unsure", "{said}");
    }
    assert_eq!(next("it's way louder now too much").moves, ["quieter=lot"]);
    // The next sentence doesn't turn a wish into good news.
    assert_eq!(next("much brighter. it's way fuller now").moves, ["brighter=lot"]);
    assert_eq!(next("way fuller and way brighter now").follow, "better");
    for said in ["the chorus really jumps out", "love it, the chorus really jumps out"] {
        assert!(next(said).moves.is_empty(), "{said}: {:?}", next(said));
    }
    assert_eq!(next("the chorus jumps out at me").moves, ["quieter=little"]);
    for said in ["the bass disappears in mono", "the highs vanish in mono"] {
        assert!(next(said).moves.is_empty(), "{said}: {:?}", next(said));
    }
}

#[test]
fn narrower_is_a_wish_only_when_they_ask_for_it() {
    let moves = |said: &str| lastfader::reply::next(said, &[]).moves;
    for said in ["make it narrower", "make it more mono", "a bit narrower please", "should be narrower"] {
        assert!(moves(said).iter().any(|m| m.starts_with("narrower")), "{said}: {:?}", moves(said));
    }
    for said in ["it's too narrow", "it sounds mono", "the image feels narrower", "make it less mono"] {
        assert!(moves(said).iter().any(|m| m.starts_with("wider")), "{said}: {:?}", moves(said));
    }
    // One move for the whole song would be wrong here.
    for said in ["make the bass mono", "can the low end be mono"] {
        assert!(moves(said).is_empty(), "{said}: {:?}", moves(said));
    }
    for said in ["it's not narrow", "it isn't mono", "it isn't narrow anymore", "the narrow sound is gone"] {
        assert!(moves(said).is_empty(), "{said}: {:?}", moves(said));
    }
}
