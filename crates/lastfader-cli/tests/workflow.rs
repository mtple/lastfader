//! End-to-end checks that drive the real executable.
use lastfader::{fixtures, read_wav, write_wav, Audio, Format, Recipe};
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
    assert_eq!(v["faults"].as_array().unwrap().len(), 0, "{v}");
    assert!(v["against_style"].is_null());
    let v = ok(t.path(), &["analyze", "mix.wav", "--style", "psych"]);
    let style = &v["against_style"];
    assert_eq!(style["style"], "psychedelic rock");
    assert!(style["findings"][0]["text"].as_str().unwrap().contains("psychedelic rock records"), "{style}");
    assert!(style["about"].as_str().unwrap().contains("isn't a target"));
    assert!(style["note"].as_str().unwrap().contains("hasn't been mastered"), "{style}");
}

#[test]
fn styles_and_records_can_be_looked_up() {
    let t = tempfile::tempdir().unwrap();
    let list = ok(t.path(), &["styles"]);
    assert!(list["styles"].as_array().unwrap().len() > 50);
    let v = ok(t.path(), &["styles", "hip", "hop"]);
    assert_eq!(v["style"]["name"], "hip-hop");
    assert!(v["style"]["sources"][0].as_str().unwrap().starts_with("http"));
    let (code, v) = run(t.path(), &["styles", "sandwiches"]);
    assert_eq!((code, v["error"]["code"].as_str()), (3, Some("style_not_found")));

    let v = ok(t.path(), &["means", "the chorus feels small"]);
    assert!(v["matches"][0]["first"].as_str().unwrap().contains("open"), "{v}");
    let (code, v) = run(t.path(), &["means", "what time is it"]);
    assert_eq!((code, v["error"]["code"].as_str()), (3, Some("nothing_close")));

    // One match has everything. A list stays short.
    let one = ok(t.path(), &["like", "come", "together"]);
    assert!(one["records"][0]["facts"].is_array());
    let some = ok(t.path(), &["like", "--sounds", "dry, warm"]);
    assert!(some["records"][0]["sound"].is_string() && some["records"][0]["facts"].is_null());
    assert_eq!(ok(t.path(), &["like"])["records"].as_array().unwrap().len(), 112);
}

#[test]
fn the_agent_guide_names_real_commands_and_words() {
    let t = tempfile::tempdir().unwrap();
    let guide = ok(t.path(), &["guide"])["guide"].as_str().unwrap().to_string();
    for (word, _) in lastfader::sound::WORDS {
        assert!(guide.contains(word), "the guide should list '{word}'");
    }
    for d in lastfader::destination::ALL {
        assert!(guide.contains(d.key), "the guide should list '{}'", d.key);
    }
}

#[test]
fn the_help_for_change_lists_every_sound_word() {
    let t = tempfile::tempdir().unwrap();
    let help = plain(t.path(), &["change", "--help"]);
    let listed: Vec<&str> = help.split("Sound words.").nth(1).unwrap().split_whitespace().collect();
    for (word, _) in lastfader::sound::WORDS {
        assert!(listed.contains(&word), "the help for change should list '{word}'");
    }
}

#[test]
fn the_song_never_recommends_another_word_than_the_moves() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    for said in ["it's muffled", "it has no punch", "not enough air", "it's dull and muddy"] {
        let v = ok(t.path(), &["means", said, "--song", "mix.wav"]);
        let (moves, song) = (v["moves"].as_array().unwrap(), &v["song"]);
        let first = &song["meanings"][0];
        assert!(!moves.is_empty() && first["problem"].is_string(), "{v}");
        for word in [&song["recommend"], &first["sound"]].into_iter().filter_map(|w| w.as_str()) {
            assert!(moves.iter().any(|m| m.as_str().unwrap().split('=').next() == Some(word)), "{v}");
        }
    }
}

