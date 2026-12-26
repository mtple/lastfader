//! Which way a sentence points. "It's dark" and "make it darker" share a word and want opposite
//! moves, so every sound word here has two meanings: too much of it, and too little.
use crate::describe::Description;
use crate::finished::against_finished;
use crate::words::{same, typos, words};
use serde::Serialize;

/// What's wrong, in one word, such as "dull" or "boomy". Wishes count too: "make it darker" is "bright".
pub type Problem = &'static str;

#[derive(Clone, Copy, PartialEq)]
enum Sort {
    /// How it sounds, such as "dark". On its own it's a complaint.
    Quality,
    /// Something there can be more or less of, such as "bass". On its own it says nothing.
    Part,
    /// Always bad, such as "muddy".
    Fault,
}
use Sort::*;

/// Words, what they are, and what's wrong when there's too much and too little.
const SOUNDS: [(&str, Sort, Problem, Problem); 43] = [
    ("dark oscuro sombre escuro", Quality, "dull", "bright"),
    ("bright brillante brillant brilhante shiny glassy crisp crispy trebly", Quality, "bright", "dull"),
    ("dull muffled veiled muted opaco apagado sourd abafado blanket", Fault, "dull", ""),
    ("highs top sparkle shimmer sizzle air hats brillo brilho", Part, "bright", "dull"),
    ("warm warmth warmer calido chaud quente tape", Quality, "muddy", "cold"),
    ("cold sterile clinical frio froid", Fault, "cold", ""),
    ("thick fat full rich fuller", Quality, "muddy", "thin"),
    ("body meat corps cuerpo corpo", Part, "muddy", "thin"),
    ("thin skinny tinny lightweight maigre magro", Fault, "thin", ""),
    ("heavy pesado lourd", Quality, "boomy", "light"),
    ("bass bottom sub weight rumble oomph", Part, "boomy", "light"),
    ("boomy boom subby tubby", Fault, "boomy", ""),
    ("lowmids", Part, "muddy", "thin"),
    ("muddy mud murky cloudy foggy soupy mushy mush turbio embarrado embolado boueux", Fault, "muddy", ""),
    ("clear clarity separation definition clarte", Quality, "", "muddy"),
    (
        "harsh abrasive piercing shrill grating painful excruciating metallic estridente criard sharp",
        Fault,
        "harsh",
        "",
    ),
    ("hurts stings stabs", Fault, "harsh", ""),
    ("edge bite", Part, "harsh", "buried"),
    ("smooth mellow gentle", Quality, "", "harsh"),
    ("sibilance sibilant esses ss spitty", Fault, "spiky", ""),
    ("presence", Part, "harsh", "buried"),
    ("forward upfront", Quality, "harsh", "buried"),
    ("buried distant hidden", Fault, "buried", ""),
    ("mids middle midrange", Part, "nasal", "hollow"),
    ("boxy nasal honky honk pinched middy", Fault, "nasal", ""),
    ("hollow scooped", Fault, "hollow", ""),
    ("punch punchy impact smack attack transients", Part, "", "soft"),
    ("squashed crushed smashed overcompressed brickwalled brick", Fault, "squashed", ""),
    ("compression compressed limiting", Part, "squashed", "uneven"),
    ("dynamics dynamic", Part, "uneven", "squashed"),
    ("glue glued cohesive gel", Part, "", "uneven"),
    ("wide width stereo sides", Quality, "wide", "narrow"),
    ("narrow mono centered centred", Fault, "narrow", ""),
    ("center centre", Part, "narrow", "wide"),
    ("phase phasey folded", Fault, "wide", ""),
    ("loud", Quality, "loud", "quiet"),
    ("volume level", Part, "loud", "quiet"),
    ("quiet", Quality, "quiet", "loud"),
    ("reverb", Part, "wet", "dry"),
    ("vocal voice singer vox lead voz voix", Part, "vocal", "buried"),
    ("drums snare kick bateria batterie", Part, "one part", "soft"),
    ("distortion distorted clipping crackling fuzzy fried", Fault, "distorted", ""),
    ("hiss hum buzz", Fault, "noise", ""),
];

/// Problems at the two ends of one scale. A move for one makes the other worse.
const OPPOSITES: [(Problem, Problem); 12] = [
    ("dull", "bright"),
    ("dull", "harsh"),
    ("light", "boomy"),
    ("thin", "muddy"),
    ("thin", "boomy"),
    ("cold", "muddy"),
    ("cold", "bright"),
    ("buried", "harsh"),
    ("hollow", "nasal"),
    ("narrow", "wide"),
    ("quiet", "loud"),
    ("uneven", "squashed"),
];

