//! What to do next: a move for each complaint, with its size, and what a reply such as "better, but
//! still" or "too far" asks of the last version. When it isn't clear, there's no move.
use crate::describe::{Description, RANGES};
use crate::finished::against_finished;
use crate::heard::{
    another_note, eases_that, everywhere, heard, heard_after, places, sizes, small_flaw, thoughts,
    turned_down, unmarked, without_mark, Ask, Problem, Spot, Thought, MOST_WORDS, REST,
};
use crate::phrases;
use crate::words::words;
use serde::Serialize;

/// A version that was made before: what was said, and the sound words that were used.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tried {
    pub name: String,
    pub from: String,
    pub said: String,
    pub sound: Vec<String>,
    /// The parts of the song it changed. Empty means all of it.
    pub at: Vec<String>,
    /// They chose this one, and nothing was made since. It comes last.
    pub picked: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Next {
    /// new, better, same, toofar, back, happy or unsure.
    pub follow: &'static str,
    /// The version to start from, when it isn't the newest one.
    pub from: Option<String>,
    /// Ready for `--sound`, most important first.
    pub moves: Vec<String>,
    /// Another move that fits their words as well as the first, for when they don't say where it is.
    pub or: Option<String>,
    /// Ready for `--at`, when they said when they hear it, or the last version only changed a part.
    pub at: Vec<String>,
    /// Sound words that went too far. `moves` takes some of them back.
    pub too_far: Vec<String>,
    /// What they like or don't want to lose, in their own words.
    pub keep: Vec<String>,
    /// Heard too, but for the mix.
    pub in_the_mix: Vec<String>,
    /// Parts of the sentence that nothing here understood.
    pub not_read: Vec<String>,
    /// The little it did understand, when most of it is in `not_read`. Then there are no moves.
    pub understood: Vec<String>,
    /// Instruments and voices the moves are meant for. A master can't change only those.
    pub parts: Vec<String>,
    /// What this rests on, in a sentence.
    pub because: String,
    /// It's a reply or a question that this knows, even when there's nothing to change.
    #[serde(skip)]
    pub known: bool,
    /// They named a sound, or used a wording we know, so it isn't only about the last change.
    #[serde(skip)]
    pub named: bool,
    #[serde(skip)]
    aims: Vec<Aim>,
    /// The newest version, when they said it's the one they like best.
    #[serde(skip)]
    chose: Option<(String, String)>,
}

/// Which part of the song a move is for. Without one, it's for the whole song.
#[derive(Debug, Clone, PartialEq)]
struct Aim {
    word: String,
    part: Option<Spot>,
    /// What they said about it.
    said: String,
}

const EVENER: &str = "evener-bass";

/// The sound word that eases a problem. Missing when it's for the mix.
fn word_for(a: &Ask) -> Option<&'static str> {
    Some(match (a.problem, a.name) {
        ("dull", "air" | "airy" | "aire" | "ar") => "airier",
        ("dull", _) => "brighter",
        (
            "harsh",
            "smooth" | "mellow" | "gentle" | "suave" | "doux" | "douce" | "macio" | "macia" | "aggressive"
            | "agressif" | "agressive" | "agresivo" | "agresiva" | "agressivo" | "agressiva",
        ) => "smoother",
        ("harsh", _) if a.highs => "darker",
        ("harsh", _) => "less-harsh",
        ("boxy", _) => "less-boxy",
        ("nasal", _) => "less-nasal",
        ("bright", _) => "darker",
        ("muddy", _) => "clearer",
        ("thin", _) => "fuller",
        ("cold", _) => "warmer",
        ("boomy", _) => "leaner",
        ("one-note", _) => EVENER,
        ("light", _) => "heavier",
        ("spiky", _) => "smoother",
        ("buried", _) => "forward",
        ("hollow", _) => "less-hollow",
        ("soft", _) => "punchier",
        ("squashed" | "distorted", _) => "open",
        ("uneven", _) => "tighter",
        ("stiff", _) => "looser",
        ("wide", _) => "narrower",
        ("narrow", _) => "wider",
        ("loud", _) => "quieter",
        ("quiet", _) => "louder",
        _ => return None,
    })
}

/// What each word helps with, for finding the one that was used, and what it brings on when it
/// goes too far. The last one is its opposite, if there is one.
#[rustfmt::skip]
const EFFECTS: [(&str, &str, &str, &str); 23] = [
    ("warmer", "cold thin harsh bright", "muddy dull", "clearer"),
    ("brighter", "dull buried", "bright", "darker"),
    ("airier", "dull", "bright", "darker"),
    ("darker", "bright harsh spiky", "dull", "brighter"),
    ("fuller", "thin cold light", "muddy boomy", "leaner"),
    ("heavier", "light thin", "boomy", "leaner"),
    ("leaner", "boomy muddy", "light thin", "heavier"),
    ("evener-bass", "one-note", "lost-note", ""),
    ("clearer", "muddy boomy dull buried", "thin cold", "warmer"),
    ("forward", "buried dull soft", "harsh vocal", "less-harsh"),
    ("less-harsh", "harsh spiky bright", "buried", "forward"),
    ("less-boxy", "boxy muddy", "hollow", "less-hollow"),
    ("less-nasal", "nasal", "hollow", "less-hollow"),
    ("less-hollow", "hollow", "boxy nasal", "less-boxy"),
    ("smoother", "spiky harsh bright", "", ""),
    ("punchier", "soft squashed", "", ""),
    ("tighter", "uneven", "squashed stiff", "looser"),
    ("looser", "squashed soft stiff", "uneven", "tighter"),
    ("open", "squashed soft distorted loud", "quiet", "louder"),
    ("wider", "narrow", "wide", "narrower"),
    ("narrower", "wide", "narrow", "wider"),
    ("louder", "quiet", "loud squashed distorted", "quieter"),
    ("quieter", "loud squashed", "quiet", "louder"),
];

/// The words that add to one range, or take from it, the one that does it most first. Measured on 24 songs: `fuller`
/// lifts the low end by about 2.4 dB, and `heavier` by 1.5 dB.
const ADDS_MOST: [(&str, &str); 5] = [
    ("boomy", "fuller heavier"),
    ("muddy", "warmer fuller"),
    ("bright", "brighter airier"),
    ("thin", "clearer leaner"),
    ("light", "leaner clearer"),
];

fn split(sound: &str) -> (&str, &str) {
    sound.split_once('=').unwrap_or((sound, ""))
}
fn sized(word: &str, size: Option<&str>) -> String {
    size.map_or(word.into(), |s| format!("{word}={s}"))
}

/// `brighter` on top of an `airier`, which already lifted some of what's missing: half a step, unless they want a lot.
fn after_airier(size: Option<&str>) -> String {
    sized("brighter", if size == Some("lot") { None } else { Some("little") })
}

/// The move that takes back most of what a word did.
fn take_back(word: &str, size: Option<&str>) -> String {
    format!("{word}=back{}", size.map_or(String::new(), |s| format!("-{s}")))
}
/// Whether it was itself a step back.
fn is_back(sound: &str) -> bool {
    split(sound).1.starts_with("back")
}
/// The same move once more, whichever way it went.
fn again(sound: &str, size: Option<&str>) -> String {
    match split(sound).0 {
        w if is_back(sound) => take_back(w, size),
        w => sized(w, size),
    }
}

/// Marks what's left to fix once they like the rest.
const LEFT: &str =
    "still only except apart left remaining todavia sigue solo salvo excepto encore sauf ainda exceto";

/// It turned out the way they wanted.
const RIGHT: [&str; 20] = [
    "that did it",
    "did the trick",
    "that fixed it",
    "what i wanted",
    "what i was after",
    "what i needed",
    "all i needed",
    "keeping this",
    "keeping it",
    "gostei muito",
    "ill take it",
    "calling it",
    "call it done",
    "me quedo con esta",
    "asi lo queria",
    "lo que queria",
    "ce que je voulais",
    "isso que eu queria",
    "ficar com essa",
    "ficar com esse",
];

fn has(list: &str, w: &str) -> bool {
    list.split_whitespace().any(|l| l == w)
}
fn any(c: &[String], list: &str) -> bool {
    c.iter().any(|t| has(list, t))
}
/// Whether any of these runs of words is in there.
fn runs(c: &[String], list: &[&str]) -> bool {
    let text = format!(" {} ", c.join(" "));
    list.iter().any(|l| text.contains(&format!(" {l} ")))
}

/// What one thought says about the last version, besides any sound it names.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cue {
    Back(Place),
    TooFar,
    Better,
    /// They ask for more of it, in so many words.
    More,
    Same,
    Unsure,
    Happy,
    /// An earlier version is worse than this one.
    Worse(Place),
    /// A question, or a "not" that says what it isn't: "is it better?", "it's not worse". That's no reason to
    /// change anything.
    Unclear,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Number(usize),
    /// "The first one" and "number 2", which can count from the versions they were choosing between.
    Nth(usize),
    Original,
    Before,
    /// "Two versions ago"
    Ago(usize),
}
use Cue::*;

fn number(t: &str) -> Option<usize> {
    let names = [
        "one uno un um",
        "two dos deux dois couple",
        "three tres trois",
        "four cuatro quatre quatro",
        "five cinco cinq",
        "six seis",
        "seven siete sept sete",
        "eight ocho huit oito",
        "nine nueve neuf nove",
        "ten diez dix dez",
    ];
    let named = names.iter().position(|l| has(l, t)).map(|i| i + 1);
    named.or_else(|| t.parse().ok().filter(|n| (1..100).contains(n)))
}

/// "Go back two versions", "undo the last two": how many, and where they say to go back.
fn steps(c: &[String]) -> Option<(usize, usize)> {
    let (i, n) = c.iter().enumerate().find_map(|(i, t)| Some((i, number(t)?)))?;
    let ahead = i.saturating_sub(4);
    let at = ahead
        + c[ahead..i]
            .iter()
            .rposition(|t| has("back undo revert scratch vuelve reviens volta deshaz annule desfaz", t))?;
    let things = "versions version steps step changes change edits edit moves move tweaks tweak rounds tries times ones \
        versiones pasos cambios etapes changements versoes passos mudancas";
    let counts =
        c[i + 1..].iter().find(|t| !has("of de", t)).is_none_or(|t| has(things, t) || has("and please", t));
    let between = c[at + 1..i]
        .iter()
        .all(|t| has("the last my your these those a of las los les os as ultimas ultimos", t));
    (counts && between).then_some((n, at))
}

/// Which version they point at, if any.
fn place(c: &[String]) -> Option<Place> {
    let next = |i: usize| c.get(i + 1).map_or("", |t| t.as_str());
    let thing = |t: &str| {
        has("one version versions take pass try attempt master was is es era est etait foi me suena soa sonne ficou", t)
            || t.is_empty()
    };
    for (i, t) in c.iter().enumerate() {
        // "Better than the last one" is good news.
        if i > 0 && any(&c[i.saturating_sub(3)..i], "than que") && !any(c, "worse peor pire pior") {
            continue;
        }
        let back = c.get(i + 2).is_some_and(|t| has("ago back earlier", t));
        if let Some(n) = number(t).filter(|_| back && has("versions steps rounds tries", next(i))) {
            return Some(Place::Ago(n));
        }
        if let Some(n) = t.strip_prefix('v').and_then(number) {
            return Some(Place::Number(n));
        }
        if has("version take versao number", t) {
            // "Let's take five" isn't about version 5.
            let amount = c.get(i + 2).is_some_and(|t| has("db decibels percent lu", t));
            if let Some(n) = number(next(i)).filter(|n| !amount && (*n < 4 || next(i).parse() == Ok(*n))) {
                return Some(if t == "number" { Place::Nth(n) } else { Place::Number(n) });
            }
        }
        // "2 sounds better" and "I like 2 more", but not "2 dB more"
        if let Ok(n @ 1..=2) = t.parse() {
            let wins = i == 0
                && has("sounds is was wins feels", next(i))
                && (next(i) == "wins" || any(&c[1..], "better best nicer winner"));
            let chosen = i > 0
                && (has("like liked love prefer pick picked choose chose", &c[i - 1])
                    && (next(i).is_empty() || has("better more best", next(i)))
                    || has("team say take keep with for to vote voted voting", &c[i - 1])
                        && next(i).is_empty());
            // "My pick is 2"
            let chosen = chosen
                || runs(&c[..i], &["pick is", "choice is", "vote is", "favorite is", "favourite is"])
                    && next(i).is_empty();
            // "2 is my favorite", "1 for me", and "2" on its own when they're asked which one
            let vote = i == 0
                && (c.len() == 1
                    || runs(
                        &c[1..c.len().min(5)],
                        &[
                            "for me",
                            "for us",
                            "it is",
                            "all the way",
                            "gets my",
                            "has my",
                            "is my favorite",
                            "is my favourite",
                            "is my pick",
                            "is my choice",
                            "is the keeper",
                            "is the one",
                        ],
                    ));
            if wins || chosen || vote {
                return Some(Place::Nth(n));
            }
        }
        // "Prefiero la 2", "a 2 ficou melhor", but not "la 2 dB"
        if let Ok(n @ 1..=2) = next(i).parse() {
            let after = c.get(i + 2).map_or("", |t| t.as_str());
            let amount = has("db decibels percent veces fois vezes", after);
            let article = has("la die", t) || has("a", t) && has("e es ficou me tem soa esta ta", after);
            if article && !amount {
                return Some(Place::Nth(n));
            }
        }
        let nth = [
            "first 1st primera primeira premiere",
            "second 2nd segunda deuxieme",
            "third 3rd tercera troisieme terceira",
        ];
        if let Some(n) = nth.iter().position(|l| has(l, t)) {
            if thing(next(i))
                || i > 0 && has("version versao", &c[i - 1])
                || has("la primera segunda", next(i))
                // "The first gets my vote"
                || has("gets got has", next(i)) && c.get(i + 2).is_some_and(|t| t == "my")
            {
                return Some(Place::Nth(n + 1));
            }
        }
        // "The mix I sent you", "what I uploaded"
        let theirs = "sent gave uploaded exported bounced brought mande envie pase subi envoye donne mandei enviei passei";
        let sent = has("mix mezcla mixage mixagem file bounce what", t) && any(&c[i + 1..], theirs);
        let own = has("mix mezcla mixage mixagem", t)
            && any(&c[i.saturating_sub(2)..i], "my raw rough untouched own mi mon minha meu");
        if has("original originale", t) || sent || own || t == "scratch" && i > 0 && c[i - 1] == "from" {
            return Some(Place::Original);
        }
        if has("previous anterior precedente earlier before avant antes prior", t)
            || (has("last old older other", t) && thing(next(i)) && !next(i).is_empty())
            || (t == "last" && has("change edit tweak move", next(i)))
        {
            return Some(Place::Before);
        }
    }
    None
}

const NEVER: &str = "not isnt wasnt dont doesnt didnt never no cant couldnt";

/// The two versions they put next to each other: "v1 and v3", "number 1 from number 2", "1 and 2".
fn two_places(c: &[String]) -> Option<[Place; 2]> {
    let at = |i: usize| c.get(i).map_or("", |t| t.as_str());
    let joins = "and or vs versus from to y et e o ou con com avec";
    let mut found: Vec<Place> = Vec::new();
    // "One or two things" and "1 or 2 dB" are no versions.
    let counts = |i: usize| {
        let on = "is are sound sounds feel both equally the just as about at really apart same so but and for to a";
        !at(i).is_empty() && !has(on, at(i))
    };
    for (i, t) in c.iter().enumerate() {
        let before = |n: usize| i.checked_sub(n).map_or("", at);
        let next_to = |a: &str, b: &str| {
            let end = if number(at(i + 2)).is_some() && has(joins, at(i + 1)) { i + 3 } else { i + 1 };
            has(joins, a) && number(b).is_some() && !counts(end)
        };
        let one = match t.as_str() {
            _ if t.strip_prefix('v').and_then(number).is_some() => {
                t.strip_prefix('v').and_then(number).map(Place::Number)
            }
            _ if has("number", before(1)) => number(t).map(Place::Nth),
            _ if has("version take versao", before(1)) => number(t).map(Place::Number),
            _ if next_to(at(i + 1), at(i + 2)) || next_to(before(1), before(2)) => number(t).map(Place::Nth),
            "first" | "primera" | "primeira" | "premiere" => Some(Place::Nth(1)),
            // "On second thought"
            "second" if at(i + 1).starts_with("thought") => None,
            "second" | "segunda" | "deuxieme" => Some(Place::Nth(2)),
            "original" => Some(Place::Original),
            "mix" if before(1) == "my" => Some(Place::Original),
            _ => None,
        };
        found.extend(one.filter(|p| !found.contains(p)));
    }
    let [a, b] = found.as_slice() else { return None };
    Some([*a, *b])
}

/// "Sound the same", "no difference between", "can't tell them apart", but not "have the same problem".
fn alike(c: &[String]) -> bool {
    let no = "no not cant cannot dont didnt doesnt arent isnt zero hardly barely little nothing ninguna ningun no aucune nao nenhuma";
    let same = c.iter().position(|t| t == "same").is_some_and(|i| {
        c.get(i + 1).is_none_or(|t| has("to as here really tbh honestly for thing song file though lol", t))
    });
    let same = same
        || any(c, "identical igual iguales iguais identicas pareil pareilles indistinguishable alike")
        || runs(c, &["exactly like", "just like", "la meme chose", "lo mismo", "a mesma coisa"]);
    let differs = "difference differences different tell apart distinguish diferencia diferenca difference";
    match same {
        true => !any(c, no),
        false => any(c, no) && any(c, differs),
    }
}

/// The names of the two they can't tell apart, if they say which.
fn the_same(all: &[Thought], tried: &[Tried], last: &Tried) -> Option<[String; 2]> {
    let name = |p: Place, c: &[String]| Some(which(p, c, tried, last)).filter(|w| w.len() == 1)?.pop();
    let named = all.iter().find_map(|t| {
        // "V1 has the same problem as v2" doesn't say so. "V1 and v2? Can't tell them apart" does.
        let says = alike(&t.words) || any(&t.words, "difference different") || t.words.len() < 5;
        let [a, b] = two_places(&t.words).filter(|_| says)?;
        Some([name(a, &t.words)?, name(b, &t.words)?]).filter(|[a, b]| a != b)
    });
    let both = || {
        let says = |t: &Thought| {
            runs(
                &t.words,
                &[
                    "the two",
                    "these two",
                    "both versions",
                    "both of them",
                    "both sound",
                    "either of them",
                    "los dos",
                    "las dos",
                    "les deux",
                    "os dois",
                    "as duas",
                ],
            )
        };
        all.iter().any(says).then(|| {
            last_pair(tried, last)
                .map(|p| p.map(String::from))
                .unwrap_or([last.from.clone(), last.name.clone()])
        })
    };
    named.or_else(both)
}

/// What a thought says about the last version, once a "not" in front of it and a question are counted in.
fn cue(t: &Thought, named: bool, complains: bool) -> Option<Cue> {
    let c = &t.words;
    let found = plain_cue(c, named, complains);
    // "Did you change anything?" says they can't hear it.
    let nothing = [
        "change anything",
        "anything change",
        "do anything",
        "anything different",
        "cambio algo",
        "mudou alguma coisa",
    ];
    if t.asked {
        let between = two_places(c).is_some() && any(c, "difference different") && any(c, "any even");
        return Some(if runs(c, &nothing) || between { Same } else { Unclear });
    }
    let (found, at) = found?;
    // "It would be better if it wasn't so harsh" isn't about the last change.
    if named && found == Better && any(c, "would could should wouldnt couldnt itd thatd if") {
        return None;
    }
    // "I'm not sure it's better", "nothing's worse", "it could be worse"
    let doubts = [
        "doubt its",
        "doubt it",
        "not sure",
        "not convinced",
        "not certain",
        "could be worse",
        "nothing is worse",
        "nothings worse",
        "no se si",
    ];
    if runs(c, &doubts) && !matches!(found, Unsure) {
        return Some(Unclear);
    }
    if t.unsure && matches!(found, Better | More | Happy | Same) {
        return Some(Unclear);
    }
    if !denied(c, at) {
        return Some(found);
    }
    Some(match found {
        Better => Same,
        // "Don't go any further" means it's far enough. "It isn't going the right way" doesn't say what is.
        More if any(c, "dont no stop never shouldnt nao") => Happy,
        Unsure | Happy => return None,
        _ => Unclear,
    })
}