#[test]
fn the_skill_can_be_installed_twice() {
    let t = tempfile::tempdir().unwrap();
    let skill = ok(t.path(), &["skill"])["skill"].as_str().unwrap().to_string();
    assert!(skill.starts_with("---\nname: lastfader\ndescription: "));
    // Agents ignore a skill whose description is longer than this.
    let description = skill.lines().find_map(|l| l.strip_prefix("description: ")).unwrap();
    assert!(description.len() < 1024 && !description.contains(": "), "{description}");
    // Hermes lists only the first 60 characters, so the first sentence has to say it all.
    assert!(description.split_once(". ").unwrap().0.len() < 60, "{description}");

    for _ in 0..2 {
        let r = ok(t.path(), &["skill", "--install", "skills"]);
        assert_eq!(r["path"], "skills/lastfader/SKILL.md");
        assert_eq!(std::fs::read_to_string(t.path().join("skills/lastfader/SKILL.md")).unwrap(), skill);
    }

    let out = Command::new(env!("CARGO_BIN_EXE_lastfader"))
        .args(["skill", "--install"])
        .env("HOME", t.path())
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(t.path().join(".claude/skills/lastfader/SKILL.md").exists());
}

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
        let t = tempfile::tempdir().unwrap();
        let level = 10f64.powf(-6.0 / 20.0);
        let wave = |i: usize| level * (std::f64::consts::TAU * 1000.0 * i as f64 / 48_000.0).sin();
        let steady: Vec<f32> = (0..5 * 48_000).flat_map(|i| [wave(i) as f32; 2]).collect();
        let steady = Audio::new(48_000, steady).unwrap();
        write_wav(&t.path().join("steady.wav"), &steady, Format::Float32, 1).unwrap();
        let recipe = "schema_version = 1\n[compressor]\nenabled = true\nthreshold_db = -18.0\nratio = 2.0\nknee_db = 0.0\n[delivery]\nformat = \"float32\"\n";
        std::fs::write(t.path().join("c.toml"), recipe).unwrap();
        let v = ok(t.path(), &["render", "steady.wav", "--recipe", "c.toml", "--out", "o"]);
        let gr = v["candidates"][0]["report"]["compressor"]["p95_db"].as_f64().unwrap();
        assert!((gr - 6.0).abs() < 0.05, "{gr}");
        assert!(t.path().join("o/traces/0001.csv").is_file());
    }

    #[test]
    fn the_eq_curve_matches_what_gets_rendered() {
        // The note about big EQ moves works from the curve, so it has to be the real one.
        let t = tempfile::tempdir().unwrap();
        let recipe = "schema_version = 1\n[eq]\nenabled = true\nlow_shelf_gain_db = -3.0\nlow_mid_gain_db = 2.0\nbell_gain_db = 4.0\nhigh_shelf_gain_db = -5.0\n[delivery]\nceiling = false\nformat = \"float32\"\n";
        std::fs::write(t.path().join("eq.toml"), recipe).unwrap();
        let eq = lastfader::Recipe::from_toml(recipe).unwrap().eq;
        for hz in [60.0, 300.0, 12_000.0] {
            let file = format!("{hz}.wav");
            let tone = fixtures::tone(48_000, hz, -20.0, 1.0);
            write_wav(&t.path().join(&file), &tone, Format::Float32, 1).unwrap();
            let out = format!("out-{hz}");
            ok(t.path(), &["render", &file, "--recipe", "eq.toml", "--out", &out]);
            let made = read_wav(&t.path().join(&out).join("audio/0001.wav")).unwrap().0;
            // Average level, because the highest sample of a 12 kHz tone depends on its phase.
            let level = |a: &Audio| {
                let half = a.slice(24_000, 24_000);
                10.0 * half.samples().iter().map(|s| (*s as f64).powi(2)).sum::<f64>().log10()
            };
            let gain = level(&made) - level(&tone);
            let curve = lastfader::sound::eq_gain_db(&eq, hz);
            assert!((gain - curve).abs() < 0.05, "{hz} Hz: rendered {gain:.2} dB, expected {curve:.2}");
        }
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

    fn song(rate: u32) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        save_mix(&t.path().join("Night Drive.wav"), rate);
        t
    }
    fn texts(v: &Value) -> String {
        v.as_array().map_or(String::new(), |a| {
            a.iter().filter_map(|f| f.as_str().or(f["text"].as_str())).collect::<Vec<_>>().join(" ")
        })
    }

    /// What one of a finished file's checks said.
    fn texts_of(file: &Value, what: &str) -> String {
        let checks = file["checks"].as_array().unwrap().iter();
        checks
            .filter(|c| c["what"] == what)
            .map(|c| c["detail"].as_str().unwrap())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn a_conversation_from_first_words_to_finished_files() {
        let t = song(44_100);
        let d = t.path();
        let original = std::fs::read(d.join("Night Drive.wav")).unwrap();
        let v1 = ok(
            d,
            &[
                "start",
                "Night Drive.wav",
                "--out",
                "nd",
                "--for",
                "streaming,cd,vinyl",
                "--said",
                "keep it natural",
                "--meant",
                "loudness only",
            ],
        );
        assert_eq!(v1["version"]["name"], "v1");
        // At least streaming's level, and further only if the limiter stays hidden.
        assert!((-14.2..=-9.6).contains(&v1["loudness_lufs"].as_f64().unwrap()), "{v1}");

        // One idea, saved in their words, measured against the version before it.
        let v2 = ok(
            d,
            &[
                "change",
                "nd",
                "--sound",
                "open",
                "--said",
                "the chorus feels small",
                "--meant",
                "less limiting",
            ],
        );
        assert_eq!(v2["version"]["from"], "v1");
        assert!(!v2["changes"].as_array().unwrap().is_empty());
        let limiting = |v: &Value| {
            let rows = v["readings"].as_array().unwrap();
            rows.iter().filter_map(|r| r["this"]["limiting_db"].as_f64()).fold(0.0, f64::max)
        };
        assert!(limiting(&v2) < limiting(&v1), "{} vs {}", limiting(&v2), limiting(&v1));

        // Words must do what they say.
        let v3 = ok(d, &["change", "nd", "--from", "v1", "--sound", "punchier=3"]);
        assert!(!texts(&v3["findings"]["since_previous"]).contains("softer"), "{v3}");
        let page = std::fs::read_to_string(d.join("nd/listen.html")).unwrap();
        for pad in ["Original", "v1", "v2", "v3"] {
            assert!(page.contains(&format!("\"title\":\"{pad}\"")), "the page should offer {pad}");
        }

        // A different agent, with nothing but the folder.
        let s = ok(d, &["status", "nd"]);
        assert_eq!(s["newest"], "v3");
        assert_eq!(s["what_their_words_meant"][1]["said"], "the chorus feels small");
        assert_eq!(s["what_their_words_meant"][1]["meant"], "less limiting");

        // The page knows how loud each file really is.
        let page = std::fs::read_to_string(d.join("nd/listen.html")).unwrap();
        let start = page.find("\"realDb\":[").expect("real levels") + 9;
        let real: Vec<f64> =
            serde_json::from_str(&page[start..=start + page[start..].find(']').unwrap()]).unwrap();
        assert!(real.iter().all(|r| *r > -0.01) && real.iter().any(|r| *r < 0.01), "{real:?}");

        // Starting over from the mix drops what earlier versions did.
        let big = ["--set", "eq.low_mid_gain_db=-6"];
        let v4 = ok(d, &["change", "nd", "--from", "original", "--sound", "brighter=1", big[0], big[1]]);
        assert_eq!(v4["version"]["from"], "original");
        let recipe = std::fs::read_to_string(d.join("nd/v4/recipes/0001.toml")).unwrap();
        let recipe: toml::Value = toml::from_str(&recipe).unwrap();
        assert_eq!(recipe["punch"]["enabled"].as_bool(), Some(false));
        assert_eq!(recipe["eq"]["high_shelf_gain_db"].as_float(), Some(0.8));
        assert!(texts(&v4["warnings"]).contains("The EQ now cuts the "), "{}", v4["warnings"]);
        assert!(!texts(&v2["warnings"]).contains("The EQ now"), "{}", v2["warnings"]);

        // Versions work with the blind test too.
        let c = ok(d, &["compare", "nd/v1", "nd/v3", "--blind", "--duration", "5", "--out", "nd/blind-1"]);
        assert_eq!(c["choices"], 3);

        let f = ok(d, &["finish", "nd", "--version", "v1", "--for", "streaming,social,cd,vinyl"]);
        let files = f["files"].as_array().unwrap();
        for (file, (rate, bits, ceiling)) in
            files.iter().zip([(44_100, 24, -1.0), (48_000, 24, -1.0), (44_100, 16, -0.3), (44_100, 24, -3.0)])
        {
            let (audio, info) = read_wav(&d.join("nd/final").join(file["file"].as_str().unwrap())).unwrap();
            assert_eq!((info.sample_rate_hz, info.bits), (rate, bits), "{file}");
            assert!(file["measured"]["true_peak_dbtp"].as_f64().unwrap() <= ceiling, "{file}");
            assert_eq!(audio.frames(), 20 * rate as usize);
            assert!(file["checks"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["what"] != "peaks" || c["result"] == "ok"));
        }
        assert!(texts_of(&files[0], "playback level").contains("own level"), "{}", files[0]);
        assert!(texts_of(&files[1], "which file to use").contains("streaming master"), "{}", files[1]);
        let vinyl = std::fs::read_to_string(d.join("nd/final/recipes/vinyl.toml")).unwrap();
        assert!(!lastfader::Recipe::from_toml(&vinyl).unwrap().limiter.enabled, "vinyl gets no limiter");
        let again = ok(d, &["finish", "nd", "--version", "v1", "--for", "streaming"]);
        assert_eq!(again["run_dir"], "nd/final", "the same file isn't made twice");
        assert_eq!(again["files"][0]["pcm_sha256"], files[0]["pcm_sha256"], "same version, same file");
        let again = ok(d, &["finish", "nd", "--version", "v1", "--for", "streaming", "--ceiling", "-4"]);
        assert_eq!(again["run_dir"], "nd/final-2", "earlier files are never replaced");
        assert_ne!(again["files"][0]["pcm_sha256"], files[0]["pcm_sha256"], "another setting");
        assert_eq!(std::fs::read(d.join("Night Drive.wav")).unwrap(), original);
    }

    #[test]
    fn a_plain_tone_word_can_be_asked_for_again() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let song = fixtures::song(48_000, 42).slice(14 * 48_000, 12 * 48_000);
        write_wav(&d.join("mix.wav"), &song, Format::Pcm24, 1).unwrap();
        let v1 = ok(d, &["start", "mix.wav", "--out", "s", "--sound", "less boxy"]);
        let v2 = ok(d, &["change", "s", "--sound", "less-boxy"]);
        let v3 = ok(d, &["change", "s", "--from", "v1", "--set", "eq.less-boxy=-1"]);
        let cut = |v: &Value| v["tone_moves"][0]["gain_db"].as_f64().unwrap();
        assert!((-3.0..=-1.5).contains(&cut(&v1)) && cut(&v2) < cut(&v1) - 1.0, "{}", v2["tone_moves"]);
        assert_eq!((cut(&v3), v3["tone_moves"].as_array().unwrap().len()), (-1.0, 1));
        assert_eq!(v2["changes"][0]["setting"], "eq.bands");
        // The guide sets a word that way, so it has to work before the word was used, and in the same place.
        let v4 = ok(d, &["change", "s", "--from", "original", "--set", "eq.less-boxy=-1.5"]);
        assert_eq!((cut(&v4), v4["tone_moves"].as_array().unwrap().len()), (-1.5, 1));
        assert_eq!(v4["tone_moves"][0]["hz"], v1["tone_moves"][0]["hz"]);
        let (_, wrong) = run(d, &["change", "s", "--from", "v1", "--set", "eq.less-bxy=-1.5"]);
        assert_eq!(wrong["error"]["code"], "unknown_setting");
        // The recipe alone gives the same file again.
        let r = ok(d, &["render", "mix.wav", "--recipe", "s/v1/recipes/0001.toml", "--out", "again"]);
        let run: Value = serde_json::from_slice(&std::fs::read(d.join("s/v1/run.json")).unwrap()).unwrap();
        assert_eq!(r["candidates"][0]["pcm_sha256"], run["candidates"][0]["pcm_sha256"]);
    }

    /// A 24-bit mono file: a stereo one whose header says each pair is two moments.
    fn save_mono(path: &Path, rate: u32, samples: Vec<f32>) {
        let audio = Audio::new(rate, samples).unwrap();
        let mut bytes = lastfader::audio::encode_wav(&audio, Format::Pcm24, 1).unwrap();
        bytes[22] = 1;
        bytes[28..32].copy_from_slice(&(rate * 3).to_le_bytes());
        bytes[32] = 3;
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn a_mono_96k_mix_opens_and_comes_out_at_48k() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let song = fixtures::song(96_000, 42).slice(14 * 96_000, 12 * 96_000);
        let left: Vec<f32> = song.samples().chunks_exact(2).map(|f| f[0]).collect();
        save_mono(&d.join("mono.wav"), 96_000, left);
        let v = ok(d, &["analyze", "mono.wav"]);
        assert_eq!(
            (v["format"]["channels"].as_u64(), v["format"]["frames"].as_u64()),
            (Some(1), Some(1_152_000))
        );
        let v = ok(d, &["start", "mono.wav", "--out", "m", "--for", "vinyl"]);
        assert!(texts(&v["warnings"]).contains("mono file"), "{v}");
        assert_eq!(texts(&v["faults"]), "", "a mono file isn't a fault");
        let v = ok(d, &["change", "m", "--sound", "wider"]);
        assert!(texts(&v["warnings"]).contains("hardly any width"), "{v}");
        let v = ok(d, &["change", "m", "--sound", "warmer"]);
        assert!(!texts(&v["warnings"]).contains("hardly any width"), "once is enough: {v}");
        let f = ok(d, &["finish", "m"]);
        let file = &f["files"][0];
        assert!(file["checks"].to_string().contains("Your mix is 96 kHz and this file is 48 kHz"), "{file}");
        let (audio, _) = read_wav(&d.join("m/final").join(file["file"].as_str().unwrap())).unwrap();
        assert_eq!((audio.rate(), audio.frames()), (48_000, 12 * 48_000));
    }

    #[test]
    fn vinyl_bass_is_centered_only_when_it_cancels() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let song = fixtures::song(48_000, 42).slice(14 * 48_000, 12 * 48_000);
        // Bass that cancels from 4 to 7 seconds, at a level where centering helps and one where
        // it would take most of the song's bass away.
        for (name, level, centered, side) in
            [("plain", 0.0, false, "17"), ("odd", 0.05, true, "24"), ("bad", 0.4, false, "20")]
        {
            let mixed = song.samples().chunks_exact(2).enumerate().flat_map(|(i, s)| {
                let t = i as f64 / 48_000.0;
                let bass = if (4.0..7.0).contains(&t) { level * (380.0 * t).sin() as f32 } else { 0.0 };
                [s[0] * 0.5 + bass, s[1] * 0.5 - bass]
            });
            let mixed = Audio::new(48_000, mixed.collect()).unwrap();
            write_wav(&d.join(format!("{name}.wav")), &mixed, Format::Pcm24, 1).unwrap();
            ok(d, &["start", &format!("{name}.wav"), "--out", name, "--for", "vinyl"]);
            let f = ok(d, &["finish", name, "--side-minutes", side]);
            let recipe = std::fs::read_to_string(d.join(name).join("final/recipes/vinyl.toml")).unwrap();
            let width = lastfader::Recipe::from_toml(&recipe).unwrap().width;
            assert_eq!((width.enabled, width.mono_below_hz == 200.0), (centered, centered), "{name}: {f}");
            let phase = texts_of(&f["files"][0], "bass phase");
            assert_eq!(phase.contains("from 0:04 to 0:07"), level > 0.0, "{phase}");
            assert_eq!(phase.contains("may be upside down"), name == "bad", "{phase}");
            assert_eq!(texts_of(&f["files"][0], "side length").contains("long"), name == "odd");
        }
        let (_, v) = run(d, &["finish", "plain", "--for", "cd", "--side-minutes", "17"]);
        assert_eq!(v["error"]["code"], "vinyl_only");
    }

    #[test]
    fn clipping_is_repaired_only_when_someone_asks() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        // 44.1 kHz, because the repair has to come before the file is brought to 48 kHz.
        let clean = fixtures::song(44_100, 42).slice(14 * 44_100, 12 * 44_100).gained(4.0);
        let cut = clean.samples().iter().map(|s| s.clamp(-0.6, 0.6)).collect();
        write_wav(&d.join("hot.wav"), &Audio::new(44_100, cut).unwrap(), Format::Pcm24, 1).unwrap();
        write_wav(&d.join("clean.wav"), &clean, Format::Float32, 1).unwrap();
        let v = ok(d, &["start", "hot.wav", "--out", "hot", "--starting-point", "mix"]);
        assert!(texts(&v["faults"]).contains("declip.enabled=true"), "{v}");
        assert!(!v["effects"].to_string().contains("declip"), "{v}");
        let v = ok(d, &["change", "hot", "--set", "declip.enabled=true"]);
        assert!(v["effects"].to_string().contains("declip"), "{v}");
        // The readings hardly see it, which doesn't mean nobody hears it.
        assert!(!texts(&v["warnings"]).contains("almost the same"), "{v}");
        ok(d, &["start", "clean.wav", "--out", "clean", "--starting-point", "mix"]);
        let made = |v: &str| read_wav(&d.join(v).join("audio/0001.wav")).unwrap().0;
        // How far each one is from the clean mix, mastered the same way.
        let off = |a: &Audio, right: &Audio| {
            let dot = |x: &Audio, y: &Audio| {
                x.samples().iter().zip(y.samples()).map(|(x, y)| (x * y) as f64).sum::<f64>()
            };
            1.0 - dot(a, right).powi(2) / (dot(a, a) * dot(right, right))
        };
        let right = made("clean/v1");
        let (clipped, repaired) = (off(&made("hot/v1"), &right), off(&made("hot/v2"), &right));
        assert!(repaired < clipped / 2.0, "{clipped} {repaired}");
        // The setting stays with the song: later versions and finished files have it too.
        ok(d, &["change", "hot", "--sound", "quieter"]);
        ok(d, &["finish", "hot"]);
        for recipe in ["v3/recipes/0001.toml", "final/recipes/streaming.toml"] {
            let text = std::fs::read_to_string(d.join("hot").join(recipe)).unwrap();
            assert!(lastfader::Recipe::from_toml(&text).unwrap().declip.enabled, "{recipe}");
        }
        let v = ok(d, &["change", "clean", "--set", "declip.enabled=true"]);
        assert!(texts(&v["warnings"]).contains("Nothing in this file is clipped"), "{v}");
        assert_eq!(made("clean/v2"), right, "a clean song stays the same, bit for bit");
        ok(d, &["change", "clean", "--sound", "quieter"]);
        let later = off(&made("hot/v3"), &made("clean/v3"));
        assert!(later < clipped / 2.0, "{clipped} {later}");
        // What's wrong with the file comes back at the end, unless it was repaired.
        let still = |v: &str| texts(&ok(d, &["finish", "hot", "--version", v])["warnings"]);
        assert!(still("v1").contains("Still in the finished files: "), "{}", still("v1"));
        assert!(!still("v2").contains("Still in"), "{}", still("v2"));
    }

    #[test]
    fn an_upside_down_side_is_flipped_only_when_someone_asks() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        // 44.1 kHz, so the flip has to survive the change to 48 kHz too.
        let clean = fixtures::song(44_100, 42).slice(14 * 44_100, 12 * 44_100);
        let over =
            clean.samples().iter().enumerate().map(|(i, s)| if i % 2 == 1 { -s } else { *s }).collect();
        write_wav(&d.join("clean.wav"), &clean, Format::Float32, 1).unwrap();
        write_wav(&d.join("over.wav"), &Audio::new(44_100, over).unwrap(), Format::Float32, 1).unwrap();
        let flip = ["--set", "flip.enabled=true"];
        // These read the song to see how far to go, so they have to hear the repaired one.
        let words = ["--from", "original", "--sound", "wider,smoother,warmer"];
        ok(d, &["start", "clean.wav", "--out", "clean", "--starting-point", "mix"]);
        ok(d, &[&["change", "clean"][..], &words].concat());
        let v = ok(d, &["start", "over.wav", "--out", "over", "--starting-point", "mix"]);
        assert!(texts(&v["faults"]).contains("flip.enabled=true"), "{v}");
        assert!(!v["effects"].to_string().contains("flip"), "{v}");
        let v2 = ok(d, &[&["change", "over"][..], &words, &flip].concat());
        assert_eq!(v2["effects"][0], "flip");
        let v3 = ok(d, &[&["change", "over", "--from", "v1"][..], &flip].concat());
        for v in [&v2, &v3] {
            assert!(!v["warnings"].to_string().contains("upside down"), "{v}");
            assert!(texts(&v["findings"]["against_original"]).contains("loses in mono"), "{v}");
        }
        assert!(!texts(&v3["warnings"]).contains("almost the same"), "{v3}");
        let made = |song: &str| read_wav(&d.join(song)).unwrap().0;
        assert_eq!(made("over/v3/audio/0001.wav"), made("clean/v1/audio/0001.wav"), "bit for bit");
        assert_eq!(made("over/v2/audio/0001.wav"), made("clean/v2/audio/0001.wav"), "bit for bit");
        let left = |song: &str| lastfader::faults::faults(&made(song), 2).len();
        assert_eq!((left("over/v1/audio/0001.wav"), left("over/v3/audio/0001.wav")), (1, 0));
        // It stays on for later versions and finished files, and then it isn't a fault anymore.
        ok(d, &["change", "over", "--from", "v3", "--sound", "quieter"]);
        ok(d, &["change", "clean", "--from", "v1", "--sound", "quieter"]);
        assert_eq!(made("over/v4/audio/0001.wav"), made("clean/v3/audio/0001.wav"));
        let still = |v: &str| texts(&ok(d, &["finish", "over", "--version", v])["warnings"]);
        assert!(!still("v4").contains("upside down"), "{}", still("v4"));
        assert!(still("v1").contains("Still in the finished files: One side"), "{}", still("v1"));
        ok(d, &["finish", "clean", "--version", "v3"]);
        assert_eq!(made("over/final/over-streaming.wav"), made("clean/final/clean-streaming.wav"));
        // `render` and `revise` do it too.
        ok(d, &["render", "over.wav", "--recipe", "over/v3/recipes/0001.toml", "--out", "again"]);
        assert_eq!(made("again/audio/0001.wav"), made("over/v3/audio/0001.wav"));
        let v = ok(d, &["revise", "over/v3", "--set", "flip.enabled=false", "--out", "off"]);
        assert_eq!((&v["change"]["settings"][0]["to"], left("off/audio/0001.wav")), (&Value::from(false), 1));

        // A song that's fine gets a warning, and again when it's finished.
        let warned = |v: &Value| texts(&v["warnings"]).contains("didn't look upside down");
        let v = ok(d, &[&["change", "clean", "--from", "v1"][..], &flip].concat());
        assert!(warned(&v) && texts(&v["warnings"]).contains("take it back. (With: lastfader change"), "{v}");
        assert!(!warned(&ok(d, &["change", "clean", "--from", "v4", "--sound", "warmer"])), "once is enough");
        assert!(warned(&ok(d, &["finish", "clean", "--version", "v5"])));
    }

    #[test]
    fn a_wave_that_sits_off_center_can_be_put_back() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let mix = fixtures::song(48_000, 42).slice(14 * 48_000, 12 * 48_000);
        let off = mix.samples().iter().map(|s| s + 0.1).collect();
        write_wav(&d.join("off.wav"), &Audio::new(48_000, off).unwrap(), Format::Pcm24, 1).unwrap();
        let v = ok(d, &["start", "off.wav", "--out", "s", "--starting-point", "mix"]);
        assert!(texts(&v["faults"]).contains("--set eq.enabled=true --set eq.low_cut_hz=10"), "{v}");
        ok(d, &["change", "s", "--set", "eq.enabled=true", "--set", "eq.low_cut_hz=10"]);
        let center = |v: &str| {
            let a = read_wav(&d.join(format!("s/{v}/audio/0001.wav"))).unwrap().0;
            a.samples().iter().map(|s| *s as f64).sum::<f64>() / a.samples().len() as f64
        };
        assert!(center("v1") > 0.1 && center("v2").abs() < 0.001, "{} {}", center("v1"), center("v2"));
        let still = |v: &str| texts(&ok(d, &["finish", "s", "--version", v])["warnings"]);
        assert!(still("v1").contains("off center"), "{}", still("v1"));
        assert!(!still("v2").contains("off center"), "{}", still("v2"));
    }

    #[test]
    fn a_song_they_already_mastered_is_left_alone() {
        let t = song(48_000);
        let d = t.path();
        let mix = read_wav(&d.join("Night Drive.wav")).unwrap().0;
        let loud = mix.gained(14.0).samples().iter().map(|s| s.clamp(-0.95, 0.95)).collect();
        write_wav(&d.join("mine.wav"), &Audio::new(48_000, loud).unwrap(), Format::Pcm24, 1).unwrap();
        let v = ok(d, &["start", "mine.wav", "--out", "warned"]);
        assert!(texts(&v["warnings"]).contains("looks mastered already"), "{v}");
        assert_eq!(
            (v["faults"][0]["kind"].as_str(), v["faults"][0]["fault"].as_str()),
            (Some("fault"), Some("clipping"))
        );

        let v = ok(
            d,
            &[
                "start",
                "mine.wav",
                "--out",
                "mine",
                "--starting-point",
                "mastered",
                "--for",
                "streaming,vinyl",
            ],
        );
        assert_eq!(v["effects"].as_array().unwrap().len(), 0);
        assert_eq!(texts(&v["findings"]["against_original"]), "", "nothing about the sound should change");
        let f = ok(d, &["finish", "mine"]);
        let number = |v: &Value, k: &str| v["files"][0]["measured"][k].as_f64().unwrap();
        // A loud master gets the room services ask for, by turning it down.
        assert!(number(&f, "integrated_lufs") > -14.0 && number(&f, "true_peak_dbtp") <= -2.0, "{f}");
        assert!(texts_of(&f["files"][0], "headroom").contains("dB quieter, because Spotify asks"), "{f}");
        assert!(!texts_of(&f["files"][0], "lossy copy").contains("distort"), "{f}");
        assert!(texts_of(&f["files"][0], "playback level").contains("turn it down"), "{f}");
        // They can have their peaks where they want them.
        let hot = ok(d, &["finish", "mine", "--for", "streaming", "--ceiling", "0"]);
        assert!((-0.2..=0.0).contains(&number(&hot, "true_peak_dbtp")), "{hot}");
        assert!(!hot["files"][0]["checks"].to_string().contains("warning"), "{hot}");
        assert_eq!(run(d, &["finish", "mine", "--ceiling", "1"]).1["error"]["code"], "bad_ceiling");
        let vinyl = f["files"][1]["checks"].to_string();
        assert!(vinyl.contains("version without a limiter"), "{vinyl}");

        // Their master can sit beside a cleaner mix as the sound to aim for.
        let v = ok(
            d,
            &[
                "start",
                "Night Drive.wav",
                "--out",
                "both",
                "--my-master",
                "mine.wav",
                "--reference",
                "mine.wav",
            ],
        );
        assert!(v["reference"]["loudness_lufs"].is_number());
        assert!(v["findings"]["against_my_master"].is_array(), "{v}");
        assert!(std::fs::read_to_string(d.join("both/listen.html")).unwrap().contains("Your master"));

        // Real masters often have extra silence at the end. Extra music is a different edit.
        let longer = |name: &str, tail: Vec<f32>| {
            let mut s = read_wav(&d.join("mine.wav")).unwrap().0.samples().to_vec();
            s.extend(tail);
            write_wav(&d.join(name), &Audio::new(48_000, s).unwrap(), Format::Pcm24, 1).unwrap();
        };
        longer("silence.wav", vec![0.0; 12 * 96_000]);
        longer("music.wav", mix.slice(0, 12 * 48_000).samples().to_vec());
        ok(d, &["start", "Night Drive.wav", "--out", "s", "--my-master", "silence.wav"]);
        let (_, v) = run(d, &["start", "Night Drive.wav", "--out", "m", "--my-master", "music.wav"]);
        assert_eq!(v["error"]["code"], "different_length");
    }

    #[test]
    fn another_agent_can_see_exact_settings_and_old_folders_still_open() {
        let t = song(48_000);
        let d = t.path();
        let mut mix = read_wav(&d.join("Night Drive.wav")).unwrap().0;
        mix = mix.slice(0, 12 * 48_000);
        write_wav(&d.join("clip.wav"), &mix, Format::Pcm24, 1).unwrap();
        let v = ok(d, &["analyze", "clip.wav"]);
        let rows = v["against_finished"]["rows"].as_array().unwrap();
        assert!(rows.iter().any(|r| r["reading"] == "boxy range" && r["span_db"][0].is_number()), "{v}");
        ok(d, &["start", "clip.wav", "--out", "s", "--sound", "warmer"]);

        // One correction with three settings is one idea, and a small move needs no warning.
        let bell = ["eq.bell_hz=1000", "eq.bell_q=1.2", "eq.bell_gain_db=-2"];
        let set = ["change", "s", "--set", bell[0], "--set", bell[1], "--set", bell[2], "--sound", "heavier"];
        let v2 = ok(d, &set);
        let notes = texts(&v2["warnings"]);
        assert!(!notes.contains("This changes") && !notes.contains("The EQ now"), "{notes}");
        assert!(v2["against_finished"]["rows"][0]["original_db"].is_number(), "{v2}");
        // Four are too many to tell apart.
        let four = ["change", "s", "--from", "v1", "--sound", "wider,punchier,brighter", "--set", bell[2]];
        let notes = texts(&ok(d, &four)["warnings"]);
        assert!(notes.contains("4 things: wider, punchier, brighter and eq bell"), "{notes}");
        // A move this big is mentioned once, not on every version after it.
        let v4 = ok(d, &["change", "s", "--from", "v1", "--set", "eq.high_shelf_gain_db=6"]);
        assert!(texts(&v4["warnings"]).contains("The EQ now lifts the air"), "{}", v4["warnings"]);
        let v5 = ok(d, &["change", "s", "--from", "v4", "--sound", "wider"]);
        assert!(!texts(&v5["warnings"]).contains("The EQ now"), "{}", v5["warnings"]);

        let set_in = |v: &Value, i: usize| v["versions"][i]["set"].to_string();
        let s = ok(d, &["status", "s"]);
        assert!(set_in(&s, 1).contains("eq.bell_gain_db=-2") && set_in(&s, 4) == "[]", "{s}");

        // A folder from before these readings and settings were saved.
        let edit = |file: &str, change: &dyn Fn(&mut Value)| {
            let path = d.join("s").join(file);
            let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            change(&mut v);
            std::fs::write(&path, v.to_string()).unwrap();
        };
        edit("song.json", &|v| {
            for version in v["versions"].as_array_mut().unwrap() {
                version.as_object_mut().unwrap().remove("set");
            }
        });
        let forget = |part: &mut Value| {
            for key in ["ranges_db", "usual_ranges_db"] {
                part.as_object_mut().unwrap().remove(key).expect("saved now");
            }
        };
        for n in 1..=5 {
            edit(&format!("v{n}/heard.json"), &|v| {
                for which in ["original", "this"] {
                    v[which].as_object_mut().unwrap().remove("typical").expect("saved now");
                    v[which]["sections"].as_array_mut().unwrap().iter_mut().for_each(forget);
                    forget(&mut v[which]["overall"]);
                }
            });
        }
        let s = ok(d, &["status", "s"]);
        assert!(set_in(&s, 1).contains("eq.bell_gain_db=-2"), "read from the recipes: {s}");
        let v6 = ok(d, &["change", "s", "--from", "v2", "--sound", "darker=2"]);
        assert!(texts(&v6["findings"]["since_previous"]).contains("highs are down"), "{}", v6["findings"]);
        // They'd gone on from v4, and then went back to v2, so both ways are still open.
        assert_eq!(run(d, &["finish", "s", "--for", "cd"]).1["error"]["code"], "which_version");
        ok(d, &["finish", "s", "--version", "v6", "--for", "cd"]);
    }

    #[test]
    fn mistakes_in_a_conversation_leave_the_song_as_it_was() {
        let t = song(48_000);
        let d = t.path();
        let (_, v) = run(d, &["start", "Night Drive.wav", "--out", "named", "--style", "sandwiches"]);
        assert_eq!(v["error"]["code"], "style_not_found");
        let title = ["--title", "Song: One/Two"];
        let v = ok(d, &["start", "Night Drive.wav", "--out", "named", title[0], title[1], "--style", "dnb"]);
        assert_eq!(v["against_style"]["style"], "drum and bass");
        assert_eq!(v["against_style"]["findings"].as_array().unwrap().len(), 2);
        let s = ok(d, &["status", "named"]);
        assert_eq!(
            (s["title"].as_str(), s["style"].as_str()),
            (Some("Song: One/Two"), Some("drum and bass"))
        );
        assert!(std::fs::read_to_string(d.join("named/listen.html"))
            .unwrap()
            .contains("\"title\":\"Song: One/Two\""));
        let f = ok(d, &["finish", "named"]);
        assert!(d.join("named/final").join(f["files"][0]["file"].as_str().unwrap()).is_file(), "{f}");
        let v = ok(d, &["start", "Night Drive.wav", "--out", "nd", "--for", "vinyl"]);
        assert!(v["against_style"].is_null());
        assert!(!std::fs::read_to_string(d.join("nd/song.json")).unwrap().contains("\"style\""));
        let before = std::fs::read(d.join("nd/song.json")).unwrap();
        for (args, code) in [
            (vec!["change", "nd", "--sound", "sparklier"], "unknown_sound"),
            (vec!["change", "nd", "--sound", "warmer=9"], "bad_steps"),
            (vec!["change", "nd", "--sound", "looser"], "effect_is_off"),
            (vec!["change", "nd", "--sound", "louder"], "no_loudness_target"),
            (vec!["change", "nd", "--from", "v7", "--sound", "warmer"], "version_not_found"),
            (vec!["finish", "nd", "--for", "cassette"], "unknown_destination"),
            (vec!["status", "nowhere"], "song_not_found"),
        ] {
            let (exit, v) = run(d, &args);
            assert_eq!((exit, v["error"]["code"].as_str()), (2, Some(code)), "{args:?}");
        }
        assert_eq!(std::fs::read(d.join("nd/song.json")).unwrap(), before);
        assert!(!d.join("nd/v2").exists());
    }

    /// A, `hz`, D and another E by turns, half a second each, with `hz` this much louder, in dB.
    fn bass_line(path: &Path, hz: f64, db: f64) {
        let line = [(110.0, 0.0), (hz, db), (73.4, 0.0), (if hz > 80.0 { 65.4 } else { 82.4 }, 0.0)];
        let s = (0..48_000 * 16).flat_map(|i| {
            let (hz, db) = line[i / 24_000 % 4];
            let t = (i % 24_000) as f64 / 48_000.0;
            let gain = 0.1 * 10f64.powf(db / 20.0) * (t / 0.02).min((0.5 - t) / 0.05).min(1.0);
            let v = (gain * (std::f64::consts::TAU * hz * t).sin()) as f32;
            [v, v]
        });
        write_wav(path, &Audio::new(48_000, s.collect()).unwrap(), Format::Pcm24, 1).unwrap();
    }

    #[test]
    fn a_bass_note_that_hardly_stands_out_makes_no_new_version() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        for (name, db, loud) in [("a", 3.5, false), ("b", 7.0, true)] {
            bass_line(&d.join("line.wav"), 82.4, db);
            ok(d, &["start", "line.wav", "--out", name]);
            let (code, v) = run(d, &["change", name, "--sound", "evener-bass=little"]);
            assert_eq!(d.join(name).join("v2").exists(), loud, "{v}");
            if loud {
                assert!(texts(&v["warnings"]).contains("Ask if that's the note"), "{v}");
                assert!(v["tone_moves"][0]["gain_db"].as_f64().unwrap() <= -0.5, "{v}");
            } else {
                assert_eq!((code, v["error"]["code"].as_str()), (2, Some("no_loud_note")), "{v}");
            }
        }
    }

    #[test]
    fn a_clear_cut_to_one_bass_note_isnt_called_too_small() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        // Eight notes under a chord, half a second each. One is 4.5 dB louder, so a cut there hardly
        // shows in the broad readings.
        let line = [110.0, 82.4, 73.4, 65.4, 98.0, 55.0, 123.5, 61.7];
        let s = (0..48_000 * 16).flat_map(|i| {
            let sine = |hz: f64| (std::f64::consts::TAU * hz * i as f64 / 48_000.0).sin();
            let (n, t) = (i / 24_000 % 8, (i % 24_000) as f64 / 48_000.0);
            let gain = if n == 1 { 0.168 } else { 0.1 } * (t / 0.02).min((0.5 - t) / 0.05).min(1.0);
            let chord = sine(220.0) + 0.7 * sine(700.0) + 0.4 * sine(3000.0) + 0.2 * sine(9000.0);
            let v = (gain * sine(line[n]) + 0.25 * chord) as f32;
            [v, v]
        });
        write_wav(&d.join("m.wav"), &Audio::new(48_000, s.collect()).unwrap(), Format::Pcm24, 1).unwrap();
        ok(d, &["start", "m.wav", "--out", "s"]);
        let v = ok(d, &["change", "s", "--sound", "evener-bass"]);
        assert!(v["tone_moves"][0]["gain_db"].as_f64().unwrap() <= -1.0, "{v}");
        assert!(!texts(&v["warnings"]).contains("almost the same"), "{v}");
    }

    #[test]
    fn the_setting_for_a_low_note_never_replaces_another_filter() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let hint = |args: &[&str]| {
            let (code, v) = run(d, args);
            assert_eq!((code, v["error"]["code"].as_str()), (2, Some("no_loud_note")), "{v}");
            v["error"]["hint"].as_str().unwrap().to_string()
        };
        bass_line(&d.join("low.wav"), 41.2, 5.0);
        ok(d, &["start", "low.wav", "--out", "s"]);
        let free = hint(&["change", "s", "--sound", "evener-bass"]);
        assert!(free.contains("--set eq.bell_gain_db=-3"), "{free}");
        // The word can come in the same change, or be there already.
        let used = hint(&["change", "s", "--sound", "evener-bass", "--sound", "warmer=0.5"]);
        assert!(!used.contains("--set") && used.contains("-0.1 dB at 2500 Hz"), "{used}");
        ok(d, &["change", "s", "--sound", "forward=1"]);
        let used = hint(&["change", "s", "--sound", "evener-bass"]);
        assert!(!used.contains("--set") && used.contains("+1.0 dB at 2500 Hz"), "{used}");

        // What it offers works, and it's still right after that.
        let set: Vec<&str> = free.split_whitespace().filter(|w| w.starts_with("eq.")).collect();
        let set: Vec<&str> = set.iter().map(|w| w.trim_end_matches('.')).collect();
        assert_eq!(set.len(), 4, "{free}");
        let sets = set.iter().flat_map(|w| ["--set", w]);
        ok(d, &["change", "s", "--from", "v1"].into_iter().chain(sets).collect::<Vec<_>>());
        let again = hint(&["change", "s", "--from", "v3", "--sound", "evener-bass"]);
        assert!(again.contains("already moves it by -3.0 dB"), "{again}");
    }

    #[test]
    fn the_loud_bass_note_is_named_and_can_be_picked_by_time() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        // E, D, C and A by turns, half a second each. E is 8 dB louder and C is 6.
        let line = [(82.4, 0.25), (73.4, 0.1), (65.4, 0.2), (110.0, 0.1)];
        let s = (0..48_000 * 16).flat_map(|i| {
            let (hz, gain) = line[i / 24_000 % 4];
            let t = (i % 24_000) as f64 / 48_000.0;
            let fade = (t / 0.02).min((0.5 - t) / 0.05).min(1.0);
            let v = (gain * fade * (std::f64::consts::TAU * hz * t).sin()) as f32;
            [v, v]
        });
        let mix = Audio::new(48_000, s.collect()).unwrap();
        write_wav(&d.join("line.wav"), &mix, Format::Pcm24, 1).unwrap();
        let v1 = ok(d, &["start", "line.wav", "--out", "s", "--sound", "evener-bass"]);
        let said = texts(&v1["warnings"]);
        assert!(said.contains("about an E") && said.contains("Ask if that's the note"), "{said}");
        let v2 =
            ok(d, &["change", "s", "--from", "original", "--sound", "evener-bass", "--at", "0:05-0:05.5"]);
        assert!(texts(&v2["warnings"]).contains("about a C"), "{v2}");
        // Which note it was came from a part, but taking it back works on the whole song.
        let v3 = ok(d, &["change", "s", "--from", "v2", "--sound", "evener-bass=back"]);
        let gain = |v: &Value| v["tone_moves"][0]["gain_db"].as_f64().unwrap();
        assert!(gain(&v2) < gain(&v3) && gain(&v3) < 0.0, "{v3}");
        assert!(!texts(&v3["warnings"]).contains("stands out"), "{v3}");

        let (code, v) =
            run(d, &["change", "s", "--from", "v2", "--at", "0:05-0:05.5", "--sound", "evener-bass=back"]);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("whole_song_only")));
        // Next to a tone word, the time is where the tone changes, and still only says which note it is.
        let both = ["change", "s", "--from", "v1", "--at", "0:04-0:12", "--sound", "evener-bass,warmer"];
        let v4 = ok(d, &both);
        let words = |v: &Value| v.to_string().matches("evener-bass").count();
        assert!(words(&v4["tone_moves"]) == 1 && words(&v4["part_moves"]) == 0, "{v4}");
        assert_eq!(v4["part_moves"][0]["bands"][0]["word"], "warmer");
        assert!(!v4["warnings"].to_string().contains("rest of the song"), "{v4}");

        // One note has nothing to stand out from.
        let one = Audio::new(48_000, mix.samples()[..48_000].repeat(32)).unwrap();
        write_wav(&d.join("one.wav"), &one, Format::Pcm24, 1).unwrap();
        let v1 = ok(d, &["start", "one.wav", "--out", "o", "--sound", "evener-bass"]);
        assert!(texts(&v1["warnings"]).contains("no bass note stands out"), "{v1}");
        let (code, v) = run(d, &["change", "o", "--sound", "evener-bass"]);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("no_loud_note")));
    }

    #[test]
    fn one_part_can_move_and_the_chosen_level_can_stay() {
        let t = song(48_000);
        let d = t.path();
        let v1 = ok(d, &["start", "Night Drive.wav", "--out", "nd", "--sound", "open"]);
        assert!(v1["streaming_playback"].as_str().unwrap().contains("Spotify"), "{v1}");
        let v2 = ok(d, &["change", "nd", "--at", "2", "--sound", "quieter=1.5"]);
        let found = texts(&v2["findings"]["since_previous"]);
        assert!(found.contains("closer together"), "{found}");
        assert_eq!(ok(d, &["status", "nd"])["versions"][1]["at"][0], "2");
        let (code, v) = run(d, &["change", "nd", "--at", "9", "--sound", "louder"]);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("bad_place")));
        let (code, v) = run(d, &["change", "nd", "--at", "2", "--sound", "wider"]);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("whole_song_only")));
        let v3 = ok(d, &["change", "nd", "--at", "2", "--sound", "less-harsh"]);
        let ride =
            &v3["changes"].as_array().unwrap().iter().find(|c| c["setting"] == "rides").unwrap()["to"][0];
        assert_eq!(
            (ride["gain_db"].as_f64(), ride["bands"][0]["word"].as_str()),
            (Some(-1.5), Some("less-harsh"))
        );
        let mastered = ["--starting-point", "mastered", "--sound", "quieter"];
        let start =
            ["start", "Night Drive.wav", "--out", "no", mastered[0], mastered[1], mastered[2], mastered[3]];
        let (code, v) = run(d, &start);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("level_stays")));

        // Their own master can come later, and its faults are named.
        let mix = read_wav(&d.join("Night Drive.wav")).unwrap().0;
        let loud = mix.gained(18.0).samples().iter().map(|s| s.clamp(-0.9, 0.9)).collect();
        write_wav(&d.join("mine.wav"), &Audio::new(48_000, loud).unwrap(), Format::Pcm24, 1).unwrap();
        let v = ok(d, &["listen", "nd", "--my-master", "mine.wav"]);
        assert!(v["warnings"].to_string().contains("In their master"), "{v}");
        assert!(std::fs::read_to_string(d.join("nd/listen.html")).unwrap().contains("Your master"));

        let level = |v: &Value| v["files"][0]["measured"]["integrated_lufs"].as_f64().unwrap();
        let louder = level(&ok(d, &["finish", "nd", "--for", "club"]));
        let same = level(&ok(d, &["finish", "nd", "--for", "club", "--no-louder"]));
        let chosen = v2["loudness_lufs"].as_f64().unwrap();
        assert!((same - chosen).abs() < 0.3 && louder > chosen + 1.0, "{chosen} {same} {louder}");

        // They heard a louder one and went back, so no file brings that back.
        let now = "v2";
        let loud = ok(d, &["change", "nd", "--from", now, "--sound", "louder=lot"]);
        let loud = loud["version"]["name"].as_str().unwrap();
        let v = ok(d, &["finish", "nd", "--for", "club", "--version", now]);
        let why = format!("They heard {loud}, which is louder, and chose {now}");
        assert!((level(&v) - chosen).abs() < 0.3 && v.to_string().contains(&why), "{chosen} {v}");
        let v = ok(d, &["finish", "nd", "--for", "club", "--version", loud]);
        assert!(!v.to_string().contains("They heard"), "{v}");

        // That never makes a quieter file louder. Streaming is quieter than what they chose for a club anyway.
        ok(d, &["start", "Night Drive.wav", "--out", "one", "--for", "club"]);
        ok(d, &["change", "one", "--sound", "open=1.5"]);
        ok(d, &["start", "Night Drive.wav", "--out", "two", "--for", "club", "--sound", "open=1.5"]);
        let [one, two] = ["one", "two"].map(|s| ok(d, &["finish", s, "--for", "streaming"]));
        assert!((level(&one) - level(&two)).abs() < 0.1, "{one} {two}");
        assert!(!one.to_string().contains("They heard"), "{one}");
    }
}