/// Bright and cold pull the same way, so they aren't opposites after all: warmer eases both.
pub fn opposed(a: Problem, b: Problem) -> bool {
    let pair = |x: Problem, y: Problem| OPPOSITES.contains(&(x, y));
    (a, b) != ("cold", "bright") && (a, b) != ("bright", "cold") && (pair(a, b) || pair(b, a))
}

/// What one sentence says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heard {
    /// Most telling first.
    pub problems: Vec<Problem>,
    /// They named a sound and are happy with it, as in "it isn't muddy anymore".
    pub content: bool,
    /// They named a sound, but not which way it's off.
    pub unclear: bool,
}

fn any(tokens: &[String], list: &str) -> bool {
    list.split_whitespace().any(|l| tokens.iter().any(|t| t == l))
}
fn run(tokens: &[String], said: &str) -> bool {
    let w: Vec<&str> = said.split_whitespace().collect();
    tokens.windows(w.len()).any(|t| t.iter().zip(&w).all(|(a, b)| a == b))
}

const NOT: &str = "not isnt arent wasnt dont doesnt didnt never aint no nothing without sin sem pas";
/// Someone asking for something, which turns "dark" from a complaint into a wish.
const WISH: &str =
    "would make want wants need needs needed could give add please id quiero que suene plus mas mais";
const GONE: &str =
    "missing gone lost lose losing lack lacks lacking disappeared vanished wheres where weak barely \
    falta manque dead empty hole limp disappears vanishes background quiet low";
const HUGE: &str = "too much lot lots ton tons overpowering overwhelming drowning eating crazy takes taking \
    loud louder cranked heavy overcooked stuck trop demasiado demasiados muito muy";
/// "The bass is drowning out the voice" says too much of one and too little of the other.
const COVERS: &str =
    "drowning drowns swallowing swallows covering covers burying eating masking overpowering";
/// Loud and quiet are about these when they're named, not about the whole song.
const PIECES: &str = "guitar guitars solo piano synth ride toms snaps strings keys horns note notes word words backing \
    bass sides vocal vocals voice singer vox drums snare kick chorus verse bridge intro outro ending drop hook bits parts";
const CALM: &str = "less reduce cut tame lower menos moins";
const OTHERS: &str = "reference others other elses everybodys radio commercial their theirs old last previous earlier original";

/// Splits where a new thought starts, so "it's dark, but keep the bass" is read as two.
fn clauses(said: &str) -> Vec<Vec<String>> {
    let mut plain = format!(" {} ", said.to_lowercase().replace('\u{2019}', "'"));
    for cut in [" but ", " and then ", " because ", " pero ", " mais "] {
        plain = plain.replace(cut, ". ");
    }
    // Two words that mean one thing.
    for (two, one) in [
        ("no más", "less"),
        ("no mas", "less"),
        ("low mids", "lowmids"),
        ("low-mids", "lowmids"),
        ("low end", "bass"),
        ("lows", "bass"),
        ("high end", "highs"),
        ("top end", "highs"),
        ("treble", "highs"),
        ("on top", "above"),
        ("in mono", "folded"),
        ("left and right", "sides"),
        ("side to side", "sides"),
        ("graves", "bass"),
        ("basses", "bass"),
        ("grave", "bass"),
        ("agudos", "highs"),
        ("aigus", "highs"),
    ] {
        plain = plain.replace(two, one);
    }
    plain.split([',', '.', ';', '!', '?', ':']).map(words).filter(|w| !w.is_empty()).collect()
}