/// "Not enough of the rest" says what one thing drowns out, and nothing about the last change.
fn of_the_rest(c: &[String]) -> bool {
    let rest = "rest other others everything anything else";
    spot(c, &["enough of", "too little of"]).is_some_and(|at| any(&c[at + 2..], rest))
}

/// Whether there's a "not" right before a word that it belongs to.
fn denied(c: &[String], at: usize) -> bool {
    const NOT: &str = "not dont doesnt didnt isnt wasnt arent werent aint never cant cannot wont wouldnt shouldnt hasnt havent hadnt \
        hardly barely scarcely without nor no nao nunca jamais ni pas ne sin sans sem";
    let from = at.saturating_sub(5);
    let Some(no) = c[from..at].iter().rposition(|t| has(NOT, t)).map(|i| i + from) else { return false };
    let between = &c[no + 1..at];
    // "Not this, it's worse" without the comma. "I don't think it's worse" is one thought.
    let over = any(between, "its thats and but now just");
    let thinks = any(between, "think say call feel believe find know mean see creo digo crois");
    let why =
        no > 0 && c[no - 1] == "why" || c[no] == "no" && no + 1 == at && no == 0 && has("go way", &c[at]);
    !(why || over && !thinks)
}

/// "Restore v1", "can you bring the original back": the version they want put back, and where the order starts.
/// Whatever else they say is about something else.
fn orders_back(c: &[String]) -> Option<(Place, usize)> {
    const ORDERS: [&str; 34] = [
        "go back",
        "back to",
        "return to",
        "returning to",
        "revert",
        "undo to",
        "undo back",
        "roll back",
        "rollback",
        "restore",
        "reset to",
        "rewind to",
        "start over from",
        "start again from",
        "switch back",
        "bring back",
        "put back",
        "volver a",
        "volvamos a",
        "volvemos a",
        "vuelve a",
        "regresa a",
        "regresemos a",
        "restaura",
        "reviens a",
        "revenons a",
        "revenir a",
        "retourne a",
        "retournons a",
        "restaure",
        "volta para",
        "voltar para",
        "volta pra",
        "voltar pra",
    ];
    // "Bring v1 back"
    let around = |i: usize| {
        let end = (i + 1..c.len().min(i + 7)).find(|j| c[*j] == "back")?;
        has("bring put give get take need want have", &c[i]).then_some(&c[i..end])
    };
    let version = |words: &[String]| {
        let end = (1..=words.len()).find(|n| place(&words[..*n]).is_some())?;
        // "Bring back the bass of v1" and "restore the original brightness" are about the sound.
        let sound = words[..words.len().min(end + 1)].iter().any(|t| crate::heard::says_sound(t));
        place(&words[..end])
            .filter(|p| !sound && matches!(p, Place::Number(_) | Place::Nth(_) | Place::Original))
    };
    (0..c.len()).find_map(|i| {
        // "Why did you go back to v1?" and "when I go back to v1" are no orders.
        let told = !any(&c[..i], "did when whenever if went every time");
        let order = ORDERS.iter().any(|o| c[i..].starts_with(&words(o)));
        let after = if order { Some(&c[i..]) } else { around(i) };
        Some((after.filter(|_| told).and_then(version)?, i))
    })
}

/// The first of these words or runs of words, and where it is.
fn spot(c: &[String], list: &[&str]) -> Option<usize> {
    list.iter()
        .filter_map(|l| {
            let len = l.split(' ').count();
            (0..c.len())
                .find(|i| c.get(*i..i + len).is_some_and(|w| w.iter().zip(l.split(' ')).all(|(a, b)| a == b)))
        })
        .min()
}
fn first(c: &[String], list: &str) -> Option<usize> {
    c.iter().position(|t| has(list, t))
}

/// The same without them, with the place of the word that says it.
fn plain_cue(c: &[String], named: bool, complains: bool) -> Option<(Cue, usize)> {
    if wants_better(c) || likes_both(c) {
        return None;
    }
    // "Undo some of that" isn't "undo that".
    // "Back to v2 and pull it back a little" goes to v2 first.
    if let Some((at, _)) = eases_that(c).filter(|_| !named && place(c).is_none()) {
        return Some((TooFar, at));
    }
    if let Some((n, at)) = steps(c) {
        return Some((Back(Place::Ago(n)), at));
    }
    if let Some((p, at)) = orders_back(c) {
        return Some((Back(p), at));
    }
    let place = place(c);
    // "V1 and v2 sound the same"
    if two_places(c).is_some() && alike(c) {
        return Some((Same, 0));
    }
    let best = [
        "couldnt be better",
        "cant be better",
        "cant get better",
        "cant get any better",
        "doesnt get better",
        "doesnt get any better",
        "wont get better",
        "couldnt be happier",
        "never been happier",
        "never sounded better",
        "cant complain",
        // "No need for more"
        "enough more",
    ];
    if runs(c, &best) {
        return Some((Happy, 0));
    }
    // Between liking it and not.
    let tepid = [
        "dont hate",
        "dont love",
        "dont mind it",
        "not unhappy",
        "not bad",
        "isnt bad",
        "not terrible",
        "dont leave",
        "less is more",
        "more is less",
        "more or less",
    ];
    if (!named || c.len() <= 5) && runs(c, &tepid) {
        return Some((Unsure, 0));
    }
    // "You don't need to change anything", "no more changes"
    let done = [
        "no more changes",
        "no more change",
        "no changes needed",
        "no change needed",
        "no need to change",
        "dont need to change",
        "dont have to change",
        "no mas",
        "ya no mas",
        "pas plus",
        "nao precisa mudar",
        "no hace falta cambiar",
    ];
    let last_word = c.len() <= 3 || !runs(c, &["no mas"]);
    if !named && last_word && runs(c, &done) {
        return Some((Happy, 0));
    }
    // "Don't change a thing" leaves all of it alone. With a name after it, that's `keep`.
    let leave = [
        "dont change",
        "dont touch",
        "no cambies",
        "no toques",
        "nao mude",
        "nao mexe",
        "nao mexa",
        "nao muda",
        "ny touche",
        "ny touchez",
        "touche pas",
        "change nothing",
        "dare change",
        "dare touch",
    ];
    if !named && (runs(c, &leave) || c.first().is_some_and(|t| t == "ne") && any(c, "change touche")) {
        return Some((Happy, 0));
    }
    let two = [
        "in between",
        "split the difference",
        "somewhere between",
        "halfway between",
        "entre las dos",
        "entre les deux",
        "entre as duas",
    ];
    if runs(c, &two) || c.first().is_some_and(|t| t == "between") {
        return Some((TooFar, 0));
    }
    let goes = [
        "go back",
        "going back",
        "went back",
        "back to",
        "switch back",
        "return to",
        "start over",
        "start from",
        "work from",
        "carry on from",
        "go on from",
        "continue from",
        "keep going from",
        "pick up from",
        "build on",
        "give me",
        "stick with",
        "stay with",
        "stay on",
        "volver a",
        "vuelve a",
        "volta para",
        "voltar para",
        "revenir a",
        "reviens a",
        "revenons a",
    ];
    let likes = "prefer preferred prefiero prefero preferais prefere preferia liked like better best closer nah gustaba gusta mejor mieux melhor use want undo revert keep aimais gostava worse nicer winner favourite favorite favorita favori preferee meilleure fav vote votes voted voting voto likes loves pick picks picked picking choice chose chosen leaning release releasing finalize finalise ship approve";
    if let Some(p) = place {
        let wins = [
            "the one",
            "reaching for",
            "reach for",
            "had more",
            "has more",
            "had the",
            "was right",
            "wins",
            "it right",
            "rather have",
            "cant stop",
            "roll with",
            "rolling with",
            "lock in",
            "going back to",
            "end up on",
            "back on",
            "on repeat",
            "keep on",
            "goes to",
            "money on",
            "went with",
            "went for",
            "more into",
            "does it for",
            "feels right",
            "speaks to me",
            "grabbed me",
            "grabs me",
            "in my head",
            "gonna say",
            "go with",
            "going with",
            "moneys on",
            "down for",
            "keeper",
            "go to",
            "it is",
            "takes it",
            "has it",
            "nails it",
            "nailed it",
            "hits different",
            "where its at",
            "all the way",
            "team",
            "me quedo con",
            "je garde",
            "fico com",
            "tenia mas",
            "avait plus",
            "tinha mais",
        ];
        // "I played v1 for my friends" and "I hear a click in v1" don't choose it.
        let mentions = any(
            c,
            "played listened showed sent shared emailed uploaded skip skips skipping skipped hearing folder",
        ) || has("where wheres", &c[0])
            || runs(c, &["is listening", "are listening"]);
        let prefers = "prefer preferred like liked better best nicer closer love loved want vote votes pick favorite favourite worse";
        // "I like parts of v1" doesn't choose all of it, and "the one my label had" says which one it was.
        let some = runs(
            c,
            &[
                "parts of",
                "bits of",
                "some of",
                "things about",
                "aspects of",
                "the one my",
                "the one they",
                "the one he",
                "the one she",
            ],
        );
        let chooses = any(c, prefers) || any(c, "than") || runs(c, &wins) || runs(c, &goes);
        if mentions && !chooses || some {
            return None;
        }
        // "V1 beats v2" and "v1 over v2"
        let beat = first(c, "beats over beat edges tops trumps")
            .or(spot(c, &["instead of", "rather than"]))
            .filter(|_| two_places(c).is_some() && !any(c, NEVER));
        if let Some(p) = beat.and_then(|at| self::place(&c[..at])) {
            return Some((Back(p), 0));
        }
        // "I hear a difference between v1 and v2" and "neither v1 nor v2"
        let pair = two_places(c).is_some();
        if pair
            && (any(c, "neither nor ni")
                || any(c, "difference different differ and y et e") && !any(c, prefers))
        {
            return Some((Unclear, 0));
        }
        // "V1 has less punch", but not "v1 has less mud"
        let less = c.iter().position(|t| has("less lacks lacking menos moins", t)).and_then(|i| c.get(i + 1));
        let less = less.filter(|_| any(c, "has had lacks lacking tiene tenia avait tem tinha"));
        if !pair
            && less.is_some_and(|t| crate::heard::says_sound(t) && !crate::heard::is_fault(t))
            && !any(c, prefers)
            && !tells(c)
        {
            return Some((Unclear, 0));
        }
        // "V1 was my favorite until I heard v2", but not "until v2 ruined it"
        let heard = "heard hear played listened tried came escuche oi entendu ecoute ouvi escutei";
        let before = c.iter().position(|t| t == "before").filter(|at| {
            let newer = matches!(self::place(&c[at + 1..]), Some(Place::Number(_)));
            newer
                && (crate::heard::complains(&c[*at..])
                    || any(&c[*at..], "ruined made turned got became went")
                        && !any(&c[*at..], "better good right"))
        });
        if let Some(at) = first(c, "until hasta jusqua ate").or(before) {
            let (before, after) = (self::place(&c[..at]), self::place(&c[at..]));
            let found = match (before, after) {
                (_, Some(p)) if any(&c[at..], heard) && !crate::heard::complains(&c[at..]) => Some(Back(p)),
                _ if any(&c[..at], NEVER) || crate::heard::complains(&c[..at]) => None,
                (Some(p), Some(_)) => Some(Back(p)),
                // "It was perfect until v2"
                (None, Some(p)) => Some(Worse(p)),
                _ => None,
            };
            if let Some(found) = found {
                return Some((found, 0));
            }
        }
        // "The last one is the winner" could be the one they're hearing.
        let best = "winner favourite favorite best mejor meilleure meilleur melhor";
        if p == Place::Before && any(c, best) && any(c, "last latest") && !any(c, "more than") {
            return Some((Unsure, 0));
        }
        // "Not as good as v1" and "worse than v1" want v1. "V1 is worse" doesn't.
        let short = [
            "as good as",
            "as nice as",
            "as much as",
            "as well as",
            "tan bueno como",
            "aussi bien que",
            "tao bom quanto",
        ];
        // "V2 isn't as good as v1" is about both, and wants the second.
        let after = |list: &[&str]| spot(c, list).and_then(|at| self::place(&c[at..])).unwrap_or(p);
        if runs(c, &short) && any(c, "not isnt wasnt doesnt dont no pas nao") {
            return Some((Back(after(&short)), 0));
        }
        if any(c, "worse peor pire pior") {
            let than = runs(c, &["worse than", "peor que", "pire que", "pior que", "pior do que"]);
            let theirs = than
                && !runs(
                    c,
                    &[
                        "than this",
                        "than these",
                        "than now",
                        "than that",
                        "que esta",
                        "que esto",
                        "que esse",
                        "que essa",
                    ],
                );
            let at = first(c, "worse peor pire pior").unwrap_or(0);
            return Some((
                if theirs {
                    Back(after(&["worse than", "peor que", "pire que", "pior que", "pior do que"]))
                } else {
                    Worse(p)
                },
                at,
            ));
        }
        // Whoever names an earlier version wants it, unless it's a comparison or a complaint.
        let compares =
            any(c, "than que same like as compared versus vs unlike identical igual meme mesma mesmo");
        let compares = compares
            && !runs(
                c,
                &["than this", "than these", "than now", "que esta", "que esto", "que ca", "que essa"],
            );
        // "V1 please" and "v1 with more air" ask for it. In "v1 was for the video" there's more that nobody has read, so
        // it's better to ask.
        const FILLER: &str = "was were rough sent uploaded v version take number nr no1 the a an one ones it is lets let us go going with for me my i id ill im we \
            please pls then just to at on of in and but so ok okay yes yeah yep yup well actually honestly maybe probably definitely think guess \
            again still too more less bit little touch some from needs need wants should have get put do can could would that this now all way day every time \
            back again first second third last earlier older previous old original mix mine hands down easy easily sure fine really \
            say saying said voting vote pick picked picks picking choose chose choosing chosen everyone everybody they he she both \
            la el le los las un una uno une por favor mas con y pero de del para version versao primera primeira premiere segunda \
            deuxieme numero sil te vous plait avec plus et mais alors com o a os as e eu yo je me prends mejor quiero quero veux \
            dame da moi damela esa ese esta tomemos vamos vayamos usemos usa usar use using used usando";
        let read = |t: &String| {
            has(FILLER, t) || number(t).is_some() || t.strip_prefix('v').is_some_and(|n| number(n).is_some())
        };
        let sounds = c.iter().any(|t| crate::heard::says_sound(t));
        let plain =
            c.iter().all(|t| read(t) || crate::heard::says_sound(t)) && !(sounds && any(c, "is sounds has"));
        let than = runs(c, &["than this", "than these", "than now"]);
        // "V1 still breathed"
        let still = c.iter().take(4).any(|t| t == "still")
            && any(c, "had breathed sounded felt worked was")
            && c[0] != "still";
        // "Before" is in many sentences that aren't about a version.
        let named = if p == Place::Before {
            c.len() <= 4 && !named
        } else {
            !complains && !compares && (plain || still || than)
        };
        // "Not the first one", but "v1 didn't have this problem" is why they want it.
        let had = [
            "wasnt so",
            "wasnt as",
            "wasnt this",
            "didnt have this",
            "didnt have that",
            "didnt do that",
            "didnt do this",
            "isnt so",
            "isnt as",
        ];
        let had = |c: &[String]| {
            runs(c, &had) && !any(c, "good nice great clear warm full wide open punchy loud better")
        };
        if had(c) {
            return Some((Back(p), 0));
        }
        let refuses = any(c, "not isnt wasnt dont doesnt didnt never wouldnt shouldnt cant no nao pas")
            && !runs(c, &["why dont", "why not"]);
        if refuses && !runs(c, &wins)
            || runs(c, &["wouldnt go", "wont go", "dont go"])
            || c.ends_with(&words("needs to go"))
            || c.ends_with(&words("has to go"))
        {
            return Some((Unclear, 0));
        }
        if runs(c, &goes) || any(c, likes) || !complains && runs(c, &wins) || named {
            return Some((Back(p), 0));
        }
    }
    if let Some(at) = spot(
        c,
        &[
            "go back",
            "undo",
            "undo that",
            "revert",
            "scratch that",
            "take that back",
            "put it back",
            "way it was",
            "how it was",
            "like it was",
            "before you touched it",
            "roll back",
            "como estaba",
            "como antes",
            "comme avant",
            "celle davant",
            "como era",
            "start over",
            "vuelve atras",
            "volver atras",
            "deshaz",
            "reviens en arriere",
            "annule",
            "volta atras",
            "desfaz",
        ],
    )
    // "When I go back to the studio"
    .filter(|_| place.is_some() || !any(c, "studio home work bed sleep office car house"))
    {
        return Some((Back(if runs(c, &["start over"]) { Place::Original } else { Place::Before }), at));
    }
    if let Some(at) = first(c, "worse peor pire pior") {
        return Some((Back(Place::Before), at));
    }
    let further = [
        "halfway there",
        "not far enough",
        "far from",
        "right direction",
        "good direction",
        "right track",
        "getting there",
        "there yet",
        "more of that",
        "more of the same",
        "keep going",
        "keep pushing",
        "double it",
        "go further",
        "too subtle",
        "not enough",
        "isnt enough",
        "wasnt enough",
        "isnt far enough",
        "wasnt far enough",
        "doesnt go far enough",
        "didnt go far enough",
        "too timid",
        "too little",
        "not quite enough",
        "not quite there",
        "almost there",
        "nearly there",
        "another notch",
        "one more step",
        "another step",
        "more rope",
        "a pelin more",
        "on the right lines",
        "getting somewhere",
        "more like it",
        "not quite",
        "not there",
        "were close",
        "so close",
        "pretty close",
        "very close",
        "just shy",
        "falta poco",
        "falta pouco",
        "ya casi",
        "quase la",
        "on y est presque",
        "encore plus",
        "dale mas",
        "manda mais",
        "vas y encore",
        "even more",
        "a step further",
        "sigue asi",
        "continue comme ca",
        "continua assim",
        "buen camino",
        "bonne voie",
        "bom caminho",
    ];
    if let Some(at) = spot(c, &further).filter(|_| !named && !of_the_rest(c)) {
        return Some((More, at));
    }
    let past = [
        "too far",
        "gone past",
        "went past",
        "past it",
        "overshot it",
        "a step too",
        "other way",
        "opposite",
        "wrong way",
        "wrong direction",
        "over the top",
        "se paso",
        "te pasaste",
        "se te fue la mano",
        "passou do ponto",
        "exagerou",
        "trop loin",
        "too strong",
        "heavy handed",
        "went overboard",
        "overkill",
        "easy there",
        "tone it down",
        "bring it back down",
        "la has pasado",
        "un peu fort",
        "vas y mollo",
        "pesou a mao",
        "too extreme",
        "not so much",
        "not that much",
        "not as much",
        "lo contrario",
        "le contraire",
        "o contrario",
    ];
    // "Pull it back", but not "just got back" or "send it back to me".
    let away = |j: usize| {
        c.get(j + 1).is_some_and(|t| t == "to") && !any(&c[c.len().min(j + 2)..], "where how what")
    };
    let eased = any(c, "it that this back")
        && (0..c.len()).any(|j| {
            has("back down off", &c[j])
                && any(&c[j.saturating_sub(4)..j], "dial ease pull scale tone bring roll take")
                && !away(j)
        })
        || runs(
            c,
            &[
                "back it off",
                "back that off",
                "back this off",
                "back it down",
                "back off",
                "step back",
                "back a bit",
                "back a touch",
                "back a little",
                "back a notch",
            ],
        );
    let over = first(c, "overdid overshot overdone overdoing overcooked overdo exagerado pasaste");
    // "Not that much better" is hardly a change.
    let compares = runs(c, &["much better", "much different", "much closer", "much of a"]);
    if let Some(at) = spot(c, &past).or(over).filter(|_| !compares) {
        return Some((TooFar, at));
    }
    // "More consistent" names a wish of its own. "A tiny bit more" is all about the last change.
    let size_only = |t: &&String| {
        !has("any no not bit more further farther less mas menos plus moins mais push touch hair tad smidge tiny little poco peu pouco notch please maybe \
            honestly tbh hmm hm lot way one could would can go give still yet encore even just quite again we us id ok um so dale tiquinho tiquito poquitin poquito pouquinho un me lo", t)
    };
    let more_said = phrases::says_something(&c.iter().filter(size_only).cloned().collect::<Vec<_>>());
    if !named {
        let much = spot(c, &["too much"]).or(first(c, "trop demasiado demais"));
        let less = first(c, "less menos moins").filter(|_| !more_said);
        let eased = first(c, "dial ease pull scale tone bring roll take back").filter(|_| eased);
        if let Some(at) = much.or(less).or(eased).or(first(c, "halfway ease")) {
            return Some((TooFar, at));
        }
    }
    // "The verse and chorus are the same size" isn't about the last change.
    let after = c.iter().position(|t| t == "same").map(|i| c.get(i + 1).map_or("", |t| t.as_str()));
    let ends_same =
        after.is_some_and(|t| t.is_empty() || has("to as thing file problem issue here tbh really song", t));
    let same = [
        "cannot find it",
        "cant find it",
        "zero difference",
        "hear what you did",
        "like before",
        "same as before",
        "no oigo",
        "no escucho",
        "nentends pas",
        "entends pas",
        "rien na change",
        "nao ouvi",
        "nao senti",
        "ta igual",
        "same old",
        "cant hear it",
        "press the button",
        "changes nothing",
        "changed nothing",
        "hardly notice",
        "barely notice",
        "barely noticeable",
        "hardly noticeable",
        "hardly tell",
        "barely tell",
        "barely hear",
        "hardly hear",
        "noto nada",
        "nentends rien",
        "mudou alguma coisa",
        "no difference",
        "no change",
        "nothing changed",
        "didnt change",
        "didnt do anything",
        "didnt do much",
        "did nothing",
        "not much different",
        "sounds identical",
        "cant tell the difference",
        "cant tell them apart",
        "couldnt tell them apart",
        "sigue igual",
        "no noto",
        "nada cambio",
        "ne change",
        "rien change",
        "aucun changement",
        "sin cambios",
        "nada mudou",
        "mudou nada",
        "lo mismo",
        "pareil quavant",
        "a mesma coisa",
        "not getting it",
        "dont get it",
        "dont hear it",
        "not hearing it",
        "pas de difference",
        "la meme chose",
        "continua igual",
        "nao mudou",
        "na mesma",
    ];
    let differs =
        any(
            c,
            "difference diferencia diferenca change changed changes different cambia cambiado cambie mudado",
        ) && any(c, "dont cant not no pas didnt nao aucune ninguna nenhuma hardly barely doesnt isnt hasnt");
    let anything = [
        "notice much",
        "hear much",
        "do anything",
        "doing anything",
        "change anything",
        "changed anything",
        "changes anything",
        "done anything",
    ];
    if runs(c, &anything) && any(c, "dont cant not didnt doesnt isnt hasnt havent hardly barely did does") {
        return Some((Same, 0));
    }
    if let Some(at) = spot(c, &same).filter(|_| !named || !differs) {
        return Some((Same, at));
    }
    if differs {
        return Some((Same, 0));
    }
    if ends_same || any(c, "identical igual pareil unchanged nope") {
        return Some((Same, first(c, "same identical igual pareil unchanged nope").unwrap_or(0)));
    }
    if let Some(at) = first(c, "better closer almost nearly helped helps improved improvement improving mejor mejoro casi mieux presque melhor melhorou quase progress")
    {
        return Some((Better, at));
    }
    // "It didn't help"
    if let Some(at) = first(c, "help helping work improve").filter(|at| denied(c, *at)) {
        return Some((Better, at));
    }
    // "I can't hear it any more" doesn't ask for more.
    let more = c.iter().enumerate().position(|(i, t)| {
        let again = i > 0 && c[i - 1] == "any" && c.len() == i + 1 && !any(c, "dont");
        has("more mas plus mais push further farther", t) && !again
    });
    if let Some(at) = more
        .or(spot(c, &["encore un peu", "encore un petit peu", "encore un tout petit"]))
        .filter(|_| !named && !more_said)
    {
        let no = any(c, "no not dont stop never nao pas");
        return Some((if no { Happy } else { More }, if no { 0 } else { at }));
    }
    if !named
        && (any(c, "hmm hm unsure dunno weird strange off maybe")
            || runs(c, &["not sure", "dont know", "let me", "ill listen", "no se", "je sais pas", "nao sei"]))
    {
        return Some((Unsure, 0));
    }
    let glad = "lovely gorgeous favourite favorite perfect perfecto perfecta parfait perfeito love great good nice yes yep yeah happy pleased satisfied exactly otimo genial awesome amazing beautiful works done nailed approved cool fechou listo bingo winner nickel impec clavado massa goosebumps chills excelente bien bom";
    let that = [
        "thats it",
        "just right",
        "thats the one",
        "gets my vote",
        "has my vote",
        "ship it",
        "ship that",
        "spot on",
        "sold",
        "me encanta",
        "jadore",
        "adorei",
        "wouldnt change",
        "asi esta bien",
        "asi se queda",
        "se queda asi",
        "dejalo asi",
        "dejala asi",
        "on laisse comme ca",
        "laisse comme ca",
        "ne touche plus",
        "reste comme ca",
        "fica assim",
        "deixa assim",
        "send it",
        "print it",
        "bounce it",
        "chefs kiss",
        "stop there",
        "leave it there",
        "this is it",
        "there it is",
        "nothing to add",
        "nothing to change",
        "no complaints",
        "nothing wrong",
        "nothings wrong",
        "nothing is wrong",
        "no notes",
        "cant fault",
        "sounds right",
        "wouldnt touch",
        "dont touch a thing",
        "cest ca",
        "on touche plus",
        "eso es",
        "agora sim",
        "ahora si",
        "exactement ca",
        "exactamente",
        "e isso",
        "isso ai",
        "queda perfecto",
        "pode mandar",
        "teared up",
        "on garde",
        "cest bon",
        "lets go",
        "were done",
    ];
    // "I'd love it to be softer" is a wish.
    let wish = runs(c, &["id love", "would love", "love to", "love it to"]);
    // "Exactly what I was after", but not "not what I was after"
    let unsaid = "back off down further not no isnt wasnt didnt dont havent hasnt nao pas ni if would could should almost nearly";
    if let Some(at) = spot(c, &RIGHT).filter(|_| !named && !any(c, unsaid)) {
        return Some((Happy, at));
    }
    if c.len() == 1 && has("super top", &c[0]) {
        return Some((Happy, 0));
    }
    if let Some(at) = spot(c, &that).filter(|_| !named && !runs(c, &["send it back"])) {
        return Some((Happy, at));
    }
    if let Some(at) =
        first(c, glad).filter(|_| !named && !wish && !any(c, "not but dont would could should if"))
    {
        return Some((Happy, at));
    }
    None
}