#[test]
fn what_a_plain_word_decided_stays_decided() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    ok(t.path(), &["start", "mix.wav", "--out", "song", "--sound", "smoother,wider,tighter"]);
    ok(t.path(), &["change", "song", "--sound", "louder=0.5"]);
    ok(t.path(), &["render", "mix.wav", "--recipe", "song/v1/recipes/0001.toml", "--out", "again"]);
    let file = |name: &str| std::fs::read(t.path().join(name)).unwrap();
    assert!(file("song/v1/audio/0001.wav") == file("again/audio/0001.wav"));
    let recipe = |v: &str| {
        let text = String::from_utf8(file(&format!("song/{v}/recipes/0001.toml"))).unwrap();
        lastfader::Recipe::from_toml(&text).unwrap()
    };
    let (first, second) = (recipe("v1"), recipe("v2"));
    assert!(!first.tame.ranges.is_empty() && first.width.side_gain_db > 0.0 && first.compressor.ratio == 1.2);
    assert!(
        first.tame == second.tame && first.width == second.width && first.compressor == second.compressor
    );
}

#[test]
fn too_much_deep_bass_is_offered_as_a_cut_and_not_made() {
    let t = tempfile::tempdir().unwrap();
    let song = fixtures::song(48_000, 42).slice(14 * 48_000, 20 * 48_000);
    let low = fixtures::tone(48_000, 28.0, -20.0, song.seconds());
    let both = song.samples().iter().zip(low.samples()).map(|(a, b)| a + b).collect();
    let mix = lastfader::Audio::new(48_000, both).unwrap();
    write_wav(&t.path().join("deep.wav"), &mix, Format::Pcm24, 1).unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    let cut = |out: &str| {
        let text = std::fs::read_to_string(t.path().join(out).join("recipes/0001.toml")).unwrap();
        lastfader::Recipe::from_toml(&text).unwrap().eq.low_cut_hz
    };
    let told = |v: &Value| v["warnings"].to_string().contains("deep bass");

    let v = ok(t.path(), &["start", "deep.wav", "--out", "a"]);
    assert!(told(&v) && cut("a/v1") == 0.0, "{v}");
    let text = v["warnings"].to_string();
    let hz = text.split("eq.low_cut_hz=").nth(1).unwrap().split('.').next().unwrap();
    let v =
        ok(t.path(), &["change", "a", "--set", "eq.enabled=true", "--set", &format!("eq.low_cut_hz={hz}")]);
    assert!(cut("a/v2") >= 20.0 && !v["warnings"].to_string().contains("biggest move"), "{v}");
    let v = ok(t.path(), &["change", "a", "--sound", "brighter"]);
    assert_eq!((cut("a/v3"), told(&v)), (cut("a/v2"), false), "it stays, and it's said once");

    // Nothing for an ordinary mix, for someone who wants more weight, or for a finished master.
    for (file, more) in [("mix.wav", None), ("deep.wav", Some(["--sound", "heavier"]))]
        .into_iter()
        .chain([("deep.wav", Some(["--starting-point", "mastered"]))])
    {
        let mut args = vec!["start", file, "--out", "b"];
        args.extend(more.iter().flatten());
        let v = ok(t.path(), &args);
        assert!(!told(&v) && cut("b/v1") == 0.0, "{args:?}: {v}");
        std::fs::remove_dir_all(t.path().join("b")).unwrap();
    }

    // A mix exported far too loud looks like a master, so what they say about it decides.
    let top = mix.sample_peak_db();
    let hot = mix.gained(9.0 - top).samples().iter().map(|s| s.clamp(-0.9999, 0.9999)).collect();
    let hot = lastfader::Audio::new(48_000, hot).unwrap();
    write_wav(&t.path().join("hot.wav"), &hot, Format::Pcm24, 1).unwrap();
    let v = ok(t.path(), &["start", "hot.wav", "--out", "c"]);
    let notes = v["warnings"].to_string();
    assert!(notes.contains("exported too loud") && told(&v), "{notes}");
    let v = ok(t.path(), &["start", "hot.wav", "--out", "d", "--starting-point", "mix"]);
    assert!(told(&v) && !v["warnings"].to_string().contains("looks mastered"), "{v}");
}

#[test]
fn a_reply_is_read_against_the_song() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    ok(t.path(), &["start", "mix.wav", "--out", "song", "--sound", "clearer", "--said", "it's muddy"]);
    let v = ok(t.path(), &["means", "better, but still a little muddy", "--song", "song"]);
    assert_eq!(
        (v["follow"].as_str(), v["moves"][0].as_str()),
        (Some("better"), Some("clearer=little")),
        "{v}"
    );
    // What it answers can be used as it is.
    ok(t.path(), &["change", "song", "--sound", v["moves"][0].as_str().unwrap()]);
    let v = ok(t.path(), &["means", "go back", "--song", "song"]);
    assert_eq!((v["from"].as_str(), v["moves"].as_array().unwrap().len()), (Some("v1"), 0), "{v}");
    // Every word it takes back is one that was used, so the program accepts that too.
    let v = ok(t.path(), &["means", "a bit too far", "--song", "song"]);
    assert_eq!(v["moves"][0], "clearer=back-little", "{v}");
    ok(t.path(), &["change", "song", "--sound", "clearer=back-little"]);
    // They chose an earlier one, so the next reply is about that.
    ok(t.path(), &["pick", "song", "v1"]);
    let v = ok(t.path(), &["means", "still the same", "--song", "song"]);
    assert_eq!((v["follow"].as_str(), v["moves"][0].as_str()), (Some("same"), Some("clearer")), "{v}");
    // A reply it knows is always answered, even when no wording is close.
    for said in ["did I go too far?", "you didn't go too far", "don't undo it", "the original is worse"] {
        for args in [&["means", said][..], &["means", said, "--song", "song"]] {
            let v = ok(t.path(), args);
            assert_eq!((v["follow"].as_str(), v["sure"].as_bool()), (Some("unsure"), Some(false)), "{v}");
            assert!(!v["because"].as_str().unwrap().is_empty(), "{v}");
        }
    }
    let (_, v) = run(t.path(), &["means", &"muddy ".repeat(500)]);
    assert_eq!(v["error"]["code"], "too_long", "{v}");
    // Half an answer isn't a sure one.
    let v = ok(t.path(), &["means", "it's muddy and the vibe is weird"]);
    assert_eq!((v["sure"].as_bool(), v["not_read"].as_array().unwrap().len()), (Some(false), 1), "{v}");
    // One familiar word in a story gets no move, but it still says which word that was.
    let v = ok(
        t.path(),
        &["means", "my aunt's loud kitchen, everyone talking over the radio while the soup burned"],
    );
    assert_eq!((v["moves"].as_array().unwrap().len(), v["understood"][0].as_str()), (0, Some("loud")), "{v}");
    // Both complaints are held up against the song.
    let v = ok(t.path(), &["means", "it's dull and too wide", "--song", "song"]);
    let heard: Vec<_> = v["song"]["meanings"].as_array().unwrap().iter().map(|m| &m["problem"]).collect();
    assert_eq!(heard.len(), 2, "{v}");
    // A mix has no versions to compare with, but its readings still count.
    assert!(ok(t.path(), &["means", "it's dull", "--song", "mix.wav"])["song"].is_object());
}

