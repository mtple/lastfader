//! End-to-end checks that drive the real executable.
use lastfader::{fixtures, write_wav, Format};
use serde_json::Value;
use std::path::Path;
use std::process::Command;

/// Runs a command in `dir` and returns its exit code and the JSON from stdout.
fn run(dir: &Path, args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_lastfader"))
        .current_dir(dir)
        .args(args)
        .arg("--json")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(text.trim().lines().count(), 1, "stdout must be exactly one JSON object: {text}");
    (out.status.code().unwrap(), serde_json::from_str(&text).unwrap())
}

fn ok(dir: &Path, args: &[&str]) -> Value {
    let (code, v) = run(dir, args);
    assert_eq!(code, 0, "{args:?}: {v}");
    assert_eq!(v["status"], "ok");
    v
}

fn save_mix(path: &Path, rate: u32) {
    let song = fixtures::song(rate, 42);
    let r = rate as usize;
    write_wav(path, &song.slice(14 * r, 20 * r), Format::Pcm24, 1).unwrap();
}

#[test]
fn errors_are_json_with_stable_codes() {
    let t = tempfile::tempdir().unwrap();
    let (code, v) = run(t.path(), &["render", "missing.wav", "--variations", "5", "--out", "x"]);
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("unreadable_wav")));
    let (code, v) = run(t.path(), &["render", "mix.wav"]);
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("bad_arguments")));
    let (code, v) = run(t.path(), &["compare", "nothing/B", "--out", "x"]);
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("run_not_found")));
    assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), 0, "failed commands leave nothing behind");
}

#[test]
fn analyze_needs_no_effects() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    let v = ok(t.path(), &["analyze", "mix.wav"]);
    assert!(v["measured"]["integrated_lufs"].as_f64().unwrap() < 0.0);
}

#[cfg(not(feature = "prototype-ffmpeg"))]
#[test]
fn a_build_without_effects_says_so() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    let (code, v) = run(t.path(), &["render", "mix.wav", "--variations", "1", "--out", "takes"]);
    assert_eq!((code, v["error"]["code"].as_str()), (4, Some("backend_unavailable")));
}

#[cfg(feature = "prototype-ffmpeg")]
mod with_effects {
    use super::*;
    use lastfader::{read_wav, Audio};