/// How much, for a reply that names no sound: "almost, just a bit more". "Not quite" only says it isn't
/// there yet.
fn size_said(all: &[&[String]]) -> Option<&'static str> {
    all.iter().find_map(|c| sizes(c).iter().find(|s| c[s.0] != "quite" && c[s.1] != "quite").map(|s| s.2))
}

/// The word that was used for a problem before, newest first.
fn used_for<'a>(a: &Ask, tried: &[&'a Tried]) -> Option<(String, &'a Tried)> {
    let own = word_for(a)?;
    let word = |s: &String| split(s).0.to_string();
    let exact = |t: &Tried| t.sound.iter().find(|s| split(s).0 == own).map(word);
    let other = |t: &Tried| {
        // One word for two complaints was for the first of them.
        let said = heard(&t.said).problems;
        let about = said.iter().take(t.sound.len()).any(|p| *p == a.problem);
        // How early the problem comes in what the word helps with. "Not enough air" was for brighter, not forward.
        let helps = |s: &&String| {
            EFFECTS.iter().find(|e| e.0 == split(s).0)?.1.split(' ').position(|p| p == a.problem)
        };
        let used = t.sound.iter().filter(|s| helps(s).is_some()).min_by_key(helps);
        used.filter(|_| about).map(word)
    };
    tried.iter().rev().find_map(|t| Some((exact(t).or_else(|| other(t))?, *t)))
}

/// What comes after "go back to v1" in the same breath.
fn after_the_choice(c: &[String]) -> &[String] {
    let end = (1..=c.len()).find(|i| matches!(plain_cue(&c[..*i], false, false), Some((Back(_), _))));
    let names = |t: &String| {
        place(std::slice::from_ref(t)).is_some()
            || number(t).is_some()
            || has("to the a version take number first second third last one it that", t)
    };
    let rest = &c[end.unwrap_or(c.len())..];
    &rest[rest.iter().take_while(|t| names(t)).count()..]
}

/// "Go back to v1 and push it further." "I liked v1 more" isn't a wish for more.
fn wants_on(rest: &[String]) -> Option<Cue> {
    let clear =
        (tells(rest) || hedges(rest)) && !rest.first().is_some_and(|t| has("more less mas plus mais", t));
    plain_cue(rest, false, false).map(|c| c.0).filter(|c| clear && matches!(c, Cue::TooFar | Cue::More))
}

/// "V1 was great until v2 made it harsh, less of that harsh": what they call the newest version, which the older one
/// never had.
fn brought_on(all: &[Thought], tried: &[Tried], last: &Tried) -> Option<Vec<Problem>> {
    let c = &all.iter().find(|t| any(&t.words, "until before") && place(&t.words).is_some())?.words;
    let at = first(c, "until before")?;
    let p = place(&c[at + 1..])?;
    let theirs = which(p, c, tried, last) == [last.name.as_str()];
    theirs.then(|| heard(&c[at + 1..].join(" ")).problems)
}

/// The versions the newest one was built on, newest first. A branch they left doesn't count.
fn behind(tried: &[Tried]) -> Vec<&Tried> {
    tried.last().map_or(vec![], |t| behind_from(t, tried))
}
fn behind_from<'a>(from: &'a Tried, tried: &'a [Tried]) -> Vec<&'a Tried> {
    let mut line: Vec<&Tried> = vec![from];
    while let Some(t) = line.last().and_then(|l| tried.iter().find(|t| t.name == l.from)) {
        // A damaged song can have a version that comes from itself.
        if line.iter().any(|l| l.name == t.name) {
            break;
        }
        line.push(t);
    }
    line
}

/// Where "start from there", "carry on from that one" or "build on that" stops.
fn goes_on(c: &[String]) -> Option<usize> {
    const VERBS: &str = "start starting begin go going carry continue keep work working pick move resume take build building proceed run \
        develop use base stick stay seguir sigue sigamos seguimos seguid continua continuar continuamos continuemos partir partimos partamos \
        parte empezar empieza empecemos arranca arrancamos trabaja trabajemos on repart repars repartons repartir part partons pars continue \
        continuons continuer continuez commence commencons siga segue seguimos vamos comeca comecar comecamos trabalha usa usar usemos";
    let is = |i: usize, list: &str| c.get(i).is_some_and(|t| has(list, t));
    let ends = |i: usize| {
        i >= c.len() || is(i, "and but with only just please y pero con et mais avec e mas com then a")
    };
    let end = (0..c.len()).find_map(|i| {
        // "From here" and "with this one" are about the newest one.
        let one = |n: usize| Some(i + n + is(i + n, "one version take pass mix") as usize);
        let bare = |n: usize| one(n).filter(|end| ends(*end));
        let from = is(i, "from off") || is(i, "desde") || is(i, "partir") && is(i + 1, "de");
        let from_at = i + 1 + usize::from(is(i, "partir"));
        match () {
            _ if from && is(from_at, "there ahi alli alla") => one(from_at + 1 - i),
            // "Move on from that" leaves it behind.
            _ if is(i.wrapping_sub(1), "on")
                && is(i.wrapping_sub(2), "move moving")
                && !is(from_at, "there") =>
            {
                None
            }
            _ if from && is(from_at, "that it esa ese ella eso celle") => bare(from_at + 1 - i),
            _ if is(i, "de") && is(i + 1, "ahi alli esa ese ella") => bare(2),
            _ if is(i, "de") && is(i + 1, "la") => bare(2),
            _ if is(i, "de") && is(i + 1, "celle") && is(i + 2, "la ci") => bare(3),
            _ if is(i, "dai dali dela dessa desse dele") => bare(1),
            _ if is(i, "on") && is(i + 1, "top") && is(i + 2, "of") && is(i + 3, "that it") => bare(4),
            _ if is(i, "on with") && is(i + 1, "that it") => bare(2),
            _ if is(i, "use take") && is(i + 1, "that") && is(i + 2, "one") => bare(2),
            _ if is(i, "use take") && is(i + 1, "that it") && is(i + 2, "as") => {
                (i + 3..c.len()).find(|j| is(*j, "base point start")).map(|j| j + 1)
            }
            _ if is(i, "sobre con com avec") && is(i + 1, "esa ese ella essa ela celle") => {
                bare(2 + usize::from(is(i + 2, "la")))
            }
            _ => None,
        }
        .filter(|_| {
            i == 0 || c[i.saturating_sub(5)..i].iter().any(|t| has(VERBS, t)) || is(i, "partir use take")
        })
    })?;
    (!any(&c[..end], "not dont never no nao pas ne wouldnt shouldnt cant")).then_some(end)
}

/// In "version 2 felt alive, let's go on from there", the version they named is the one they choose, whatever else
/// they say about it. This puts that in words the rest here can read.
fn starts_there(all: &mut [Thought], hears: &mut crate::heard::Heard) {
    let Some((at, end)) =
        all.iter().enumerate().filter(|(_, t)| !t.asked).find_map(|(n, t)| Some((n, goes_on(&t.words)?)))
    else {
        return;
    };
    // "It sounds like v1 now" doesn't choose v1.
    let version = |c: &[String]| {
        place(c)
            .filter(|p| matches!(p, Place::Number(_) | Place::Nth(_) | Place::Original))
            .filter(|_| !any(c, "than like closer worse peor pire pior como comme"))
    };
    // "V1 didn't work" and "not v1" don't choose it.
    let refused = |c: &[String]| {
        any(c, "not dont didnt doesnt isnt wasnt never no cant wouldnt nao pas neither nor without")
    };
    // The nearest one before it. After "start from there" there's no telling.
    let Some((n, p)) = (0..=at)
        .rev()
        .find_map(|n| {
            let c = if n == at { &all[n].words[..end] } else { &all[n].words[..] };
            Some((n, version(c)?, refused(c)))
        })
        .filter(|(_, _, refused)| !refused)
        .map(|(n, p, _)| (n, p))
    else {
        return;
    };
    let chosen = match p {
        Place::Number(n) => format!("prefer v{n}"),
        Place::Nth(n) => format!("prefer number {n}"),
        _ => "prefer original".into(),
    };
    let rest = all[at].words[end..].to_vec();
    // "Use that as the base" is no bass.
    if any(&all[at].words[..end], "as") {
        hears.asks.retain(|a| a.thought != at || a.name != "bass");
    }
    all[at].words = words(&chosen).into_iter().chain(rest).collect();
    // What they like about it is why they choose it. A complaint is still one.
    if n < at && hears.asks.iter().all(|a| a.thought != n || a.compares) {
        all[n].words.clear();
        hears.asks.retain(|a| a.thought != n);
        hears.fine.retain(|a| a.thought != n);
        hears.eased.retain(|a| a.thought != n);
        hears.liked.retain(|a| a.0.thought != n);
        hears.one_part.retain(|m| *m != n);
    }
}

/// "I love v1" chooses v1, and so does "I love v1, just a bit dull". "I love the bass in v1" and "v1 is great, half as
/// much" don't.
fn praises_older(all: &mut [Thought], hears: &crate::heard::Heard, tried: &[Tried]) {
    let glad = "love loved adore great perfect amazing awesome beautiful lovely gorgeous fantastic excellent incredible wonderful superb \
        stunning killer good nice cool huge sick dope solid brilliant rocks encanta encanto adoro adorei jadore perfecta perfecto perfeita perfeito parfait parfaite genial geniale otima \
        otimo linda lindo hermosa hermoso increible incrivel incroyable magnifique superbe super buena bueno boa bom bonne bon";
    let filler = "i im we all really just so very absolutely totally honestly actually oh wow ok yes yeah yep man the a la le el o me it its is \
        was sounds sounded feels felt one version number take first second third original mix my to pretty damn much lot most thanks thank you \
        gracias merci obrigado obrigada es esta est ta e y et and muy mucho muito tres je j c cest era etait estava suena sonne soa";
    let named = |t: &String| {
        number(t).is_some() || t.strip_prefix('v').unwrap_or(t).bytes().all(|b| b.is_ascii_digit())
    };
    let plain = |t: &Thought| {
        !t.asked
            && !t.but
            && t.hold.is_empty()
            && t.words.iter().all(|w| has(glad, w) || has(filler, w) || named(w))
    };
    let Some(last) = tried.last() else { return };
    // "I'm fond of the sides on v2, though the top is a bit sharp": the wish is for the version they like.
    if let Some((n, names)) = only_names(all, hears, tried) {
        let c = &all[n].words;
        // One that nothing here can read still counts after a "but".
        let next = all
            .get(n + 1)
            .filter(|t| tied(all, n) && !t.asked && !any(&t.words, NEVER) && !any(&t.words, "i im was were"));
        let here = all.iter().any(|t| any(&t.words, "this here stay keep keeping sure"));
        let wish = !here && (hears.asks.iter().any(|a| a.thought != n) || next.is_some());
        // "V1 was a big step, but it's still harsh" is about the newest one.
        let past = any(c, "was were had started made did heard sent played listened showed last before")
            || all.iter().any(|t| any(&t.words, "still now"));
        // "V2 grew on me", but not "I love the bass in v2" or "v2 is great for the video"
        let part = |t: &String| {
            crate::heard::says_sound(t) || has("bit bits part parts some for about how start starts intro", t)
        };
        let alone = all.len() == 1 && !c.iter().any(part);
        // "I love v1 but v2 is fuller"
        let other =
            two_places(c).is_some() || (0..all.len()).any(|m| m != n && place(&all[m].words).is_some());
        if let ([v], true) = (
            names.as_slice(),
            (wish || alone) && !other && (likes_it(c) || tied(all, n) && !past && !turns_down(c)),
        ) {
            all[n].words = words(&format!("prefer {v}"));
            return;
        }
    }
    let mut about = (0..all.len()).filter(|n| place(&all[*n].words).is_some());
    let (Some(n), None) = (about.next(), about.next()) else { return };
    let asks = |m: usize| hears.asks.iter().any(|a| a.thought == m);
    if !plain(&all[n]) || asks(n) || (0..all.len()).any(|m| !plain(&all[m]) && !asks(m)) {
        return;
    }
    let c = &all[n].words;
    let Some(p) = place(c).filter(|_| any(c, glad) && two_places(c).is_none()) else { return };
    match (which(p, c, tried, last).as_slice(), p) {
        ([v], Place::Number(_) | Place::Nth(_) | Place::Original) => {
            all[n].words = words(&format!("prefer {v}"))
        }
        ([], Place::Number(v)) => all[n].words = words(&format!("prefer v{v}")),
        _ => {}
    }
}