#[test]
fn after_a_pick_the_rest_of_the_reply_is_about_that_version() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "wider", "--said", "it's narrow"]);
    ok(d, &["change", "s", "--from", "v1", "--sound", "brighter", "--said", "it's dull"]);
    ok(d, &["change", "s", "--from", "v1", "--sound", "clearer", "--said", "it's dull"]);
    let means = |said: &str| ok(d, &["means", said, "--song", "s"]);
    let read = |v: &serde_json::Value| (v["from"].clone(), v["moves"].clone(), v["sure"].clone());
    let more = "number 1 is better, but it's still a bit dull";
    let before = means(more);
    ok(d, &["pick", "s", "v2", "--said", more]);
    // Before the pick it's a guess from the newest two. After it, both say v2 and what to do with it.
    let after = means(more);
    assert_eq!((&before["from"], &before["moves"]), (&after["from"], &after["moves"]), "{before} {after}");
    assert_eq!(read(&after), ("v2".into(), serde_json::json!(["brighter=little"]), true.into()), "{after}");
    // The newest one can't be number 1, so it asks. Nothing else in the song says which.
    ok(d, &["pick", "s", "v3"]);
    let v = means("number 1 is better");
    assert_eq!((v["from"].is_null(), v["sure"].as_bool()), (true, Some(false)), "{v}");
    assert_eq!(means("number 2 is better")["from"], "v3");
    // Once they go on, the pick is about an older pair.
    ok(d, &["change", "s", "--sound", "open"]);
    assert_eq!(means("it's dull")["because"], "Clearer wasn't enough.");
}

#[test]
fn a_word_can_be_taken_back_and_nobody_guesses_which_version_won() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "less-boxy"]);
    let recipe = |v: &str| {
        let text = std::fs::read_to_string(d.join(format!("s/{v}/recipes/0001.toml"))).unwrap();
        lastfader::Recipe::from_toml(&text).unwrap()
    };
    let cut = |v: &str| recipe(v).eq.bands[0].gain_db;
    // Part of it, then part of what's left.
    ok(d, &["change", "s", "--sound", "less-boxy=back,wider,tighter"]);
    ok(d, &["change", "s", "--sound", "less-boxy=back"]);
    assert!((cut("v2") - cut("v1") * 0.33).abs() < 0.011 && (cut("v3") - cut("v2") * 0.33).abs() < 0.011);
    // The other words, without touching the rest.
    ok(d, &["change", "s", "--sound", "wider=back-lot,tighter=back"]);
    let (was, now) = (recipe("v3"), recipe("v4"));
    assert!((now.width.side_gain_db - was.width.side_gain_db * 0.1).abs() < 0.011);
    assert!(now.compressor.ratio < 1.12 && now.compressor.ratio > 1.03 && now.eq == was.eq);
    let (_, v) = run(d, &["change", "s", "--sound", "airier=back"]);
    assert_eq!(v["error"]["code"], "word_not_used");

    // Two from the same place: the newest may be the one they turned down.
    let a = ok(d, &["change", "s", "--sound", "brighter"]);
    assert!(!a["warnings"].to_string().contains("almost the same"), "{a}");
    let b = ok(d, &["change", "s", "--from", "v4", "--set", "eq.less-boxy=-0.6", "--said", "hm"]);
    assert!(b["warnings"].to_string().contains("sounds almost the same as v4"), "{b}");
    assert_eq!(ok(d, &["status", "s"])["undecided"], serde_json::json!(["v5", "v6"]));
    for args in [vec!["finish", "s"], vec!["change", "s", "--sound", "darker"]] {
        let (code, v) = run(d, &args);
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("which_version")), "{v}");
    }
    // Once they've chosen, both start there, and a new session can see it.
    ok(d, &["pick", "s", "V5", "--said", "that's the one"]);
    let s = ok(d, &["status", "s"]);
    assert_eq!((&s["picked"]["version"], &s["undecided"]), (&"v5".into(), &serde_json::json!([])));
    assert_eq!(s["what_their_words_meant"][0]["turned_down"], true, "{s}");
    // One they like just as much wasn't turned down. Finishing keeps that too.
    let (_, v) = run(d, &["pick", "s", "v5", "--tie", "v9"]);
    assert_eq!(v["error"]["code"], "version_not_found");
    ok(d, &["pick", "s", "v5", "--tie", "V6", "--tie", "v5"]);
    let tied = || {
        let s = ok(d, &["status", "s"]);
        assert_eq!(
            (&s["picked"]["tie"], &s["undecided"]),
            (&serde_json::json!(["v6"]), &serde_json::json!([]))
        );
        assert_eq!(s["what_their_words_meant"][0].get("turned_down"), None, "{s}");
    };
    tied();
    assert_eq!(ok(d, &["finish", "s", "--version", "v5"])["version"], "v5");
    tied();
    assert_eq!(ok(d, &["change", "s", "--sound", "darker"])["version"]["from"], "v5");
    // They went on, so the old choice and the new version are both possible.
    let (_, v) = run(d, &["finish", "s"]);
    assert_eq!(v["error"]["code"], "which_version");
    assert_eq!(ok(d, &["finish", "s", "--version", "v7"])["version"], "v7");
    let s = ok(d, &["status", "s"]);
    assert_eq!((&s["picked"]["version"], &s["picked"]["said"]), (&"v7".into(), &serde_json::Value::Null));
}

#[test]
fn a_part_changes_its_tone_and_the_rest_stays() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let mix = fixtures::song(48_000, 42);
    write_wav(&d.join("mix.wav"), &mix, Format::Pcm24, 1).unwrap();
    let end = mix.seconds();
    let part = format!("{}-{}", end - 9.0, end - 3.0);
    let level = |v: &str, from: f64, seconds: f64| {
        let audio = lastfader::read_wav(&d.join(format!("s/{v}/audio/0001.wav"))).unwrap().0;
        lastfader::meter::loudness(&audio.slice((from * 48e3) as usize, (seconds * 48e3) as usize))
            .unwrap()
            .unwrap()
    };
    let moved = |v: &str, from: f64, seconds: f64| level(v, from, seconds) - level("v1", from, seconds);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let v2 = ok(d, &["change", "s", "--at", &part, "--sound", "warmer=lot"]);
    let kept = v2["part_moves"][0]["level_db"].as_f64().unwrap();
    assert!(kept < -0.3, "{v2}");
    let (rest, here) = (moved("v2", 0.0, end - 10.0), moved("v2", end - 9.0, 6.0));
    assert!(rest.abs() < 0.3 && here.abs() < 0.3, "{rest} {here}");
    // Taking it back takes the level along.
    let v3 = ok(d, &["change", "s", "--sound", "warmer=back"]);
    let left = v3["part_moves"][0]["level_db"].as_f64().unwrap();
    assert!((left / kept - 0.33).abs() < 0.12, "{kept} {left}");
    // Here the level is the point, so the rest gives way, and it says so.
    let v4 = ok(d, &["change", "s", "--from", "v1", "--at", "4", "--sound", "louder=3"]);
    assert!(v4["warnings"].to_string().contains("The rest of the song went down by"), "{v4}");
    // They hear the part that changed.
    let c = ok(d, &["compare", "s/v1", "s/v2", "--duration", "5", "--out", "c"]);
    let start = c["passage"]["start_seconds"].as_f64().unwrap();
    assert!(start > end - 13.0, "{c}");
}

#[test]
fn fuller_on_a_part_with_a_lot_of_bass_says_once_that_it_only_lifts_the_body() {
    use lastfader::dsp::{filtered, Biquad};
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let song = fixtures::song(48_000, 42).slice(14 * 48_000, 20 * 48_000);
    let mix = filtered(&song, &[Biquad::low_shelf(90.0, 12.0, 48_000)]);
    let mix = lastfader::Audio::new(48_000, mix.samples().iter().map(|s| s * 0.25).collect()).unwrap();
    write_wav(&d.join("mix.wav"), &mix, Format::Pcm24, 1).unwrap();
    // The first ten seconds, well before the part.
    let rest = |v: &str| {
        let audio = lastfader::read_wav(&d.join(format!("s/{v}/audio/0001.wav"))).unwrap().0;
        lastfader::meter::loudness(&audio.slice(0, 10 * 48_000)).unwrap().unwrap()
    };
    let says = |v: &Value| v["warnings"].to_string().contains("`fuller` only lifts the body");
    let offers_leaner = |v: &Value| v["warnings"].to_string().contains("`leaner`");
    let more = |v: &Value| v["part_moves"][0]["bands"][0]["gain_db"].as_f64().unwrap();
    let ask = ["change", "s", "--at", "0:12-0:18", "--sound", "fuller"];
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let v2 = ok(d, &ask);
    assert_eq!(v2["part_moves"][0]["bands"][0]["shape"], "bell", "{v2}");
    assert!(says(&v2), "{v2}");
    let v3 = ok(d, &ask);
    assert!(more(&v3) > more(&v2) && !says(&v3), "once is enough: {v3}");
    for v in ["v2", "v3"] {
        let moved = rest(v) - rest("v1");
        assert!(moved.abs() < 0.2, "{v}: {moved}");
    }
    // They've had less bass already, on that part or on the whole song.
    assert!(offers_leaner(&v2), "{v2}");
    for at in [&["--at", "0:12-0:18"][..], &[]] {
        let first = [&["change", "s", "--from", "v1", "--sound", "leaner=little"][..], at].concat();
        let from = ok(d, &first)["version"]["name"].as_str().unwrap().to_string();
        let v = ok(d, &[&ask[..], &["--from", &from]].concat());
        assert!(says(&v) && !offers_leaner(&v), "{v}");
    }
}

#[test]
fn a_word_is_taken_back_where_it_was_used() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    let recipe = |v: &str| {
        let text = std::fs::read_to_string(d.join("s").join(v).join("recipes/0001.toml")).unwrap();
        lastfader::Recipe::from_toml(&text).unwrap()
    };
    let here = |v: &str| recipe(v).rides.first().map_or(0.0, |r| r.bands[0].gain_db);
    let all = |v: &str| recipe(v).eq.bands.first().map_or(0.0, |b| b.gain_db);
    let near = |a: f64, b: f64| (a - b).abs() < 0.011;
    ok(d, &["start", "mix.wav", "--out", "s"]);
    ok(d, &["change", "s", "--at", "2", "--sound", "less-harsh"]);
    // It was only used on a part, so that's what they mean.
    let v3 = ok(d, &["change", "s", "--sound", "less-harsh=back"]);
    assert!(near(here("v3"), here("v2") * 0.33) && all("v3") == 0.0, "{} {}", here("v2"), here("v3"));
    assert!(v3["warnings"].to_string().contains("taken back on part 2 only"), "{v3}");
    assert_eq!(ok(d, &["status", "s"])["versions"][2]["at"][0], "2");
    // The same word on the whole song is a move of its own.
    ok(d, &["change", "s", "--from", "v2", "--sound", "less-harsh"]);
    assert!(all("v4") < -1.0 && here("v4") == here("v2"));
    ok(d, &["change", "s", "--from", "v4", "--sound", "less-harsh=back"]);
    assert!(near(all("v5"), all("v4") * 0.33) && here("v5") == here("v4"));
    ok(d, &["change", "s", "--from", "v4", "--at", "2", "--sound", "less-harsh=back"]);
    assert!(all("v6") == all("v4") && near(here("v6"), here("v4") * 0.33));
    // Two ways open, and one of them only differs on a part.
    let (_, v) = run(d, &["change", "s", "--sound", "less-harsh=back"]);
    assert_eq!(v["error"]["code"], "which_version");
    ok(d, &["pick", "s", "v6"]);
    let (_, v) = run(d, &["change", "s", "--sound", "less-harsh=back,brighter"]);
    assert_eq!(v["error"]["code"], "different_parts");
    let (_, v) = run(d, &["change", "s", "--at", "1", "--sound", "less-harsh=back"]);
    assert_eq!(v["error"]["code"], "word_not_used");
    ok(d, &["change", "s", "--sound", "less-harsh=back"]);
    assert!(all("v7") == all("v6") && here("v7") > here("v6"));
    // The level too, and a note when the moves on one part add up.
    ok(d, &["change", "s", "--at", "2", "--sound", "quieter=2"]);
    ok(d, &["change", "s", "--sound", "quieter=back"]);
    assert!(near(recipe("v9").rides[0].gain_db, -0.66) && here("v9") == here("v7"));
    let v10 = ok(d, &["change", "s", "--at", "2", "--sound", "less-harsh=3"]);
    assert!(v10["warnings"].to_string().contains("the EQ now cuts the bite"), "{v10}");
    assert!(v10["warnings"].to_string().contains("From 0:"), "{v10}");
    assert_eq!(v10["part_moves"][0]["bands"][0]["word"], "less-harsh");
    // Used more than once there: back above the version that wasn't enough, then most of what's left.
    ok(d, &["change", "s", "--sound", "less-harsh=back"]);
    assert!(
        near(here("v11"), here("v9") + 0.33 * (here("v10") - here("v9"))),
        "{} {}",
        here("v10"),
        here("v11")
    );
    ok(d, &["change", "s", "--sound", "less-harsh=back"]);
    assert!(here("v12") > here("v11") * 0.4 && all("v12") == all("v6") && all("v6") < -1.0);
    // Hardly anything is left there, so now it's about the use before it.
    let v13 = ok(d, &["change", "s", "--sound", "less-harsh=back"]);
    assert!(near(all("v13"), all("v6") * 0.33) && here("v13") == here("v12"));
    assert!(v13["warnings"].to_string().contains("taken back on the whole song"), "{v13}");
    let (_, v) = run(d, &["change", "s", "--at", "1", "--sound", "less-harsh=back"]);
    assert!(v["error"]["hint"].as_str().unwrap().contains("the whole song and on part 2"), "{v}");
}

#[test]
fn two_words_that_pull_against_each_other_say_what_is_left() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    let note = |v: &Value, what: &str| v["warnings"].to_string().contains(what);
    let words = |v: &Value| {
        let moves = v["tone_moves"].as_array().unwrap().clone();
        moves.iter().map(|b| b["word"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let v2 = ok(d, &["change", "s", "--from", "v1", "--sound", "forward", "--sound", "less-harsh"]);
    assert_eq!(words(&v2), ["forward", "less-harsh"], "{v2}");
    assert!(note(&v2, "forward and less-harsh pull against each other"), "{v2}");
    // On one part too, and in the first version.
    let v3 = ok(d, &["change", "s", "--from", "v1", "--at", "0:01-0:04", "--sound", "brighter,darker"]);
    assert!(note(&v3, "brighter and darker pull against each other"), "{v3}");
    let v1 = ok(d, &["start", "mix.wav", "--out", "t", "--sound", "wider,narrower"]);
    assert!(note(&v1, "wider and narrower turn the same setting opposite ways"), "{v1}");
    // One after another is an answer to what they heard.
    let v4 = ok(d, &["change", "s", "--from", "v1", "--sound", "forward"]);
    assert!(!note(&v4, "pull against"), "{v4}");
    let v5 = ok(d, &["change", "s", "--from", "v4", "--sound", "less-harsh"]);
    assert!(words(&v5) == ["forward"] && !note(&v5, "pull against"), "{v5}");
    let v6 = ok(d, &["change", "s", "--from", "v1", "--sound", "warmer,brighter"]);
    assert!(!note(&v6, "pull against"), "{v6}");
}

#[test]
fn taking_a_word_back_leaves_the_others_alone() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    let recipe = |v: &str| {
        let text = std::fs::read_to_string(d.join(format!("s/{v}/recipes/0001.toml"))).unwrap();
        lastfader::Recipe::from_toml(&text).unwrap()
    };
    let near = |a: f64, b: f64| (a - b).abs() < 0.02;
    // Written loosely, used twice, and with a number for another word on the same setting.
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "Less Boxy"]);
    let (_, v) = run(d, &["change", "s", "--from", "original", "--sound", "warmer=back"]);
    assert_eq!(v["error"]["code"], "nothing_to_take_back", "{v}");
    ok(d, &["change", "s", "--sound", "less-boxy,wider=1"]);
    ok(d, &["change", "s", "--sound", "narrower=3,brighter=1"]);
    ok(d, &["change", "s", "--sound", "less-boxy=back,wider=back"]);
    let (one, two, three, four) = (recipe("v1"), recipe("v2"), recipe("v3"), recipe("v4"));
    let cut = |r: &lastfader::Recipe| r.eq.bands[0].gain_db;
    assert!(
        cut(&two) < cut(&one) - 0.5 && near(cut(&four), cut(&two) - 0.67 * (cut(&two) - cut(&one))),
        "{} {}",
        cut(&two),
        cut(&four)
    );
    assert!(near(four.width.side_gain_db, three.width.side_gain_db - 0.67), "narrower stays");
    assert!(four.eq.high_shelf_gain_db == three.eq.high_shelf_gain_db, "brighter stays");
    // Too far again takes from all that's left, also with another word in between.
    ok(d, &["change", "s", "--sound", "forward=1"]);
    ok(d, &["change", "s", "--sound", "less-boxy=back"]);
    assert!(near(cut(&recipe("v6")), cut(&four) * 0.33), "{}", cut(&recipe("v6")));
    // Again and again goes toward nothing, and never past it.
    ok(d, &["change", "s", "--sound", "brighter=back-lot"]);
    ok(d, &["change", "s", "--sound", "brighter=back-lot"]);
    let high = |v: &str| recipe(v).eq.high_shelf_gain_db;
    assert!(near(high("v7"), high("v6") * 0.1) && (0.0..0.03).contains(&high("v8")), "{}", high("v8"));
}

#[test]
fn a_choice_outlives_other_versions() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let next =
        |from: &str, sound: &str| ok(d, &["change", "s", "--from", from, "--sound", sound, "--said", sound]);
    let down = |v: &str| {
        let s = ok(d, &["status", "s"]);
        let said = s["what_their_words_meant"].as_array().unwrap().clone();
        said.iter().any(|w| w["version"] == v && w["turned_down"] == true)
    };
    // Going on from one side of a branch doesn't settle it once they go back.
    next("v1", "brighter");
    next("v2", "wider");
    next("v1", "darker");
    let (_, e) = run(d, &["finish", "s"]);
    assert_eq!(e["error"]["code"], "which_version", "{e}");
    assert!(e["error"].to_string().contains("v3 and v4"), "{e}");
    // They liked an earlier one best, so what came after it was turned down.
    ok(d, &["pick", "s", "v2"]);
    assert!(down("v3") && down("v4") && !down("v2"));
    assert_eq!(ok(d, &["status", "s"])["findings"]["version"], "v2");
    // Another one for vinyl doesn't change the choice.
    let v = ok(d, &["finish", "s", "--version", "v4", "--for", "vinyl"]);
    assert!(v["warnings"].to_string().contains("They chose v2"), "{v}");
    assert_eq!(ok(d, &["finish", "s", "--for", "download"])["version"], "v2");
    // One they haven't heard yet isn't turned down, and nobody is sent to one that is.
    next("v1", "warmer");
    assert!(!down("v5"));
    let (_, e) = run(d, &["finish", "s"]);
    let hint = e["error"].to_string();
    assert!(hint.contains("--version v2") && !hint.contains("v4"), "{e}");
    // With both open, finishing one they'd passed over still doesn't make it the choice.
    ok(d, &["finish", "s", "--version", "v4", "--for", "download"]);
    assert_eq!(ok(d, &["status", "s"])["picked"]["version"], "v2");
    assert_eq!(run(d, &["finish", "s"]).1["error"]["code"], "which_version");
    let (_, e) = run(d, &["pick", "s", "original"]);
    assert_eq!(e["error"]["code"], "not_a_version");
}