/// Reads which way each sound word in a sentence points. Nothing is guessed: a word whose
/// direction isn't clear is left out.
pub fn heard(said: &str) -> Heard {
    let mut out = Heard::default();
    let low = said.to_lowercase();
    // "Warm but not muddy" is a wish for warm.
    let both = [" but still ", " but not ", " without losing "].iter().any(|b| low.contains(b));
    let all = clauses(said);
    for (n, clause) in all.iter().enumerate() {
        // "The mix is crisp but this isn't" is about what this one lacks.
        let unlike = all
            .get(n + 1)
            .is_some_and(|c| c.len() <= 5 && c.last().is_some_and(|t| any(std::slice::from_ref(t), NOT)));
        // "When it's loud" and "some moments" say when, so harsh there means only now and then.
        let moments = [
            "when it",
            "when its loud",
            "gets loud",
            "loud parts",
            "loud bits",
            "some moments",
            "now and then",
        ]
        .iter()
        .any(|m| run(clause, m));
        if any(clause, "level volume loudness")
            && any(clause, "jumps jump jumping around swings changes over place")
        {
            push(&mut out.problems, "uneven");
        }
        for (i, token) in clause.iter().enumerate() {
            for (names, sort, over, under) in SOUNDS {
                let Some(name) = names.split_whitespace().find(|n| same(n, token) || misspelled(n, token))
                else {
                    continue;
                };
                // "Murky in the middle" says where, and "too loud" is often about one part.
                if (sort == Part && placed(clause, i))
                    || (["loud", "quiet"].contains(&name) && any(clause, PIECES))
                {
                    out.unclear = true;
                    break;
                }
                let compares = token.ends_with("er") && !name.ends_with("er") && token != name;
                if moments
                    && ["loud", "quiet", "vocal", "drums"].contains(&names.split(' ').next().unwrap_or(""))
                {
                    break;
                }
                let over = if moments && over == "harsh" { "spiky" } else { over };
                match way(clause, i, sort, compares, both) {
                    Way::Over if unlike && sort == Quality => push(&mut out.problems, under),
                    Way::Over if !over.is_empty() => push(&mut out.problems, over),
                    Way::Under if !under.is_empty() => push(&mut out.problems, under),
                    Way::Fine => out.content = true,
                    Way::Unclear => out.unclear = true,
                    _ => {}
                }
                break;
            }
        }
    }
    out.content &= out.problems.is_empty();
    out
}

/// A doubled or dropped double letter, or one letter off a long word. Anything looser would read
/// "could" as "cold" and "thing" as "thin".
fn misspelled(name: &str, token: &str) -> bool {
    let plain = |w: &str| {
        let mut c: Vec<char> = w.chars().collect();
        c.dedup();
        c.into_iter().collect::<String>().replace("ey", "y")
    };
    let long = name.chars().count().min(token.chars().count()) >= 7;
    token.chars().count() >= 5 && (plain(name) == plain(token) || long && typos(name, token) == 1)
}

/// Whether a part is only a place here, as in "in the middle" or "up top".
fn placed(clause: &[String], i: usize) -> bool {
    let place = ["middle", "center", "centre", "top", "bottom"].contains(&clause[i].as_str());
    let before = |n: usize| i.checked_sub(n).map_or("", |j| clause[j].as_str());
    place
        && (before(1) == "up" || (["in", "at"].contains(&before(2)) && before(1) == "the"))
        && !any(clause, "nothing no missing hole empty stuck everything more")
}

fn push(list: &mut Vec<Problem>, p: Problem) {
    if !list.contains(&p) {
        list.push(p);
    }
}

#[derive(PartialEq)]
enum Way {
    Over,
    Under,
    Fine,
    Unclear,
}