/// "V2 grew on me", "I'm drawn to v2", "je craque pour la v2"
fn likes_it(c: &[String]) -> bool {
    let likes = "happier like liked likes love loved loves loving adore adored enjoy enjoyed enjoying dig digging prefer preferred prefers favor favour         favorite favourite fond drawn partial keen fell falling hooked obsessed rather vibe vibes vibing grew growing grown moves moved hits slaps         bangs bumps sings shines pops rocks glows breathes works suits alive nicer cooler lovely beautiful gorgeous great amazing awesome         fantastic stunning killer sick dope chills goosebumps fun expensive classy magic special winner sweet         gusta gustan gusto encanta encanto prefiero convence mola molan mejor quedo tira flipa cambie lindo linda bonita bonito         prefere aime jaime adore jadore craque plait parle kiffe prends garde mieux belle beau plutot         gefallt gefiel mag liebe lieber besser schoner nehme behalte bevorzuge         prefiro gosto gostei curti curto adorei adoro pegou melhor fico legal mudei";
    let says = [
        "speaks to",
        "has something",
        "something about",
        "came around",
        "come around",
        "coming back to",
        "coming around",
        "after all",
        "second thought",
        "second thoughts",
        "changed my mind",
        "change that to",
        "what i want",
        "is it",
        "has it",
        "id go for",
        "id go with",
        "id take",
        "im into",
        "really into",
        "more into",
        "im feeling",
        "leaning towards",
        "leaning to",
        "sits better",
        "feels better",
        "feels good",
        "feels right",
        "is right",
        "more life",
        "tiene algo",
        "tem algo",
        "hat was",
        "bin fur",
    ];
    (any(c, likes) || runs(c, &says)) && !turns_down(c)
}

/// Whether a thought that names a version has a word in it that can speak against it.
fn turns_down(c: &[String]) -> bool {
    let turned = "not no dont doesnt didnt isnt wasnt arent werent never neither nor cant cannot wont wouldnt shouldnt couldnt hardly barely less \
        least nothing used until except without wish nao pas ni nunca nicht kein keine nie menos moins if when out off scrap scrapped \
        forget lose lost ditch drop dropped skip mistake ruined ruins broke killed undid went wrong worse worst bad awful terrible horrible \
        mess weird odd strange boring meh hate hated dislike bothers bother bothered annoying annoys rough off fail failed flat lifeless \
        overdone feo fea peor malo mala pire moche nul pior ruim schlecht schlechter";
    // "V1 was for the video"
    any(c, turned) || runs(c, &["was for", "is for", "were for", "too"]) || crate::heard::complains(c)
}

/// "V2 slaps, but a bit louder": after a "but", "just" or "needs", the wish is for the version they named, and the rest
/// speaks for it.
fn tied(all: &[Thought], n: usize) -> bool {
    all.get(n + 1).is_some_and(|t| {
        t.but || t.words.first().is_some_and(|w| has("just only needs aber nur solo so seulement juste", w))
    })
}

/// "My sister cried at v1. A bit less": an earlier version they name without saying if that's the one they want.
fn only_names(all: &[Thought], hears: &crate::heard::Heard, tried: &[Tried]) -> Option<(usize, Vec<String>)> {
    let last = tried.last()?;
    let cues: Vec<Option<Cue>> = (all.iter().enumerate())
        .map(|(n, t)| cue(t, hears.read.contains(&n), hears.asks.iter().any(|a| a.thought == n)))
        .collect();
    let newest = |t: &Thought| {
        any(&t.words, &last.name)
            || runs(&t.words, &["this one", "this version", "new one", "newest", "latest", "last one"])
    };
    // "V1 was a demo. This is better, a bit more" is about the newest one.
    let better =
        |(t, c): (&Thought, &Option<Cue>)| matches!(c, Some(Better | Happy)) && place(&t.words).is_none();
    let settled =
        cues.iter().any(|c| matches!(c, Some(Back(_) | Worse(_)))) || all.iter().zip(&cues).any(better);
    if settled || all.iter().any(newest) {
        return None;
    }
    (all.iter().enumerate()).find_map(|(n, t)| {
        let c = &t.words;
        let p = place(c).filter(|p| matches!(p, Place::Number(_) | Place::Nth(_) | Place::Original))?;
        let compares = any(c, "than like as compared versus vs unlike closer que comme como");
        // "The first one was dull" is about that one, and the rest about the newest.
        let faults = hears.asks.iter().any(|a| a.thought == n && !a.compares);
        // "No difference between v1 and v2" is about both.
        let alike = cues[n] == Some(Same) && two_places(c).is_some();
        let open = !alike && !t.asked && !compares && !faults;
        let names = which(p, c, tried, last);
        (open && !names.is_empty() && !names.contains(&last.name)).then_some((n, names))
    })
}

/// As long as it isn't clear which version they mean, nothing takes back or repeats what the newest one did.
fn ask_which(out: &mut Next, said: &str, all: &[Thought], tried: &[Tried]) {
    // "I like v1 and v2" is about both.
    let both = all.iter().any(|t| likes_both(&t.words));
    if out.follow == "back" || out.follow == "happy" && (out.from.is_some() || both) || all.is_empty() {
        return;
    }
    let hears = heard(said);
    let (Some(last), Some((n, names))) = (tried.last(), only_names(all, &hears, tried)) else { return };
    // "V2 slaps, but a bit louder" may be a wish for v2. "V1 was for the video, and I want more bass" isn't.
    let tied = tied(all, n) && !any(&all[n].words, NEVER);
    let theirs = |m: &String| tied || is_back(m) || last.sound.iter().any(|s| split(s).0 == split(m).0);
    let had = out.moves.len();
    out.moves.retain(|m| !theirs(m));
    out.or = out.or.take().filter(|m| !theirs(m));
    let named = names.join(" or ").replace("original", "the original");
    let ask = format!(
        "They talk about {named}, but not whether they want that one back. Ask if they mean {named} or {}, and save the one they choose with pick.",
        last.name
    );
    let dropped = out.moves.len() < had;
    if dropped {
        out.too_far.retain(|w| !last.sound.iter().any(|s| split(s).0 == w));
        (out.from, out.because) = (None, String::new());
    }
    if out.moves.is_empty() {
        out.at.clear();
        if out.in_the_mix.is_empty() {
            (out.follow, out.because) = ("unsure", String::new());
        }
    }
    out.because = format!("{ask} {}", out.because).trim_end().into();
    let words = all[n].words.join(" ");
    if !out.not_read.contains(&words) {
        out.not_read.insert(0, words);
    }
    // What the dropped moves were for.
    let about = |(m, t): (usize, &Thought)| {
        let bare = matches!(plain_cue(&t.words, false, false), Some((TooFar | More | Better | Same, _)));
        let asks = out.moves.is_empty() && hears.asks.iter().any(|a| a.thought == m);
        let said = t.words.join(" ");
        (dropped && (bare || asks) && !out.not_read.contains(&said)).then_some(said)
    };
    let left: Vec<String> = all.iter().enumerate().filter_map(about).collect();
    out.not_read.extend(left);
}

/// "Go back to number 1" can be v1, whatever they heard last.
const GO_BACK: [&str; 3] = ["go back", "back to", "going back"];

/// Which version they mean. Two answers when they were choosing between versions made from the same place,
/// because "number 1" can be the first of those, or v1.
fn which(want: Place, said: &[String], tried: &[Tried], last: &Tried) -> Vec<String> {
    let mut choices: Vec<&str> =
        tried.iter().filter(|t| t.from == last.from).map(|t| t.name.as_str()).collect();
    choices.sort_by_key(|n| (n.len(), *n));
    let choosing = choices.len() > 1;
    let named = |n: usize| tried.iter().map(|t| t.name.as_str()).find(|t| *t == format!("v{n}"));
    let before = choices.iter().position(|n| *n == last.name).and_then(|i| i.checked_sub(1));
    let back = runs(said, &GO_BACK);
    // "Number 1 is worse" and "the first one was dull" are about the one they left.
    let likes = "better best nicer like liked love prefer preferred wins winner prefiero prefiere prefere prefiro mejor mieux melhor";
    let faulted = any(said, "worse peor pire pior") || crate::heard::complains(said) && !any(said, likes);
    let pair = last_pair(tried, last);
    let by_pick = match want {
        Place::Nth(n) if last.picked => picked_as(n, tried, last),
        _ => None,
    };
    let mut all: Vec<&str> = match want {
        Place::Original => vec!["original"],
        // They picked it because of what they say here.
        Place::Nth(1..=2) if by_pick.is_some() && !back && !faulted => by_pick.unwrap_or_default(),
        // Further back than the first version there's only their mix.
        Place::Ago(n) => vec![behind(tried).get(n).map_or("original", |t| t.name.as_str())],
        Place::Number(n) => named(n).into_iter().collect(),
        // After a pair, "number 1 is better" is about those two. "Go back to the first one" can be about v1.
        Place::Nth(n @ 1..=2) if pair.is_some() && !back => pair.map(|p| p[n - 1]).into_iter().collect(),
        Place::Nth(n) if choosing => choices.get(n - 1).copied().into_iter().chain(named(n)).collect(),
        Place::Nth(n) => named(n).into_iter().collect(),
        // Two made for the same reply from different versions.
        Place::Before if any(said, "other") && pair.is_some_and(|p| !choices.contains(&p[0])) => {
            pair.map(|p| p[0]).into_iter().collect()
        }
        Place::Before if choices.len() == 2 && any(said, "other") => {
            choices.iter().copied().filter(|n| *n != last.name).collect()
        }
        // "Go back" undoes the last change. "The last one was better" can be the one next to it.
        Place::Before if place(said).is_some() => {
            before.map(|i| choices[i]).into_iter().chain([last.from.as_str()]).collect()
        }
        Place::Before => vec![&last.from],
    };
    all.dedup();
    all.into_iter().map(String::from).collect()
}

/// In the order they were made. The one they picked comes last in `tried`, whatever its number.
fn by_number(tried: &[Tried]) -> Vec<&Tried> {
    let mut all: Vec<&Tried> = tried.iter().collect();
    all.sort_by_key(|t| (t.name.len(), t.name.as_str()));
    all
}

fn same_reply(a: &Tried, b: &Tried) -> bool {
    !a.said.is_empty() && a.said == b.said
}

/// The two newest versions, when they were made from the same place or for the same reply, and nothing was picked
/// since.
fn last_pair<'a>(tried: &'a [Tried], last: &Tried) -> Option<[&'a str; 2]> {
    let all = by_number(tried);
    let [.., a, b] = all.as_slice() else { return None };
    // One that goes on from an earlier try at the same reply can be up against that one.
    let goes_on = b.from != a.name && all.iter().any(|t| t.name == b.from && same_reply(t, b));
    let pair = a.from == b.from || same_reply(a, b) && !goes_on;
    (pair && b.name == last.name).then_some([&a.name, &b.name])
}

/// "Number 1 is better", after a pick: the one they picked. Two answers when it can't be, such as the newest of two.
/// None when they picked one that isn't among the last ones they heard.
fn picked_as<'a>(n: usize, tried: &'a [Tried], last: &'a Tried) -> Option<Vec<&'a str>> {
    let all = by_number(tried);
    let new = all.last()?;
    // What they can have heard next to each other. More than two may have been made, and only two of them played.
    let mut heard: Vec<&Tried> =
        all.iter().rev().take_while(|t| t.from == new.from || same_reply(t, new)).copied().collect();
    if heard.len() == 1 {
        heard.extend(all.iter().find(|t| t.name == new.from && t.name != new.name));
    }
    heard.reverse();
    let other = match heard.iter().position(|t| t.name == last.name)? {
        at if n == 1 && at > 0 && at + 1 == heard.len() => heard[at - 1],
        0 if n == 2 => heard[1..].last()?,
        _ => return Some(vec![&last.name]),
    };
    // After v1 and v2, number 2 is v2 either way.
    if other.name == format!("v{n}") {
        return Some(vec![&other.name]);
    }
    Some(vec![&other.name, &last.name])
}

/// "Number 1" is v4 when they heard v4 and v5, so say that.
fn taken_as(want: Place, name: &str, picked: bool) -> String {
    match want {
        Place::Nth(n) if picked && name != format!("v{n}") => {
            format!(" That's the one they picked, so {name} and not v{n}.")
        }
        Place::Nth(n) if name != format!("v{n}") => {
            let nth = if n == 1 { "first" } else { "second" };
            format!(" This takes it as the {nth} of the last two, so {name} and not v{n}.")
        }
        _ => String::new(),
    }
}

/// A second word that can have done it, for `or`.
fn other_cause(ours: &[(&Tried, &String)], size: Option<&str>) -> Option<String> {
    let first = split(ours.first()?.1).0;
    ours.iter()
        .find(|(t, s)| split(s).0 != first && t.at.is_empty())
        .map(|(_, s)| take_back(split(s).0, size))
}

/// Whether warmer can be why it's dull now. It softens the top only a little, so not when that was longer ago, when
/// the song was called dull before, when a bigger change can be why, or when they want more warmth.
fn warmer_dulled(said: &str, line: &[&Tried], tried: &[Tried]) -> bool {
    let warmer = |t: &&Tried| t.sound.iter().any(|s| split(s).0 == "warmer");
    let before = |t: &Tried| {
        t.sound.iter().any(|s| ["brighter", "airier", "darker"].contains(&split(s).0))
            || heard(&t.said).problems.contains(&"dull")
    };
    let cold = heard(said).problems.iter().any(|p| ["cold", "thin"].contains(p));
    line.first().is_some_and(warmer) && !tried.iter().any(before) && !cold && !any(&words(said), LEFT)
}

/// "It got dull", "too dark" and "the highs are gone" say what they hear. "More top" and "add some air" ask for it.
fn went_dull(a: &Ask, c: &[String]) -> bool {
    let wishes = "add make give want wants need needs could can should please raise boost lift bump push bring turn enough quiero quero veux";
    let more = "more mas plus mais";
    let since = "now got gotten became lost lose loses losing gone went disappeared vanished anymore ahora maintenant agora perdio perdeu perdu";
    let dull = crate::heard::is_fault(a.name) || has("dark oscuro oscura sombre escuro escura", a.name);
    let bright = has("bright brillante brillant brilhante", a.name) && !any(c, more);
    let part = any(c, since) && !any(c, more);
    !a.compares
        && !any(c, wishes)
        && !runs(c, &["id like", "id love", "would like", "would love"])
        && (dull || bright || part)
}

/// The moves of ours that can have brought a problem on, unless they were taken back since. The newest version
/// comes first, and in one version the word that adds most to that range.
fn causes<'a>(
    problem: Problem,
    line: &[&'a Tried],
    said: &str,
    tried: &[Tried],
) -> Vec<(&'a Tried, &'a String)> {
    let effect = |s: &str| EFFECTS.iter().find(|e| e.0 == split(s).0);
    let most = ADDS_MOST.iter().find(|m| m.0 == problem).map_or("", |m| m.1);
    let rank = |s: &String| most.split(' ').position(|w| w == split(s).0).unwrap_or(usize::MAX);
    let warmer = problem != "dull" || warmer_dulled(said, line, tried);
    let mut since: Vec<&str> = Vec::new();
    let mut found: Vec<(&Tried, &String)> = Vec::new();
    for t in line {
        let caused = |s: &&String| {
            let e =
                effect(s).filter(|e| has(e.2, problem) && !is_back(s) && (split(s).0 != "warmer" || warmer));
            e.is_some_and(|e| !since.iter().any(|x| *x == e.3 || *x == e.0))
        };
        let mut here: Vec<&String> = t.sound.iter().filter(caused).collect();
        here.sort_by_key(|s| rank(s));
        found.extend(here.into_iter().map(|s| (*t, s)));
        since.extend(t.sound.iter().filter_map(|s| effect(s)).map(|e| e.0));
    }
    found
}

/// A move of ours that was partly taken back, when what it brought on is still there.
fn half_undone<'a>(problem: Problem, line: &[&'a Tried]) -> Option<(&'a Tried, &'a String)> {
    let effect = |s: &str| EFFECTS.iter().find(|e| e.0 == split(s).0);
    // What's left of warmer's softer top is too little to hear.
    let caused = |s: &&String| {
        effect(s).is_some_and(|e| has(e.2, problem)) && (split(s).0, problem) != ("warmer", "dull")
    };
    let eases = |s: &String| effect(s).is_some_and(|e| has(e.1, problem));
    // What they tried against it since is what to go on with instead.
    let t = line.iter().find(|t| t.sound.iter().any(|s| caused(&s) || eases(s)))?;
    let s = t.sound.iter().rev().find(caused)?;
    // After "way too far" there's hardly anything left of it, so the song itself is like that.
    (is_back(s) && split(s).1 != "back-lot").then_some((t, s))
}

/// Reads what they said about a song. `tried` is every version so far, oldest first.
pub fn next(said: &str, tried: &[Tried]) -> Next {
    let mut out = answer(said, tried);
    let all = thoughts(said);
    keep_complaints(&mut out, said, &all, tried);
    let parts = places(said, &all);
    aim(&mut out, &parts);
    ask_which(&mut out, said, &all, tried);
    if let Some((v, chose)) = out.chose.take() {
        out.because = format!("{chose} {}", out.because);
        out.from = out.from.or(Some(v));
    }
    if let ("back", true, Some(p)) = (out.follow, out.moves.is_empty(), parts.iter().flatten().next()) {
        out.because += &format!(" They said that about one part only ({}).", p.said);
        out.not_read.push(p.said.clone());
    }
    // "It's harsh. From 0:42 to 0:50": the second one was read too.
    let only_where = |s: &String| {
        let n = all.iter().position(|t| t.words.join(" ") == *s);
        n.is_some_and(|n| {
            parts[n].as_ref().is_some_and(|p| !p.at.is_empty()) && without_mark(&all[n].words).is_empty()
        })
    };
    out.not_read.retain(|s| !only_where(s));
    for list in [&mut out.not_read, &mut out.keep, &mut out.in_the_mix, &mut out.understood] {
        list.iter_mut().for_each(|s| *s = unmarked(said, s));
    }
    out.because = unmarked(said, &out.because);
    out
}

/// "It isn't dark anymore" and "no more mud"
fn over(c: &[String]) -> bool {
    let gone = ["no more", "nao ta mais", "nao esta mais", "nao soa mais", "nest plus"];
    (any(c, "anymore") && any(c, "not isnt no aint arent") || runs(c, &gone))
        && !any(c, "want need make please")
}