#[test]
fn only_what_was_up_against_the_choice_was_turned_down() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--said", "dull"]);
    let next = |from: &str, sound: &str| {
        ok(d, &["change", "s", "--from", from, "--sound", sound, "--said", "dull"]);
    };
    // Nobody may ever have played v2.
    next("original", "clearer");
    next("v1", "brighter");
    next("v3", "brighter");
    next("v3", "wider");
    ok(d, &["pick", "s", "v4"]);
    let s = ok(d, &["status", "s"]);
    let how = |i: usize| {
        let words = &s["what_their_words_meant"][i];
        (words["turned_down"] == true, words["not_chosen"] == true)
    };
    let (down, unknown, chosen) = ((true, false), (false, true), (false, false));
    assert_eq!([0, 1, 2, 3, 4].map(how), [chosen, unknown, chosen, chosen, down], "{s}");
}

#[test]
fn how_much_louder_it_is_and_what_fades_in_mono_are_said() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    // Quiet, with so much at the sides that a lot of it goes on one speaker.
    let song = fixtures::song(48_000, 42).slice(14 * 48_000, 20 * 48_000);
    let wide = |s: &[f32]| {
        let (mid, side) = ((s[0] + s[1]) / 8.0, (s[0] - s[1]) * 0.7);
        [mid + side, mid - side]
    };
    let wide = song.samples().chunks_exact(2).flat_map(wide).collect();
    write_wav(&d.join("mix.wav"), &lastfader::Audio::new(48_000, wide).unwrap(), Format::Pcm24, 1).unwrap();
    let found = ok(d, &["analyze", "mix.wav"]);
    assert!(found["stands_out"].as_array().unwrap().iter().any(|f| f["kind"] == "mono"), "{found}");
    let mix = found["measured"]["integrated_lufs"].as_f64().unwrap();
    let v = ok(d, &["start", "mix.wav", "--out", "s"]);
    let louder = v["louder_than_mix_db"].as_f64().unwrap();
    assert!(louder >= 1.0 && (louder - v["loudness_lufs"].as_f64().unwrap() + mix).abs() < 0.11, "{louder}");
    let text = plain(d, &["start", "mix.wav", "--out", "s2"]);
    assert!(text.contains(&format!("It's {louder:.1} dB louder than the mix")), "{text}");
    // The file for social media has its own check for mono.
    let said = |to: &str| ok(d, &["finish", "s", "--for", to])["warnings"].to_string();
    assert!(said("streaming").contains("dB when played in mono") && !said("social").contains("in mono"));
}

#[test]
fn a_change_nobody_would_hear_names_one_they_would() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let note = |args: &[&str]| {
        let v = ok(d, args);
        let all = v["warnings"].as_array().unwrap().clone();
        all.iter().filter_map(|w| w.as_str()).find(|w| w.contains("almost the same")).map(str::to_string)
    };
    // After some of a word was taken back, asking for it again only lands in between.
    ok(d, &["change", "s", "--sound", "forward"]);
    ok(d, &["change", "s", "--sound", "forward=back-little"]);
    let said = note(&["change", "s", "--sound", "forward"]).expect("a note");
    let how = said.split('`').nth(1).unwrap();
    assert!(how.starts_with("--from v3 --set eq.forward="), "{said}");
    let args: Vec<&str> = ["change", "s"].into_iter().chain(how.split(' ')).collect();
    assert_eq!(note(&args), None, "{how}");
    // The same way as they were going.
    let said = note(&["change", "s", "--from", "v1", "--set", "eq.less-boxy=-0.4"]).expect("a note");
    assert!(said.contains("--from v1 --set eq.less-boxy=-"), "{said}");
}

#[test]
fn the_same_word_for_the_same_complaint_is_noticed_once() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "heavier", "--said", "it's way too lightweight"]);
    let noticed = |sound: &str, said: &str| {
        let v = ok(d, &["change", "s", "--sound", sound, "--said", said]);
        v["warnings"].to_string().contains("That's heavier 3 times for the same complaint")
    };
    assert!(!noticed("heavier", "still not enough low end"));
    assert!(!noticed("wider", "it's too narrow"));
    assert!(!noticed("heavier", "yes, more of that"), "that's no complaint");
    assert!(noticed("heavier", "better, but still not enough low end"));
    assert!(!noticed("heavier=0.5", "still not enough low end"), "they know by now");
    ok(d, &["start", "mix.wav", "--out", "dull", "--sound", "brighter", "--said", "it's dull"]);
    for _ in 0..3 {
        let v = ok(d, &["change", "dull", "--sound", "brighter", "--said", "still dull"]);
        assert!(!v["warnings"].to_string().contains("3 times"), "a dull song can need that many: {v}");
    }
}

#[test]
fn both_sides_of_a_branch_stay_open_once_they_go_back() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let next = |from: &str, sound: &str| {
        ok(d, &["change", "s", "--from", from, "--sound", sound]);
        ok(d, &["status", "s"])["undecided"].to_string()
    };
    assert_eq!(next("v1", "brighter"), "[]");
    assert_eq!(next("v1", "darker"), r#"["v2","v3"]"#);
    assert_eq!(next("v2", "wider"), "[]", "they went on from v2");
    assert_eq!(next("v3", "wider"), r#"["v4","v5"]"#, "and then back to v3");
    assert_eq!(next("v5", "fuller"), "[]", "and went on from there");
    assert_eq!(next("v1", "warmer"), r#"["v6","v7"]"#);
}

#[cfg(unix)]
#[test]
fn a_mix_can_come_through_a_pipe() {
    use std::io::Write;
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    let file = ok(t.path(), &["analyze", "mix.wav"]);
    let mut child = Command::new(env!("CARGO_BIN_EXE_lastfader"))
        .args(["analyze", "/dev/stdin", "--json"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&std::fs::read(t.path().join("mix.wav")).unwrap()).unwrap();
    let out = child.wait_with_output().unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!((&v["measured"], &v["format"]), (&file["measured"], &file["format"]), "{v}");
}

#[test]
fn a_version_that_comes_from_itself_is_refused() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    ok(t.path(), &["start", "mix.wav", "--out", "s"]);
    ok(t.path(), &["change", "s", "--sound", "warmer=1"]);
    let file = t.path().join("s/song.json");
    let good: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    // From itself, and from a later one that comes from it.
    for from in ["v1", "v2"] {
        let mut song = good.clone();
        song["versions"][0]["from"] = from.into();
        std::fs::write(&file, song.to_string()).unwrap();
        for args in [
            &["status", "s"][..],
            &["change", "s", "--sound", "wider=1"],
            &["finish", "s"],
            &["means", "go back", "--song", "s"],
        ] {
            let (code, v) = run(t.path(), args);
            assert_eq!((code, v["error"]["code"].as_str()), (2, Some("damaged_file")), "{v}");
            assert!(v["error"]["hint"].as_str().unwrap().contains("backup"));
        }
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut all: Vec<String> =
        std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
    all.sort();
    all
}

#[cfg(unix)]
#[test]
fn two_changes_at_once_are_both_kept() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    ok(t.path(), &["start", "mix.wav", "--out", "song"]);
    std::thread::scope(|s| {
        for word in ["warmer=1", "brighter=1"] {
            let dir = t.path();
            s.spawn(move || ok(dir, &["change", "song", "--from", "v1", "--sound", word, "--said", word]));
        }
    });
    let v = ok(t.path(), &["status", "song"]);
    assert_eq!((v["versions"].as_array().unwrap().len(), v["newest"].as_str()), (3, Some("v3")), "{v}");
}

#[cfg(unix)]
#[test]
fn stopped_commands_leave_nothing() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    // Two starts that were stopped, one of them early.
    std::fs::create_dir_all(t.path().join("song.partial-1/v1")).unwrap();
    std::fs::create_dir(t.path().join("song.partial-2")).unwrap();
    ok(t.path(), &["start", "mix.wav", "--out", "song"]);
    assert_eq!(names(t.path()), ["mix.wav", "song"]);

    // One change was stopped halfway, and one just before it was written down.
    let song = t.path().join("song");
    std::fs::create_dir_all(song.join("v2/audio")).unwrap();
    std::fs::create_dir_all(song.join("v3.partial-1/audio")).unwrap();
    std::fs::write(song.join("listen.partial-1"), "half").unwrap();
    // These only look like it. They're the musician's own.
    let own = ["listen.partial-", "mix.partial-+7", "mix.partial-bounce.wav", "song.partial-old idea.wav"];
    for name in own {
        std::fs::write(song.join(name), "mine").unwrap();
    }
    std::fs::create_dir(song.join("v3.partial-notes")).unwrap();
    assert_eq!(ok(t.path(), &["change", "song", "--sound", "airier=1"])["version"]["name"], "v3");
    let mut left = ["listen.html", "song.json", "v1", "v2", "v3", "v3.partial-notes"].to_vec();
    left.extend(own);
    left.sort();
    assert_eq!(names(&song), left);
}

#[test]
fn a_song_that_changed_in_the_meantime_is_not_saved_over() {
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    ok(t.path(), &["start", "mix.wav", "--out", "song"]);
    let song = t.path().join("song");
    let file = song.join("song.json");
    for (args, making) in [
        (&["change", "song", "--sound", "warmer=1"][..], "v2.partial-"),
        (&["finish", "song", "--for", "streaming"][..], "final.partial-"),
    ] {
        let theirs = std::fs::read_to_string(&file).unwrap().replace("\"title\": \"", "\"title\": \"New ");
        let (code, v) = std::thread::scope(|s| {
            let ours = s.spawn(|| run(t.path(), args));
            while !ours.is_finished() && !names(&song).iter().any(|n| n.starts_with(making)) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            std::fs::write(&file, &theirs).unwrap();
            ours.join().unwrap()
        });
        assert_eq!((code, v["error"]["code"].as_str()), (2, Some("song_changed")), "{v}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), theirs);
        assert_eq!(names(&song), ["listen.html", "song.json", "v1"]);
    }
}

#[cfg(unix)]
#[test]
fn a_broken_ffmpeg_never_stops_a_master() {
    use std::os::unix::fs::PermissionsExt;
    let t = tempfile::tempdir().unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    let list = "case \"$*\" in *-encoders*) echo ' A libvorbis'; echo ' A aac'; exit;; esac";
    // One that gives back 60% of the song hasn't checked it. The last one gives back all of it.
    let whole = std::fs::metadata(t.path().join("mix.wav")).unwrap().len() / 6 * 8;
    let some = format!("case \"$*\" in *-c:a*) cat;; *) head -c {};; esac", whole / 80 * 48);
    let programs = ["echo no >&2; exit 1", "cat > /dev/null", "exit", &some, "cat"];
    for (n, after) in programs.iter().enumerate() {
        let program = t.path().join("ffmpeg");
        std::fs::write(&program, format!("#!/bin/sh\n{list}\n{after}\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let song = format!("song{n}");
        for args in [&["start", "mix.wav", "--out", &song][..], &["finish", &song]] {
            let out = Command::new(env!("CARGO_BIN_EXE_lastfader"))
                .current_dir(t.path())
                .env("LASTFADER_FFMPEG", &program)
                .args(args)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(out.status.success(), "{after}: {text}");
            let unchecked = args[0] == "finish" && *after != "cat";
            assert_eq!(text.contains("Lossy copies weren't checked"), unchecked, "{after}: {text}");
        }
    }
}

#[test]
fn odd_requests_and_damaged_songs_get_plain_answers() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let music = fixtures::song(48_000, 42).slice(14 * 48_000, 12 * 48_000);
    let long = music.with_frames(30 * 48_000);
    write_wav(&d.join("mix.wav"), &long, Format::Pcm24, 1).unwrap();
    ok(d, &["start", "mix.wav", "--out", "song", "--title", "...untitled"]);
    let v = ok(d, &["status", "song"]);
    let last = v["sections"].as_array().unwrap().last().unwrap()["start_seconds"].as_f64().unwrap();
    assert!(last >= 12.0, "the silence is a part of its own: {v}");
    // Trimming takes away the whole last part.
    let v = ok(d, &["finish", "song", "--trim-silence"]);
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    assert_eq!(v["files"][0]["file"], "untitled-streaming.wav", "not a hidden file");

    let v = ok(
        d,
        &["change", "song", "--sound", "louder=1", "--said", "- more of this", "--at", "0:02\u{2013}0:06"],
    );
    assert_eq!(v["version"]["said"], "- more of this");
    let (code, v) = run(d, &["change", "song", "--sound", "quieter=1", "--at", "2-9"]);
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("bad_place")), "there is no section 9: {v}");

    // The same word until there's no more of it.
    let more = || run(d, &["change", "song", "--sound", "brighter=3"]);
    let (code, v) = (0..8).map(|_| more()).find(|(code, _)| *code != 0).expect("it stops somewhere");
    let says = v["error"]["message"].as_str().unwrap();
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("too_far")), "{v}");
    assert!(says.starts_with("brighter can't go"), "{says}");

    let file = d.join("song/song.json");
    let good: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    for (field, bad, says) in [
        ("versions", serde_json::json!([]), "damaged_file"),
        ("sections", serde_json::json!([]), "damaged_file"),
        ("destinations", serde_json::json!([]), "damaged_file"),
        ("schema_version", serde_json::json!(99), "newer_song"),
    ] {
        let mut song = good.clone();
        song[field] = bad;
        std::fs::write(&file, song.to_string()).unwrap();
        for command in ["status", "listen", "finish"] {
            let (code, v) = run(d, &[command, "song"]);
            assert_eq!((code, v["error"]["code"].as_str()), (2, Some(says)), "{command}, {field}: {v}");
        }
    }
}

#[test]
fn a_song_that_moves_with_its_mix_carries_on() {
    let t = tempfile::tempdir().unwrap();
    let (old, new) = (t.path().join("old"), t.path().join("new"));
    std::fs::create_dir(&old).unwrap();
    save_mix(&old.join("mix.wav"), 48_000);
    std::fs::copy(old.join("mix.wav"), old.join("mine.wav")).unwrap();
    ok(&old, &["start", "mix.wav", "--out", "song", "--my-master", "mine.wav"]);
    std::fs::rename(&old, &new).unwrap();
    assert_eq!(ok(&new, &["status", "song"])["original_found"], true);
    ok(&new, &["change", "song", "--sound", "warmer=1"]);
    ok(&new.join("song"), &["finish", "."]);

    // Without it, the way out is in the hint.
    std::fs::rename(new.join("mix.wav"), t.path().join("mix.wav")).unwrap();
    assert_eq!(ok(&new, &["status", "song"])["original_found"], false);
    for (code, before) in [("original_missing", false), ("original_changed", true)] {
        if before {
            std::fs::write(new.join("mix.wav"), "a newer export").unwrap();
        }
        let (exit, v) = run(&new, &["change", "song", "--sound", "airier=1"]);
        let hint = v["error"]["hint"].as_str().unwrap();
        assert_eq!((exit, v["error"]["code"].as_str()), (2, Some(code)));
        assert!(hint.contains("Put the one from the start in") && !hint.contains("--input"), "{hint}");
    }
}

#[test]
fn a_second_try_settles_nothing_and_a_choice_isnt_passed_over() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let next = |from: &str, sound: &str| {
        ok(d, &["change", "s", "--from", from, "--sound", sound]);
        ok(d, &["status", "s"])["undecided"].to_string()
    };
    next("v1", "brighter");
    next("v1", "darker");
    next("v2", "wider");
    assert_eq!(next("v3", "wider"), r#"["v4","v5"]"#);
    assert_eq!(next("v3", "narrower"), r#"["v4","v5","v6"]"#, "another try from v3 says nothing about v4");
    // Something came after the one they chose, and they turned it down. A newer one from elsewhere
    // doesn't replace their choice.
    ok(d, &["pick", "s", "v3"]);
    assert_eq!(next("v1", "warmer"), r#"["v3","v7"]"#);
    let (_, e) = run(d, &["change", "s", "--sound", "punchier"]);
    assert_eq!(e["error"]["code"], "which_version", "{e}");
    assert!(e["error"]["hint"].as_str().unwrap().contains("--from v3"), "{e}");
    assert_eq!(next("v3", "punchier"), "[]", "now they've gone on from it");
    // The same when they'd gone on from another one before they chose it.
    ok(d, &["pick", "s", "v4"]);
    assert_eq!(next("v1", "fuller"), r#"["v4","v9"]"#);
}

#[test]
fn finishing_again_says_what_is_the_same_and_what_was_saved() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--for", "download"]);
    ok(d, &["change", "s", "--sound", "brighter"]);
    ok(d, &["pick", "s", "v2"]);
    let first = ok(d, &["finish", "s"]);
    // This mix is cut out of a longer song, and it's said once more here.
    let warned = first["warnings"].as_array().unwrap();
    assert_eq!(warned.len(), 1, "{first}");
    assert!(warned[0].as_str().unwrap().starts_with("The music is still playing"));
    let again = ok(d, &["finish", "s"]);
    assert!(
        again["warnings"].to_string().contains("Nothing has changed since final, so this file is already"),
        "{again}"
    );
    assert_eq!((&again["run_dir"], &again["files"]), (&first["run_dir"], &first["files"]));
    assert!(plain(d, &["finish", "s"]).ends_with("Already in s/final\n"));
    assert_eq!(names(&d.join("s")), ["final", "listen.html", "song.json", "v1", "v2"]);
    assert_eq!(ok(d, &["status", "s"])["finished"].as_array().unwrap().len(), 1);
    // A file that isn't what we made isn't the same.
    let made = d.join("s/final").join(first["files"][0]["file"].as_str().unwrap());
    let mut bytes = std::fs::read(&made).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    std::fs::write(&made, bytes).unwrap();
    assert_eq!(ok(d, &["finish", "s"])["run_dir"], "s/final-2");
    // With the old files gone, there's nothing to be the same as, even if the rest of the folder is there.
    for folder in ["final", "final-2"] {
        for file in std::fs::read_dir(d.join("s").join(folder)).unwrap().map(|f| f.unwrap().path()) {
            if file.extension().is_some_and(|e| e == "wav") {
                std::fs::remove_file(file).unwrap();
            }
        }
    }
    let gone = ok(d, &["finish", "s"]);
    assert!(!gone["warnings"].to_string().contains("Nothing has changed"), "{gone}");
    for folder in ["final", "final-2", "final-3"] {
        std::fs::remove_dir_all(d.join("s").join(folder)).unwrap();
    }
    let new = ok(d, &["finish", "s"]);
    assert!(!new["warnings"].to_string().contains("Nothing has changed"), "{new}");
    // Another version isn't the same, and finishing a newer one makes it the choice.
    ok(d, &["change", "s", "--sound", "darker"]);
    let other = ok(d, &["finish", "s", "--version", "v3"])["warnings"].to_string();
    assert!(other.contains("They'd chosen v2. Now v3 is saved") && !other.contains("Nothing"), "{other}");
    assert_eq!(ok(d, &["status", "s"])["picked"]["version"], "v3");
}

#[test]
fn finishing_again_keeps_the_newest_checks() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let finish = |places, minutes| {
        ok(d, &["finish", "s", "--version", "v1", "--for", places, "--side-minutes", minutes])
    };
    let (first, again) = (finish("streaming,vinyl", "12"), finish("vinyl", "30"));
    assert_eq!(first["run_dir"], again["run_dir"]);
    assert_ne!(first["files"][1], again["files"][0], "a side this long has to be quieter");
    let saved = std::fs::read_to_string(d.join("s/final/result.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        saved["files"],
        serde_json::json!([first["files"][0], again["files"][0]]),
        "streaming keeps its checks"
    );
}

#[test]
fn a_change_too_small_to_hear_names_the_next_size() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--for", "download"]);
    ok(d, &["change", "s", "--sound", "tighter=little"]);
    for (first, then) in [("tighter=some", "tighter=lot"), ("punchier=0.5", "punchier=2")] {
        let made = ok(d, &["change", "s", "--from", "v1", "--sound", first])["warnings"].to_string();
        assert!(made.contains("almost the same") && made.contains(&format!("--sound {then}`")), "{made}");
    }
}

#[test]
fn every_change_to_smoother_is_listed() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "smoother"]);
    let v = ok(d, &["change", "s", "--sound", "smoother=back"]);
    let changes = v["changes"].as_array().unwrap();
    let ranges = changes.iter().find(|c| c["setting"] == "tame.ranges").expect("what was taken back");
    let sum = |v: &Value| v.as_array().unwrap().iter().map(|r| r.as_f64().unwrap()).sum::<f64>();
    assert!(sum(&ranges["to"]) < sum(&ranges["from"]) * 0.5, "{ranges}");
}

