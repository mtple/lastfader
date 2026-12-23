//! Saves a choice, then shows what it was.
use crate::compare::{Key, Mode, Trial};
use crate::session;
use crate::{Heard, Outcome, RevealArgs};
use lastfader::{Error, Recipe, Result};
use serde_json::{json, Value};

pub fn reveal(a: &RevealArgs) -> Result<Outcome> {
    let trial: Trial = session::read_json(&a.page.join("trial.json"))?;
    let key: Key = session::read_json(&a.page.join("private/key.json"))?;
    if key.trial_id != trial.trial_id {
        return Err(Error::invalid("trial_mismatch", "this page and its key are from different comparisons"));
    }
    match (trial.mode, &a.pick, &a.picks) {
        (Mode::Pick, Some(p), None) => pick(a, &trial, &key, p.trim()),
        (Mode::Identify, None, Some(p)) => identify(a, &trial, &key, p.trim()),
        (Mode::Pick, ..) => {
            Err(Error::invalid("wrong_answer_type", "this page needs --pick with one number"))
        }
        (Mode::Identify, ..) => Err(Error::invalid(
            "wrong_answer_type",
            format!("this page needs --picks with {} digits", trial.rounds),
        )),
    }
}

/// Stores the first answer. Repeating it is fine; changing it afterwards is not.
fn save(a: &RevealArgs, trial: &Trial, answer: &Value) -> Result<()> {
    let path = a.page.join("response.json");
    if path.exists() {
        let old: Value = session::read_json(&path)?;
        if old["answer"] == *answer {
            return Ok(());
        }
        return Err(Error::invalid(
            "already_answered",
            format!("this page already has an answer: {}", old["answer"]),
        )
        .hint("Build a new page with compare to listen again with a fresh shuffle."));
    }
    let record = json!({
        "schema_version": lastfader::SCHEMA_VERSION,
        "trial_id": trial.trial_id,
        "answered_unix": session::now(),
        "answer": answer,
        "heard": a.heard.map(heard_name),
    });
    let tmp = a.page.join(format!("response.json.partial-{}", std::process::id()));
    session::write(&tmp, session::pretty(&record))?;
    std::fs::rename(&tmp, &path).map_err(|e| Error::runtime("write_failed", e.to_string()))
}

fn heard_name(h: Heard) -> &'static str {
    match h {
        Heard::Yes => "yes",
        Heard::Guessing => "guessing",
        Heard::Unsure => "unsure",
    }
}

fn pick(a: &RevealArgs, trial: &Trial, key: &Key, choice: &str) -> Result<Outcome> {
    let chosen = match choice {
        "tie" | "neither" | "skip" => None,
        n => Some(n.parse::<usize>().ok().filter(|n| (1..=trial.choices).contains(n)).ok_or_else(|| {
            Error::invalid(
                "bad_pick",
                format!("'{choice}' is not on this page; use 1 to {}, tie, neither or skip", trial.choices),
            )
        })?),
    };
    save(a, trial, &json!(choice))?;
    let entry = chosen.map(|n| &key.choices[n - 1]);
    let settings = match entry.and_then(|e| Some((e.run_dir.as_ref()?, e.recipe.as_ref()?))) {
        Some((dir, r)) => std::fs::read_to_string(dir.join(r))
            .ok()
            .and_then(|t| Recipe::from_toml(&t).ok())
            .map(|r| serde_json::to_value(r).expect("serializable")),
        None => None,
    };
    let numbers: Vec<Value> = key
        .choices
        .iter()
        .enumerate()
        .map(|(i, e)| json!({"number": i + 1, "take": e.take, "name": e.name, "preview_gain_db": e.preview_gain_db}))
        .collect();
    let mut text = match entry {
        Some(e) => format!("You picked {choice}: {} ({})", e.name, e.take),
        None => format!("Saved: {choice}"),
    };
    for (i, e) in key.choices.iter().enumerate() {
        text.push_str(&format!("\n  {}  {} ({})", i + 1, e.name, e.take));
    }
    Ok(Outcome {
        body: json!({
            "run_dir": a.page,
            "source_sha256": trial.source_sha256,
            "artifacts": {"response": "response.json"},
            "trial_id": trial.trial_id,
            "answer": choice,
            "picked": entry.map(|e| json!({"take": e.take, "name": e.name})),
            "settings": settings,
            "numbers": numbers,
        }),
        text,
        partial: false,
    })
}

fn identify(a: &RevealArgs, trial: &Trial, key: &Key, picks: &str) -> Result<Outcome> {
    let answers = key.answers.as_deref().unwrap_or("");
    if picks.len() != answers.len() || !picks.chars().all(|c| c == '1' || c == '2') {
        return Err(Error::invalid(
            "bad_picks",
            format!("--picks needs {} digits, each 1 or 2", answers.len()),
        ));
    }
    save(a, trial, &json!(picks))?;
    let n = answers.len();
    let correct = picks.chars().zip(answers.chars()).filter(|(x, y)| x == y).count();
    let chance = chance_of(n, correct);
    let mut warnings = Vec::new();
    if a.heard.is_none() {
        warnings.push("Not recorded: whether you heard the change or were guessing. Next time add --heard.");
    }
    let text = format!(
        "{correct} of {n} correct. Guessing does at least this well {:.1}% of the time.\nAnswers: {answers}",
        chance * 100.0
    );
    Ok(Outcome {
        body: json!({
            "run_dir": a.page,
            "source_sha256": trial.source_sha256,
            "artifacts": {"response": "response.json"},
            "trial_id": trial.trial_id,
            "question": key.question,
            "answer": picks,
            "answers": answers,
            "correct": correct,
            "rounds": n,
            "chance_of_guessing_this_well": chance,
            "heard": a.heard.map(heard_name),
            "takes": key.choices.iter().map(|e| json!({
                "take": e.take, "name": e.name, "average_compression_db": e.average_compression_db,
            })).collect::<Vec<_>>(),
            "warnings": warnings,
        }),
        text,
        partial: false,
    })
}

/// Probability of at least `k` right out of `n` coin flips.
fn chance_of(n: usize, k: usize) -> f64 {
    let mut c = 1f64;
    let mut sum = 0f64;
    for i in 0..=n {
        if i >= k {
            sum += c;
        }
        c = c * (n - i) as f64 / (i + 1) as f64;
    }
    sum / 2f64.powi(n as i32)
}

#[cfg(test)]
mod tests {
    #[test]
    fn chance_matches_known_values() {
        assert!((super::chance_of(5, 5) - 1.0 / 32.0).abs() < 1e-12);
        assert!((super::chance_of(15, 12) - 0.017578125).abs() < 1e-12);
        assert_eq!(super::chance_of(5, 0), 1.0);
    }
}