/// No complaint may drop out of the answer. One that got no move, whatever the rest of the reply says, is passed on
/// as not read.
fn keep_complaints(out: &mut Next, said: &str, all: &[Thought], tried: &[Tried]) {
    // "Go back, it's too bright", after brighter, is answered by going back.
    let from = out.from.as_ref().and_then(|f| tried.iter().find(|t| t.name == *f));
    let stays = from.map_or(vec![], |f| behind_from(f, tried));
    let undone: Vec<&Tried> = match (&out.from, out.follow) {
        (Some(_), "back") => behind(tried).into_iter().filter(|t| !stays.contains(t)).collect(),
        _ => vec![],
    };
    if all.is_empty() || said.split_whitespace().count() > MOST_WORDS {
        return;
    }
    // "It sounds boomy I love it", without a comma, isn't happy yet.
    if out.follow == "happy" && out.moves.is_empty() && out.not_read.is_empty() {
        let named: Vec<String> =
            all.iter().filter(|t| crate::heard::complains(&t.words)).map(|t| t.words.join(" ")).collect();
        if !named.is_empty() {
            out.follow = "unsure";
            out.because =
                "They sound happy with it, but they named a problem too. Ask if they want that changed."
                    .into();
            out.not_read = named;
        }
    }
    let hears = heard(said);
    for a in &hears.asks {
        let Some(t) = all.get(a.thought) else { continue };
        // "Less muddy" and "warmer" can be good news, and "the first one was dull" is about an old version.
        let wish = a.less || a.compares || any(&t.words, "more mas plus mais");
        let gone = out.follow == "happy" && over(&t.words);
        let older = place(&t.words).is_some()
            && any(&t.words, "was had were wasnt werent era tenia etait avait tinha");
        let about = |m: &String| {
            // Taking warmer back is no help against harsh.
            EFFECTS.iter().any(|e| e.0 == split(m).0 && has(if is_back(m) { e.2 } else { e.1 }, a.problem))
        };
        let words = t.words.join(" ");
        let passed_on = [&out.not_read, &out.in_the_mix, &out.keep, &out.understood].iter().any(|l| {
            l.iter().any(|s| words.contains(s.as_str()) || s.contains(&words) || s.contains(&a.said))
        });
        let moved = out.moves.iter().chain(&out.or).any(about);
        let undone = !causes(a.problem, &undone, said, tried).is_empty();
        // "Use number 2 as the base" is no bass.
        let start = runs(&t.words, &["as the base", "as a base"]);
        let mix = out.because.contains("for the mix");
        if !(wish
            || gone
            || older
            || undone
            || start
            || mix
            || moved
            || passed_on
            || hears.fine.iter().any(|f| f.thought == a.thought))
        {
            out.not_read.push(words);
        }
    }
}

/// Sets `at` for the moves. One change has one place, so a move for somewhere else waits for its own version.
fn aim(out: &mut Next, parts: &[Option<Spot>]) {
    let aims = std::mem::take(&mut out.aims);
    if out.moves.is_empty() || !out.at.is_empty() {
        return;
    }
    // A wording from the table can come with a time too.
    let timed = || parts.iter().flatten().find(|p| !p.at.is_empty()).cloned();
    let part = |m: &String| match aims.iter().find(|a| a.word == split(m).0) {
        _ if is_back(m) && split(m).0 == EVENER => None,
        Some(a) => a.part.clone(),
        None => timed(),
    };
    let at = |m: &String| part(m).filter(|_| on_a_part(m)).map_or(vec![], |p| p.at);
    out.at = at(&out.moves[0]);
    let mut missed: Vec<String> = Vec::new();
    for m in out.moves.clone() {
        let (word, there) = (split(&m).0, at(&m));
        if there != out.at {
            let place =
                if there.is_empty() { String::new() } else { format!("--at {} ", there.join(" --at ")) };
            out.because += &format!(
                " Make a version of its own with {place}--sound {m}, because that isn't about the same part."
            );
            missed.extend(aims.iter().find(|a| a.word == word).map(|a| a.said.clone()));
            continue;
        }
        let Some(p) = part(&m).filter(|_| there.is_empty()) else { continue };
        let why = match on_a_part(&m) {
            true => format!(" Find out where that starts and stops ({}), and use --at.", p.said),
            false => format!(" {} always changes the whole song.", capital(word)),
        };
        if !out.because.contains(&why) {
            out.because += &why;
        }
        missed.push(p.said);
    }
    out.moves.retain(|m| at(m) == out.at);
    missed.retain(|m| !out.not_read.contains(m));
    missed.dedup();
    out.not_read.append(&mut missed);
}

/// Whether a move can change only a part of the song.
fn on_a_part(sound: &str) -> bool {
    let word = split(sound).0;
    ["louder", "quieter", EVENER].contains(&word) || crate::tone::fits(word)
}

/// Whether two places share something. `None` when one is in times and the other in sections.
fn overlap(a: &[String], b: &[String]) -> Option<bool> {
    let end = |t: &str| t.split(':').try_fold(0.0, |sum, n| Some(sum * 60.0 + n.parse::<f64>().ok()?));
    let ends = |p: &String| {
        let (from, to) = p.split_once('-').unwrap_or((p, p));
        // Two sections next to each other share no more than two that aren't.
        let next = if p.contains(':') { 0.0 } else { 1.0 };
        Some((end(from)?, end(to)? + next))
    };
    let timed = |p: &[String]| p.iter().any(|p| p.contains(':'));
    if a == b {
        return Some(true);
    }
    (timed(a) == timed(b)).then(|| {
        let mut pairs =
            a.iter().filter_map(ends).flat_map(|a| b.iter().filter_map(ends).map(move |b| (a, b)));
        pairs.any(|(a, b)| a.0 < b.1 && b.0 < a.1)
    })
}

/// "The verse" can be "the second verse", but the first one can't.
fn same_name(a: &str, b: &str) -> bool {
    let last = |t: &str| t.rsplit(' ').next().map(String::from);
    let order = |t: &str| t.split(' ').count() > 2;
    a == b || last(a) == last(b) && !(order(a) && order(b))
}