/// Runs a command without `--json` and returns what it printed.
fn plain(dir: &Path, args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_lastfader")).current_dir(dir).args(args).output().unwrap();
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn the_short_output_has_what_an_agent_needs() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    let v1 = plain(d, &["start", "mix.wav", "--out", "s", "--sound", "less-boxy"]);
    assert!(v1.contains("Audio: s/v1/audio/0001.wav") && v1.contains("The limiter is"), "{v1}");
    let set = ["--set", "eq.high_shelf_hz=2500", "--set", "eq.high_shelf_gain_db=-2"];
    let v2 = plain(d, &["change", "s", set[0], set[1], set[2], set[3]]);
    let filters = v2.lines().find(|l| l.contains("Filters now")).unwrap();
    assert!(filters.contains("less-boxy -") && filters.contains("high_shelf -2.0 dB at 2500 Hz"), "{v2}");
    let f = plain(d, &["finish", "s", "--for", "streaming,vinyl"]);
    let tell: Vec<&str> = f.lines().filter(|l| l.contains("Tell them: ")).collect();
    assert!(tell.len() == 2 && tell[0].contains("next to a song you like"), "{f}");
}

#[test]
fn the_note_on_big_moves_comes_in_full_once() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let to = |db: &str| {
        let set = format!("eq.high_shelf_gain_db={db}");
        let v = ok(d, &["change", "s", "--from", "v1", "--set", "eq.enabled=true", "--set", &set]);
        let notes = v["warnings"].as_array().unwrap().clone();
        notes.iter().filter_map(|n| n.as_str()).find(|n| n.contains("The EQ now")).map(String::from)
    };
    assert_eq!(to("3"), None);
    assert!(to("5").unwrap().contains("biggest move we've found"));
    assert_eq!((to("5"), to("6.5")), (None, None), "they know, and it hasn't grown much");
    let later = to("8").unwrap();
    assert!(later.contains("The EQ now lifts the air by up to") && !later.contains("biggest"), "{later}");
}

#[test]
fn the_note_on_big_moves_names_the_place_that_goes_furthest() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let note = |args: &[&str]| {
        let v = ok(d, &[&["change", "s"], args].concat());
        let notes = v["warnings"].as_array().unwrap().clone();
        let about = notes.iter().filter_map(|n| n.as_str()).find(|n| n.contains("he EQ now "));
        about.unwrap_or("").to_string()
    };
    let (first, second) = ("0:02-0:06", "0:12-0:18");
    // One change takes two parts past the line, and the second one goes further.
    assert_eq!(note(&["--at", first, "--sound", "brighter=2"]), "");
    assert_eq!(note(&["--at", second, "--sound", "brighter=3"]), "");
    let both = note(&["--sound", "brighter=3"]);
    assert!(
        both.starts_with("From 0:12 to 0:18, the EQ now lifts") && both.contains("biggest move"),
        "{both}"
    );
    // Now the whole song goes past it as well, and that part still goes further.
    assert_eq!(note(&["--from", "v1", "--sound", "brighter=3"]), "");
    assert_eq!(note(&["--from", "v5", "--at", second, "--sound", "brighter=3"]), "", "they know that part");
    let more = note(&["--from", "v6", "--sound", "brighter=3"]);
    assert!(more.starts_with("From 0:12 to 0:18, the EQ now lifts") && !more.contains("biggest"), "{more}");
    assert_eq!(note(&["--from", "v7", "--sound", "warmer=0.5"]), "", "once is enough");
}

/// A song with a steady tone in it, so a cut there makes everything else stand out.
fn save_heavy_mix(path: &Path, hz: f64) {
    let song = fixtures::song(48_000, 42).slice(14 * 48_000, 12 * 48_000);
    let tone = fixtures::tone(48_000, hz, -24.0, song.seconds());
    let both = song.samples().iter().zip(tone.samples()).map(|(a, b)| a * 0.5 + b).collect();
    write_wav(path, &lastfader::Audio::new(48_000, both).unwrap(), Format::Pcm24, 1).unwrap();
}

/// Makes a version, and gives its note on side effects, if there is one.
fn side_note(d: &Path, from: &str, sound: &str) -> String {
    let v = ok(d, &["change", "s", "--from", from, "--sound", sound]);
    let notes = v["warnings"].as_array().unwrap().clone();
    let mut about = notes.iter().filter_map(|n| n.as_str()).filter(|n| n.contains("at the same volume"));
    about.next().unwrap_or("").to_string()
}

#[test]
fn what_a_cut_brings_up_is_said_once() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_heavy_mix(&d.join("mix.wav"), 480.0);
    ok(d, &["start", "mix.wav", "--out", "s"]);
    let one = side_note(d, "v1", "less-boxy");
    assert!(one.starts_with("Side effect of less-boxy: at the same volume, nearly everything else"), "{one}");
    assert!(
        one.contains("louder than in v1") && one.ends_with("ease less-boxy.") && one.len() < 160,
        "{one}"
    );
    assert_eq!(side_note(d, "v2", "brighter=little"), "", "once is enough");
    // Small cuts that each say nothing can add up.
    assert_eq!(side_note(d, "v1", "less-boxy=little"), "");
    let sum = side_note(d, "v4", "clearer=little");
    assert!(sum.starts_with("The cuts add up, and clearer was the last: "), "{sum}");
    assert!(sum.contains("than in the mix") && sum.ends_with("ease clearer."), "{sum}");
}

#[test]
fn a_new_complaint_about_what_we_did_says_so() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_heavy_mix(&d.join("mix.wav"), 480.0);
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "less-boxy=lot"]);
    let because = |said: &str| {
        let v = ok(d, &["means", said, "--song", "s"]);
        assert_eq!(v["follow"], "new", "{v}");
        v["because"].as_str().unwrap().to_string()
    };
    let bright = because("it's too bright");
    assert!(bright.contains("Some of that is ours: at the same volume, the sizzle and air are "), "{bright}");
    assert!(bright.ends_with(" dB louder in v1 than in the mix."), "{bright}");
    // The cut made the highs louder, so it's no reason for a dull song.
    assert!(!because("it's dull").contains("ours"));
}

#[test]
fn a_side_effect_is_blamed_on_a_word_that_can_undo_it() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_heavy_mix(&d.join("mix.wav"), 200.0);
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "warmer=lot"]);
    // This works by taking back most of what warmer did, so easing warmer would only make it worse.
    let note = side_note(d, "v1", "clearer=lot");
    assert!(note.starts_with("Side effect of clearer: ") && note.ends_with("ease clearer."), "{note}");
    ok(d, &["change", "s", "--from", "v2", "--sound", "clearer=back"]);
    let air = |v: &str| {
        let heard = std::fs::read(d.join("s").join(v).join("heard.json")).unwrap();
        let heard: Value = serde_json::from_slice(&heard).unwrap();
        heard["this"]["overall"]["ranges_db"][6].as_f64().unwrap()
    };
    assert!(air("v2") > air("v1") + 0.9 && air("v3") < air("v2") - 0.5, "easing it brings the air back");
}

#[test]
fn taking_a_word_back_has_no_side_effect() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_heavy_mix(&d.join("mix.wav"), 480.0);
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "less-boxy"]);
    ok(d, &["change", "s", "--sound", "less-boxy"]);
    assert_eq!(side_note(d, "v2", "less-boxy=back"), "");
    assert_eq!(side_note(d, "v2", "less-boxy=back-little,clearer=lot"), "");
}

/// Runs with another FFmpeg.
fn run_with(ffmpeg: &Path, dir: &Path, args: &[&str]) -> (i32, Value) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lastfader"));
    let out = c.current_dir(dir).env("LASTFADER_FFMPEG", ffmpeg).args(args).arg("--json").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    (out.status.code().unwrap(), serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}")))
}

#[cfg(unix)]
#[test]
fn a_file_that_still_clips_says_why_it_stopped_there() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    // A lossy copy that's too loud, however far the file is turned down.
    let loud: Vec<u8> = std::iter::repeat_n(1.3f32.to_le_bytes(), 20 * 48_000 * 2).flatten().collect();
    std::fs::write(d.join("loud"), loud).unwrap();
    let list = "case \"$*\" in *-encoders*) echo ' A libvorbis'; echo ' A aac'; exit;; esac";
    let ffmpeg = d.join("pretend");
    script(&ffmpeg, &format!("{list}\ncat > /dev/null\ncat '{}/loud'", d.display()));
    ok(d, &["start", "mix.wav", "--out", "s", "--sound", "quieter=3"]);
    let (_, v) = run_with(&ffmpeg, d, &["finish", "s"]);
    let checks = v["files"][0]["checks"].to_string();
    assert!(checks.contains("so it doesn't distort when an app makes a smaller copy"), "{checks}");
    assert!(
        checks.contains(
            "The worst copy still goes 3.3 dB too high. It stopped there because its peaks are at -2"
        ),
        "{checks}"
    );
}

/// The start of a FLAC, which says how long it is.
fn flac(frames: u64) -> Vec<u8> {
    let mut b = b"fLaC\0\0\0\x22".to_vec();
    b.extend([0; 13]);
    b.extend(frames.to_be_bytes()[3..].iter());
    b.extend([0; 99]);
    b
}

#[test]
fn without_ffmpeg_other_files_get_a_way_out() {
    let t = tempfile::tempdir().unwrap();
    let none = t.path().join("nothing");
    let files: [(&str, &str, Vec<u8>); 7] = [
        ("a.flac", "a FLAC file", flac(1000)),
        ("a.mp3", "an MP3 file", b"\xFF\xFB\x90\x64 and so on".to_vec()),
        ("tagged.mp3", "an MP3 file", b"ID3\x03\0\0\0\0\0\x02..\xFF\xFB\x90\x64 and so on".to_vec()),
        ("a.m4a", "an M4A file", b"\0\0\0\x1Cftypm4a and so on".to_vec()),
        ("a.ogg", "an Ogg file", b"OggS\0 and so on and on".to_vec()),
        ("a.aac", "an AAC file", b"\xFF\xF1\x50\x80 and so on".to_vec()),
        // What it's called doesn't matter.
        ("wrong.wav", "a FLAC file", flac(1000)),
    ];
    for (name, is, bytes) in &files {
        std::fs::write(t.path().join(name), bytes).unwrap();
        for args in [&["analyze", name][..], &["start", name, "--out", "song"]] {
            let (code, v) = run_with(&none, t.path(), args);
            let (message, hint) = (v["error"]["message"].as_str(), v["error"]["hint"].as_str());
            assert_eq!((code, v["error"]["code"].as_str()), (2, Some("needs_ffmpeg")), "{v}");
            assert!(message.unwrap().starts_with(&format!("{name} is {is}")), "{v}");
            // Exporting a WAV comes first. FFmpeg is only the other way.
            let (export, install) = (hint.unwrap().find("export a stereo WAV"), hint.unwrap().find("FFmpeg"));
            assert!(export.is_some() && export < install, "{v}");
        }
    }
    assert_eq!(std::fs::read_dir(t.path()).unwrap().count(), files.len(), "nothing is left behind");
    save_mix(&t.path().join("wav.mp3"), 48_000);
    let (code, v) = run_with(&none, t.path(), &["start", "wav.mp3", "--out", "song"]);
    assert_eq!((code, &v["converted"]), (0, &Value::Null), "{v}");
    assert!(!t.path().join("song/mix.wav").exists(), "a WAV is used where it is");
}

/// An FFmpeg that says `about` for any file and gives `wav` as its audio, wherever it's asked to.
#[cfg(unix)]
fn pretend(dir: &Path, about: &str, wav: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let program = dir.join("pretend");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{0}/asked'\nfor last; do :; done\ncase \"$*\" in\n*pcm_*) case \"$last\" in file:*) exec > \"${{last#file:}}\";; esac; cat '{0}/{wav}';;\n*) printf '%s\\n' '{about}' >&2; exit 1;;\nesac\n",
        dir.display()
    );
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

#[test]
#[cfg(unix)]
fn a_flac_becomes_the_songs_own_wav() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("made.wav"), 48_000);
    let about = "  Duration: 00:00:20.00, start: 0.000000, bitrate: 1538 kb/s\n  Stream #0:0: Audio: flac, 48000 Hz, stereo, s32 (24 bit)";
    let ffmpeg = pretend(d, about, "made.wav");
    // A name that FFmpeg would take for a place on the network.
    let name = "http:my song.flac";
    std::fs::write(d.join(name), flac(20 * 48_000)).unwrap();
    let args = ["start", name, "--out", "song", "--my-master", name, "--sound", "warmer"];
    let (code, v) = run_with(&ffmpeg, d, &args);
    assert_eq!(code, 0, "{v}");
    assert_eq!((&v["converted"]["from"], &v["converted"]["lossless"]), (&name.into(), &true.into()), "{v}");
    assert_eq!(v["title"], "http:my song");
    let asked = std::fs::read_to_string(d.join("asked")).unwrap();
    // On a Mac, the way to the temporary folder goes through a link.
    let real = d.canonicalize().unwrap();
    for line in asked.lines() {
        let from = format!("-protocol_whitelist file -f flac -i file:{}", real.join(name).display());
        assert!(line.contains(&from), "{line}");
    }
    assert!(asked.contains("pcm_s24le"), "all 24 bits are kept: {asked}");
    let made = std::fs::read(d.join("made.wav")).unwrap();
    for file in ["song/mix.wav", "song/my-master.wav"] {
        assert!(std::fs::read(d.join(file)).unwrap() == made, "{file}");
    }

    // The song doesn't need the FLAC or FFmpeg any more, wherever it goes.
    std::fs::remove_file(d.join(name)).unwrap();
    std::fs::create_dir(d.join("away")).unwrap();
    std::fs::rename(d.join("song"), d.join("away/song")).unwrap();
    let nothing = d.join("nothing");
    let again = |args: &[&str]| {
        let (code, v) = run_with(&nothing, d, args);
        assert_eq!(code, 0, "{args:?}: {v}");
        v
    };
    again(&["change", "away/song", "--sound", "airier=1"]);
    again(&["compare", "away/song/v1", "--include-original", "--out", "page"]);
    let v = again(&["status", "away/song"]);
    assert_eq!((&v["original_found"], &v["original_made_from"]), (&true.into(), &name.into()));
    // And it sounds the same as one made from that WAV.
    again(&["start", "made.wav", "--out", "plain", "--my-master", "made.wav", "--sound", "warmer"]);
    let v1 = |song: &str| std::fs::read(d.join(song).join("v1/audio/0001.wav")).unwrap();
    assert!(v1("away/song") == v1("plain"));

    // One that only opens halfway isn't used, and leaves nothing.
    std::fs::write(d.join("half.flac"), flac(40 * 48_000)).unwrap();
    let (code, v) = run_with(&ffmpeg, d, &["start", "half.flac", "--out", "half"]);
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("unreadable_audio")), "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("50% of the audio is missing"), "{v}");
    let left =
        std::fs::read_dir(d).unwrap().flatten().any(|f| f.file_name().to_string_lossy().starts_with("half."));
    assert!(left && !d.join("half").exists() && std::fs::read_dir(d).unwrap().count() == 7, "only half.flac");
}

#[test]
#[cfg(unix)]
fn a_lossy_file_is_opened_and_said_once() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("made.wav"), 48_000);
    std::fs::write(d.join("a.mp3"), b"\xFF\xFB\x90\x64 and so on").unwrap();
    // With and without the tag that says how much silence the encoder added.
    for (start, notes) in [("0.023021", 0), ("0.000000", 1)] {
        let about = format!("  Duration: 00:00:20.02, start: {start}, bitrate: 320 kb/s\n  Stream #0:0: Audio: mp3, 48000 Hz, stereo, fltp, 320 kb/s\n  Stream #0:1: Video: png, rgb24(pc), 300x300, 90k tbr (attached pic)");
        let ffmpeg = pretend(d, &about, "made.wav");
        let (code, v) = run_with(&ffmpeg, d, &["analyze", "a.mp3"]);
        assert_eq!(code, 0, "{v}");
        let lossy = v["faults"].as_array().unwrap().iter().filter(|f| f["fault"] == "lossy copy").count();
        assert_eq!(lossy, 1, "{v}");
        let said = v["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|w| w.as_str().unwrap().contains("silence was added"));
        assert_eq!(said.count(), notes, "{v}");
    }
}

/// Only where there is one. GitHub's machines may not have it.
#[test]
fn a_real_ffmpeg_gives_back_every_sample() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    let encode = |name: &str, args: &[&str]| {
        let mut c = Command::new("ffmpeg");
        c.current_dir(d).args(["-nostdin", "-v", "error", "-i", "mix.wav"]).args(args).arg(name);
        c.status().is_ok_and(|s| s.success())
    };
    let mix = lastfader::read_wav(&d.join("mix.wav")).unwrap().0;
    for (name, args, lossless) in [
        ("a.flac", &["-sample_fmt", "s32"][..], true),
        ("a.m4a", &["-c:a", "alac", "-sample_fmt", "s32p"], true),
        ("b.m4a", &["-c:a", "aac", "-b:a", "256k"], false),
        ("a.mp3", &["-c:a", "libmp3lame", "-b:a", "320k"], false),
        ("a.ogg", &["-c:a", "libvorbis", "-q:a", "8"], false),
    ] {
        if !encode(name, args) {
            eprintln!("No FFmpeg that can make {name}, so it wasn't checked.");
            continue;
        }
        let out = name.replace('.', "-");
        let v = ok(d, &["start", name, "--out", &out]);
        assert_eq!(v["converted"]["lossless"], lossless, "{v}");
        let back = lastfader::read_wav(&d.join(&out).join("mix.wav")).unwrap().0;
        if lossless {
            assert!(back == mix, "{name}");
        } else {
            // It starts at the same moment, and is less than one block of the format longer.
            let off = lastfader::relate::relate(&mix, &back).starts_later_seconds;
            let more = back.frames() as i64 - mix.frames() as i64;
            assert!(off.abs() < 0.002 && (0..2048).contains(&more), "{name}: {off} s, {more} samples");
        }
    }
}