    #[test]
    fn render_compare_reveal_revise_from_saved_files_only() {
        let t = tempfile::tempdir().unwrap();
        // Spaces and accents in paths are normal for music folders.
        let first = t.path().join("Été mixes");
        std::fs::create_dir(&first).unwrap();
        save_mix(&first.join("mix.wav"), 48_000);
        let original = std::fs::read(first.join("mix.wav")).unwrap();

        let r = ok(&first, &["render", "mix.wav", "--variations", "5", "--out", "takes"]);
        let labels: Vec<_> = r["candidates"].as_array().unwrap().iter().map(|c| c["label"].clone()).collect();
        assert_eq!(labels, ["A", "B", "C", "D", "E"]);
        let mut hashes = std::collections::HashSet::new();
        for c in r["candidates"].as_array().unwrap() {
            assert_eq!(c["report"]["delivery"]["meets_ceiling"], true, "{c}");
            assert!(c["report"]["output"]["true_peak_dbtp"].as_f64().unwrap() <= -1.0);
            assert!(hashes.insert(c["pcm_sha256"].to_string()), "two takes are identical");
        }
        assert!(!r.to_string().contains("mixes"), "results must not expose private paths");

        // Blind pages must not give anything away.
        let c = ok(&first, &["compare", "takes", "--blind", "--duration", "8", "--out", "listen"]);
        assert_eq!(c["choices"], 6);
        assert!(c["loudness_spread_lu"].as_f64().unwrap() <= 0.1);
        let page = std::fs::read_to_string(first.join("listen/index.html")).unwrap();
        let trial = std::fs::read_to_string(first.join("listen/trial.json")).unwrap();
        for secret in ["Forward", "Limiter alone", "takes/", "Original mix", "preview_gain"] {
            for text in [&page, &trial, &c.to_string()] {
                assert!(!text.contains(secret), "'{secret}' leaked before the reveal");
            }
        }
        assert!(!page.contains("http://") && !page.contains("https://"), "the page must work offline");

        // Another session: the folder has moved, and only the files are left.
        let second = t.path().join("tomorrow");
        std::fs::rename(&first, &second).unwrap();
        let picked = ok(&second, &["reveal", "listen", "--pick", "3"]);
        assert_eq!(picked["numbers"].as_array().unwrap().len(), 6);
        ok(&second, &["reveal", "listen", "--pick", "3"]);
        let (code, v) = run(&second, &["reveal", "listen", "--pick", "4"]);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("already_answered")));

        let set = ["--set", "compressor.ratio=1.75"];
        let (code, v) = run(&second, &["revise", "takes/B", set[0], set[1], "--out", "gentler"]);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("original_missing")));
        let v = ok(&second, &["revise", "takes/B", set[0], set[1], "--input", "mix.wav", "--out", "gentler"]);
        let change = &v["change"];
        assert_eq!(change["parent_reproduced_exactly"], true);
        assert_eq!(change["settings"][0]["from"], 3.0);
        assert_eq!(change["settings"][0]["to"], 1.75);
        let gr = &change["average_compression_db"];
        assert!(gr["to"].as_f64().unwrap() < gr["from"].as_f64().unwrap(), "{gr}");
        let read = |p: &str| {
            lastfader::Recipe::from_toml(&std::fs::read_to_string(second.join(p)).unwrap()).unwrap()
        };
        let (b, a) = (read("takes/recipes/0002.toml"), read("gentler/recipes/0001.toml"));
        assert_eq!(a.eq, b.eq);
        assert_eq!(a.compressor.threshold_db, b.compressor.threshold_db);
        assert_eq!(std::fs::read(second.join("mix.wav")).unwrap(), original, "the original must not change");

        // Replaying a saved recipe gives the same audio.
        let replay =
            ok(&second, &["render", "mix.wav", "--recipe", "takes/recipes/0002.toml", "--out", "replay"]);
        assert_eq!(replay["candidates"][0]["pcm_sha256"], r["candidates"][1]["pcm_sha256"]);

        // The hearing test.
        let args = [
            "compare",
            "takes/B",
            "gentler/A",
            "--blind",
            "--passage-from",
            "listen",
            "--identify",
            "less-compression",
            "--trials",
            "5",
            "--input",
            "mix.wav",
            "--out",
            "review",
        ];
        let q = ok(&second, &args);
        assert_eq!((q["choices"].as_u64(), q["rounds"].as_u64()), (Some(2), Some(5)));
        assert_eq!(q["passage"], c["passage"]);
        let key: Value =
            serde_json::from_str(&std::fs::read_to_string(second.join("review/private/key.json")).unwrap())
                .unwrap();
        let (code, _) = run(&second, &["reveal", "review", "--picks", "12"]);
        assert_eq!(code, 2);
        let picks = key["answers"].as_str().unwrap();
        let score = ok(&second, &["reveal", "review", "--picks", picks, "--heard", "yes"]);
        assert_eq!(score["correct"], 5);
        assert_eq!(score["chance_of_guessing_this_well"], 0.03125);

        // A different file under the same name is refused.
        save_mix(&second.join("other.wav"), 44_100);
        let (code, v) =
            run(&second, &["revise", "takes/B", set[0], set[1], "--input", "other.wav", "--out", "no"]);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("original_changed")));
    }

    #[test]
    fn compressor_matches_theory_at_a_constant_level() {
        // -6 dBFS is 12 dB over a -18 dB threshold. At 2:1 that is 6 dB of reduction.
        // This uses a square wave because FFmpeg smooths the waveform before measuring
        // it, so a sine at the same peak reads about 1 dB lower.
        let t = tempfile::tempdir().unwrap();
        let level = 10f32.powf(-6.0 / 20.0);
        let square: Vec<f32> =
            (0..5 * 48_000).flat_map(|i| [if i / 240 % 2 == 0 { level } else { -level }; 2]).collect();
        let square = Audio::new(48_000, square).unwrap();
        write_wav(&t.path().join("square.wav"), &square, Format::Float32, 1).unwrap();
        let recipe = "schema_version = 1\n[compressor]\nenabled = true\nthreshold_db = -18.0\nratio = 2.0\nknee_db = 0.0\n[delivery]\nformat = \"float32\"\n";
        std::fs::write(t.path().join("c.toml"), recipe).unwrap();
        let v = ok(t.path(), &["render", "square.wav", "--recipe", "c.toml", "--out", "o"]);
        let gr = v["candidates"][0]["report"]["compressor"]["p95_db"].as_f64().unwrap();
        assert!((gr - 6.0).abs() < 0.05, "{gr}");
        assert!(t.path().join("o/traces/0001.csv").is_file());
    }

    #[test]
    fn an_empty_recipe_changes_nothing() {
        let t = tempfile::tempdir().unwrap();
        save_mix(&t.path().join("mix.wav"), 48_000);
        std::fs::write(t.path().join("r.toml"), "schema_version = 1\n[delivery]\nformat = \"float32\"\n")
            .unwrap();
        ok(t.path(), &["render", "mix.wav", "--recipe", "r.toml", "--out", "o"]);
        let read = |p: &str| -> Audio { read_wav(&t.path().join(p)).unwrap().0 };
        assert_eq!(read("mix.wav"), read("o/audio/0001.wav"));
    }

    #[test]
    fn settings_follow_the_level_of_the_mix() {
        let t = tempfile::tempdir().unwrap();
        save_mix(&t.path().join("mix.wav"), 48_000);
        let quiet = read_wav(&t.path().join("mix.wav")).unwrap().0.gained(-12.0);
        write_wav(&t.path().join("quiet.wav"), &quiet, Format::Pcm24, 1).unwrap();
        let get = |f: &str, out: &str| {
            let v = ok(t.path(), &["render", f, "--variations", "2", "--out", out]);
            v["candidates"][1]["report"]["compressor"]["average_db"].as_f64().unwrap()
        };
        let (a, b) = (get("mix.wav", "loud"), get("quiet.wav", "soft"));
        assert!((a - b).abs() < 0.05, "{a} vs {b}");
    }

    #[test]
    fn a_44100_mix_is_converted_once_and_stays_aligned() {
        let t = tempfile::tempdir().unwrap();
        save_mix(&t.path().join("mix.wav"), 44_100);
        ok(t.path(), &["render", "mix.wav", "--variations", "1", "--out", "takes"]);
        let (a, info) = read_wav(&t.path().join("takes/audio/0001.wav")).unwrap();
        assert_eq!((info.sample_rate_hz, a.frames()), (48_000, 20 * 48_000));
        let c = ok(t.path(), &["compare", "takes", "--blind", "--duration", "5", "--out", "listen"]);
        assert_eq!(c["choices"], 2);
    }
}