fn answer(said: &str, tried: &[Tried]) -> Next {
    if words(said).len() > MOST_WORDS {
        let because =
            format!("That's more than {MOST_WORDS} words, so nothing here read it. Go by your own reading.");
        return Next { follow: "unsure", because, ..Next::default() };
    }
    // Which of the two for the bass came last.
    let bass = tried
        .iter()
        .rev()
        .flat_map(|t| &t.sound)
        .map(|s| split(s).0)
        .find(|w| ["leaner", EVENER].contains(w));
    let one_note = bass == Some(EVENER);
    let mut hears = heard_after(said, one_note);
    let mut all = thoughts(said);
    starts_there(&mut all, &mut hears);
    praises_older(&mut all, &hears, tried);
    let last = tried.last();
    let parts = places(said, &all);
    let mut asks = hears.asks.clone();
    for a in asks.iter_mut().filter(|_| one_note) {
        let c = &all[a.thought].words;
        let whole = any(c, "bass all whole overall everything");
        let boomy = a.problem == "boomy" && a.name == "boomy";
        let since = last.is_some_and(|l| l.sound.iter().any(|s| split(s).0 == EVENER && !is_back(s)));
        // "Still boomy" and "less boomy", after one note was turned down, are about that note.
        if boomy && !whole && (a.less || a.compares || any(c, LEFT)) {
            a.problem = "one-note";
        }
        // "Now the bass is thin" blames the last change. "More bass" doesn't, and taking it back would bring the
        // loud note back.
        if ["light", "thin"].contains(&a.problem) && since && any(c, "now got became went lost gone") {
            a.problem = "lost-note";
        }
    }
    // Complaints and wishes are told apart by their form: "it's thin" and "make it fuller".
    let wishing = |a: &Ask| {
        a.compares || any(&all[a.thought].words, "more make want need needs give add please mas plus mais")
    };
    let complains = |n: usize| hears.asks.iter().any(|a| a.thought == n && !wishing(a));
    // "The first one was dull" is about the first one.
    let mut older = Vec::new();
    if last.is_some() {
        let theirs = |a: &Ask| {
            let named = place(&all[a.thought].words);
            let before = named == Some(Place::Before)
                && runs(
                    &all[a.thought].words,
                    &["one before", "version before", "previous one", "previous version", "last version"],
                );
            let named =
                matches!(named, Some(Place::Number(_) | Place::Nth(_) | Place::Ago(_) | Place::Original));
            // "V2 is too dull", when that's the one they have, is about that.
            let newest = last.zip(place(&all[a.thought].words)).is_some_and(|(l, p)| {
                (!l.picked || matches!(p, Place::Number(_)))
                    && which(p, &all[a.thought].words, tried, l) == [l.name.as_str()]
            });
            // "V2 has less bass" says what it is.
            let c = &all[a.thought].words;
            let has = any(c, "has had") && any(c, "more less");
            (named || before) && (has || !newest && !wishing(a))
        };
        older = asks.iter().filter(|a| theirs(a)).cloned().collect();
        asks.retain(|a| !theirs(a));
    }
    // "I liked it dark" wants back what a word of ours took away. Without one, it's a wish for dark.
    let mut taken = Vec::new();
    for (a, under) in &hears.liked {
        let eased =
            |s: &&String| !is_back(s) && EFFECTS.iter().any(|e| e.0 == split(s).0 && has(e.1, a.problem));
        match behind(tried).iter().find_map(|t| Some((*t, t.sound.iter().find(eased)?))) {
            Some((t, s)) => taken.push((t, s, a.size, "they liked what", "took away")),
            None if !under.is_empty() => asks.push(Ask { problem: under, ..a.clone() }),
            None => {}
        }
    }
    // "Not as much sparkle", after brighter, is what they want. After warmer it's what they miss, and after darker it can
    // be either, so they get asked.
    let mut either_way = Vec::new();
    for a in asks.iter_mut() {
        let c = &all[a.thought].words;
        let (little, too_much) = (crate::heard::too_little(a.name), a.problem);
        let line = behind(tried);
        if runs(&c[..c.len().min(3)], &["not as much"])
            && !any(c, "please")
            && !causes(little, &line, said, tried).is_empty()
            && causes(a.problem, &line, said, tried).is_empty()
        {
            a.problem = little;
            let eased = |s: &String| {
                split(s).0 != "warmer" && EFFECTS.iter().any(|e| e.0 == split(s).0 && has(e.1, too_much))
            };
            if line.iter().any(|t| t.sound.iter().any(eased)) {
                either_way.push(a.thought);
            }
        }
    }
    asks.retain(|a| !either_way.contains(&a.thought));
    // "A bit less punch", after punchier
    let mut less = Vec::new();
    for a in &hears.eased {
        let added =
            |s: &&String| !is_back(s) && EFFECTS.iter().any(|e| e.0 == split(s).0 && has(e.1, a.problem));
        if let Some((t, s)) = behind(tried).iter().find_map(|t| Some((*t, t.sound.iter().find(added)?))) {
            less.push(a.thought);
            taken.push((t, s, a.size, "they want less of what", "added"));
        }
    }
    // Thin with too little bass is one move, or the bass would go up twice.
    let light = asks.iter().find(|a| a.problem == "light").and_then(|a| a.size);
    if asks.iter().any(|a| a.problem == "light") && asks.iter().any(|a| a.problem == "thin") {
        asks.retain(|a| a.problem != "light");
        for a in asks.iter_mut().filter(|a| a.problem == "thin") {
            (a.name, a.size) = ("full", a.size.or(light));
        }
    }
    let cues: Vec<Option<Cue>> = (all.iter().enumerate())
        .map(|(n, t)| {
            let t = Thought { words: without_mark(&t.words), ..t.clone() };
            Some(t)
                .filter(|t| !t.words.is_empty())
                .and_then(|t| cue(&t, hears.read.contains(&n), complains(n)))
                .map(|c| if either_way.contains(&n) { Unclear } else { c })
        })
        .collect();
    let not_read = |n: usize, t: &Thought| {
        let named = hears.read.contains(&n);
        !named
            && matches!(cues[n], None | Some(Unsure | Unclear))
            && !hears.one_part.contains(&n)
            && !less.contains(&n)
            && t.hold.is_empty()
            && !hears.protected.contains(&n)
            // "Turn it down" has no telling word in it, but it asks for something.
            && (phrases::says_something(&t.words) || turned_down(&t.words).is_some() || in_table(&t.words))
            && !t
                .words
                .iter()
                .all(|w| has("thanks thank you cheers gracias merci obrigado obrigada man bro mate", w))
    };
    // In "guitar: too harsh", the first part only says what it's about.
    let not_read = |n: usize, t: &Thought| {
        let subject = hears.asks.iter().any(|a| a.thought == n + 1) && crate::heard::only_names(&t.words);
        !subject && not_read(n, t)
    };
    let better_how = all.iter().any(|t| wants_better(&t.words));
    // "I like the original and v1" has only one that can be saved.
    let two = |c: &[String]| match (two_places(c), last) {
        (Some(two), Some(last)) => two.iter().all(|p| {
            let could_be = which(*p, c, tried, last);
            !could_be.is_empty() && could_be.iter().all(|v| v != "original")
        }),
        _ => true,
    };
    let both = tried.len() > 1 && all.iter().any(|t| likes_both(&t.words) && two(&t.words));
    let not_read: Vec<String> = (all.iter().enumerate())
        .filter(|(n, t)| {
            not_read(*n, t)
                && (asks.is_empty() || !wants_better(&t.words) && !of_the_rest(&t.words))
                && !(both && likes_both(&t.words))
        })
        .map(|(_, t)| t.words.join(" "))
        .collect();
    // "I like number 2 better", when that's the one they have, is a choice and no way back. What else they say is
    // about that version, and read like any other reply.
    let mut cues = cues;
    let mut chose = None;
    let mut reasons: Vec<String> = Vec::new();
    if let Some(last) = last {
        let back = cues.iter().enumerate().find_map(|(n, c)| match c {
            Some(Back(p)) => Some((n, *p)),
            _ => None,
        });
        if let Some((n, p)) =
            back.filter(|(n, p)| which(*p, &all[*n].words, tried, last) == [last.name.as_str()])
        {
            let rest = after_the_choice(&all[n].words);
            // "Number 1 was harsh" is about the one they turned down.
            older.retain(|a| {
                let c = &all[a.thought].words;
                match (place(c), p) {
                    (Some(Place::Nth(a)), Place::Nth(b)) => a == b,
                    (about, _) => about.is_some_and(|p| which(p, c, tried, last) == [last.name.as_str()]),
                }
            });
            asks.append(&mut older);
            asks.retain(|a| a.thought != n || heard(&rest.join(" ")).problems.contains(&a.problem));
            let rest_cue = plain_cue(rest, false, false).map(|c| c.0).filter(|c| *c == Happy);
            cues[n] = rest_cue.or_else(|| wants_on(rest));
            // "Go back to v1, the bass was hurting", when they picked v1 before: that's about the one they leave.
            if tried.len() > 1 && orders_back(&all[n].words).is_some() {
                let theirs = |m: usize| m == n || about_older(&all[m].words, all[m].but, false);
                let left = |a: &Ask| !theirs(a.thought) && place(&all[a.thought].words).is_none();
                reasons = asks.iter().filter(|a| left(a)).map(|a| all[a.thought].words.join(" ")).collect();
                asks.retain(|a| !left(a));
                for m in (0..all.len()).filter(|m| !theirs(*m)) {
                    cues[m] = cues[m].filter(|c| !matches!(c, TooFar | Same));
                }
            }
            chose = Some((last, taken_as(p, &last.name, last.picked)));
        }
    }
    let told = |c: &Cue| cues.iter().any(|x| x.as_ref() == Some(c));
    // "Better, but a bit dull" is a reply, also when they don't say which song it's about.
    let reply_words = cues.iter().flatten().any(|c| !matches!(c, Happy | Unsure | Unclear))
        || all.iter().any(|t| any(&t.words, LEFT) || over(&t.words));
    // A first version without any sound word still sounds like their mix.
    let plain = tried.is_empty() || tried.len() == 1 && tried[0].sound.is_empty();
    let first_message = plain && !reply_words;
    let there = |n: &usize| fader("", &all[*n].words).unwrap_or_else(|| all[*n].words.join(" "));
    let in_the_mix = hears.one_part.iter().map(there).collect();
    let known = all.iter().any(|t| t.asked) || cues.iter().any(Option::is_some);
    let mut out = Next { in_the_mix, keep: hears.keep.clone(), not_read, known, ..Next::default() };

    // Good news needs to be clear. "I could do without the mud" isn't.
    let doubt = (all.iter().enumerate())
        .filter(|(n, _)| hears.read.contains(n) || hears.protected.contains(n))
        .find(|(n, t)| cues[*n] != Some(Happy) && !clearly_fine(&t.words))
        .map(|(_, t)| t.words.as_slice());

    // The same when they're going back, besides what they said about that.
    let unclear = |back: usize| {
        let other =
            |n: &usize| *n != back && hears.read.contains(n) && hears.asks.iter().all(|a| a.thought != *n);
        let all: Vec<String> = (0..all.len())
            .filter(other)
            .filter(|n| !clearly_fine(&all[*n].words))
            .map(|n| all[n].words.join(" "))
            .collect();
        all
    };

    let put = |a: &Ask, back: usize| {
        if a.thought == back {
            a.said.clone()
        } else {
            all[a.thought].words.join(" ")
        }
    };

    // "I liked the bass in the last one" is about the bass that's gone since.
    let mut missed = false;
    for f in hears.fine.iter().filter(|f| !f.problem.is_empty() && last.is_some()) {
        let c = &all[f.thought].words;
        if place(c) == Some(Place::Before) && any(c, "liked loved better preferred") {
            asks.push(Ask { size: None, ..f.clone() });
            out.keep.clear();
            missed = true;
        }
    }
    if let Some((last, note)) = chose {
        let others = [&TooFar, &More, &Same].iter().any(|c| told(c));
        let of = if last_pair(tried, last).is_some() { " of the last two" } else { "" };
        let chose = format!("They chose {}{of}.{note}", last.name);
        if asks.is_empty() && !others {
            if let Some(t) = doubt {
                return unsure(out, t);
            }
            out.follow = "happy";
            // "I prefer the second one, but it lacks something": there's more to do than saving it.
            out.because = match out.not_read.is_empty() {
                true if last.picked => format!("{chose} It's saved, and they didn't ask for more."),
                true => format!("{chose} It's the one they have, so save it with pick."),
                false => format!("{chose} Save it with pick, but read the rest of what they said first."),
            };
            if !reasons.is_empty() {
                out.follow = "back";
                out.because = format!("They want {} back, and that's the one they have.", last.name);
                also_said(&mut out, &reasons, Some(&last.name));
            }
            out.from = Some(last.name.clone());
            return out;
        }
        out.chose = Some((last.name.clone(), chose));
    }
    let back = cues.iter().enumerate().find_map(|(n, c)| match c {
        Some(Back(p)) if !missed => Some((n, *p)),
        _ => None,
    });
    if let (Some((n, p)), Some(last)) = (back, last) {
        let could_be = which(p, &all[n].words, tried, last);
        let to = could_be.first().filter(|_| could_be.len() == 1).cloned();
        let c = &all[n].words;
        let rest = after_the_choice(c);
        let worse = any(c, "worse peor pire pior");
        // "The last one had more punch" is why, not one more wish.
        let why = |a: &Ask| {
            a.thought == n
                && any(c, "had was has were wasnt werent tenia avait tinha better")
                && (a.compares || !hedges(rest))
        };
        let there = |a: &Ask| {
            place(&all[a.thought].words)
                .is_some_and(|p| which(p, &all[a.thought].words, tried, last) == could_be)
        };
        let mut also: Vec<String> = Vec::new();
        let brought = brought_on(&all, tried, last);
        asks.append(&mut older.clone());
        asks.retain(|a| brought.as_ref().is_none_or(|b| !b.contains(&a.problem)));
        asks.retain(|a| {
            let named = older.contains(a);
            let keep = match a.thought.cmp(&n) {
                _ if why(a) => return false,
                std::cmp::Ordering::Equal => {
                    heard(&rest.join(" ")).problems.contains(&a.problem) && about_older(rest, false, worse)
                }
                _ if named => there(a),
                std::cmp::Ordering::Greater => about_older(&all[a.thought].words, all[a.thought].but, worse),
                std::cmp::Ordering::Less => false,
            };
            if !keep && (!named || a.thought == n) {
                also.push(put(a, n));
            }
            keep
        });
        // "Go back and ease it a little" is about that one, but "too far, go back" isn't.
        let mut asked =
            all.iter().zip(&cues).skip(n + 1).filter(|(t, _)| about_older(&t.words, t.but, worse));
        let on = asked.find_map(|(_, c)| c.filter(|c| matches!(c, TooFar | More)));
        let on = on.or_else(|| wants_on(rest)).filter(|on| *on != TooFar || brought.is_none());
        let pair = |v: &str| last_pair(tried, last).is_some_and(|p| p.contains(&v));
        out.follow = "back";
        out.because = match &to {
            Some(v) if v == "original" => "They want the original back.".into(),
            Some(v) if pair(v) => {
                let note = taken_as(p, v, false);
                format!("They chose {v} of the last two.{note} Save that with pick, and the next change starts there.")
            }
            Some(v) => {
                format!("They want {v} back. Save that with pick, and the next change starts there.")
            }
            None if last.picked && could_be.last() == Some(&last.name) && !runs(c, &GO_BACK) => format!(
                "They picked {}, but this sounds like {}. Ask which one they mean, and save that with pick.",
                last.name, could_be[0]
            ),
            None if could_be.len() > 1 => format!(
                "They want an earlier version back: {}. Go by how you named them, or ask. Then save it with pick.",
                could_be.join(" or ")
            ),
            None => {
                "They want an earlier version back, but there's none by that number. Ask which one.".into()
            }
        };
        if matches!(p, Place::Ago(n) if n > behind(tried).len()) {
            out.because =
                "They want to go back further than the first version, so that's the original.".into();
        }
        also_said(&mut out, &also, to.as_deref());
        out.not_read.extend(unclear(n));
        if to.is_none() {
            // The rest was said about that one, whichever it is.
            add(&mut out, &asks, None, &all, &parts);
            if !out.moves.is_empty() {
                out.because += " Then change that one.";
            }
            return out;
        }
        // "I like number 1 better. Ease that back a little" is about what number 1 did.
        out.keep.retain(|k| place(&words(k)).is_none());
        let theirs = tried.iter().find(|t| Some(&t.name) == to.as_ref());
        out.from = to;
        let line: Vec<&Tried> = theirs.map_or(vec![], |t| behind_from(t, tried));
        for a in &asks {
            // What that version pushed up is eased first.
            let ours: Vec<(&Tried, &String)> = causes(a.problem, &line, said, tried)
                .into_iter()
                .filter(|(t, _)| t.at.is_empty() || Some(*t) == theirs)
                // "With more air" is a wish, and no complaint about what's there.
                .filter(|_| a.less || !wishing(a) || any(&words(&a.said), "too"))
                .filter(|(_, s)| {
                    a.problem != "dull" || split(s).0 != "warmer" || went_dull(a, &all[a.thought].words)
                })
                .collect();
            let (Some((t, s)), None) = (ours.first(), parts[a.thought].as_ref()) else {
                add(&mut out, std::slice::from_ref(a), None, &all, &parts);
                continue;
            };
            let word = split(s).0;
            if out.too_far.iter().any(|w| w == word) {
                continue;
            }
            out.moves.push(take_back(word, a.size));
            out.too_far.push(word.into());
            out.because += &format!(" {} went too far.", capital(word));
            out.or = out.or.take().or(other_cause(&ours, a.size));
            let part = (!t.at.is_empty()).then(|| Spot { at: t.at.clone(), said: t.at.join(", ") });
            out.aims.push(Aim { word: word.into(), part, said: all[a.thought].words.join(" ") });
        }
        // "I like number 1 better. Yes, that's it"
        let done = cues.iter().enumerate().any(|(m, c)| m != n && *c == Some(Happy))
            || runs(rest, &["thats perfect", "thats it", "its perfect", "thats the one"]);
        if done && asks.is_empty() && on.is_none() && also.is_empty() && out.not_read.is_empty() {
            out.follow = "happy";
            let v = out.from.clone().unwrap_or_default();
            out.because = match v.as_str() {
                "original" => {
                    "They like their mix best and they're happy with it, so leave it as it is.".into()
                }
                _ => format!("They chose {v} and they're happy with it. Save that with pick, and it's done."),
            };
            return out;
        }
        // "Go back to v2 and give me half as much": half of what isn't said.
        let half = ["half as much", "half that", "half of that", "half of it"];
        // So is "with the crowd a bit nearer", when nothing here can read it.
        let with = rest.iter().find(|t| !has("and but y pero et mais e mas", t));
        let with = with.is_some_and(|t| has("with con com avec", t))
            && !hears.asks.iter().any(|a| a.thought == n)
            && !hears.one_part.contains(&n);
        if on.is_none() && (with || runs(rest, &half)) {
            out.not_read.push(rest.join(" ").trim_start_matches("and ").into());
        }
        if let Some(on) = on.filter(|_| asks.is_empty()) {
            let after = std::iter::once(rest).chain(all.iter().skip(n + 1).map(|t| t.words.as_slice()));
            let size = size_said(&after.collect::<Vec<_>>());
            match theirs {
                Some(t) if on == TooFar => undo(&mut out, theirs, &t.sound, size),
                Some(t) => out.moves.extend(t.sound.iter().map(|s| again(s, size))),
                None => {}
            }
        }
        return out;
    }

    // "V1 is worse" keeps the one they have, unless that's the one they mean.
    let worse = cues.iter().enumerate().find_map(|(n, c)| match c {
        Some(Worse(p)) => {
            last.filter(|l| which(*p, &all[n].words, tried, l) == [l.name.as_str()]).map(|l| (n, l))
        }
        _ => None,
    });
    if let Some((n, last)) = worse {
        (out.follow, out.from) = ("back", Some(last.from.clone()));
        out.because = format!("They say {} is worse, so go back to what it was made from.", last.name);
        let (keep, also): (Vec<Ask>, Vec<Ask>) =
            asks.into_iter().partition(|a| a.thought > n && about_older(&all[a.thought].words, false, true));
        let brought = brought_on(&all, tried, last).unwrap_or_default();
        asks = keep.into_iter().filter(|a| !brought.contains(&a.problem)).collect();
        let from = out.from.clone();
        out.not_read.extend(unclear(n));
        also_said(&mut out, &also.iter().map(|a| put(a, n)).collect::<Vec<_>>(), from.as_deref());
        add(&mut out, &asks, None, &all, &parts);
        return out;
    }

    // "If that's what fuller does, I'll have some more" names our own word, and the rest says what they want.
    let mention = last.iter().flat_map(|l| &l.sound).find_map(|sound| {
        let word = split(sound).0;
        let said = word.replace('-', " ");
        let named = |n: &usize| {
            let t = &all[*n];
            runs(&t.words, &[&said])
                && (t.asked && all.len() > 1
                    || !t.asked
                        && any(
                            &t.words,
                            "if so whatever si se thats thing does did works working cest isso eso",
                        ))
                && !any(&t.words, "still than not isnt need needs want make could should")
                && !runs(&t.words, &[&format!("so much {said}")])
        };
        Some((word, (0..all.len()).find(named)?))
    });
    if let (Some((word, at)), false, false) = (mention, told(&Same), told(&Unsure)) {
        asks.retain(|a| a.thought != at);
        out.not_read.retain(|t| *t != all[at].words.join(" "));
        let rest = |n: &usize| hears.asks.iter().all(|a| a.thought != *n || a.thought == at);
        let size =
            size_said(&(0..all.len()).filter(rest).map(|n| all[n].words.as_slice()).collect::<Vec<_>>());
        let more =
            "more mas mais plus encore again much twice double keep helping helpings seconds loads plenty";
        let refuses = "no nah not hate dislike stop dont without off undo sin sans sem nao";
        let others = || (0..all.len()).filter(|n| *n != at).map(|n| all[n].words.as_slice());
        let stop = others().any(|t| any(t, refuses) && !any(t, more));
        out.not_read.retain(|t| !any(&words(t), more) && !stop);
        if asks.is_empty() && !out.not_read.is_empty() {
            (out.follow, out.because) =
                ("unsure", format!("They're talking about {word}, and this didn't understand the rest."));
            return out;
        }
        if asks.is_empty() {
            if told(&TooFar) || stop {
                (out.follow, out.because) = ("toofar", format!("{} went too far.", capital(word)));
                undo(&mut out, last, &[word.to_string()], size);
            } else {
                out.follow = "better";
                out.because = format!("{} helped, and they want more of it.", capital(word));
                out.at = last.map_or(vec![], |l| l.at.clone());
                out.moves.push(sized(word, size));
            }
            return out;
        }
    }

    // Good news about what was tried: "less muddy", or "much warmer, love it".
    let glad = told(&Happy) || (told(&Better) || told(&More)) || !hears.fine.is_empty();
    let wishes = "make want needs need could can please would should give give still favor svp plait quiero quero veux";
    // "Love it, a touch louder" asks for it.
    let asks_little =
        |a: &Ask| a.size == Some("little") && !any(&all[a.thought].words, "its is sounds feels got now less");
    let done_well = |a: &Ask| {
        let c = &all[a.thought].words;
        if all[a.thought].but || any(c, wishes) || any(c, "half too trop demasiado") || asks_little(a) {
            return false;
        }
        // "Way warmer, thanks", but "warmer, thanks" can be a way to order.
        let gone = runs(c, &["no more"]);
        let kind = |t: &&Thought| !any(&t.words, "not no but though dont isnt") || gone && t.words == *c;
        let thanked = all.iter().all(|t| kind(&t))
            && any(&words(said), "thanks thank gracias merci obrigado obrigada valeu")
            && (gone || any(c, "much way so now finally mucho bien muito bem ahora agora maintenant"));
        let love = "love loving perfect happy amazing awesome beautiful lovely gorgeous nailed perfecto parfait perfeito encanta jadore adorei";
        let glad =
            |n: usize| cues[n] == Some(Happy) && (any(&all[n].words, love) || runs(&all[n].words, &RIGHT));
        let clear = !any(&words(said), "not no");
        if a.compares || c.iter().any(|t| compares(t)) || gone || any(c, "mas plus mais") {
            let tried: Vec<&Tried> = tried.iter().collect();
            // "Warmer and fuller, beautiful" is good news, even when only one of them was tried.
            return (told(&Happy) || thanked) && used_for(a, &tried).is_some()
                || clear && (a.thought + 1..all.len()).any(glad);
        }
        // "Super warm now, love it", after warmer
        let own = a.name.trim_end_matches('y');
        let ours = last.is_some_and(|l| l.sound.iter().any(|s| !is_back(s) && split(s).0.starts_with(own)));
        let lowers =
            any(c, "dial cut reduce lower tame ease trim tone roll pull scale take turn drop lose remove")
                || runs(c, &["back off"]);
        ours && !lowers && (clear && (0..all.len()).any(glad) || thanked && any(c, "finally"))
    };
    // "It's warmer now" and "so much warmer", after warmer, say what they hear. "Now a bit warmer" asks for it.
    let mut heard_it = false;
    let unsure_yet = any(&words(said), LEFT) || any(&words(said), "if dont cant");
    let describes = |a: &Ask| {
        let c = &all[a.thought].words;
        let at = c.iter().position(|t| compares(t));
        let says = at.is_some_and(|at| {
            any(&c[at + 1..], "now")
                || any(&c[..at], "its is sounds feels got")
                || runs(&c[..at], &["so much"])
        });
        let ours = last.is_some_and(|l| used_for(a, &[l]).is_some());
        a.compares && says && ours && !unsure_yet && !any(c, wishes) && !any(c, "not isnt no but than half")
    };
    // "It isn't dark anymore" is good news when dark was the complaint, or when they love it. "It isn't warm
    // anymore" on its own can be a loss.
    let gone = |a: &Ask| {
        let theirs = |w: &String| w.len() > 3 && has(&words(&a.said).join(" "), w);
        // They said it was dark, and didn't ask for dark.
        let named = |t: &Tried| {
            let problems = heard(&t.said).problems;
            // "It's muffled" said so too.
            let same = problems.contains(&crate::heard::too_much_of(a.name));
            (same || words(&t.said).iter().any(theirs)) && !problems.contains(&a.problem)
        };
        let before = tried.iter().any(named);
        let thanked = any(&words(said), "thanks thank gracias merci obrigado obrigada valeu");
        over(&all[a.thought].words) && (told(&Happy) || before || thanked)
    };
    // Nobody said it was dark, and nothing we did took that away: it can be good news or a loss, so they get asked.
    let either = |a: &Ask| {
        let both_ways = "dark bright heavy bassy thick fat loud quiet oscuro oscura sombre escuro escura brillante brillant brilhante \
            pesado pesada lourd lourde";
        let ours = !causes(a.problem, &behind(tried), said, tried).is_empty();
        over(&all[a.thought].words) && all[a.thought].words.iter().any(|t| has(both_ways, t)) && !ours
    };
    let mut fixed = false;
    let mut good_news = Vec::new();
    asks.retain(|a| {
        if gone(a) {
            fixed = true;
            return false;
        }
        if either(a) {
            good_news.push(all[a.thought].words.join(" "));
            return false;
        }
        if describes(a) && !told(&More) && !told(&Happy) {
            heard_it = true;
            return false;
        }
        if all.len() > 1 && done_well(a) {
            out.keep.push(a.name.into());
            fixed = true;
            return false;
        }
        let done = used_for(a, &tried.iter().collect::<Vec<_>>()).is_some()
            && !any(&all[a.thought].words, "half")
            && !asks_little(a)
            && !any(&all[a.thought].words, wishes)
            && (a.less || a.compares && glad && all.len() > 1);
        if done && a.compares {
            out.keep.push(a.name.into());
        }
        fixed |= done;
        !done
    });
    let glad = glad || fixed;
    if !good_news.is_empty() {
        out.not_read.append(&mut good_news.clone());
        if asks.is_empty() && taken.is_empty() {
            out.follow = "unsure";
            out.because =
                "They say something is gone, but not if they're glad about it. Ask if that's good news."
                    .into();
            return out;
        }
    }
    let still =
        |a: &Ask| any(&all[a.thought].words, "still todavia aun sigue encore toujours ainda continua");
    let size = size_said(
        &(all.iter().enumerate())
            .filter(|(n, _)| !hears.fine.iter().any(|f| f.thought == *n))
            .map(|(_, t)| t.words.as_slice())
            .collect::<Vec<_>>(),
    );
    // "They're different, but I like them about the same"
    if both && asks.is_empty() && taken.is_empty() && !told(&More) && !told(&TooFar) {
        out.follow = "happy";
        out.known = true;
        let names = |i: usize| tried[tried.len() - i].name.as_str();
        // "I like v1 and v2" says which two, also when there's a newer one.
        let one = |p: Place, c: &[String]| match last.map(|l| which(p, c, tried, l)).as_deref() {
            Some([v]) => tried.iter().map(|t| t.name.as_str()).find(|t| t == v),
            _ => None,
        };
        let mut said = all.iter().filter_map(|t| {
            let [a, b] = two_places(&t.words)?;
            let mut two = [one(a, &t.words)?, one(b, &t.words)?];
            two.sort_by_key(|n| (n.len(), *n));
            (two[0] != two[1]).then_some(two)
        });
        let pair = said.next().or_else(|| last_pair(tried, last?));
        let [a, b] = pair.unwrap_or([names(2), names(1)]);
        out.because = format!("They like both, so there's nothing to change. Save both, with the one that changed less first, such as `pick {a} --tie {b}`.");
        return out;
    }
    if asks.is_empty() && taken.is_empty() && !either_way.is_empty() {
        out.follow = "unsure";
        out.because = "It isn't clear if they miss it or want even less of it. Ask which.".into();
        return out;
    }
    if asks.is_empty() && taken.is_empty() {
        if better_how && !told(&More) && !told(&TooFar) && out.in_the_mix.is_empty() {
            out.follow = "unsure";
            out.known = true;
            let finished = all.iter().any(|t| like_a_record(&t.words));
            out.because = match last {
                _ if !finished => "They want it better, but they didn't say how. Ask what bothers them about it.",
                None => "They want it to sound finished, but they didn't say what's missing. Play them the first version with no sound words, and ask.",
                Some(_) => "They want it to sound finished, but they didn't say what's missing. Ask what they still miss.",
            }
            .into();
            return out;
        }
        // "So much warmer"
        heard_it |= all.iter().any(|t| {
            let much = |i: usize| i > 1 && compares(&t.words[i]) && runs(&t.words[i - 2..i], &["so much"]);
            !any(&t.words, "than") && (0..t.words.len()).any(much)
        });
        // "A lot better" says how much it helped, not how much more they want.
        let sized = size.is_some()
            && !heard_it
            && !all.iter().any(|t| runs(&t.words, &["lot better", "beaucoup mieux"]));
        let more = told(&More) || told(&TooFar) || sized;
        if (told(&Better) || heard_it) && !more && !all.iter().any(|t| unfinished(&t.words)) {
            let glad = told(&Happy) || all.iter().any(|t| praise(&t.words));
            if glad && any(&words(said), LEFT) {
                out.follow = "better";
                out.because =
                    "They like it, except for something this can't read. Go by your own reading.".into();
            } else if glad {
                if let Some(t) = doubt {
                    return unsure(out, t);
                }
                let save = if last.is_some() { ", and save it with pick" } else { "" };
                let happy = format!("It's better, and they sound happy with it, so leave it alone{save}.");
                (out.follow, out.because) = ("happy", happy);
            } else {
                out.follow = "better";
                out.because = "It's better, and they didn't ask for more. Ask if this is it, or if it should go further.".into();
            }
            return out;
        }
        let everywhere = all.iter().any(|t| everywhere(&t.words));
        reply(&mut out, &cues, size, last, parts.iter().flatten().next(), everywhere);
        // "I can't tell v1 from v3" is about those two, and not about the last change.
        if let (true, Some(last)) = (out.follow == "same", last) {
            if let Some(two) = the_same(&all, tried, last) {
                let says = |n: &String| if n == "original" { "the original".into() } else { n.clone() };
                let hears =
                    format!("They can't hear a difference between {} and {}.", says(&two[0]), says(&two[1]));
                out.because = out.because.replacen("They can't hear the last change.", &hears, 1);
                if !two.contains(&last.name) {
                    out.moves.clear();
                    out.aims.clear();
                    out.at.clear();
                    out.because +=
                        &format!(" That isn't about {}, so ask what they think of that one.", last.name);
                }
            }
        }
        // Without a last version, "too much of it down there" isn't about one.
        if last.is_none() && !out.not_read.is_empty() {
            out.follow = "";
        }
        // "Perfect" is praise, even when a wording in the table has that word in it.
        let sorted = fixed
            || told(&Happy) && (out.not_read.is_empty() || last.is_some())
            || !out.in_the_mix.is_empty()
            || cues.iter().any(|c| matches!(c, Some(Unclear | Worse(_))));
        if (out.follow == "unsure" || out.follow.is_empty()) && !sorted {
            // What was understood already is left out.
            match hears.content {
                true => {
                    let left = out.not_read.clone();
                    table(&mut out, "", &left, first_message);
                }
                false => table(
                    &mut out,
                    said,
                    &all.iter().map(|t| t.words.join(" ")).collect::<Vec<_>>(),
                    first_message,
                ),
            }
            if !out.moves.is_empty() {
                out.parts.extend((0..all.len()).flat_map(|n| crate::heard::players(&all, n)));
                mix_first(&mut out);
            }
        }
        // "Love it, except the highs" doesn't say what's wrong with them.
        let except = any(&words(said), LEFT) || runs(&words(said), &["just the", "but the", "one thing"]);
        if told(&Happy) && except && last.is_some() && !out.not_read.is_empty() && out.moves.is_empty() {
            out.follow = "better";
            out.because =
                "They like it, except for something this can't read. Go by your own reading.".into();
            return out;
        }
        if out.follow.is_empty() && !out.in_the_mix.is_empty() {
            (out.follow, out.because) = ("new", "That's for the mix.".into());
        }
        if out.follow.is_empty() {
            let happy =
                told(&Happy) || fixed || hears.content && out.not_read.is_empty() && hears.liked.is_empty();
            if let Some(t) = doubt.filter(|_| happy) {
                return unsure(out, t);
            }
            out.follow = if happy { "happy" } else { "unsure" };
            out.because = match happy {
                true if last.is_some() => {
                    "They sound happy with it, so leave it alone, and save it with pick.".into()
                }
                true => "They sound happy with it, so leave it alone.".into(),
                false if all.iter().any(|t| t.asked) => {
                    "That's a question, so answer it before changing anything.".into()
                }
                false => "Not sure what they want. Go by your own reading, or ask.".into(),
            };
        }
        return out;
    }

    // "Louder, I'm afraid it'll sound quiet next to others" is one wish and the reason for it.
    let worry = |a: &Ask| {
        let c = &all[a.thought].words;
        any(c, "afraid scared worried worry fear concerned nervous otherwise miedo peur medo")
            || runs(c, &["dont want it", "dont want to", "so it doesnt", "or it", "or else"])
    };
    if asks.iter().any(|a| !worry(a)) {
        asks.retain(|a| !worry(a));
    }
    out.named = true;
    // A word that's only in a version they turned down, or went on without, says nothing about this one.
    let line = behind(tried);
    let open = |t: &Tried| {
        let choosing =
            out.chose.is_none() && last.is_some_and(|l| !l.picked && (t.from == l.from || same_reply(t, l)));
        line.iter().any(|l| l.name == t.name) || choosing
    };
    let current: Vec<&Tried> = tried.iter().filter(|t| open(t)).collect();
    let mut follow = Vec::new();
    let mut why: Vec<String> = Vec::new();
    // What a version was for, once its words are in the moves.
    let there = |t: &Tried| (!t.at.is_empty()).then(|| Spot { at: t.at.clone(), said: t.at.join(", ") });
    let aimed = |out: &mut Next, from: usize, part: Option<Spot>, said: String| {
        out.at.clear();
        for m in &out.moves[from..] {
            out.aims.push(Aim { word: split(m).0.into(), part: part.clone(), said: said.clone() });
        }
    };
    for (t, s, size, before, after) in taken {
        let had = out.moves.len();
        undo(&mut out, Some(t), std::slice::from_ref(s), size);
        aimed(&mut out, had, there(t), String::new());
        follow.push("toofar");
        why.push(format!("{before} {} {after}", split(s).0));
    }
    if first_message {
        let flaws: Vec<usize> = (0..asks.len()).filter(|i| flaw(&asks[*i], &all)).collect();
        flaws.into_iter().for_each(|i| asks[i].size = Some("some"));
    }
    for a in &asks {
        let c = &all[a.thought].words;
        let (part, had) = (parts[a.thought].as_ref(), out.moves.len());
        let whole = everywhere(c);
        // Whether it can be about the part that version changed.
        let same_part = |t: &Tried| match part {
            _ if t.at.is_empty() => true,
            // There the time only says which note.
            _ if a.problem == "one-note" && still(a) => true,
            None => true,
            Some(p) if p.said == REST => false,
            Some(p) if !p.at.is_empty() => overlap(&p.at, &t.at) != Some(false),
            Some(p) => {
                let before = places(&t.said, &thoughts(&t.said));
                let named = before.iter().flatten().find(|b| b.at.is_empty());
                named.map_or(still(a) || told(&Better) || told(&Same), |b| same_name(&b.said, &p.said))
            }
        };
        // "Still harsh", after a change to one part, is about that part.
        let about = |t: &Tried| match part {
            _ if whole => None,
            Some(p) if !p.at.is_empty() && overlap(&p.at, &t.at) != Some(true) => Some(p.clone()),
            _ => there(t).or_else(|| part.cloned()),
        };
        let other = |t: &Tried| a.problem == "one-note" && another_note(c, &t.said);
        let near: Vec<&Tried> = current.iter().copied().filter(|t| same_part(t) && !other(t)).collect();
        let used = used_for(a, &near);
        // Only a part of what the whole song got can't be taken back.
        let undoable = |t: &Tried| match part {
            _ if whole => t.at.is_empty(),
            Some(p) if t.at.is_empty() => p.at.is_empty(),
            _ => same_part(t),
        };
        let ours: Vec<(&Tried, &String)> = causes(a.problem, &line, said, tried)
            .into_iter()
            .filter(|(t, _)| undoable(t) && (last.is_some_and(|l| l.name == t.name) || t.at.is_empty()))
            // "More top" is a wish of their own. "It got dull" can be what warmer did.
            .filter(|(_, s)| a.problem != "dull" || split(s).0 != "warmer" || went_dull(a, c))
            .collect();
        let cause = ours.first().copied();
        if let Some((t, s)) = half_undone(a.problem, &line).filter(|(t, _)| undoable(t)) {
            out.moves.push(again(s, a.size));
            follow.push(if told(&Better) || a.size == Some("little") { "better" } else { "same" });
            why.push(format!("some of {} is still there", split(s).0));
            aimed(&mut out, had, about(t), c.join(" "));
            continue;
        }
        match (cause, used) {
            (Some((t, s)), used) if !still(a) || used.is_none() => {
                undo(
                    &mut out,
                    Some(t),
                    std::slice::from_ref(s),
                    a.size.or(told(&TooFar).then_some(size).flatten()),
                );
                follow.push("toofar");
                why.push(format!("{} went too far", split(s).0));
                out.or = out.or.take().or(other_cause(&ours, a.size));
                aimed(&mut out, had, there(t).or_else(|| part.cloned()), c.join(" "));
            }
            (_, Some((word, t))) => {
                let better = (told(&Better) || told(&More))
                    || a.size == Some("little")
                    || glad
                    || any(c, "half")
                    // "Wider", after wider, asks for more. "Still not wide" says it did nothing.
                    || wishing(a) && !still(a) && !told(&Same) && !any(c, "not isnt enough dont");
                follow.push(if better { "better" } else { "same" });
                // It only reaches the very top, and that wasn't what's missing.
                if word == "airier" {
                    out.moves.push(after_airier(a.size));
                    why.push("airier wasn't enough, and brighter starts lower down".into());
                    aimed(&mut out, had, about(t), c.join(" "));
                    continue;
                }
                out.moves.push(sized(&word, a.size));
                why.push(format!(
                    "{word} {}",
                    if better { "helped, and they want more of it" } else { "wasn't enough" }
                ));
                aimed(&mut out, had, about(t), c.join(" "));
            }
            _ => {
                add(&mut out, std::slice::from_ref(a), None, &all, &parts);
                let less = match a.problem {
                    "wet" => Some("use less reverb".into()),
                    "dry" => Some("add a little reverb".into()),
                    "one-note" => None,
                    p => fader(p, &all[a.thought].words),
                };
                if out.moves.len() == had && less.is_some() {
                    out.in_the_mix.pop();
                }
                out.in_the_mix.extend(less);
                if out.moves.len() > had {
                    // "One bass note is louder than the guitar" isn't about the guitar.
                    if a.problem != "one-note" {
                        out.parts.extend(crate::heard::players(&all, a.thought));
                    }
                }
                // "Great, only the hats are still sharp" has one thing left to fix. "Love it, but the voice
                // sank" is something new.
                let left = told(&Happy) && any(&all[a.thought].words, LEFT);
                let better = last.is_none() && (told(&Better) || told(&More)) || last.is_some() && left;
                follow.push(if better { "better" } else { "new" });
                if out.moves.len() > had {
                    let hear =
                        if a.problem == "one-note" { "one bass note that's too loud" } else { a.problem };
                    why.push(format!("they hear {hear}"));
                }
            }
        }
    }
    // "Keep going, and it's a bit dull" and "I can't hear it. It's a bit dull too" want the last one again.
    if let (true, true, Some(t)) = (told(&More) || told(&Same), follow.iter().all(|f| *f == "new"), last) {
        let again: Vec<String> = t.sound.iter().map(|s| again(s, None)).collect();
        follow.insert(0, if told(&More) { "better" } else { "same" });
        for m in &again {
            out.aims.insert(0, Aim { word: split(m).0.into(), part: there(t), said: String::new() });
        }
        out.moves.splice(0..0, again);
    }
    // "There's not enough air, and ease that back a little" asks for both. What went too far is what they didn't
    // ask for more of.
    let excess = "boomy muddy boxy nasal harsh spiky bright loud wide one-note";
    // "More clarity" is a wish for more, though what it helps against is mud.
    let much = |a: &Ask| has(excess, a.problem) && crate::heard::too_little(a.name) != a.problem;
    // "If that's warmer, it's too much of it" isn't one.
    let orders = |a: &Ask| {
        let c = &all[a.thought].words;
        any(c, "more make give want need needs add please mas plus mais")
            || a.compares && !any(c, "that thats what does if is its now got get")
    };
    let wishes = asks.iter().all(|a| orders(a) && !a.less && !much(a));
    let ease = (all.iter().enumerate()).find(|(n, t)| {
        let eases = any(&t.words, "back") || eases_that(&t.words).is_some() || wishes;
        cues[*n] == Some(TooFar) && eases && !hears.asks.iter().any(|a| a.thought == *n)
    });
    // "Ease off, it's muddy now" and "that's too much, it's muddy" blame the last change. "It's muddy, ease off" names
    // what to ease.
    let beside = |a: &Ask, n: usize| (a.thought + 1 == n || n + 1 == a.thought) && much(a);
    let since = |a: &Ask| any(&all[a.thought].words, "now got became went gets");
    let ease = ease.filter(|(n, t)| {
        let blames = |a: &Ask| since(a) || any(&t.words, "too trop demasiado demais");
        !follow.contains(&"toofar") && !asks.iter().any(|a| beside(a, *n) && blames(a))
    });
    if let (Some((_, eased)), None) = (ease, last) {
        out.not_read.push(eased.words.join(" "));
    }
    if let (Some((n, eased)), Some(t)) = (ease, last) {
        let size = size_said(&[eased.words.as_slice()]);
        // In "it's too bright. Ease that back a little", what to ease is the brightness.
        let that = asks.iter().any(|a| beside(a, n));
        let airier = |s: &str| if split(s).0 == "airier" { "brighter" } else { split(s).0 }.to_string();
        let asked = |s: &&String| out.moves.iter().any(|m| airier(m) == airier(s));
        let rest: Vec<String> = t.sound.iter().filter(|s| !asked(s)).cloned().collect();
        if that {
            if let ([m], true) = (out.moves.as_mut_slice(), asks.len() == 1) {
                if split(m).1.is_empty() {
                    *m = sized(m, size);
                }
            }
        } else if rest.is_empty() || !t.at.is_empty() {
            out.not_read.push(eased.words.join(" "));
        } else {
            let had = out.moves.len();
            undo(&mut out, last, &rest, size);
            aimed(&mut out, had, None, String::new());
            follow.insert(0, "toofar");
            why.insert(0, "the last change went too far".into());
        }
    }
    // "Too far, now it's boxy": when only one thing was tried, that's what went too far.
    let mut dropped = Vec::new();
    if let (true, false, None, Some(t)) = (told(&TooFar), follow.contains(&"toofar"), ease, last) {
        if t.sound.len() == 1 && follow.iter().all(|f| *f == "new") {
            // What that word doesn't bring on is still a complaint of its own.
            let brings = EFFECTS.iter().find(|e| e.0 == split(&t.sound[0]).0).map_or("", |e| e.2);
            dropped.extend(
                asks.iter().filter(|a| !has(brings, a.problem)).map(|a| all[a.thought].words.join(" ")),
            );
            out.moves.clear();
            out.aims.clear();
            undo(&mut out, last, &t.sound, asks[0].size.or(size));
            let at = std::mem::take(&mut out.at);
            let part = (!at.is_empty()).then(|| Spot { said: at.join(", "), at });
            out.aims.push(Aim { word: split(&t.sound[0]).0.into(), part, said: String::new() });
            follow = vec!["toofar"];
            why = vec![format!("{} went too far", split(&t.sound[0]).0)];
        }
    }
    // A part with no sound word in it can still be a wording we know.
    for part in out.not_read.clone() {
        let mut more = Next::default();
        table(&mut more, &part, &[], first_message);
        if let (false, Some(n)) = (more.moves.is_empty(), all.iter().position(|t| t.words.join(" ") == part))
        {
            out.parts.extend(crate::heard::players(&all, n));
        }
        if !more.follow.is_empty() {
            // "It's weak", after "I'm not feeling the bass", is the same complaint again.
            let helps = |m: &str, p: Problem| EFFECTS.iter().any(|e| e.0 == split(m).0 && has(e.1, p));
            let weak = |p: Problem| if p == "light" { "thin" } else { p };
            let known = |m: &String| asks.iter().any(|a| helps(m, a.problem) || helps(m, weak(a.problem)));
            let same = more.moves.iter().any(known);
            more.moves.retain(|m| !known(m));
            if more.moves.is_empty() && more.in_the_mix.is_empty() && !same {
                continue;
            }
            out.moves.append(&mut more.moves);
            out.in_the_mix.append(&mut more.in_the_mix);
            out.not_read.retain(|n| *n != part);
        }
    }
    dropped.retain(|d| !out.not_read.contains(d));
    out.not_read.append(&mut dropped);
    // Fog hides detail anywhere from the low-mids up, and the word doesn't say where.
    let fog = |a: &&Ask| has("foggy cloudy blurry smeared", a.name);
    if let Some(a) = asks.iter().find(fog).filter(|_| out.moves.iter().any(|m| split(m).0 == "clearer")) {
        out.or = Some(sized("less-boxy", a.size));
    }
    // "It got dull, so ease the warmth a little" takes warmer back once, and a little.
    for i in 0..out.moves.len() {
        let same = |m: &&String| is_back(m) && split(m).0 == split(&out.moves[i]).0 && split(m).1 != "back";
        if let (Some(sized), true) = (out.moves.iter().find(same).cloned(), split(&out.moves[i]).1 == "back")
        {
            out.moves[i] = sized;
        }
    }
    // What bothers them most goes first.
    let rank = |m: &String| match split(m).1 {
        "lot" | "back-lot" => 0,
        "little" | "some" | "back-little" => 2,
        _ => 1,
    };
    out.moves.sort_by_key(rank);
    let opposite = |a: &str, b: &str| {
        let (a, b) = (split(a).0, split(b).0);
        EFFECTS.iter().any(|e| e.0 == a && e.3 == b || e.0 == b && e.3 == a)
    };
    // Taking "brighter" back and going darker is the same wish twice.
    let twice = |a: &str, b: &str| opposite(a, b) && is_back(a) != is_back(b);
    let once: Vec<String> = (out.moves.iter().enumerate())
        .filter(|(i, m)| !out.moves[..*i].iter().any(|o| twice(o, m)))
        .map(|(_, m)| m.clone())
        .collect();
    out.moves = once;
    // Two moves that undo each other can't both be what they want, so the later one was misread.
    let undoes = |a: &str, b: &str| opposite(a, b) || split(a).0 == split(b).0 && is_back(a) != is_back(b);
    if let Some(at) = (1..out.moves.len()).find(|i| out.moves[..*i].iter().any(|m| undoes(m, &out.moves[*i])))
    {
        out.not_read.push(all[asks.last().map_or(0, |a| a.thought)].words.join(" "));
        out.moves.remove(at);
    }
    let mut had: Vec<String> = Vec::new();
    out.moves.retain(|m| {
        let word = split(m).0.to_string();
        !had.contains(&word) && {
            had.push(word);
            true
        }
    });
    out.follow = follow.first().copied().unwrap_or("new");
    let mut had: Vec<String> = Vec::new();
    out.in_the_mix.retain(|m| !had.contains(m) && (had.push(m.clone()), true).1);
    let mut had: Vec<String> = Vec::new();
    why.retain(|w| !had.contains(w) && (had.push(w.clone()), true).1);
    out.because = match why.is_empty() {
        true => "That's for the mix.".into(),
        false => format!("{}.", capital(&why.join(", and "))),
    };
    mix_first(&mut out);
    // One familiar word in a story isn't a request. Clear words need a longer story to be doubted.
    let limit = if asks.iter().all(|a| a.bare) { 0.5 } else { 0.7 };
    // "V2 undid the point of v1, it's bright again"
    let undid = |t: &Thought| {
        two_places(&t.words).is_some()
            && any(&t.words, "undid undoes undone ruined ruins broke breaks killed kills spoiled wrecked")
    };
    let reply =
        cues.iter().any(|c| matches!(c, Some(TooFar | Better | More | Same))) || all.iter().any(undid);
    if !reply && !asks.is_empty() && unread(&all, &hears.read, &out.not_read) > limit {
        let names = asks.iter().map(|a| a.said.clone()).filter(|s| !s.is_empty()).collect();
        out = Next {
            understood: names,
            keep: out.keep,
            not_read: out.not_read,
            follow: "unsure",
            ..Next::default()
        };
        out.because = format!(
            "This only understood \"{}\", and most of what they said is about something else. Go by your own reading.",
            out.understood.join("\" and \"")
        );
    }
    out
}