/// An AIFF by its parts. `kind` makes it the newer sort, which can hold other samples.
fn aiff(kind: Option<&[u8; 4]>, channels: u16, frames: u32, bits: u16, data: &[u8]) -> Vec<u8> {
    let part = |name: &[u8; 4], b: &[u8]| {
        let mut p = [&name[..], &(b.len() as u32).to_be_bytes(), b].concat();
        p.resize(p.len().next_multiple_of(2), 0);
        p
    };
    // 48000 with 80 bits.
    let rate = [0x40, 0x0E, 0xBB, 0x80, 0, 0, 0, 0, 0, 0];
    let mut about = [&channels.to_be_bytes()[..], &frames.to_be_bytes(), &bits.to_be_bytes(), &rate].concat();
    about.extend(kind.iter().flat_map(|k| [&k[..], b"\x02ab\0"].concat()));
    let sound = [&[0; 8], data].concat();
    let form = if kind.is_some() { b"AIFC" } else { b"AIFF" };
    let parts =
        [part(b"NAME", b"odd"), part(b"COMM", &about), part(b"SSND", &sound), part(b"ID3 ", &[9; 40])];
    part(b"FORM", &[&form[..], &parts.concat()].concat())
}

#[test]
fn an_aiff_opens_without_ffmpeg() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    let mix = std::fs::read(d.join("mix.wav")).unwrap();
    let (audio, _) = lastfader::read_wav(&d.join("mix.wav")).unwrap();
    let n = audio.frames() as u32;
    let turn =
        |b: &[u8], size| b.chunks_exact(size).flat_map(|s| s.iter().rev().copied()).collect::<Vec<_>>();
    let pcm = &mix[44..];
    let float: Vec<u8> = audio.samples().iter().flat_map(|s| s.to_be_bytes()).collect();
    let double: Vec<u8> = audio.samples().iter().flat_map(|s| (*s as f64).to_be_bytes()).collect();
    // With four bytes for 24 bits, the last one is empty.
    let four: Vec<u8> = pcm.chunks_exact(3).flat_map(|s| [s[2], s[1], s[0], 0]).collect();
    let good = [
        ("a.aiff", aiff(None, 2, n, 24, &turn(pcm, 3))),
        ("called.wav", aiff(None, 2, n, 24, &turn(pcm, 3))),
        ("32.aif", aiff(None, 2, n, 32, &four)),
        ("little.aifc", aiff(Some(b"sowt"), 2, n, 24, pcm)),
        ("float.aiff", aiff(Some(b"fl32"), 2, n, 32, &float)),
        ("double.aiff", aiff(Some(b"fl64"), 2, n, 64, &double)),
    ];
    let none = d.join("nothing");
    for (name, bytes) in &good {
        std::fs::write(d.join(name), bytes).unwrap();
        let (code, v) = run_with(&none, d, &["render", name, "--variations", "1", "--out", "takes"]);
        assert_eq!((code, &v["converted"]["lossless"]), (0, &true.into()), "{name}: {v}");
        assert!(lastfader::read_wav(&d.join("takes/mix.wav")).unwrap().0 == audio, "{name}");
        std::fs::remove_dir_all(d.join("takes")).unwrap();
    }
    // One byte counts from 0 in a WAV, and from the middle in an AIFF. One side has odd lengths.
    let small: Vec<u8> = pcm.chunks_exact(6).map(|s| s[2]).take(400_001).collect();
    for (name, bytes, middle) in [
        ("8.aiff", aiff(None, 1, 400_001, 8, &small), 0),
        ("raw.aiff", aiff(Some(b"raw "), 1, 400_001, 8, &small), 128),
    ] {
        std::fs::write(d.join(name), bytes).unwrap();
        let mut to = std::fs::File::create(d.join("8.wav")).unwrap();
        lastfader::aiff::to_wav(&d.join(name), &mut to).unwrap().unwrap();
        let back = lastfader::read_wav(&d.join("8.wav")).unwrap().0;
        let same = (back.samples().iter().step_by(2).zip(&small)).all(|(s, b)| {
            let value = if middle == 0 { *b as i8 as f32 } else { *b as f32 - 128.0 };
            *s == value / 128.0
        });
        assert!(same && back.frames() == small.len(), "{name}");
    }

    // Damaged ones, and one that was never closed.
    let whole = &good[0].1;
    std::fs::write(d.join("half.aiff"), &whole[..whole.len() / 2]).unwrap();
    let (code, v) = run_with(&none, d, &["analyze", "half.aiff"]);
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("unreadable_audio")), "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("50% of the audio is missing"), "{v}");
    let mut open = aiff(None, 2, 0, 24, &turn(pcm, 3));
    let at = open.windows(4).position(|w| w == b"SSND").unwrap();
    open[at + 4..at + 8].fill(0);
    std::fs::write(d.join("open.aiff"), &open).unwrap();
    let (code, v) = run_with(&none, d, &["analyze", "open.aiff"]);
    assert_eq!(code, 0, "{v}");
    // Talk stored as ulaw needs FFmpeg, and nonsense never gets anywhere.
    let odd = [aiff(Some(b"ulaw"), 2, n, 16, pcm), whole[..30].to_vec(), b"FORM\0\0\0\0AIFF".to_vec()];
    let wild = [aiff(None, 0, n, 24, pcm), aiff(None, 2, n, 0, pcm), aiff(None, 9, u32::MAX, 32, &[1; 64])];
    for bytes in odd.iter().chain(&wild) {
        std::fs::write(d.join("odd.aiff"), bytes).unwrap();
        let (code, v) = run_with(&none, d, &["analyze", "odd.aiff"]);
        assert_eq!(code, 2, "{v}");
        assert!(v["error"]["hint"].as_str().is_some() || v["error"]["message"].as_str().is_some(), "{v}");
    }
}

#[test]
fn a_very_quiet_mix_isnt_blamed_on_the_limiter() {
    let t = tempfile::tempdir().unwrap();
    let song = fixtures::song(48_000, 42).slice(14 * 48_000, 20 * 48_000).gained(-45.0);
    write_wav(&t.path().join("quiet.wav"), &song, Format::Float32, 1).unwrap();
    let said = |args: &[&str]| plain(t.path(), args);
    for text in [said(&["start", "quiet.wav", "--out", "song"]), said(&["finish", "song"])] {
        assert!(text.contains("Stopped at") && text.contains("so quiet that it was turned up"), "{text}");
        assert!(!text.contains("the limiter would start to be heard"), "{text}");
    }
}

/// The system only says no to more memory than it has where it can be given a limit.
#[test]
#[cfg(target_os = "linux")]
fn a_file_too_long_for_the_memory_is_refused_before_the_work() {
    let t = tempfile::tempdir().unwrap();
    // 70 minutes that take no room on the disk.
    let size = 70 * 60 * 48_000 * 6u32;
    let mut head = [b"RIFF", &(size + 36).to_le_bytes()[..], b"WAVEfmt \x10\0\0\0\x01\0\x02\0"].concat();
    head.extend([48_000u32.to_le_bytes(), 288_000u32.to_le_bytes()].concat());
    head.extend(b"\x06\0\x18\0data");
    head.extend(size.to_le_bytes());
    let file = std::fs::File::create(t.path().join("album.wav")).unwrap();
    std::io::Write::write_all(&mut &file, &head).unwrap();
    file.set_len(size as u64 + 44).unwrap();
    save_mix(&t.path().join("mix.wav"), 48_000);
    for args in [
        "analyze album.wav",
        "start album.wav --out song",
        "render album.wav --variations 1 --out song",
        "analyze mix.wav --reference album.wav",
        "analyze mix.wav --against album.wav",
        "start mix.wav --reference album.wav --out song",
        "start mix.wav --my-master album.wav --out song",
    ] {
        let line = format!("ulimit -v 4000000; exec '{}' {args} --json", env!("CARGO_BIN_EXE_lastfader"));
        let out = Command::new("sh").current_dir(t.path()).args(["-c", &line]).output().unwrap();
        let v: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {out:?}"));
        assert_eq!((out.status.code(), v["error"]["code"].as_str()), (Some(2), Some("too_long")), "{v}");
        assert!(v["error"]["message"].as_str().unwrap().contains("album.wav is 70 minutes long"), "{v}");
        assert!(!t.path().join("song").exists());
    }
}

/// Runs with other settings of the system.
#[cfg(unix)]
fn run_in(dir: &Path, set: &[(&str, &Path)], args: &[&str]) -> std::process::Child {
    let mut c = Command::new(env!("CARGO_BIN_EXE_lastfader"));
    c.current_dir(dir).envs(set.iter().copied()).args(args).arg("--json");
    c.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());
    c.spawn().unwrap()
}

#[cfg(unix)]
fn answer(child: std::process::Child) -> Value {
    serde_json::from_slice(&child.wait_with_output().unwrap().stdout).unwrap()
}

#[cfg(unix)]
fn script(path: &Path, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// An FFmpeg that says a file is `long`, and then runs `sound` after the start of a WAV.
#[cfg(unix)]
fn pretend_with(dir: &Path, long: &str, sound: &str) -> std::path::PathBuf {
    let head = std::fs::read(dir.join("mix.wav")).unwrap()[..44].to_vec();
    std::fs::write(dir.join("head"), head).unwrap();
    let program = dir.join("pretend");
    let about = format!("  Duration: {long}, start: 0.000000, bitrate: 1 kb/s\n  Stream #0:0: Audio: flac, 48000 Hz, stereo, s32 (24 bit)");
    // Wherever it's asked to write.
    let to = "for last; do :; done\ncase \"$last\" in file:*) exec > \"${last#file:}\";; esac";
    let text = format!(
        "case \"$*\" in *pcm_*) ;; *) printf '%s\\n' '{about}' >&2; exit 1;; esac\n{to}\necho $$ > '{0}/pid'\ncat '{0}/head'\n{sound}",
        dir.display()
    );
    script(&program, &text);
    program
}

#[test]
#[cfg(unix)]
fn a_tiny_file_cant_fill_the_disk() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    for folder in ["bin", "tmp"] {
        std::fs::create_dir(d.join(folder)).unwrap();
    }
    // A disk with 100 MB free, and a name with a space.
    script(&d.join("bin/df"), "echo 'Filesystem 1024-blocks Used Available Capacity Mounted on'\necho 'my disk 900000 800000 100000 89% /a b'");
    let path = format!("{}:{}", d.join("bin").display(), std::env::var("PATH").unwrap());
    let set = |ffmpeg: &Path| {
        let own = |p: &Path| p.to_path_buf();
        [("LASTFADER_FFMPEG", own(ffmpeg)), ("PATH", path.clone().into()), ("TMPDIR", d.join("tmp"))]
    };
    let tries = [
        // It says how long it is, and that's too much for the memory or the disk.
        ("1000:00:00.00", 0u64, "too_long"),
        ("00:10:00.00", 0, "write_failed"),
        // It doesn't say, or it's wrong. This would be 300 MB.
        ("N/A", 0, "write_failed"),
        ("00:00:20.00", 20 * 48_000, "write_failed"),
    ];
    let ffmpeg = d.join("pretend");
    for (long, frames, code) in tries {
        std::fs::write(d.join("small.flac"), flac(frames)).unwrap();
        pretend_with(d, long, "head -c 300000000 /dev/zero");
        let set = set(&ffmpeg);
        let set: Vec<(&str, &Path)> = set.iter().map(|(k, v)| (*k, v.as_path())).collect();
        for args in [&["analyze", "small.flac"][..], &["start", "small.flac", "--out", "song"]] {
            let v = answer(run_in(d, &set, args));
            assert_eq!(v["error"]["code"], code, "{long}: {v}");
            assert!(v["error"]["message"].as_str().unwrap().starts_with("small.flac"), "{v}");
            assert_eq!(std::fs::read_dir(d.join("tmp")).unwrap().count(), 0, "nothing is left");
            assert!(!d.join("song").exists());
        }
    }
    // Where the disk can't be read, it goes on as before.
    script(&d.join("bin/df"), "echo no; exit 1");
    let sound = format!("tail -c +45 '{}'", d.join("mix.wav").display());
    std::fs::write(d.join("small.flac"), flac(20 * 48_000)).unwrap();
    pretend_with(d, "00:00:20.00", &sound);
    let set = set(&ffmpeg);
    let set: Vec<(&str, &Path)> = set.iter().map(|(k, v)| (*k, v.as_path())).collect();
    let v = answer(run_in(d, &set, &["start", "small.flac", "--out", "song"]));
    assert_eq!(v["status"], "ok", "{v}");
    assert!(std::fs::read(d.join("song/mix.wav")).unwrap() == std::fs::read(d.join("mix.wav")).unwrap());
}

#[test]
#[cfg(unix)]
fn a_song_is_never_cut_short_when_ffmpeg_breaks_off() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    // Neither the file nor FFmpeg says how long it is.
    std::fs::write(d.join("a.flac"), flac(0)).unwrap();
    // The first name is taken by a folder of their own.
    std::fs::create_dir_all(d.join("tmp/lastfader-audio-0")).unwrap();
    let (ffmpeg, tmp) = (d.join("pretend"), d.join("tmp"));
    let set = [("LASTFADER_FFMPEG", ffmpeg.as_path()), ("TMPDIR", tmp.as_path())];
    let half = format!("tail -c +45 '{}' | head -c 3000000", d.join("mix.wav").display());
    for (end, fine) in [("exit 1", false), ("kill -9 $$", false), ("exit 0", true)] {
        pretend_with(d, "N/A", &format!("{half}\n{end}"));
        for args in [&["analyze", "a.flac"][..], &["start", "a.flac", "--out", "takes"]] {
            let v = answer(run_in(d, &set, args));
            if fine {
                assert_eq!(v["status"], "ok", "{v}");
            } else {
                assert_eq!(v["error"]["code"], "unreadable_audio", "{end}: {v}");
                assert!(!d.join("takes").exists());
            }
            assert_eq!(names(&tmp), ["lastfader-audio-0"]);
        }
    }
}

#[test]
#[cfg(unix)]
fn a_stopped_or_refused_file_leaves_nothing() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    std::fs::create_dir(d.join("tmp")).unwrap();
    write_wav(&d.join("other.wav"), &fixtures::song(48_000, 7).slice(0, 90 * 48_000), Format::Pcm24, 1)
        .unwrap();
    ok(d, &["start", "mix.wav", "--out", "song"]);
    let ffmpeg = d.join("pretend");
    let tmp = d.join("tmp");
    let set = [("LASTFADER_FFMPEG", ffmpeg.as_path()), ("TMPDIR", tmp.as_path())];
    let listen = ["listen", "song", "--my-master", "a.flac"];
    let before = names(&d.join("song"));

    // A master of another song is refused, however often they try.
    std::fs::write(d.join("a.flac"), flac(90 * 48_000)).unwrap();
    pretend(d, "  Duration: 00:01:30.00, start: 0.000000, bitrate: 1 kb/s\n  Stream #0:0: Audio: flac, 48000 Hz, stereo, s32 (24 bit)", "other.wav");
    for _ in 0..2 {
        let v = answer(run_in(d, &set, &listen));
        assert_eq!(v["error"]["code"], "different_length", "{v}");
        assert_eq!(names(&d.join("song")), before);
    }

    // Stopped halfway. FFmpeg doesn't go on alone.
    std::fs::write(d.join("a.flac"), flac(20 * 48_000)).unwrap();
    pretend_with(d, "00:00:20.00", "while head -c 100000 /dev/zero; do sleep 0.1; done");
    for args in [&["analyze", "a.flac"][..], &listen] {
        let _ = std::fs::remove_file(d.join("pid"));
        let mut child = run_in(d, &set, args);
        let wait = |ready: &dyn Fn() -> bool| {
            (0..600).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(50));
                ready()
            })
        };
        assert!(wait(&|| std::fs::read_to_string(d.join("pid")).is_ok_and(|p| p.ends_with('\n'))));
        std::thread::sleep(std::time::Duration::from_millis(500));
        child.kill().unwrap();
        child.wait().unwrap();
        let pid = std::fs::read_to_string(d.join("pid")).unwrap();
        let runs = || {
            Command::new("kill")
                .args(["-0", pid.trim()])
                .stderr(std::process::Stdio::null())
                .status()
                .unwrap()
                .success()
        };
        assert!(wait(&|| !runs()), "FFmpeg is still running after {args:?}");
    }

    // The next command clears up what the stopped one left.
    pretend(d, "  Duration: 00:00:20.00, start: 0.000000, bitrate: 1 kb/s\n  Stream #0:0: Audio: flac, 48000 Hz, stereo, s32 (24 bit)", "mix.wav");
    for args in [&["analyze", "a.flac"][..], &listen] {
        let v = answer(run_in(d, &set, args));
        assert_eq!(v["status"], "ok", "{v}");
    }
    assert_eq!(std::fs::read_dir(&tmp).unwrap().count(), 0);
    let mut after = before.clone();
    after.push("my-master.wav".into());
    after.sort();
    assert_eq!(names(&d.join("song")), after);

    // A link in its place is left alone, wherever it leads.
    std::fs::remove_file(d.join("song/my-master.wav")).unwrap();
    std::os::unix::fs::symlink(d.join("outside.wav"), d.join("song/my-master.wav")).unwrap();
    let v = answer(run_in(d, &set, &listen));
    assert_eq!(v["status"], "ok", "{v}");
    assert!(!d.join("outside.wav").exists() && d.join("song/my-master-2.wav").is_file());

    // And a mistake leaves no empty folders.
    let (code, _) = run(d, &["start", "missing.wav", "--out", "no/such/song"]);
    assert_eq!((code, d.join("no").exists()), (2, false));
}

#[test]
fn a_kind_that_never_opens_names_the_ones_that_do() {
    let t = tempfile::tempdir().unwrap();
    let kinds: [(&str, &[u8]); 4] = [
        ("a CAF file", b"caff\0\x01\0\0desc"),
        ("a WavPack file", b"wvpk and so on"),
        ("a WMA file", b"\x30\x26\xB2\x75\x8E\x66\xCF\x11\xA6\xD9\0\xAA"),
        ("a WebM file", b"\x1A\x45\xDF\xA3 and so on"),
    ];
    for (is, bytes) in kinds {
        std::fs::write(t.path().join("song.x"), bytes).unwrap();
        let (code, v) = run(t.path(), &["analyze", "song.x"]);
        let hint = v["error"]["hint"].as_str().unwrap();
        assert!(code == 2 && v["error"]["message"].as_str().unwrap().contains(is), "{v}");
        assert!(hint.contains("WAV and AIFF always work") && hint.contains("FLAC"), "{v}");
    }
}

/// What the page is given to work with.
fn on_the_page(song: &Path) -> Value {
    let page = std::fs::read_to_string(song.join("listen.html")).unwrap();
    let data = page.split("id=\"data\">").nth(1).unwrap().split("</script>").next().unwrap();
    serde_json::from_str(data).unwrap()
}

