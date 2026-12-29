//! What to do next: a move for each complaint, with its size, and what a reply such as "better, but
//! still" or "too far" asks of the last version. When it isn't clear, there's no move.
use crate::heard::{heard, sizes, thoughts, Ask, Problem};
use crate::phrases;
use crate::words::words;
use serde::Serialize;

/// A version that was made before: what was said, and the sound words that were used.
#[derive(Debug, Clone, Default)]
pub struct Tried {
    pub name: String,
    pub from: String,
    pub said: String,
    pub sound: Vec<String>,
    /// The parts of the song it changed. Empty means all of it.
    pub at: Vec<String>,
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
    /// Ready for `--at`, when the last version only changed a part.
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
    /// They named a sound, or used a wording we know, so it isn't only about the last change.
    #[serde(skip)]
    pub named: bool,
}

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
        ("light", _) => "heavier",
        ("spiky", _) => "smoother",
        ("buried", _) => "forward",
        ("hollow", _) => "forward",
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
const EFFECTS: [(&str, &str, &str, &str); 21] = [
    ("warmer", "cold thin harsh bright", "muddy", "clearer"),
    ("brighter", "dull buried", "bright", "darker"),
    ("airier", "dull", "bright", "darker"),
    ("darker", "bright harsh spiky", "dull", "brighter"),
    ("fuller", "thin cold light", "muddy boomy", "leaner"),
    ("heavier", "light thin", "boomy", "leaner"),
    ("leaner", "boomy muddy", "light thin", "heavier"),
    ("clearer", "muddy boomy dull buried", "thin cold", "warmer"),
    ("forward", "buried hollow dull soft", "harsh vocal", "less-harsh"),
    ("less-harsh", "harsh spiky bright", "buried", "forward"),
    ("less-boxy", "boxy muddy", "hollow", ""),
    ("less-nasal", "nasal", "hollow", "forward"),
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

fn split(sound: &str) -> (&str, &str) {
    sound.split_once('=').unwrap_or((sound, ""))
}
fn sized(word: &str, size: Option<&str>) -> String {
    size.map_or(word.into(), |s| format!("{word}={s}"))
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

/// Which version they point at, if any.
fn place(c: &[String]) -> Option<Place> {
    let next = |i: usize| c.get(i + 1).map_or("", |t| t.as_str());
    let thing = |t: &str| {
        has("one version versions take pass try attempt master was is es era est etait foi", t)
            || t.is_empty()
    };
    for (i, t) in c.iter().enumerate() {
        // "Better than the last one" is good news.
        if i > 0 && any(&c[i.saturating_sub(3)..i], "than que") && !any(c, "worse peor pire pior") {
            continue;
        }
        let number = |t: &str| match t {
            "one" | "uno" | "un" | "um" => Some(1),
            "two" | "dos" | "deux" | "dois" => Some(2),
            "three" | "tres" | "trois" => Some(3),
            _ => t.parse().ok().filter(|n| (1..100).contains(n)),
        };
        let back = c.get(i + 2).is_some_and(|t| has("ago back earlier", t));
        if let Some(n) = number(t).filter(|_| back && has("versions steps rounds tries", next(i))) {
            return Some(Place::Ago(n));
        }
        if let Some(n) = t.strip_prefix('v').and_then(number) {
            return Some(Place::Number(n));
        }
        if has("version take versao number", t) {
            if let Some(n) = number(next(i)) {
                return Some(if t == "number" { Place::Nth(n) } else { Place::Number(n) });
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

fn cue(c: &[String], named: bool, complains: bool) -> Option<Cue> {
    let place = place(c);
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
        return Some(TooFar);
    }
    let goes = [
        "go back",
        "going back",
        "went back",
        "back to",
        "switch back",
        "return to",
        "start over",
        "give me",
        "stick with",
        "stay with",
        "volver a",
        "vuelve a",
        "volta para",
        "voltar para",
        "revenir a",
        "reviens a",
        "revenons a",
    ];
    let likes = "prefer preferred prefiero prefero preferais prefere preferia liked like better best closer nah gustaba gusta mejor mieux melhor use want undo revert keep aimais gostava worse nicer winner favourite favorite favorita favori preferee meilleure";
    if let Some(p) = place {
        let wins = [
            "the one",
            "reaching for",
            "reach for",
            "had more",
            "had the",
            "was right",
            "wins",
            "it right",
            "rather have",
            "me quedo con",
            "je garde",
            "fico com",
            "tenia mas",
            "avait plus",
            "tinha mais",
        ];
        // "The last one is the winner" could be the one they're hearing.
        let best = "winner favourite favorite best mejor meilleure meilleur melhor";
        if p == Place::Before && any(c, best) && any(c, "last latest") && !any(c, "more than") {
            return Some(Unsure);
        }
        // Whoever names an earlier version wants it, unless it's a comparison, a question or a complaint.
        let compares =
            any(c, "than que same like as compared versus vs unlike identical igual meme mesma mesmo");
        let asks = c.first().is_some_and(|t| has("is what which how why does did do are where when", t));
        let compares = compares
            && !runs(
                c,
                &["than this", "than these", "than now", "que esta", "que esto", "que ca", "que essa"],
            );
        // "Before" is in many sentences that aren't about a version.
        let named =
            if p == Place::Before { c.len() <= 4 && !named } else { !complains && !compares && !asks };
        // "Not the first one"
        let refuses = runs(
            c,
            &[
                "not the",
                "not v",
                "dont want",
                "dont go",
                "dont like",
                "didnt like",
                "not that",
                "no quiero",
                "je veux pas",
                "nao quero",
            ],
        );
        if refuses && !runs(c, &wins) {
            return None;
        }
        if runs(c, &goes) || any(c, likes) || !complains && runs(c, &wins) || named {
            return Some(Back(p));
        }
    }
    if runs(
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
    ) {
        return Some(Back(if runs(c, &["start over"]) { Place::Original } else { Place::Before }));
    }
    if any(c, "worse peor pire pior") {
        return Some(Back(Place::Before));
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
        "go further",
        "too subtle",
        "not enough",
        "too timid",
        "too little",
        "not quite enough",
        "not quite there",
        "almost there",
        "nearly there",
        "another notch",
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
    if runs(c, &further) && !named {
        return Some(More);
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
    let eased = any(c, "dial ease pull scale tone back bring roll take")
        && any(c, "back down off")
        && any(c, "it that this back");
    if runs(c, &past) || any(c, "overdid overshot overdone overdoing overcooked overdo exagerado pasaste") {
        return Some(TooFar);
    }
    // "More consistent" names a wish of its own. "A tiny bit more" is all about the last change.
    let size_only = |t: &&String| {
        !has("bit more less mas menos plus moins mais push touch hair tad smidge tiny little poco peu pouco notch please maybe \
            honestly tbh hmm hm lot way one could would can go give still yet encore even just quite again we us id ok um so dale tiquinho tiquito poquitin poquito pouquinho un me lo", t)
    };
    let more_said = phrases::says_something(&c.iter().filter(size_only).cloned().collect::<Vec<_>>());
    if !named {
        let much = runs(c, &["too much", "c trop", "cest trop", "un peu trop", "e demais", "es demasiado"])
            || any(c, "trop demasiado demais");
        let less = any(c, "less menos moins") && !more_said;
        if much || less || eased || any(c, "halfway ease") {
            return Some(TooFar);
        }
    }
    // "The verse and chorus are the same size" isn't about the last change.
    let after = c.iter().position(|t| t == "same").map(|i| c.get(i + 1).map_or("", |t| t.as_str()));
    let ends_same =
        after.is_some_and(|t| t.is_empty() || has("to as thing file problem issue here tbh really song", t));
    let same = [
        "cannot find it",
        "cant find it",
        "what changed",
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
        "do anything",
        "doing anything",
        "press the button",
        "did anything change",
        "did you change",
        "change anything",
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
        "notice much",
        "hear much",
        "not hearing it",
        "pas de difference",
        "la meme chose",
        "continua igual",
        "nao mudou",
        "na mesma",
    ];
    if runs(c, &same)
        || ends_same
        || any(c, "identical igual pareil unchanged nope")
        || (any(c, "difference diferencia diferenca change")
            && !runs(c, &["dont change"])
            && any(c, "dont cant not no pas didnt nao aucune ninguna nenhuma"))
    {
        return Some(Same);
    }
    if any(c, "better closer almost nearly helped helps improved improvement improving mejor mejoro casi mieux presque melhor melhorou quase further farther progress") {
        return Some(Better);
    }
    if !named
        && !more_said
        && (any(c, "more mas plus mais push") || runs(c, &["encore un peu"]))
        && !any(c, "no not dont")
    {
        return Some(More);
    }
    if !named
        && (any(c, "hmm hm unsure dunno weird strange off maybe")
            || runs(c, &["not sure", "dont know", "let me", "ill listen", "no se", "je sais pas", "nao sei"]))
    {
        return Some(Unsure);
    }
    let glad = "lovely gorgeous favourite favorite perfect perfecto perfecta parfait perfeito love great good nice yes yep yeah happy pleased satisfied exactly otimo genial awesome amazing beautiful works done nailed approved cool fechou listo bingo winner nickel impec clavado massa goosebumps chills excelente bien bom";
    let that = [
        "thats it",
        "thats the one",
        "ship it",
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
    if !named && (any(c, glad) && !wish && !any(c, "not but dont") || runs(c, &that)) {
        return Some(Happy);
    }
    None
}

/// How much, for a reply that names no sound: "almost, just a bit more". "Not quite" only says it isn't
/// there yet.
fn size_said(all: &[&[String]]) -> Option<&'static str> {
    all.iter().find_map(|c| sizes(c).iter().find(|s| c[s.0] != "quite" && c[s.1] != "quite").map(|s| s.2))
}

/// The word that was used for a problem before, newest first.
fn used_for(a: &Ask, tried: &[Tried]) -> Option<String> {
    let own = word_for(a)?;
    let word = |s: &String| split(s).0.to_string();
    let exact = |t: &Tried| t.sound.iter().find(|s| split(s).0 == own).map(word);
    let other = |t: &Tried| {
        // One word for two complaints was for the first of them.
        let said = heard(&t.said).problems;
        let about = said.iter().take(t.sound.len()).any(|p| *p == a.problem);
        let helps = |s: &&String| EFFECTS.iter().any(|e| e.0 == split(s).0 && has(e.1, a.problem));
        t.sound.iter().find(helps).filter(|_| about).map(word)
    };
    tried.iter().rev().find_map(|t| exact(t).or_else(|| other(t)))
}

/// The versions the newest one was built on, newest first. A branch they left doesn't count.
fn behind(tried: &[Tried]) -> Vec<&Tried> {
    let mut line: Vec<&Tried> = tried.last().into_iter().collect();
    while let Some(t) = line.last().and_then(|l| tried.iter().find(|t| t.name == l.from)) {
        line.push(t);
    }
    line
}

/// Which version they mean. Two answers when they were choosing between versions made from the same place,
/// because "number 1" can be the first of those, or v1.
fn which(want: Place, said: &[String], tried: &[Tried], last: &Tried) -> Vec<String> {
    let mut choices: Vec<&str> =
        tried.iter().filter(|t| t.from == last.from).map(|t| t.name.as_str()).collect();
    choices.sort_by_key(|n| (n.len(), *n));
    let choosing = choices.len() > 1;
    let named = |n: usize| tried.iter().map(|t| t.name.as_str()).find(|t| *t == format!("v{n}"));
    let before = choices.iter().position(|n| *n == last.name).and_then(|i| i.checked_sub(1));
    let mut all: Vec<&str> = match want {
        Place::Original => vec!["original"],
        Place::Ago(n) => behind(tried).get(n).map(|t| t.name.as_str()).into_iter().collect(),
        Place::Number(n) => named(n).into_iter().collect(),
        Place::Nth(n) if choosing => choices.get(n - 1).copied().into_iter().chain(named(n)).collect(),
        Place::Nth(n) => named(n).into_iter().collect(),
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

/// The move of ours that brought a problem on, unless it was taken back since.
fn brought_on<'a>(problem: Problem, line: &[&'a Tried]) -> Option<(&'a Tried, &'a String)> {
    let effect = |s: &str| EFFECTS.iter().find(|e| e.0 == split(s).0);
    let mut since: Vec<&str> = Vec::new();
    for t in line {
        for s in &t.sound {
            let Some(e) = effect(s) else { continue };
            if has(e.2, problem) && !is_back(s) && !since.iter().any(|x| *x == e.3 || *x == e.0) {
                return Some((t, s));
            }
        }
        since.extend(t.sound.iter().filter_map(|s| effect(s)).map(|e| e.0));
    }
    None
}

/// A move of ours that was partly taken back, when what it brought on is still there.
fn half_undone<'a>(problem: Problem, line: &[&'a Tried]) -> Option<(&'a Tried, &'a String)> {
    let effect = |s: &str| EFFECTS.iter().find(|e| e.0 == split(s).0);
    let caused = |s: &&String| effect(s).is_some_and(|e| has(e.2, problem));
    let eases = |s: &String| effect(s).is_some_and(|e| has(e.1, problem));
    // What they tried against it since is what to go on with instead.
    let t = line.iter().find(|t| t.sound.iter().any(|s| caused(&s) || eases(s)))?;
    let s = t.sound.iter().rev().find(caused)?;
    // After "way too far" there's hardly anything left of it, so the song itself is like that.
    (is_back(s) && split(s).1 != "back-lot").then_some((t, s))
}

/// Reads what they said about a song. `tried` is every version so far, oldest first.
pub fn next(said: &str, tried: &[Tried]) -> Next {
    let hears = heard(said);
    let all = thoughts(said);
    let last = tried.last();
    let mut asks = hears.asks.clone();
    // Complaints and wishes are told apart by their form: "it's thin" and "make it fuller".
    let wishing =
        |a: &Ask| a.compares || any(&all[a.thought].words, "more make want need add please mas plus mais");
    let complains = |n: usize| hears.asks.iter().any(|a| a.thought == n && !wishing(a));
    // "The first one was dull" is about the first one.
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
            (named || before) && !wishing(a)
        };
        asks.retain(|a| !theirs(a));
    }
    // "Is this brighter?" asks, and "make it brighter than version one" wants more, not less.
    let question = |n: usize| {
        let first = all[n].words.first().is_some_and(|t| has("is was does did are", t));
        first && all[n].words.get(1).is_some_and(|t| has("it this that the these they", t))
    };
    if last.is_some() {
        asks.retain(|a| !(a.compares && question(a.thought)));
    }
    // "I liked it dark" wants back what a word of ours took away. Without one, it's a wish for dark.
    let mut taken = Vec::new();
    for (a, under) in &hears.liked {
        let eased =
            |s: &&String| !is_back(s) && EFFECTS.iter().any(|e| e.0 == split(s).0 && has(e.1, a.problem));
        match behind(tried).iter().find_map(|t| Some((*t, t.sound.iter().find(eased)?))) {
            Some((t, s)) => taken.push((t, s, a.size)),
            None if !under.is_empty() => asks.push(Ask { problem: under, ..a.clone() }),
            None => {}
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
    let cues: Vec<Option<Cue>> =
        (all.iter().enumerate()).map(|(n, t)| cue(&t.words, hears.read.contains(&n), complains(n))).collect();
    let not_read = |n: usize, t: &crate::heard::Thought| {
        let named = hears.read.contains(&n);
        !named
            && matches!(cues[n], None | Some(Unsure))
            && !hears.one_part.contains(&n)
            && t.hold.is_empty()
            && !hears.protected.contains(&n)
            && phrases::says_something(&t.words)
            && !t
                .words
                .iter()
                .all(|w| has("thanks thank you cheers gracias merci obrigado obrigada man bro mate", w))
    };
    // In "guitar: too harsh", the first part only says what it's about.
    let not_read = |n: usize, t: &crate::heard::Thought| {
        let subject = hears.asks.iter().any(|a| a.thought == n + 1) && crate::heard::only_names(&t.words);
        !subject && not_read(n, t)
    };
    let not_read: Vec<String> =
        (all.iter().enumerate()).filter(|(n, t)| not_read(*n, t)).map(|(_, t)| t.words.join(" ")).collect();
    let told = |c: &Cue| cues.iter().any(|x| x.as_ref() == Some(c));
    let there = |n: &usize| fader("", &all[*n].words).unwrap_or_else(|| all[*n].words.join(" "));
    let in_the_mix = hears.one_part.iter().map(there).collect();
    let mut out = Next { in_the_mix, keep: hears.keep.clone(), not_read, ..Next::default() };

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
    let back = cues.iter().enumerate().find_map(|(n, c)| match c {
        Some(Back(p)) if !missed => Some((n, *p)),
        _ => None,
    });
    if let (Some((n, p)), Some(last)) = (back, last) {
        let could_be = which(p, &all[n].words, tried, last);
        let to = could_be.first().filter(|_| could_be.len() == 1).cloned();
        // "The last one had more punch" is why, not one more wish.
        let why = |a: &Ask| a.thought == n && any(&all[n].words, "had was has were tenia avait tinha better");
        asks.retain(|a| !why(a));
        if to.as_ref() == Some(&last.name) && asks.is_empty() && !told(&TooFar) && !told(&More) {
            (out.follow, out.because) =
                ("happy", format!("They like {} best, the one they have. Save that with pick.", last.name));
            return out;
        }
        out.follow = "back";
        out.because = match &to {
            Some(v) if v == "original" => "They want the original back.".into(),
            Some(v) => {
                format!("They want {v} back. Save that with pick, and the next change starts there.")
            }
            None if could_be.len() > 1 => format!(
                "They want an earlier version back: {}. Go by how you named them, or ask. Then save it with pick.",
                could_be.join(" or ")
            ),
            None => {
                "They want an earlier version back, but there's none by that number. Ask which one.".into()
            }
        };
        if to.is_none() {
            return out;
        }
        // "I like number 1 better. Ease that back a little" is about what number 1 did.
        out.keep.retain(|k| place(&words(k)).is_none());
        let theirs = tried.iter().find(|t| Some(&t.name) == to.as_ref());
        out.from = to;
        add(&mut out, &asks, None);
        if asks.is_empty() && (told(&TooFar) || told(&More)) {
            let size = size_said(&all.iter().map(|t| t.words.as_slice()).collect::<Vec<_>>());
            match theirs {
                Some(t) if told(&TooFar) => undo(&mut out, theirs, &t.sound, size),
                Some(t) => out.moves.extend(t.sound.iter().map(|s| again(s, size))),
                None => {}
            }
        }
        return out;
    }

    // "If that's what fuller does, I'll have some more" names our own word, and the rest says what they want.
    let mention = last.iter().flat_map(|l| &l.sound).find_map(|sound| {
        let word = split(sound).0;
        let said = word.replace('-', " ");
        let named = |n: &usize| {
            let t = &all[*n];
            runs(&t.words, &[&said])
                && (question(*n) && all.len() > 1
                    || any(&t.words, "if so whatever si se thats thing does did works working cest isso eso"))
                && !any(&t.words, "still than not isnt need needs want make could should")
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
                out.moves.push(sized(word, size));
            }
            return out;
        }
    }

    // Good news about what was tried: "less muddy", or "much warmer, love it".
    let glad = told(&Happy) || (told(&Better) || told(&More)) || !hears.fine.is_empty();
    let wishes = "make want needs need could can please would should give give still";
    let mut fixed = false;
    asks.retain(|a| {
        let done = used_for(a, tried).is_some()
            && !any(&all[a.thought].words, "half")
            && (a.less || a.compares && glad && !any(&all[a.thought].words, wishes) && all.len() > 1);
        if done && a.compares {
            out.keep.push(a.name.into());
        }
        fixed |= done;
        !done
    });
    let glad = glad || fixed;
    let still =
        |a: &Ask| any(&all[a.thought].words, "still todavia aun sigue encore toujours ainda continua");
    let size = size_said(
        &(all.iter().enumerate())
            .filter(|(n, _)| !hears.fine.iter().any(|f| f.thought == *n))
            .map(|(_, t)| t.words.as_slice())
            .collect::<Vec<_>>(),
    );
    if asks.is_empty() && taken.is_empty() {
        reply(&mut out, &cues, size, last);
        // Without a last version, "too much of it down there" isn't about one.
        if last.is_none() && !out.not_read.is_empty() {
            out.follow = "";
        }
        // "Perfect" is praise, even when a wording in the table has that word in it.
        let sorted = told(&Happy) && (out.not_read.is_empty() || last.is_some())
            || !out.in_the_mix.is_empty()
            || last.is_some() && hears.asks.iter().any(|a| question(a.thought));
        if (out.follow == "unsure" || out.follow.is_empty()) && !sorted {
            table(&mut out, said, &all.iter().map(|t| t.words.join(" ")).collect::<Vec<_>>());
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
            let happy = told(&Happy) || hears.content && out.not_read.is_empty() && hears.liked.is_empty();
            out.follow = if happy { "happy" } else { "unsure" };
            out.because = match happy {
                true if last.is_some() => {
                    "They sound happy with it, so leave it alone, and save it with pick.".into()
                }
                true => "They sound happy with it, so leave it alone.".into(),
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
    let line = behind(tried);
    let mut follow = Vec::new();
    let mut why = Vec::new();
    for (t, s, size) in taken {
        undo(&mut out, Some(t), std::slice::from_ref(s), size);
        follow.push("toofar");
        why.push(format!("they liked what {} took away", split(s).0));
    }
    for a in &asks {
        let used = used_for(a, tried);
        let cause = brought_on(a.problem, &line)
            .filter(|(t, _)| last.is_some_and(|l| l.name == t.name) || t.at.is_empty());
        if let Some((_, s)) = half_undone(a.problem, &line) {
            out.moves.push(again(s, a.size));
            follow.push(if told(&Better) || a.size == Some("little") { "better" } else { "same" });
            why.push(format!("some of {} is still there", split(s).0));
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
            }
            (_, Some(word)) => {
                let better = (told(&Better) || told(&More))
                    || a.size == Some("little")
                    || glad
                    || any(&all[a.thought].words, "half")
                    // "Wider", after wider, asks for more. "Still not wide" says it did nothing.
                    || wishing(a) && !still(a) && !told(&Same) && !any(&all[a.thought].words, "not isnt enough dont");
                follow.push(if better { "better" } else { "same" });
                out.moves.push(sized(&word, a.size));
                why.push(format!(
                    "{word} {}",
                    if better { "helped, and they want more of it" } else { "wasn't enough" }
                ));
            }
            _ => {
                let had = out.moves.len();
                add(&mut out, std::slice::from_ref(a), None);
                let less = match a.problem {
                    "wet" => Some("use less reverb".into()),
                    "dry" => Some("add a little reverb".into()),
                    p => fader(p, &all[a.thought].words),
                };
                if out.moves.len() == had && less.is_some() {
                    out.in_the_mix.pop();
                }
                out.in_the_mix.extend(less);
                if out.moves.len() > had {
                    out.parts.extend(crate::heard::players(&all, a.thought));
                }
                // "Great, only the hats are still sharp" has one thing left to fix. "Love it, but the voice
                // sank" is something new.
                let left = told(&Happy) && any(&all[a.thought].words, LEFT);
                let better = last.is_none() && (told(&Better) || told(&More)) || last.is_some() && left;
                follow.push(if better { "better" } else { "new" });
                if out.moves.len() > had {
                    why.push(format!("they hear {}", a.problem));
                }
            }
        }
    }
    // "Keep going, and it's a bit dull" and "I can't hear it. It's a bit dull too" want the last one again.
    if let (true, true, Some(t)) = (told(&More) || told(&Same), follow.iter().all(|f| *f == "new"), last) {
        let again: Vec<String> = t.sound.iter().map(|s| again(s, None)).collect();
        follow.insert(0, if told(&More) { "better" } else { "same" });
        out.moves.splice(0..0, again);
    }
    // "Too far, now it's boxy": when only one thing was tried, that's what went too far.
    if let (true, false, Some(t)) = (told(&TooFar), follow.contains(&"toofar"), last) {
        if t.sound.len() == 1 && follow.iter().all(|f| *f == "new") {
            out.moves.clear();
            undo(&mut out, last, &t.sound, asks[0].size.or(size));
            follow = vec!["toofar"];
            why = vec![format!("{} went too far", split(&t.sound[0]).0)];
        }
    }
    // A part with no sound word in it can still be a wording we know.
    for part in out.not_read.clone() {
        let mut more = Next::default();
        table(&mut more, &part, &[]);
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
    // Fog hides detail anywhere from the low-mids up, and the word doesn't say where.
    let fog = |a: &&Ask| has("foggy cloudy blurry smeared", a.name);
    if let Some(a) = asks.iter().find(fog).filter(|_| out.moves.iter().any(|m| split(m).0 == "clearer")) {
        out.or = Some(sized("less-boxy", a.size));
    }
    // What bothers them most goes first.
    let rank = |m: &String| match split(m).1 {
        "lot" | "back-lot" => 0,
        "little" | "back-little" => 2,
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
    out.because = match why.is_empty() {
        true => "That's for the mix.".into(),
        false => format!("{}.", capital(&why.join(", and "))),
    };
    mix_first(&mut out);
    // One familiar word in a story isn't a request. Clear words need a longer story to be doubted.
    let limit = if asks.iter().all(|a| a.bare) { 0.5 } else { 0.7 };
    let reply = cues.iter().any(|c| matches!(c, Some(TooFar | Better | More | Same)));
    if !reply && !asks.is_empty() && unread(&all, &hears.read, &out.not_read) > limit {
        let names = asks.iter().map(|a| a.problem.to_string()).collect();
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
fn unread(all: &[crate::heard::Thought], read: &[usize], not_read: &[String]) -> f64 {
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
            "In the mix, {mix}. That's the place to fix it, because a master changes the whole song."
        );
        out.because = format!("{first} {}", out.because);
    }
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str())
}

/// First moves for new complaints.
fn add(out: &mut Next, asks: &[Ask], size: Option<&str>) {
    for a in asks {
        match word_for(a) {
            Some(w) => out.moves.push(sized(w, a.size.or(size))),
            None => out.in_the_mix.push(a.name.into()),
        }
    }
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
    let Some(t) = version.filter(|t| !t.at.is_empty()) else {
        out.moves.extend(sounds.iter().map(|s| match split(s).0 {
            // It was already on its way back and that went too far, so it goes forward again. Tone words
            // land in between by themselves.
            w if is_back(s) && crate::tone::fits(w) => sized(w, size),
            w if is_back(s) => sized(w, size.or(Some("little"))),
            w => take_back(w, size),
        }));
        return;
    };
    out.from = Some(t.from.clone());
    out.at = t.at.clone();
    for s in &t.sound {
        let less = match split(s) {
            _ if !sounds.contains(s) => Some(s.clone()),
            (w, "lot") => Some(w.into()),
            (w, "") => Some(sized(w, Some("little"))),
            (w, n) => n.parse().ok().filter(|n| *n >= 1.0).map(|n: f64| format!("{w}={}", n / 2.0)),
        };
        out.moves.extend(less);
    }
}

/// A reply that names no sound is about everything the last version changed.
fn reply(out: &mut Next, cues: &[Option<Cue>], size: Option<&'static str>, last: Option<&Tried>) {
    let told = |c: Cue| cues.contains(&Some(c));
    let (follow, because) = match () {
        _ if told(TooFar) => ("toofar", "The last change went too far"),
        _ if (told(Better) || told(More)) => ("better", "It's going the right way, and they want more of it"),
        _ if told(Same) && !told(Happy) => ("same", "They can't hear the last change"),
        _ if told(Unsure) => ("unsure", "They aren't sure yet, so ask what they notice, or wait"),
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
    match follow {
        "toofar" => undo(out, last, &t.sound, size),
        _ => {
            out.at = t.at.clone();
            for s in &t.sound {
                out.moves.push(again(s, size));
            }
        }
    }
}

/// Wordings that no sound word covers, such as "the chorus doesn't lift", if one is nearly the same.
fn table(out: &mut Next, said: &str, parts: &[String]) {
    for part in std::iter::once(said).chain(parts.iter().map(String::as_str)).filter(|p| words(p).len() > 1) {
        let Ok(found) = phrases::means(part) else { continue };
        let Some(m) = found.first().filter(|m| m.closeness >= 0.8) else { continue };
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
                out.moves.push(sized(&w, size_said(&[&words(part)])));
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