/// The share of the words that are in thoughts nothing here understood.
fn unread(all: &[Thought], read: &[usize], not_read: &[String]) -> f64 {
    let mut missed = 0;
    for (n, t) in all.iter().enumerate() {
        // "It's cold, like a hospital corridor" says the same thing twice.
        let says = t
            .words
            .iter()
            .find(|w| !has("it its is was sounds sounded feels felt just all on que ca on cest", w));
        let simile = n > 0 && says.is_some_and(|w| has("like as como comme dirait parece", w))
            || crate::heard::chasing(&t.words) && runs(&t.words, &["feel like", "sound like"]);
        let strange = read.contains(&n) && crate::heard::mostly_strange(&t.words);
        if strange || !simile && not_read.contains(&t.words.join(" ")) {
            missed += t.words.len();
        }
    }
    missed as f64 / all.iter().map(|t| t.words.len()).sum::<usize>().max(1) as f64
}

/// A master can't change one instrument, so say what to do in the mix instead.
fn mix_first(out: &mut Next) {
    let mut had: Vec<String> = Vec::new();
    out.parts.retain(|m| !had.contains(m) && (had.push(m.clone()), true).1);
    let named = |p: &&String| !out.in_the_mix.iter().any(|m| m.contains(p.as_str()));
    let rest: Vec<&str> = out.parts.iter().filter(named).map(String::as_str).collect();
    if !rest.is_empty() {
        let only = format!("change only the {}", rest.join(" and the "));
        out.in_the_mix.push(only);
    }
    if !out.parts.is_empty() {
        let mix = out.in_the_mix.join(", and ");
        let first = format!(
            "In the mix, {mix}. That's the place to fix it, because a master changes every instrument at once."
        );
        out.because = format!("{first} {}", out.because);
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// "Not enough air" in a song that's short from 5 kHz up, where `airier` won't be enough because it only reaches
/// the very top. True when that changed the move.
pub fn lower_than_air(next: &mut Next, song: &Description, tried: &[Tried]) -> bool {
    let rows = against_finished(song);
    // How far under the middle finished song, as a part of what's usual for that range.
    let down = |range: usize| {
        let row = rows.iter().find(|r| r.reading == RANGES[range].0)?;
        Some(row.this_db / row.span_db[0].abs())
    };
    let airier = next.moves.iter().position(|m| split(m).0 == "airier" && !is_back(m));
    // If over 10 kHz is further down than what's under it, the very top is what's missing.
    let (Some(at), Some(under), Some(over)) = (airier, down(5), down(6)) else { return false };
    if under >= 0.0 || under >= over {
        return false;
    }
    let size = Some(split(&next.moves[at]).1).filter(|s| !s.is_empty());
    let airier = |s: &String| split(s).0 == "airier" && !is_back(s);
    let lifted = behind(tried).iter().any(|t| t.sound.iter().any(airier));
    let lower = if lifted { after_airier(size) } else { sized("brighter", size) };
    if next.moves.iter().any(|m| split(m).0 == "brighter") {
        next.moves.remove(at);
    } else {
        next.moves[at] = lower;
    }
    next.because
        .push_str(" `airier` won't be enough here, because the song is short from 5 kHz up: `brighter`.");
    true
}

/// "It's a bit muddy", in a first message, gets three quarters of a step. "A bit brighter" gets half.
fn flaw(a: &Ask, all: &[Thought]) -> bool {
    let small = |t: &Thought| sizes(&t.words).iter().any(|s| s.2 == "little");
    if a.size != Some("little") {
        return false;
    }
    // "It's a bit dull, brighten it a little" says how far to go.
    let wish = |t: &Thought| {
        let asks = heard(&t.words.join(" ")).asks;
        small(t) && !small_flaw(&t.words, asks.first()) && asks.iter().all(|b| b.problem == a.problem)
    };
    let own = &all[a.thought];
    let rest = &all[a.thought + 1..];
    match small(own) {
        true => small_flaw(&own.words, Some(a)) && !rest.iter().any(wish),
        // "It's muddy, just a bit"
        false => {
            let both = |t: &Thought| own.words.iter().chain(&t.words).cloned().collect::<Vec<_>>();
            rest.iter().find(|t| small(t)).is_some_and(|t| small_flaw(&both(t), Some(a)))
        }
    }
}

/// First moves for new complaints.
fn add(out: &mut Next, asks: &[Ask], size: Option<&str>, all: &[Thought], parts: &[Option<Spot>]) {
    for a in asks {
        match word_for(a) {
            Some(w) => {
                let (part, said) = (parts[a.thought].clone(), all[a.thought].words.join(" "));
                out.aims.push(Aim { word: w.into(), part, said });
                out.moves.push(sized(w, a.size.or(size)));
            }
            None => out.in_the_mix.push(a.name.into()),
        }
    }
}

/// "It's just too dark", "still a bit thin": a flaw in something they like.
fn hedges(c: &[String]) -> bool {
    any(c, "still just only slightly bit little encore toujours juste seulement solo todavia aun sigue ainda apenas")
        || sizes(c).iter().any(|s| s.2 == "little")
}

/// "Make it wider", "can you ease it", "with more bass"
pub(crate) fn tells(c: &[String]) -> bool {
    let lead = "and then also please maybe lets let us can could would you we i id im want like need it needs to with y et e";
    let verbs = "make add give turn tame reduce cut lower raise boost lift fix bring take push ease dial pull scale tone roll back widen \
        brighten darken soften tighten warm open more less mas plus mais menos moins hazlo haz ponle dale fais mets ajoute faz deixa";
    let at = c.iter().position(|t| !has(lead, t));
    any(c, "please want need needs") && !any(c, "dont doesnt didnt not no")
        || at.is_some_and(|i| has(verbs, &c[i]) || i > 0 && c[i - 1] == "with")
}

/// "Warmer", but not "over".
fn compares(t: &str) -> bool {
    t.ends_with("er") && crate::heard::says_sound(t)
}

/// Whether something said after "go back to v1" is about v1. Otherwise it's why they're going back, and goes away
/// with the version that had it. "It's worse" is about the newest one, and so is what comes with it.
fn about_older(c: &[String], but: bool, worse: bool) -> bool {
    // "Number 1 is better, but it lost a little sparkle" is about number 1.
    let newest = any(c, "now went gone got gets became made makes turned ahora maintenant agora")
        || !but && any(c, "lost")
        || c.first().is_some_and(|t| has("this these that thats", t));
    let states = any(c, "its is was are sounds feels theres has have");
    let wish = tells(c) || !states && c.iter().any(|t| compares(t)) || any(c, "mas plus mais") && !states;
    !newest && (wish || !worse && (but || hedges(c)))
}

/// A complaint that isn't turned into a move is still passed on.
fn also_said(out: &mut Next, said: &[String], version: Option<&str>) {
    let mut said = said.to_vec();
    said.dedup();
    if !said.is_empty() {
        let version = version.map_or("the older version".into(), |v| {
            if v == "original" {
                "the original".into()
            } else {
                v.to_string()
            }
        });
        out.because += &format!(
            " They also said \"{}\", so check whether {version} is like that too.",
            said.join("\" and \"")
        );
    }
}

/// "It isn't harsh any more" and "don't touch the bass" are clear. With a "not", a "could" or the like, any word
/// that isn't expected there can turn it round: "I'm not happy with the mud", "I could live without it".
fn clearly_fine(c: &[String]) -> bool {
    // "I love how it isn't harsh"
    let c = match spot(c, &["love how", "love that", "like how", "like that"]) {
        Some(at) if at <= 1 => &c[at + 2..],
        _ => c,
    };
    let turns = "no not none nothing never without neither nor isnt arent wasnt werent dont doesnt didnt cant cannot wont wouldnt shouldnt \
        couldnt hasnt havent aint could would should if id need needs want wish hope hoped unless until hardly barely nao pas sin sans sem ni";
    let good = "good great nice perfect fine love lovely well happy better glad right bien bon bom beautiful";
    let glue = "it its is was are were be been the a an i im ive we you they theyre at all so too very really any anymore more now finally that thats longer of and \
        or in on to my me hear hearing sound sounds sounding feel feels get gets getting seem seems left there theres here gone quite overly bit as \
        much anywhere about either chorus choruses verse verses bridge intro outro section part moment moments ears again still has have song mix track change touch lose add adding make making push stop please keep leave call say exactly remotely least one than overpowering further cut toques toque touchez mexa lo \
        el la los las le les un une uno una es esta suena ya mas plus du tout nada muy tan trop cest est ca son sonne o os ta ne nest demasiado mais";
    // "I'm not after this much bass"
    let much = runs(c, &["so much", "this much", "that much", "all this", "all that"]);
    // "No need for" was made "enough" by now.
    if any(c, "enough") && much {
        return false;
    }
    let Some(no) = first(c, turns) else { return true };
    // "Nothing nice about it"
    let denied = c[no + 1..].iter().take(4).any(|t| has(good, t));
    // "It doesn't need more bass", but not "it doesn't need the mud"
    let asks = any(c, "need needs want") && !any(c, "more any change") && !c.iter().any(|t| compares(t));
    let unless = any(c, "could would should if id wish hope hoped unless until");
    let note = crate::heard::one_note(c).is_some();
    let known = |t: &String| {
        note && has("note notes low that this a b c d e f g stick sticks jump jumps stand stands out", t)
            || has(turns, t)
            || has(glue, t)
            || has(good, t)
            || has("need needs want", t)
            || crate::heard::says_sound(t)
    };
    // "No mud, please" and "don't leave it muddy" may be about mud that's there now.
    let wishes =
        any(c, "please want keep leave make making id") && c.iter().any(|t| crate::heard::is_fault(t));
    // "I can't not hear it"
    let maybe = "could would should if id need needs want wish hope hoped unless until nor ni";
    let twice = c.iter().filter(|t| has(turns, t) && !has(maybe, t)).count() > 1 || c[0] == "without";
    !denied && !wishes && !twice && !much && !asks && !unless && c.iter().all(known)
}

fn unsure(mut out: Next, said: &[String]) -> Next {
    let said = said.join(" ");
    out.keep.retain(|k| !said.contains(k.as_str()));
    out.follow = "unsure";
    out.because = "It isn't clear whether they like that. Go by your own reading, or ask.".into();
    if !out.not_read.contains(&said) {
        out.not_read.push(said);
    }
    out
}

/// What to turn up or down in the mix, for a part that's too loud or too quiet.
fn fader(problem: Problem, clause: &[String]) -> Option<String> {
    let part = crate::heard::player(clause)?;
    let wish = any(clause, "should could make want need needs turn bring can");
    let up = match problem {
        "buried" => true,
        "vocal" | "one part" => false,
        _ if any(clause, "quiet buried")
            || crate::heard::unheard(clause)
            || wish && any(clause, "louder up") =>
        {
            true
        }
        _ if any(clause, "loud prominent dominant present louder") || wish && any(clause, "quieter") => false,
        _ => return None,
    };
    Some(format!("turn the {part} {} 1 to 2 dB", if up { "up" } else { "down" }))
}

/// Takes some of a version's words back. A change to one part can't be, so that starts again from the
/// version before it with less.
fn undo(out: &mut Next, version: Option<&Tried>, sounds: &[String], size: Option<&str>) {
    out.too_far.extend(sounds.iter().map(|s| split(s).0.to_string()));
    // For one bass note, the part only says which note it is, so that can be taken back.
    let one_note = sounds.iter().all(|s| split(s).0 == EVENER);
    let Some(t) = version.filter(|t| !t.at.is_empty() && !one_note) else {
        out.moves.extend(sounds.iter().map(|s| match split(s).0 {
            // It was already on its way back and that went too far, so it goes forward again. Tone words
            // land in between by themselves.
            w if is_back(s) && crate::tone::fits(w) => sized(w, size),
            w if is_back(s) => sized(w, size.or(Some("little"))),
            w => take_back(w, size),
        }));
        return;
    };
    out.at = t.at.clone();
    // What was on its way back goes forward again, as in the whole song.
    if sounds.iter().all(|s| is_back(s)) {
        out.moves.extend(sounds.iter().map(|s| match split(s).0 {
            w if crate::tone::fits(w) => sized(w, size),
            w => sized(w, size.or(Some("little"))),
        }));
        return;
    }
    let less = |s: &String| match split(s) {
        _ if !sounds.contains(s) => Some(s.clone()),
        (w, _) if is_back(s) => Some(take_back(w, Some("little"))),
        (w, "lot") => Some(w.into()),
        (w, "" | "some") => Some(sized(w, Some("little"))),
        (w, n) => n.parse().ok().filter(|n| *n >= 1.0).map(|n: f64| format!("{w}={}", n / 2.0)),
    };
    match t.sound.iter().map(less).collect::<Option<Vec<_>>>() {
        Some(less) => {
            out.from = Some(t.from.clone());
            out.moves.extend(less);
        }
        // Half of "a little" is hard to hear, so that's taken back instead.
        None => out.moves.extend(sounds.iter().map(|s| take_back(split(s).0, size))),
    }
}

/// Whether a "better" says it isn't there yet: "better, but", "getting there", "keep going".
fn unfinished(c: &[String]) -> bool {
    any(c, "but yet still though not isnt almost nearly closer helped helps improving progress direction track getting again \
            half pero todavia aun casi mais encore presque mas ainda quase")
        || runs(c, &["right way", "keep going", "keep at it", "keep pushing", "go on", "carry on", "sigue asi", "continue comme ca"])
}

/// "Make it sound better" and "I want it to sound great" are wishes, not praise.
fn wants_better(c: &[String]) -> bool {
    if like_a_record(c) {
        return true;
    }
    let better = "better mejor meilleur mieux melhor";
    let asks = [
        "make it",
        "make this",
        "make my",
        "make the",
        "make them",
        "make everything",
        "want it",
        "want this",
        "want my",
        "need it to",
        "needs to",
        "get it to",
        "get this to",
        "hazlo",
        "haz que",
        "quiero que",
        "quero que",
        "deixa",
        "faz",
        "je veux que",
        "rends",
        "fais",
    ];
    let hopes = [
        "could be",
        "could sound",
        "should be",
        "should sound",
        "podria sonar",
        "poderia soar",
        "pourrait sonner",
    ];
    let you = runs(c, &["you make"]) && !any(c, "can could would please will");
    (runs(c, &asks) && (any(c, better) || any(c, "good great amazing awesome perfect nice beautiful"))
        || runs(c, &hopes) && any(c, better))
        && !you
        && !any(c, "not no dont didnt doesnt cant couldnt wouldnt never did does helped love how nao pas")
}

/// "Can you make it sound like a real record?"
fn like_a_record(c: &[String]) -> bool {
    let kinds = "real proper actual finished released";
    let songs = "record records song track release single album";
    let like = c.iter().position(|t| t == "like").is_some_and(|i| {
        let c = &c[i + 1..c.len().min(i + 4)];
        !any(c, "this that") && (any(c, "record records") || any(c, kinds) && any(c, songs))
    });
    let theirs = [
        "como un disco",
        "como una cancion de verdad",
        "comme un vrai disque",
        "comme un vrai morceau",
        "como um disco",
        "como uma musica de verdade",
    ];
    let asks =
        any(c, "make get want need should can could hazlo haz quiero que rends fais veux quero faz deixa");
    (like || runs(c, &theirs)) && asks && !any(c, "not dont doesnt isnt already does no")
}

/// "I like them about the same", "I can't choose"
fn likes_both(c: &[String]) -> bool {
    let likes =
        "like love good great nice fine work works happy gustan encantan aime bien bons gosto adoro boas";
    let alike = ["the same", "equally", "just as much", "igual", "autant", "pareil", "do mesmo jeito"];
    let two = any(c, "both either ambos ambas")
        || runs(c, &["los dos", "las dos", "les deux", "os dois", "as duas", "das duas", "dos dois"]);
    let two = two || two_places(c).is_some() && !any(c, "until than except instead before");
    let undecided = [
        "torn between",
        "cant decide",
        "cant choose",
        "cant pick",
        "hard to choose",
        "hard to pick",
        "toss up",
        "its a tie",
        "no puedo elegir",
        "no me decido",
        "narrive pas a choisir",
        "nao consigo escolher",
    ];
    let denied = any(c, "not dont doesnt isnt arent neither no nao pas ni sound sounds");
    !denied && any(c, likes) && (two || any(c, "them they") && runs(c, &alike)) || runs(c, &undecided)
}

/// Praise that can share a thought with "better": "much better, I love it".
fn praise(c: &[String]) -> bool {
    any(c, "love loving happy perfect great amazing awesome beautiful lovely gorgeous nailed thanks done gracias merci obrigado obrigada valeu")
        || runs(
            c,
            &[
                "i like",
                "really like",
                "keep it",
                "keep this",
                "keep that",
                "go with",
                "leave it",
                "thank you",
                "thats it",
                "the one",
            ],
        )
}

/// A reply that names no sound is about everything the last version changed.
fn reply(
    out: &mut Next,
    cues: &[Option<Cue>],
    size: Option<&'static str>,
    last: Option<&Tried>,
    part: Option<&Spot>,
    everywhere: bool,
) {
    let told = |c: Cue| cues.contains(&Some(c));
    let (follow, because) = match () {
        _ if told(TooFar) => ("toofar", "The last change went too far"),
        _ if (told(Better) || told(More)) => ("better", "It's going the right way, and they want more of it"),
        _ if told(Same) && !told(Happy) => ("same", "They can't hear the last change"),
        _ if told(Unsure) => ("unsure", "They aren't sure yet, so ask what they notice, or wait"),
        _ if told(Unclear) => (
            "unsure",
            "That's a question, or it only says what the change isn't, so there's nothing to change yet",
        ),
        _ if cues.iter().any(|c| matches!(c, Some(Worse(_)))) => {
            ("unsure", "They say an earlier version is worse, so they may be happy with this one")
        }
        _ => return,
    };
    (out.follow, out.because) = (follow, format!("{because}."));
    if follow == "unsure" {
        return;
    }
    if let Some(t) = last.filter(|t| t.sound.is_empty()) {
        out.because.push_str(" That was an exact setting, so set it again, ");
        out.because.push_str(if follow == "toofar" {
            "closer to where it was."
        } else {
            "further the same way."
        });
        out.from = (follow == "toofar").then(|| t.from.clone());
        return;
    }
    let Some(t) = last else {
        out.because.push_str(" Add --song to see what that was, or go by the last version's sound words.");
        return;
    };
    // "A bit more at 1:10" says where, unless that's in the part that changed already.
    let part = part.filter(|p| t.at.is_empty() || !p.at.is_empty() && overlap(&p.at, &t.at) != Some(true));
    if follow == "toofar" {
        undo(out, last, &t.sound, size);
        if let Some(p) = part {
            let was = if t.at.is_empty() { "the whole song".into() } else { t.at.join(", ") };
            out.because +=
                &format!(" That was for {was}, so it goes back there and not only for {}.", p.said);
            out.not_read.push(p.said.clone());
        }
        return;
    }
    out.moves.extend(t.sound.iter().map(|s| again(s, size)));
    if !(everywhere && told(More)) {
        out.at = t.at.clone();
    }
    if let Some(p) = part {
        out.at.clear();
        for m in &out.moves {
            out.aims.push(Aim { word: split(m).0.into(), part: Some(p.clone()), said: p.said.clone() });
        }
    }
}

/// "It's weak" has no telling word in it, but the table knows it.
fn in_table(c: &[String]) -> bool {
    let mut found = Next::default();
    table(&mut found, &c.join(" "), &[], false);
    !found.moves.is_empty()
}

/// Wordings that no sound word covers, such as "the chorus doesn't lift", if one is nearly the same.
fn table(out: &mut Next, said: &str, parts: &[String], first_message: bool) {
    for part in std::iter::once(said).chain(parts.iter().map(String::as_str)).filter(|p| words(p).len() > 1) {
        let Ok(found) = phrases::means(part) else { continue };
        let Some(m) = found.first().filter(|m| m.closeness >= 0.8) else { continue };
        // "So much more bass now" can be good news, a wish or a complaint.
        if runs(&words(part), &["so much more"]) {
            continue;
        }
        // "The chorus lifts" shares most words with "the chorus doesn't lift".
        if crate::heard::negated(&words(part)) != crate::heard::negated(&words(&m.like)) {
            continue;
        }
        out.named = true;
        if m.phrase.fix == "no" {
            (out.follow, out.because) = ("unsure", "That's for the mix.".into());
            out.in_the_mix.push(m.like.clone());
        } else {
            out.follow = "new";
            out.because = format!("It's close to \"{}\". {}", m.like, m.phrase.first);
            // "Fix the first one that's off" and "lower it in the mix" aren't one move.
            let first = &m.phrase.first;
            let whole = !first.contains(" only");
            let clear = whole && first.starts_with('`') || first.starts_with("If ") && m.phrase.sure == "yes";
            if let (true, Some(w)) = (clear, phrases::first_sound(&m.phrase)) {
                let said = words(part);
                let small = first_message && small_flaw(&said, None);
                let size = size_said(&[&said]);
                out.moves.push(sized(&w, if small && size == Some("little") { Some("some") } else { size }));
            }
        }
        if part == said {
            out.not_read.clear();
        }
        out.not_read.retain(|n| n != part);
        return;
    }
}

/// Puts the wordings that lead to the same move first. None fit when it's only about the last change.
pub fn line_up(found: Vec<phrases::Match>, next: &Next) -> Vec<phrases::Match> {
    if !next.named && !["new", "unsure"].contains(&next.follow) {
        return vec![];
    }
    // Taking "brighter" back is for the wordings that lead to "darker".
    let word = next.moves.first().map(|m| match EFFECTS.iter().find(|e| e.0 == split(m).0) {
        Some(e) if is_back(m) => e.3,
        _ => split(m).0,
    });
    let leads = |m: &phrases::Match| word.is_some() && phrases::first_sound(&m.phrase).as_deref() == word;
    let (mut first, rest): (Vec<_>, Vec<_>) = found.into_iter().partition(leads);
    first.extend(rest);
    first
}