fn way(clause: &[String], i: usize, sort: Sort, compares: bool, both: bool) -> Way {
    let before = &clause[..i];
    let not = any(before, NOT);
    let wish = any(clause, WISH) || both;
    let calm = any(before, CALM);
    let than = clause.iter().position(|t| t == "than");
    // "The reference is wider" is about what this one lacks.
    let theirs = any(&clause[..than.unwrap_or(clause.len()).min(i)], OTHERS);
    // "So much wider" is praise when it's about theirs.
    let too = any(before, "too") || (!theirs && run(clause, "so much"));
    let fond = any(clause, "love keep perfect great nice good thanks happy") || run(clause, "like it");
    let hands_off = run(clause, "dont touch") || run(clause, "dont change");
    // A voice or a drum is only off when something says it's loud or lost.
    let player = any(&clause[i..=i], "vocal voice singer vox lead voz voix drums snare kick");

    if hands_off || (fond && !wish && !too && !any(clause, NOT)) {
        return Way::Fine;
    }
    if run(before, "no more") {
        return Way::Over;
    }
    // In a comparison, only what comes before "than" is described, and only if it's clear how.
    if let Some(than) = than {
        let more = compares || any(&clause[..than], "more bigger louder stronger");
        let less = any(&clause[..than], "less smaller quieter weaker");
        return match i < than && more != less {
            true if more != theirs => Way::Over,
            true => Way::Under,
            false => Way::Unclear,
        };
    }
    // "Bring it back" wants more, "too far back" is too little, and "push it back" wants less.
    if sort == Part && any(clause, "back") {
        return match () {
            _ if any(clause, "far bring") => Way::Under,
            _ if any(clause, "push pull move") => Way::Over,
            _ => Way::Unclear,
        };
    }
    if let Some(at) = clause.iter().position(|t| any(std::slice::from_ref(t), COVERS)) {
        if sort == Part {
            return if i < at { Way::Over } else { Way::Under };
        }
    }
    if any(clause, "enough") {
        return if not { Way::Under } else { Way::Unclear };
    }
    if not && too {
        return Way::Fine;
    }
    // How big the picture is says how wide it is.
    if any(clause, "sides stereo width") && any(clause, "small tiny empty") {
        return Way::Under;
    }
    match sort {
        Fault if not && !any(before, "no nothing") => Way::Fine,
        Fault => Way::Over,
        Quality => {
            if not && wish && run(clause, "be this") {
                return Way::Over;
            }
            if not && wish && (compares || any(before, "more")) {
                return Way::Fine;
            }
            if too || calm {
                return Way::Over;
            }
            // "Other people's songs sound full" says that this one doesn't, and "open it out left and
            // right" asks for more without saying so.
            let lacks = theirs || any(before, "more bring push") || any(clause, "lost lacks lacking no");
            let opens = any(clause, "sides") && any(clause, "open spread bigger");
            if not || compares || wish || lacks || opens {
                return Way::Under;
            }
            Way::Over
        }
        Part => {
            // "Turn the highs down" asks for less. "Someone turned the highs down" says they're gone.
            let away = any(clause, "down out off");
            let done = any(clause, "turned pulled rolled took taken sucked got someone somebody");
            let asks = any(clause, "come turn bring pull roll take dial");
            if away && done {
                return Way::Under;
            }
            let next = |list: &str| i > 0 && any(&clause[i - 1..i], list);
            let calm = calm && (!player || next(CALM));
            if (away && asks) || calm || (too && (!player || any(clause, "loud"))) {
                return Way::Over;
            }
            let grows = any(clause, "piling building stacking adding");
            let over = ["takes over", "taking over", "out of control"].iter().any(|o| run(clause, o));
            if grows || over || (done && any(clause, "up")) {
                return Way::Over;
            }
            let there = run(clause, "isnt there") || run(clause, "arent there") || run(clause, "feel the");
            let up = any(clause, "up") && (asks || wish);
            let raise = up || any(clause, "more raise push boost") || (wish && any(clause, "louder"));
            if not || there || raise || any(before, "cant barely hardly") || any(clause, GONE) {
                return Way::Under;
            }
            if next("all") || run(before, "all i hear") || any(clause, HUGE) {
                return Way::Over;
            }
            if !player && (wish || any(clause, "use")) {
                return Way::Under;
            }
            Way::Unclear
        }
    }
}

/// What the song's readings say about one problem.
#[derive(Debug, Clone, Serialize)]
pub struct Reads {
    pub problem: Problem,
    /// "backs it up", "points the other way" or "can't tell".
    pub verdict: &'static str,
    pub text: String,
}

/// Which reading would show a problem, and whether it would be high or low.
const SHOWS: [(Problem, &str, bool); 15] = [
    ("dull", "sizzle", false),
    ("bright", "sizzle", true),
    ("harsh", "bite", true),
    ("buried", "bite", false),
    ("nasal", "nasal range", true),
    ("hollow", "boxy range", false),
    ("muddy", "body", true),
    ("thin", "body", false),
    ("boomy", "low end", true),
    ("light", "low end", false),
    ("spiky", "spikes", true),
    ("uneven", "swing", true),
    ("squashed", "peaks", false),
    ("wide", "width", true),
    ("narrow", "width", false),
];

/// Holds one song up against a problem. Songs differ from each other more than most problems change
/// them, so this only speaks when a reading is unusual, and it never overrules the words.
pub fn reads(problem: Problem, song: &Description) -> Reads {
    let shows = SHOWS.iter().find(|s| s.0 == problem);
    let rows = against_finished(song);
    let Some((row, high)) = shows.and_then(|s| Some((rows.iter().find(|r| r.reading == s.1)?, s.2))) else {
        let text = "No reading here tells this apart from an ordinary song.".into();
        return Reads { problem, verdict: "can't tell", text };
    };
    let verdict = match row.how_unusual {
        "usual" => "can't tell",
        _ if (row.this_db > 0.0) == high => "backs it up",
        _ => "points the other way",
    };
    let than = if row.this_db > 0.0 { "above" } else { "below" };
    let how = match row.how_unusual {
        "usual" => "which is ordinary".into(),
        rare => format!("and {rare} go that far"),
    };
    let text = format!(
        "The {} reading is {:.1} dB {than} the middle of finished songs, {how}.",
        row.reading,
        row.this_db.abs()
    );
    Reads { problem, verdict, text }
}