#[test]
fn the_part_that_plays_is_named_everywhere() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    let v = ok(d, &["start", "mix.wav", "--out", "s"]);
    assert_eq!(v["passage"]["text"], "The page plays the whole song, 0:20.");
    let v = ok(d, &["listen", "s", "--start", "0:05", "--duration", "10"]);
    let text = v["passage"]["text"].as_str().unwrap();
    assert!(text.starts_with("The page plays only 0:05 to 0:15 of 0:20."), "{text}");
    assert_eq!(
        (v["passage"]["start_seconds"].as_f64(), v["passage"]["seconds"].as_f64()),
        (Some(5.0), Some(10.0))
    );
    let page = on_the_page(&d.join("s"));
    assert_eq!((page["songStart"].as_f64(), page["songLength"].as_f64()), (Some(5.0), Some(20.0)));
    // The whole song is for this page only.
    let v = ok(d, &["listen", "s", "--whole"]);
    let whole = v["passage"]["text"].as_str().unwrap();
    assert!(whole.starts_with("The page plays the whole song, 0:20. It's "), "{whole}");
    assert!(whole.ends_with("The next version goes back to 0:05 to 0:15."), "{whole}");
    assert_eq!(on_the_page(&d.join("s"))["songStart"].as_f64(), Some(0.0));
    assert_eq!(ok(d, &["status", "s"])["passage"]["text"], "The page plays the whole song, 0:20.");
    ok(d, &["pick", "s", "v1"]);
    assert_eq!(on_the_page(&d.join("s"))["songStart"].as_f64(), Some(0.0), "a pick keeps the page they have");
    let (code, _) = run(d, &["listen", "s", "--whole", "--start", "3"]);
    assert_eq!(code, 2);
    // The next version plays the same part, and says so.
    assert!(plain(d, &["change", "s", "--sound", "darker"]).trim_end().ends_with(text));
    assert_eq!(ok(d, &["status", "s"])["passage"]["text"], text);
    // Another length alone stays at the same place.
    let v = ok(d, &["listen", "s", "--duration", "4"]);
    assert!(v["passage"]["text"].as_str().unwrap().contains("only 0:05 to 0:09 of"), "{v}");
    assert_eq!(run(d, &["listen", "s", "--start", "0:19"]).1["error"]["code"], "bad_passage");
}

#[test]
fn their_pick_stays_on_the_page_and_numbers_match_the_names() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--my-master", "mix.wav"]);
    ok(d, &["change", "s", "--sound", "warmer"]);
    ok(d, &["pick", "s", "v2"]);
    ok(d, &["change", "s", "--sound", "brighter"]);
    ok(d, &["change", "s", "--from", "v3", "--sound", "airier"]);
    let shown = |what: &str| -> Vec<String> {
        let page = on_the_page(&d.join("s"));
        page["pads"].as_array().unwrap().iter().map(|p| p[what].as_str().unwrap_or("").to_string()).collect()
    };
    assert_eq!(shown("title"), ["Original", "Your master", "v2", "v3", "v4"]);
    assert_eq!(shown("tag"), ["", "", "your pick", "", "newest"]);
    // Their own files have no number, so 2 is v2.
    assert_eq!(shown("key"), ["0", "m", "2", "3", "4"]);
    // The label is what was done, next to the version it's best compared with.
    let notes = shown("note");
    assert!(
        notes[2].starts_with("The original, louder, with ") && notes[2].ends_with("more warmth"),
        "{notes:?}"
    );
    assert_eq!(notes[4], "v3 with more air");
    // Choosing an older one doesn't put it in front of the ones made before it.
    ok(d, &["pick", "s", "v3"]);
    ok(d, &["change", "s", "--from", "v1", "--sound", "darker"]);
    assert_eq!(shown("title"), ["Original", "Your master", "v1", "v3", "v5"]);
    ok(d, &["listen", "s", "--versions", "v4,v1,v4"]);
    assert_eq!(shown("title"), ["Original", "Your master", "v1", "v4"]);
}

#[test]
fn a_song_can_get_its_name_when_its_finished() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--title", "Untitled"]);
    assert_eq!(ok(d, &["finish", "s"])["files"][0]["file"], "Untitled-streaming.wav");
    let v = ok(d, &["finish", "s", "--title", " Night Drive "]);
    assert_eq!(
        (&v["title"], &v["files"][0]["file"]),
        (&"Night Drive".into(), &"Night-Drive-streaming.wav".into())
    );
    assert!(v["warnings"].to_string().contains("in final, still have the old name, Untitled."), "{v}");
    // It's kept: on the page, for another agent, and for the next files.
    assert_eq!(on_the_page(&d.join("s"))["title"], "Night Drive");
    assert_eq!(ok(d, &["status", "s"])["title"], "Night Drive");
    let v = ok(d, &["finish", "s"]);
    assert_eq!(
        (&v["run_dir"], &v["files"][0]["file"]),
        (&"s/final-2".into(), &"Night-Drive-streaming.wav".into())
    );
    assert_eq!(ok(d, &["finish", "s", "--title", ""])["title"], "Night Drive");
}

#[test]
fn a_song_that_isnt_there_says_where_it_looked() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    std::fs::create_dir_all(d.join("s")).unwrap();
    let (_, v) = run(d, &["status", "gone"]);
    let (message, hint) = (v["error"]["message"].as_str().unwrap(), v["error"]["hint"].as_str().unwrap());
    assert!(message.starts_with("there's no song folder at /") && message.ends_with("/gone"), "{v}");
    assert!(hint.starts_with("If the song was started somewhere else"), "{v}");
    // From inside the folder, which is an easy mistake.
    std::fs::write(d.join("s/song.json"), "{}").unwrap();
    let (_, v) = run(&d.join("s"), &["status", "s"]);
    assert!(v["error"]["hint"].as_str().unwrap().contains("Use . for this one"), "{v}");
}

/// A song with a few versions: words for all of it, and words for one part. v3 is their pick.
fn older_song(d: &Path, mix: &Audio) {
    write_wav(&d.join("old.wav"), mix, Format::Pcm24, 1).unwrap();
    let start = ["start", "old.wav", "--out", "one", "--title", "Night Drive", "--for", "streaming,vinyl"];
    ok(d, &[&start[..], &["--sound", "fuller", "--style", "psych"]].concat());
    ok(d, &["change", "one", "--sound", "airier,louder=lot"]);
    ok(d, &["change", "one", "--at", "0:20-0:30", "--sound", "less-harsh,louder=1", "--said", "it stings"]);
    ok(d, &["listen", "one", "--start", "0:12", "--duration", "20"]);
}

#[test]
fn versions_they_still_have_to_choose_from_are_all_on_the_page() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("mix.wav"), 48_000);
    ok(d, &["start", "mix.wav", "--out", "s", "--title", "Extra (vox up)"]);
    ok(d, &["change", "s", "--sound", "warmer"]);
    ok(d, &["change", "s", "--from", "v2", "--sound", "brighter"]);
    ok(d, &["change", "s", "--from", "v1", "--sound", "fuller"]);
    let open = ok(d, &["status", "s"])["undecided"].clone();
    assert_eq!(open, serde_json::json!(["v3", "v4"]));
    let page = on_the_page(&d.join("s"));
    let titles: Vec<&str> =
        page["pads"].as_array().unwrap().iter().map(|p| p["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Original", "v1", "v3", "v4"]);
    // A name that every distributor takes.
    assert_eq!(ok(d, &["finish", "s", "--version", "v4"])["files"][0]["file"], "Extra-vox-up-streaming.wav");
}

fn short_mix() -> Audio {
    fixtures::song(48_000, 42).slice(10 * 48_000, 34 * 48_000)
}

fn recipe(path: &Path) -> Recipe {
    Recipe::from_toml(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn level(path: &Path) -> f64 {
    lastfader::meter::loudness(&read_wav(path).unwrap().0).unwrap().unwrap()
}

#[test]
fn the_same_file_like_an_older_song_gives_the_same_master() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    older_song(d, &short_mix());
    ok(d, &["pick", "one", "v3"]);
    ok(d, &["change", "one", "--sound", "darker"]);
    std::fs::copy(d.join("old.wav"), d.join("new.wav")).unwrap();
    let v = ok(d, &["start", "new.wav", "--out", "two", "--like", "one"]);
    // It says which version it used, and that there's a newer one.
    assert_eq!(v["like"]["version"], "v3");
    let text = v["like"]["text"].as_str().unwrap();
    assert!(text.contains("v3 in one, the one they picked before v4 was made"), "{text}");
    assert!(!v["warnings"].to_string().contains("eft out"), "{v}");
    let status = ok(d, &["status", "two"]);
    assert_eq!((&status["title"], &status["destinations"][1]), (&"Night Drive".into(), &"vinyl".into()));
    assert_eq!(status["like"], serde_json::json!({"song": "one", "version": "v3"}));
    assert_eq!(v["version"]["said"], "it stings");
    assert_eq!(v["passage"]["start_seconds"], 12.0);
    let made = |s: &str| read_wav(&d.join(s)).unwrap().0;
    assert_eq!(made("two/v1/audio/0001.wav"), made("one/v3/audio/0001.wav"), "bit for bit");

    ok(d, &["finish", "one", "--version", "v3"]);
    let v = ok(d, &["finish", "two"]);
    for file in ["final/Night-Drive-streaming.wav", "final/Night-Drive-vinyl.wav"] {
        assert!(made(&format!("one/{file}")) == made(&format!("two/{file}")), "{file}");
    }
    // Both folders have files with these names, so it says which ones are new.
    let notes = v["warnings"].to_string();
    assert!(notes.contains("The files in one/final have the same names"), "{notes}");
    assert!(notes.contains("Upload the ones in two/final"), "{notes}");
    let v = ok(d, &["finish", "two", "--title", "Night Drive 2"]);
    assert!(!v["warnings"].to_string().contains("same names"), "{v}");

    // The words came along, so they can be taken back and aren't asked for twice.
    let v = ok(d, &["change", "two", "--sound", "airier=back"]);
    assert_eq!(v["version"]["name"], "v2");
    // The old folder can go. The new one doesn't need it.
    std::fs::remove_dir_all(d.join("one")).unwrap();
    ok(d, &["change", "two", "--sound", "warmer"]);
    ok(d, &["finish", "two"]);
    // With the old one's name, it still isn't the old one.
    std::fs::rename(d.join("two"), d.join("one")).unwrap();
    ok(d, &["listen", "one", "--versions", "v1,v2"]);
    assert_ne!(on_the_page(&d.join("one"))["pads"][1]["title"], "Old master");
}

#[test]
fn a_new_export_at_another_level_sounds_the_same() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let mix = short_mix();
    older_song(d, &mix);
    ok(d, &["pick", "one", "v3"]);
    write_wav(&d.join("quiet.wav"), &mix.gained(-3.0), Format::Pcm24, 1).unwrap();
    let v = ok(d, &["start", "quiet.wav", "--out", "two", "--like", "one"]);
    assert!(v["warnings"].to_string().contains("3.0 dB quieter than the old one"), "{v}");
    let [old, new] = ["one/v3", "two/v1"].map(|s| recipe(&d.join(s).join("recipes/0001.toml")));
    assert!((new.trim.gain_db - 3.0).abs() < 0.02, "{}", new.trim.gain_db);
    assert_eq!((&new.eq, &new.rides, &new.limiter), (&old.eq, &old.rides, &old.limiter));
    ok(d, &["finish", "one"]);
    ok(d, &["finish", "two"]);
    let files = ["final/Night-Drive-streaming.wav", "final/Night-Drive-vinyl.wav"];
    for (a, b) in files.map(|f| (f, f)).into_iter().chain([("v3/audio/0001.wav", "v1/audio/0001.wav")]) {
        let (a, b) = (level(&d.join("one").join(a)), level(&d.join("two").join(b)));
        assert!((a - b).abs() < 0.1, "{a} {b}");
    }
    // Without a limiter too.
    for (name, from) in [("three", &["--starting-point", "mastered"][..]), ("four", &["--like", "three"])] {
        let file = if name == "three" { "old.wav" } else { "quiet.wav" };
        ok(d, &[&["start", file, "--out", name][..], from].concat());
    }
    let [a, b] = ["three", "four"].map(|s| level(&d.join(s).join("v1/audio/0001.wav")));
    assert!((a - b).abs() < 0.1, "{a} {b}");
    // Both play the same part, so the old master can be next to the new one.
    let page = on_the_page(&d.join("two"));
    let pads = page["pads"].as_array().unwrap();
    let titles: Vec<&str> = pads.iter().map(|p| p["title"].as_str().unwrap()).collect();
    assert_eq!(titles, ["Original", "Old master", "v1"]);
    assert_eq!((&pads[1]["key"], &pads[1]["note"]), (&"b".into(), &"v3 in one, from the old mix".into()));
}

#[test]
fn a_part_only_stays_on_the_same_music() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let mix = short_mix();
    older_song(d, &mix);
    // The fixtures all have the same beat, so other music is one of them backwards.
    let backwards = mix.samples().chunks_exact(2).rev().flatten().copied().collect();
    let other = Audio::new(48_000, backwards).unwrap();
    let frames = mix.frames();
    let join = |a: Audio, b: &Audio| {
        Audio::new(48_000, a.samples().iter().chain(b.samples()).copied().collect()).unwrap()
    };
    let save = |name: &str, a: &Audio| write_wav(&d.join(name), a, Format::Pcm24, 1).unwrap();
    // One instrument louder: the same song, a little more of its highs in the middle of the stereo image.
    let louder = mix.samples().chunks_exact(2).flat_map(|f| [f[0] * 0.9 + f[1] * 0.2, f[1]]).collect();
    save("vocal.wav", &Audio::new(48_000, louder).unwrap());
    save("late.wav", &join(fixtures::tone(48_000, 100.0, -120.0, 0.5), &mix).slice(0, frames));
    save("other.wav", &other.slice(0, frames));
    // The same length, but the part has other music now.
    let (from, to) = (18 * 48_000, 32 * 48_000);
    let edited = join(join(mix.slice(0, from), &other.slice(from, to - from)), &mix.slice(to, frames - to));
    save("edited.wav", &edited);

    let start = |name: &str| {
        let v = ok(d, &["start", &format!("{name}.wav"), "--out", name, "--like", "one"]);
        let parts = recipe(&d.join(name).join("v1/recipes/0001.toml")).rides.len();
        (v["like"]["text"].as_str().unwrap().to_string(), v["warnings"].to_string(), parts)
    };
    let (text, notes, parts) = start("vocal");
    assert!(text.contains("v3 in one, the newest one, because no pick was saved there"), "{text}");
    assert!(parts == 1 && !notes.contains("Left out"), "{notes}");

    let (_, notes, parts) = start("late");
    assert!(parts == 1 && notes.contains("starts 0.5 seconds later"), "{notes}");
    let moved =
        "what was done to one part moved along: less-harsh and louder=1 is from 0:20.5 to 0:30.5 here";
    assert!(notes.contains(moved) && !notes.contains("Left out"), "{notes}");
    // The old master is moved too, so both play the same music.
    assert_eq!(on_the_page(&d.join("late"))["pads"][1]["title"], "Old master");
    // A new ending has nothing of it, so there it's left out.
    save("longer.wav", &join(mix.slice(0, frames), &other.slice(0, 10 * 48_000)));
    start("longer");
    let (from, to) = (mix.seconds() + 2.0, mix.seconds() + 8.0);
    ok(d, &["listen", "longer", "--start", &from.to_string(), "--duration", &(to - from).to_string()]);
    assert_eq!(on_the_page(&d.join("longer"))["pads"][1]["title"], "v1");

    let (_, notes, parts) = start("edited");
    assert!(parts == 0 && notes.contains("because the music there isn't the same"), "{notes}");

    let (_, notes, parts) = start("other");
    assert!(parts == 0 && notes.contains("another song, take or tempo"), "{notes}");
    assert!(notes.contains("lastfader change other --at FROM-TO --sound less-harsh,louder=1"), "{notes}");
    // Another song keeps its own name.
    assert_eq!(ok(d, &["status", "other"])["title"], "other");
}

#[test]
fn repairs_only_come_along_when_the_new_file_needs_them() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    let clean = fixtures::song(44_100, 42).slice(14 * 44_100, 12 * 44_100).gained(4.0);
    let save = |name: &str, samples: Vec<f32>| {
        write_wav(&d.join(name), &Audio::new(44_100, samples).unwrap(), Format::Float32, 1).unwrap()
    };
    let broken = |by: f32| -> Vec<f32> {
        let cut = clean.samples().iter().map(|s| s.clamp(-0.6, 0.6) * by);
        cut.enumerate().map(|(i, s)| if i % 2 == 1 { -s } else { s }).collect()
    };
    save("broken.wav", broken(1.0));
    save("again.wav", broken(0.9));
    save("clean.wav", clean.samples().to_vec());
    ok(d, &["start", "broken.wav", "--out", "one", "--starting-point", "mix"]);
    ok(d, &["change", "one", "--set", "declip.enabled=true", "--set", "flip.enabled=true"]);
    for (name, on) in [("again", true), ("clean", false)] {
        let v = ok(d, &["start", &format!("{name}.wav"), "--out", name, "--like", "one"]);
        let r = recipe(&d.join(name).join("v1/recipes/0001.toml"));
        assert_eq!((r.declip.enabled, r.flip.enabled), (on, on), "{name}: {v}");
        let notes = v["warnings"].to_string();
        assert_eq!(notes.contains("This one isn't clipped, so that's off now"), !on, "{notes}");
        assert_eq!(notes.contains("This one doesn't look upside down"), !on, "{notes}");
        // What's repaired isn't a fault they have to hear about.
        assert!(v["faults"].as_array().unwrap().is_empty(), "{}", v["faults"]);
    }
}

#[test]
fn like_says_what_it_needs_and_works_with_older_folders() {
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    save_mix(&d.join("old.wav"), 48_000);
    save_mix(&d.join("new.wav"), 44_100);
    ok(d, &["start", "old.wav", "--out", "one", "--sound", "warmer"]);
    let start = ["start", "new.wav", "--out", "two", "--like"];
    let (code, v) = run(d, &[&start[..], &["nothing"]].concat());
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("song_not_found")));
    let (code, v) = run(d, &[&start[..], &["one", "--sound", "airier"]].concat());
    assert_eq!((code, v["error"]["code"].as_str()), (2, Some("like_with_sound")));
    assert!(!d.join("two").exists());

    // What an older program didn't save yet.
    let mut song: Value = serde_json::from_slice(&std::fs::read(d.join("one/song.json")).unwrap()).unwrap();
    for field in ["style", "faults", "picked", "finished", "like"] {
        song.as_object_mut().unwrap().remove(field);
    }
    song["versions"][0]
        .as_object_mut()
        .unwrap()
        .retain(|k, _| ["name", "from", "said", "meant", "sound", "created_unix"].contains(&&**k));
    std::fs::write(d.join("one/song.json"), song.to_string()).unwrap();
    let v = ok(d, &[&start[..], &["one", "--for", "cd", "--title", "Mine"]].concat());
    assert_eq!(
        v["like"]["text"].as_str().unwrap().split(" The page").next(),
        Some("Same settings as v1 in one.")
    );
    assert!(v["warnings"].to_string().contains("This file is 44.1 kHz and the old one was 48 kHz"), "{v}");
    let status = ok(d, &["status", "two"]);
    assert_eq!((&status["title"], &status["destinations"]), (&"Mine".into(), &serde_json::json!(["cd"])));
    let [old, new] = ["one", "two"].map(|s| recipe(&d.join(s).join("v1/recipes/0001.toml")));
    assert_eq!(old.eq, new.eq);
}
