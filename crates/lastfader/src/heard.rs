//! Which way a sentence points. "It's dark" and "make it darker" share a word and want opposite
//! moves, so every sound word here has two meanings: too much of it, and too little.
use crate::describe::Description;
use crate::finished::against_finished;
use crate::words::{same, stem, typos, words};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;

/// More words than this in one message aren't read. A message about a mix is a few sentences.
pub(crate) const MOST_WORDS: usize = 400;
/// A thought is cut here when nothing else ends it, so long run-on text takes time in step with its length.
const LONGEST: usize = 40;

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
#[rustfmt::skip]
const SOUNDS: [(&str, Sort, Problem, Problem); 51] = [
    ("dark oscuro oscura sombre escuro escura", Quality, "dull", "bright"),
    ("bright brillante brillant brilhante shiny glassy crisp crispy trebly", Quality, "bright", "dull"),
    ("dull muffled veiled muted opaco opaca apagado apagada sourd sourde terne abafado abafada blanket lifeless dim", Fault, "dull", ""),
    ("highs top sparkle shimmer sizzle air airy hats hat hihats hihat cymbals platillos platos cymbales pratos brillo brilho aire ar", Part, "bright", "dull"),
    ("warm warmth warmer calido calida calidez calor chaud chaude chaleur quente tape", Quality, "muddy", "cold"),
    ("cold sterile clinical digital frio fria froid froide", Fault, "cold", ""),
    ("thick fat full rich fuller lush", Quality, "muddy", "thin"),
    ("body meat corps cuerpo corpo", Part, "muddy", "thin"),
    ("thin skinny tinny lightweight flimsy anemic wimpy puny maigre magro magra fino fina delgado delgada", Fault, "thin", ""),
    ("heavy pesado pesada lourd lourde", Quality, "boomy", "light"),
    ("bassy", Quality, "boomy", "light"),
    ("bass bottom sub weight rumble oomph", Part, "boomy", "light"),
    ("boomy boom subby tubby bloated blooming flubby retumba", Fault, "boomy", ""),
    ("lowmids", Part, "muddy", "thin"),
    ("muddy mud murky murk cloudy foggy soupy soup swamp swampy porridge woolly blurry smeared mushy mush congested turbio turbia embarrado embarrada embolado embolada boueux boueuse brouillon", Fault, "muddy", ""),
    ("clear clarity separation definition claridad clareza nitidez clarte", Quality, "", "muddy"),
    ("harsh abrasive piercing shrill strident shouty scratchy needle poke grating painful excruciating metallic metalico brittle estridente stridente aspero aspera chillon chillona criard criarde agressif agressive agresivo agresiva agressivo agressiva aggressive sharp", Fault, "harsh", ""),
    ("hurts stings stabs molesta molestan pique piquent duele lastima machuca doi", Fault, "harsh", ""),
    ("edge bite", Part, "harsh", "buried"),
    ("smooth mellow gentle suave doux douce macio macia", Quality, "", "harsh"),
    ("sibilance sibilant sibilantes esses ss spitty chiado", Fault, "spiky", ""),
    ("presence presencia presenca", Part, "harsh", "buried"),
    ("forward upfront", Quality, "harsh", "buried"),
    ("buried distant hidden drowned sunk enterrada enterrado ahogada hundida afogada noyee enterree lejana distante lointaine", Fault, "buried", ""),
    ("mids mid middle midrange medios mediums", Part, "nasal", "hollow"),
    ("boxy cardboard encajonado encajonada", Fault, "boxy", ""),
    ("nasal honky honk pinched middy fanhoso fanhosa nasillard nasillarde gangoso", Fault, "nasal", ""),
    ("hollow scooped hueco hueca creux oco oca", Fault, "hollow", ""),
    ("punch punchy impact smack snap knock thump slam attack transients pegada", Part, "", "soft"),
    ("squashed squished squeezed flattened choked suffocating crushed smashed overcompressed brickwalled brick aplastado aplastada achatado achatada espremido espremida esmagado esmagada ecrase ecrasee", Fault, "squashed", ""),
    ("compression compressed limiting comprimido comprimida comprime comprimee", Part, "squashed", "uneven"),
    ("dynamics dynamic dinamica dynamique", Part, "uneven", "squashed"),
    ("glue glued cohesive gel pegado", Part, "", "uneven"),
    ("tight", Quality, "stiff", "uneven"),
    ("stiff robotic robot rigid", Fault, "stiff", ""),
    ("uneven jumpy irregular desigual inegal sloppy loose", Fault, "uneven", ""),
    ("wide spread spacious ancho ancha", Quality, "wide", "narrow"),
    ("width stereo sides estereo lados cotes", Part, "wide", "narrow"),
    ("narrow mono centered centred estrecho estrecha etroit etroite estreito estreita", Fault, "narrow", ""),
    ("center centre", Part, "narrow", "wide"),
    ("phase phasey folded", Fault, "wide", ""),
    ("loud", Quality, "loud", "quiet"),
    ("volume level", Part, "loud", "quiet"),
    ("quiet", Quality, "quiet", "loud"),
    ("reverb ambience", Part, "wet", "dry"),
    ("vocal voice singer vox lead voz voix vocalist lyrics words cantante chanteuse chanteur cantora", Part, "vocal", "buried"),
    ("drums snare kick drummer claps toms bateria batterie bombo caja caisse", Part, "one part", "soft"),
    ("distortion distorted clipping crackling fuzzy fried distorsion distorcido saturado", Fault, "distorted", ""),
    ("hissy fizzy", Fault, "bright", ""),
    ("hiss hum buzz", Fault, "noise", ""),
    ("sss tss", Fault, "bright", ""),
];

/// Problems at the two ends of one scale. A move for one makes the other worse.
const OPPOSITES: [(Problem, Problem); 16] = [
    ("dull", "bright"),
    ("dull", "harsh"),
    ("light", "boomy"),
    ("thin", "muddy"),
    ("thin", "boomy"),
    ("light", "one-note"),
    ("thin", "one-note"),
    ("cold", "muddy"),
    ("cold", "bright"),
    ("buried", "harsh"),
    ("hollow", "nasal"),
    ("hollow", "boxy"),
    ("stiff", "uneven"),
    ("narrow", "wide"),
    ("quiet", "loud"),
    ("uneven", "squashed"),
];

/// Bright and cold pull the same way, so they aren't opposites after all: warmer eases both.
pub fn opposed(a: Problem, b: Problem) -> bool {
    let pair = |x: Problem, y: Problem| OPPOSITES.contains(&(x, y));
    (a, b) != ("cold", "bright") && (a, b) != ("bright", "cold") && (pair(a, b) || pair(b, a))
}

/// One thing they complained about or asked for.
#[derive(Debug, Clone, PartialEq)]
pub struct Ask {
    pub problem: Problem,
    /// The sound it came from. "Air" and "treble" are both "dull", and need different words.
    pub name: &'static str,
    /// "little" or "lot", if they said how much. `reply` makes it "some" for a small flaw in a first message.
    pub size: Option<&'static str>,
    /// "Less muddy", which can also be good news about the last change.
    pub less: bool,
    /// "Warmer", which can be a wish or good news.
    pub compares: bool,
    /// "The cymbals are sharp" is about the highs.
    pub highs: bool,
    /// A bare "dark" or "wide" can describe anything. "Too dark", "muddy" and "no bass" are about the sound.
    pub bare: bool,
    /// Which thought of the sentence it's in.
    pub thought: usize,
    /// How they put it, such as "too much bass".
    pub said: String,
}

/// What one sentence says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heard {
    /// Most telling first.
    pub problems: Vec<Problem>,
    /// The same, with how much of each.
    pub asks: Vec<Ask>,
    /// Sounds they're happy with, and what too little of each would be.
    pub fine: Vec<Ask>,
    /// "I liked it dark": what it was, and the problem of having too little of that.
    pub liked: Vec<(Ask, Problem)>,
    /// "Less punch": they want less of something that's never a problem by itself, and what too little of it would be.
    pub eased: Vec<Ask>,
    /// What they like or don't want to lose, in their own words.
    pub keep: Vec<String>,
    /// They named a sound and are happy with it, as in "it isn't muddy anymore".
    pub content: bool,
    /// They named a sound, but not which way it's off.
    pub unclear: bool,
    /// Thoughts about how loud one instrument is, which is for the mix.
    pub one_part: Vec<usize>,
    /// Thoughts that only ask to leave something as it is.
    pub protected: Vec<usize>,
    /// Thoughts where a sound was named and understood.
    pub read: Vec<usize>,
}

fn any(tokens: &[String], list: &str) -> bool {
    list.split_whitespace().any(|l| tokens.iter().any(|t| t == l))
}
fn run(tokens: &[String], said: &str) -> bool {
    let w: Vec<&str> = said.split_whitespace().collect();
    tokens.windows(w.len()).any(|t| t.iter().zip(&w).all(|(a, b)| a == b))
}

const NOT: &str =
    "not isnt arent wasnt dont doesnt didnt never aint cannot nao no nothing without sin sem pas \
    nowhere wouldnt shouldnt wont hasnt havent werent neither nor nothings none zero";
/// Words that ask for something, so "not" before one of them says what not to do.
const ORDER: &str = "want wants wanted need needs make add let put push boost raise turn bring cut reduce lower take please should have";
/// After one of these the "not" is over: "not bright, just harsh".
const JUST: &str = "just only rather simply instead its thats";
/// Someone asking for something, which turns "dark" from a complaint into a wish.
const WISH: &str =
    "would should make want wants wanted need needs needed could give add please id quiero que suene plus mas mais";
const GONE: &str =
    "missing gone sumiu sumiram perdio perdeu perdu disparu lost lose losing killed kill faltan lack lacks lacking disappeared vanished wheres where weak barely \
    falta manque faltando dead empty hole limp light disappears vanishes background quiet low";
const SINGER: &str = "vocal vocals voice voices singer vox lead voz voix vocalist lyrics words";
const DRUMS: &str = "drums snare kick drummer claps toms bateria batterie bombo caja caisse";
const HUGE: &str = "dominant dominates dominating prominent overbearing too much lot lots ton tons overpowering overwhelming drowning eating crazy takes taking \
    loud louder cranked heavy overcooked overpower overpowers stuck trop demasiado demasiados muito muy mucho mucha muchos";
/// "The bass is drowning out the voice" says too much of one and too little of the other.
const COVERS: &str =
    "drowning drowns swallowing swallows covering covers burying eating eats masking overpowering tapa tapan cubre couvre couvrent mange engole";
/// Loud and quiet are about these when they're named, not about the whole song.
const PIECES: &str = "guitar guitars solo piano synth ride cymbal cymbals hats toms snaps strings keys horns note notes word words backing \
    bass sides vocal vocals voice singer vox drums snare kick chorus verse bridge intro outro ending drop hook bits parts part passage passages section sections";
/// A voice that's doing this is too quiet, unless it does it to something else.
const SINKS: &str = "drown drowns drowning drowned lost sink sinks sinking sunk swallowed disappear disappears disappearing buried \
    underneath beneath";
/// Asks for less, wherever it stands: "the snare could calm down".
const SETTLE: &str = "calm settle relax chill tame tamed taming restrained";
const STEADY: &str = "consistent steady steadier controlled evened";
const PRAISE: &str = "good great nice perfect fine love lovely well solid better";
const CALM: &str = "less reduce cut tame lower menos moins";
const OTHERS: &str = "reference records others other elses everybodys radio commercial their theirs old last previous earlier original";

/// Two words that mean one thing, or a word from another language.
const ONE_WORD: [(&str, &str); 148] = [
    // How much they thank isn't how much they want.
    ("thank you so much", "thank you"),
    ("thank you very much", "thank you"),
    ("thanks so much", "thanks"),
    ("thanks a lot", "thanks"),
    ("merci beaucoup", "merci"),
    ("thx", "thanks"),
    ("bom demais", "otimo"),
    ("boa demais", "otimo"),
    ("mais um pouco", "um pouco mais"),
    ("mais um pouquinho", "um pouquinho mais"),
    ("d'", "de "),
    ("l'", "la "),
    ("é ", "es "),
    ("bass guitar", "bassline"),
    ("bass line", "bassline"),
    ("hi hat", "hat"),
    ("hi-hat", "hat"),
    ("bvs ", "backing vocals "),
    ("warm up", "make warmer"),
    ("brighten ", "make brighter "),
    ("darken ", "make darker "),
    ("thicken ", "make fuller "),
    ("fatten ", "make fuller "),
    ("beef up", "more"),
    ("warm it up", "make it warmer"),
    ("warm this up", "make it warmer"),
    ("excessive ", "too much "),
    ("an excess of", "too much"),
    ("excessively", "too"),
    ("overly", "too"),
    ("verb ", "reverb "),
    ("voc ", "vocal "),
    ("vocs ", "vocal "),
    ("gtr", "guitar"),
    ("too little", "not enough"),
    ("to little", "not enough"),
    ("too few", "not enough"),
    ("very little", "not enough"),
    ("demasiado poco", "not enough"),
    ("muy poco", "not enough"),
    ("trop peu", "not enough"),
    ("muito pouco", "not enough"),
    ("no más", "no more"),
    ("no mas", "no more"),
    ("low mids", "lowmids"),
    ("low-mids", "lowmids"),
    ("low end", "bass"),
    ("down low", "bass"),
    ("lows", "bass"),
    ("high end", "highs"),
    ("top end", "highs"),
    ("treble", "highs"),
    ("on top", "above"),
    ("in mono", "folded"),
    ("left and right", "sides"),
    ("side to side", "sides"),
    ("left to right", "sides"),
    ("up front", "upfront"),
    ("plus large", "wider"),
    ("trop large", "too wide"),
    ("an s ", "sibilance "),
    ("the s ", "the sibilance "),
    ("s sounds", "sibilance"),
    ("s's", "sibilance"),
    ("far away", "distant"),
    ("half gone", "half here"),
    ("can not", "cannot"),
    ("left the building", "is gone"),
    ("not sure about", "about"),
    ("el bajo", "el bass"),
    ("o baixo", "o bass"),
    ("se come", "eats"),
    ("no need for so much", "less"),
    ("no need for that much", "less"),
    ("no need for this much", "less"),
    ("no need for it to be so", "not so"),
    ("no need to be so", "not so"),
    ("no need for", "enough"),
    ("graves", "bass"),
    ("basses", "bass"),
    ("la basse", "la bass"),
    ("grave", "bass"),
    ("agudos", "highs"),
    ("aigus", "highs"),
    ("trop basse", "trop quiet"),
    ("muy baja", "too quiet"),
    ("muito baixa", "too quiet"),
    ("está baixa", "too quiet"),
    ("mais alto", "louder"),
    ("más alto", "louder"),
    ("plus fort", "louder"),
    ("más fuerte", "louder"),
    ("to muddy", "too muddy"),
    ("went with it", "is gone"),
    ("trop fort", "too loud"),
    ("demasiado fuerte", "too loud"),
    ("muy fuerte", "too loud"),
    ("muito alto", "too loud"),
    ("alto demais", "too loud"),
    ("alto o suficiente", "loud enough"),
    ("assez fort", "loud enough"),
    ("assez de patate", "enough punch"),
    ("bass's", "bass is"),
    ("se pierden", "are lost"),
    ("se pierde", "is lost"),
    ("se perdent", "are lost"),
    ("se perd ", "is lost "),
    ("se perdem", "are lost"),
    ("se perde ", "is lost "),
    ("está perdida", "is lost"),
    ("suena plano", "sounds flat"),
    ("suena plana", "sounds flat"),
    ("está plano", "is flat"),
    ("está plana", "is flat"),
    ("es plat ", "sounds flat "),
    ("cest plat ", "sounds flat "),
    ("c'est plat ", "sounds flat "),
    ("trop plat ", "sounds flat "),
    ("manque de relief", "sounds flat"),
    ("tá chapado", "is squashed"),
    ("sem dinâmica", "no dynamics"),
    ("sin dinámica", "no dynamics"),
    ("sans dynamique", "no dynamics"),
    ("sin vida", "flat"),
    ("sans vie", "flat"),
    ("sem vida", "flat"),
    ("no refrão", "in refrao"),
    ("no refrao", "in refrao"),
    ("agudo", "highs"),
    ("no verso", "in verso"),
    ("no final", "in final"),
    ("no meio", "in meio"),
    ("no início", "in inicio"),
    ("no solo", "in solo"),
    ("no carro", "in carro"),
    ("de abajo", "in the bass"),
    ("abajo", "in the bass"),
    ("embaixo", "in the bass"),
    ("en bas", "in the bass"),
    ("en haut", "in the highs"),
    ("arriba", "in the highs"),
    ("em cima", "in the highs"),
    ("flojo", "weak"),
    ("fraco", "weak"),
    ("faible", "weak"),
    ("apretado", "squashed"),
    ("apertado", "squashed"),
    ("trop serré", "squashed"),
];
/// Instruments and voices, one of each. A move for one of these changes the others too.
const PLAYERS: &str = "guitar piano synth key keyboard string horn brass sax saxophone organ violin viola cello flute \
    clarinet trumpet trombone harp harmonica accordion banjo mandolin ukulele rhodes wurli bell drum snare kick tom hat hihat \
    cymbal ride crash overhead shaker tambourine conga bongo clap percussion perc pad lead riff chord arp solo sample loop \
    acoustic electric bassline vocal voice singer vocalist vox harmony harmonies choir chorister rapper guitarra bateria \
    batterie guitare voz voix cantante teclado clavier";
/// Everyday words that say nothing about the sound, so not knowing what they're for isn't a gap.
const COMMON: &str = "friend friends she he her him his they them their we us our who which whose whole all any some both each every one ones two bit \
    be been being am were had has having did does done will would could should might may must can cant about after before again also \
    always already even ever just only quite rather maybe perhaps pretty actually honestly basically though although because since until \
    while than as if how why where here there yes no yeah yep nah nope ok okay well oh ah hey hmm um uh lol please thanks thank sorry \
    say said says saying tell think thought guess know mean feel feeling feels felt find seem seems look looks seemed hear heard hearing \
    listen listening listened put give gave gives take takes took go goes going went come comes coming came let lets try tried keep keeps \
    want wanted wants need needs like liked love loved prefer wish hope song songs track mix mixes master version versions part parts \
    section verse chorus bridge intro outro hook drop ending music audio sound sounds sounding sounded played play plays headphones \
    speakers speaker car phone kitchen studio monitors first second last next previous now then today still yet once too very much many \
    more most less least little lot lots few way far same other others another else something anything everything nothing thing things \
    stuff kind sort bring back up down in out over under through around away off onto into by at by between across along everywhere \
    somewhere right wrong bad worse worst better best closer nice good great amount level point half percent place time times \
    moment moments minute whenever day everyone everybody somebody someone people nobody anybody sit sits sitting get gets getting got \
    become becomes turn turned make makes made making start starts end change changed changes does work works working help helped helps \
    solve fix fixed real really super kinda gonna gotta wanna isnt arent wasnt werent wont wouldnt couldnt shouldnt havent hasnt \
    im ive id ill youre youve youll its thats theres hes shes theyre weve whats lets ya bro man mate guys \
    muy mas menos pero porque como cuando donde todo toda todos todas algo nada cada solo tambien ya ahora antes despues bien mal \
    mejor peor esto eso ese esa este aqui alli hay ha han he hace hacer puede puedes tiene tienen gusta gustaria oigo oye escucho \
    cancion tema mezcla parte estribillo estrofa voy vez un unos unas al del le les nos te tu favor gracias creo bastante poco otra otro \
    tres plus moins mais parce comme quand ou tout toute tous toutes quelque chose rien chaque aussi deja maintenant avant apres mieux \
    mal ca cela ce cette ces ici il elle ils elles nous vous on ai as a ont avait peut faut faire fait dirait trouve entend entends \
    ecoute chanson morceau mixage partie refrain couplet merci crois assez peu autre meme jaime voudrais aimerais sen den nen y \
    mais menos porque quando onde tudo todo toda algo cada tambem ja agora antes depois bem melhor pior isso isto esse essa este esta \
    aqui ali tem tao pode gosto gostaria ouco escuto musica faixa mixagem parte refrao verso obrigado obrigada acho bastante pouco \
    outra outro vez voce ta to pra pro so fica ficou ficar ficando deu da dar";
/// What only a mix can change.
const MIX_WORK: &str = "balance balanced unbalanced imbalanced panning panned pan delay delays echo messy cluttered crowded space";
/// Images people use, and the plain word for each.
#[rustfmt::skip]
const SAYINGS: [(&str, &str); 27] = [
    ("not", "anything but"),
    ("less of", "dont go so heavy on|don't go so heavy on|dont go heavy on|don't go heavy on|dont go heavier on|don't go heavier on|dont go too heavy on|don't go too heavy on"),
    ("missing", "short on|begging for|crying out for"),
    ("more", "go heavier on|go heavy on"),
    ("a bit of", "a pinch of|a dash of|a splash of"),
    ("less of", "not so heavy on|not as heavy on|not quite so heavy on|chill on|easy with the|we can lose|you can lose|we could lose|you could lose"),
    ("want less", "could do with less"),
    ("too much of", "too heavy on"),
    ("is too much", "goes a bit far|went a bit far|goes too far|went too far|is overdone|was overdone"),
    ("thats too much", "thats overdone|that's overdone"),
    ("more", "a bigger dose of|another dose of|an extra dose of"),
    ("give me", "gimme|gimmie|lemme have"),
    ("harsh", "tearing my head off|taking my head off|hurts my ears|hurt my ears|hurting my ears|ear fatigue|fatiguing|tiring to listen|tires my ears|tired ears|ice pick|icepick|makes me wince|makes me flinch|nails on a chalkboard|cuts my head|fait mal aux oreilles|me fait mal|casse les oreilles|ça agresse|perçant|perçante|strident|revienta los oídos|molesta al oído|molesta a los oídos|me taladra|perfora|machuca o ouvido|fura o ouvido|ardido|dói no ouvido|ardendo"),
    ("muffled", "underwater|under water|under a pillow|pillow over|through a wall|behind a wall|behind a curtain|behind a door|the next room|next door|cotton|wet towel|heavy coat|closed in up top|debajo del agua|bajo el agua|algodón|tapado|étouffé|étouffée|sous la eau|sous l'eau|couverture|coton|debaixo d'água|cobertor|muito fechado|tá fechado"),
    ("distant", "miles away|miles behind|a mile away|too far back|back of the room|back of the hall|down the hall|other end of|down a well|muy atrás|muito atrás|demasiado atrás|tão atrás|tan atrás|al fondo|lejos|en retrait|dans le fond|au fond|loin|lá atrás|no fundo|longe|escondida|escondido|cachée"),
    ("thin", "tin can|phone call|telephone|transistor radio|am radio|no meat on|lata|enlatado|flaco|aigrelet|fluet|magrinho"),
    ("boxy", "shoebox|shoe box|in a box|mailing tube|megaphone|en una caja|dans une boîte|dans un carton|numa caixa"),
    ("nasal", "through his nose|through her nose|through the nose|through its nose|blocked nose|has a cold|du nez|pelo nariz|por la nariz"),
    ("muddy", "molasses|gravy|treacle|one big blob|a blob|all blurs|blurs together|bouillie|ça bave|una bola|lodo|un barro|barro|lama|um bolo"),
    ("boomy", "one note bass|woofy|rattles|rattling|shakes the|takes over the room|bola de graves|retumba|résonne|gronde|ressoa"),
    ("no bass", "no bottom|floats away|no foundation|no floor|nothing underneath|sans fond|sans assise|sin cuerpo abajo|sem chão|sem peso"),
    ("squashed", "pancake|pancaked|sausage|flattened out|cant breathe|can't breathe|no room to breathe|doesn't breathe|holding its breath|took all the life out|takes the life out|took the life out|sucked the life|wall of noise|no respira|respire pas|não respira|chapado"),
    ("drums soft", "drums are flat|drums have no life|no crack on the snare|snare has no crack|batería floja|batería sin fuerza|sin pegada|sem pegada|batterie molle|bateria mole"),
    ("narrow", "crammed in the middle|squeezed in the middle|stuck in the middle|all in the middle|one speaker|tunnel|claustrophobic|down a pipe|todo en el centro|tout au centre|tout au milieu|tudo no meio"),
    ("uneven", "difference between loud and quiet|difference between the loud and|gap between loud and|gap between the loud and|louder than the quiet|loud and some are quiet|loud and others are quiet|blasts out of nowhere|jumps out of nowhere|whispers then shouts|up and down in volume"),
    ("not loud enough", "reach for the volume|reaching for the volume|reach for the knob|crank it to hear|turn it up to hear"),
    ("is gone", "went missing|nowhere to be found|cant find the|walked out|se fue|se perdió|a disparu|desapareció|sumiu|desapareceu"),
];
/// Where a new thought starts, so "it's dark, but keep the bass" is read as two.
const TURNS: &str = "but then because though although however except while pero porem tho par";
/// "Mais" is "but" in French and "more" in Portuguese, and "mas" is "more" in Spanish and "but" in
/// Portuguese. The next word tells.
const AFTER_BUT: &str =
    "cest ca la le les il elle on pas trop encore toujours maintenant un une ce je jai avec garde \
    sans manque ainda esta a o agora falta sem muito nao meio e ficou os as tem";
/// What they want to hold on to comes after one of these.
const HOLD: [&str; 30] = [
    "without losing",
    "without loosing",
    "without touching",
    "without killing",
    "dont lose",
    "dont loose",
    "not lose",
    "dont touch",
    "dont change",
    "dont mess with",
    "dont kill",
    "dont want to lose",
    "not at the expense of",
    "hold on to",
    "hold onto",
    "careful with",
    "keeping",
    "keep",
    "leave",
    "preserve",
    "sin perder",
    "sin tocar",
    "no pierdas",
    "mantener",
    "sans perdre",
    "sans toucher",
    "garder",
    "garde",
    "sem perder",
    "manter",
];
/// After "keep" or "leave", these don't name anything to protect.
const NOT_A_THING: &str =
    "it that this them everything anything nothing thing things rest going pushing getting as doing in mind up me anything";
const SKIP: &str =
    "the a an all of my your his her our how that el la los las le les l o os as um uma mi mon ma de da do \
    really is are what";
const STOPS: &str = "of from is are its as please while alone when so just i and or but with on at in to";

/// One thought: its words, and the ones that only say what to leave alone.
#[derive(Debug, Clone, Default)]
pub(crate) struct Thought {
    pub words: Vec<String>,
    pub hold: Vec<String>,
    /// It asks something instead of saying it: "is it better?"
    pub asked: bool,
    /// It was said with "right?" or "no?" after it.
    pub unsure: bool,
    /// It comes after a "but", so it isn't the reason for what's before it.
    pub but: bool,
}

/// "Muddy" and "harsh" are never what anyone wants.
pub(crate) fn is_fault(token: &str) -> bool {
    kind(token).is_some_and(|k| SOUNDS[k.0].1 == Fault && (token == k.1 || !token.ends_with("er")))
}

/// A sound, or an instrument.
pub(crate) fn says_sound(token: &str) -> bool {
    sound(token) || [SINGER, DRUMS].iter().any(|l| l.split_whitespace().any(|t| t == token))
}

fn sound(token: &str) -> bool {
    kind(token).is_some()
}

/// The first sound a word stands for: its row in the table, and the name it matched.
fn kind(token: &str) -> Option<(usize, &'static str)> {
    type Seen = HashMap<String, Option<(usize, &'static str)>>;
    thread_local!(static SEEN: RefCell<Seen> = RefCell::default());
    static NAMES: OnceLock<Vec<(usize, &'static str, &'static str)>> = OnceLock::new();
    if let Some(k) = SEEN.with_borrow(|s| s.get(token).copied()) {
        return k;
    }
    let names = NAMES.get_or_init(|| {
        let rows = SOUNDS.iter().enumerate();
        rows.flat_map(|(row, s)| s.0.split_whitespace().map(move |n| (row, n, stem(n)))).collect()
    });
    let (own, first) = (stem(token), token.chars().next());
    let found = names
        .iter()
        .find(|(_, name, root)| (*root == own || name.chars().next() == first) && is(name, token))
        .map(|(row, name, _)| (*row, *name));
    SEEN.with_borrow_mut(|s| s.insert(token.into(), found));
    found
}

/// The word that stands for a row of sounds.
fn first_name(row: usize) -> &'static str {
    SOUNDS[row].0.split(' ').next().unwrap_or("")
}

fn is(name: &str, token: &str) -> bool {
    // "A bit" isn't a kind of "bite", and what drowns out the rest isn't drowned.
    const EXACT: &str =
        "tape bite poke drowned sunk stiff scratchy robot loose hissy fizzy jumpy blurry bassy highs hiss hum spread esses ss sss hat hats";
    match EXACT.split_whitespace().any(|e| e == name) {
        // "Dois" is two.
        _ if name == "doi" => name == token,
        true => name == token || token.strip_suffix('s') == Some(name),
        false => same(name, token) || misspelled(name, token),
    }
}

/// Swaps whole words, or their plural, so "longer" doesn't have "longe" in it.
fn swap(text: String, from: &str, to: &str) -> String {
    let ends = |t: &str| t.chars().next().is_none_or(|c| !c.is_alphanumeric());
    let (mut out, mut done, mut start) = (String::new(), 0, 0);
    while let Some(at) = text[start..].find(from).map(|at| at + start) {
        let after = &text[at + from.len()..];
        let ended = from.ends_with([' ', '\'']) || ends(after) || after.strip_prefix('s').is_some_and(ends);
        if text[..at].ends_with(' ') && ended {
            out.push_str(&text[done..at]);
            out.push_str(to);
            done = at + from.len();
            start = done;
        } else {
            start = at + from.chars().next().map_or(1, char::len_utf8);
        }
    }
    if done == 0 {
        return text;
    }
    out + &text[done..]
}

pub(crate) fn thoughts(said: &str) -> Vec<Thought> {
    let mut plain = format!(" {} ", spots(said).0.to_lowercase().replace('\u{2019}', "'"));
    for dash in [" - ", "\u{2014}", "\u{2013}", "(", ")", "\n", "/", "...", "\"", "“", "”", "¡", "¿"] {
        plain = plain.replace(dash, ". ");
    }
    for (plainly, sayings) in SAYINGS {
        for saying in sayings.split('|') {
            plain = swap(plain, saying, plainly);
        }
    }
    for (two, one) in ONE_WORD {
        plain = swap(plain, two, one);
    }
    let mut all: Vec<Thought> = Vec::new();
    for (part, tokens) in plain
        .split_inclusive([',', '.', ';', '!', '?', ':'])
        .flat_map(|p| words(p).chunks(LONGEST).map(|c| (p, plainer(c.to_vec()))).collect::<Vec<_>>())
    {
        let mark = part.ends_with('?');
        if let Some(last) = all.last_mut().filter(|_| mark && TAGS.contains(&tokens.join(" ").as_str())) {
            last.unsure = true;
            continue;
        }
        // "Más" with its accent is always "more".
        let more = part.contains("más");
        let mut cuts = vec![0];
        for (i, t) in tokens.iter().enumerate() {
            let next = tokens.get(i + 1..i + 2).unwrap_or(&[]);
            // "Mais quente" is "warmer", wherever it stands.
            let but = any(next, AFTER_BUT) || i == 0 && !next.iter().any(|t| sound(t));
            if any(&tokens[i..=i], TURNS) || (t == "mais" || t == "mas" && !more) && but {
                cuts.push(i);
            }
        }
        cuts.push(tokens.len());
        for w in cuts.windows(2) {
            let mut piece = &tokens[w[0]..w[1]];
            let mut turns = false;
            let more = more || piece.get(1).is_some_and(|t| sound(t) && !any(piece, "demais"));
            if piece
                .first()
                .is_some_and(|t| any(std::slice::from_ref(t), TURNS) || !more && (t == "mais" || t == "mas"))
            {
                turns = (piece[0] == "mais" || piece[0] == "mas") && piece.iter().any(|t| sound(t));
                piece = &piece[1..];
            }
            // "Loud but still dynamic" already has the second one, or wants to keep it.
            let fault = |t: &String| kind(t).is_some_and(|k| SOUNDS[k.0].1 == Fault);
            let but = w[0] > 0 || tokens.first().is_some_and(|t| t == "but");
            let kept = all.last().is_some_and(|a: &Thought| {
                a.words.iter().any(|t| sound(t)) && !any(&a.words, REPLY) && one_note(&a.words).is_none()
            });
            if but
                && kept
                && piece.len() < 4
                && !piece.iter().any(fault)
                && piece.first().is_some_and(|t| t == "still")
                && !any(piece, "needs need wants lacks missing not")
            {
                all.push(Thought { hold: noun(&piece[1..]), ..Thought::default() });
                continue;
            }
            let mark = mark && w[1] == tokens.len();
            let but = tokens.get(w[0]).is_some_and(|t| {
                (w[0] > 0 && !any(std::slice::from_ref(t), "because then"))
                    || any(std::slice::from_ref(t), "but though although however except pero porem")
            });
            // "Mais trop brillante", "a bit dull though"
            let but = but || turns || w[1] + 1 == tokens.len() && any(&tokens[w[1]..], "though tho");
            // "Ça manque pas un peu de basses ?" says it does, like "isn't it too bright?"
            let says_so = mark
                && any(piece, "manque falta trop demasiado demais peu poco pouco muy muito")
                && piece.iter().any(|t| sound(t));
            if let Some(no) =
                piece.iter().position(|t| any(std::slice::from_ref(t), "pas no nao")).filter(|_| says_so)
            {
                let rest = [&piece[..no], &piece[no + 1..]].concat();
                all.extend(at_and(&rest).into_iter().map(|t| Thought { but, ..held(t) }));
                continue;
            }
            let missing = went_missing(piece);
            let asked = missing.is_none() && asks_something(piece, mark);
            let piece = missing.as_deref().unwrap_or(piece);
            all.extend(at_and(piece).into_iter().flat_map(ease_apart).map(|t| Thought {
                asked,
                but,
                ..held(t)
            }));
        }
    }
    all.retain(|t| !t.words.is_empty() || !t.hold.is_empty());
    all
}

/// "Why did the voice lose its warmth when you made it wider?" says the voice lost its warmth.
fn went_missing(c: &[String]) -> Option<Vec<String>> {
    let from = c.iter().position(|t| !any(std::slice::from_ref(t), "so and ok okay hey but well wait"))?;
    let c = &c[from..];
    let is = |i: usize, list: &str| c.get(i).is_some_and(|t| any(std::slice::from_ref(t), list));
    let come = is(0, "how") && is(1, "come");
    let does = is(1, "did does do has have is are");
    if !(come || is(0, "why where how") && does || is(0, "what") && is(1, "happened") && is(2, "to")) {
        return None;
    }
    // What was done to it is no wish.
    let end = (2..c.len()).find(|i| is(*i, "when since after once now because")).unwrap_or(c.len());
    let short = end == c.len();
    let c = &c[..end];
    let heard = |t: &String| kind(t).is_some_and(|k| SOUNDS[k.0].1 != Fault);
    let faults = c.iter().any(|t| is_fault(t));
    if faults || any(c, "not isnt") || any(c, "you we i") && !any(c, "lose") {
        return None;
    }
    let lost = c.iter().position(|t| any(std::slice::from_ref(t), "lose loses losing lost less no little"));
    let whose = match lost {
        Some(at) => &c[2..at.max(2)],
        None if short => return None,
        None if is(0, "where") && any(c, "go") || is(1, "happened") => &c[2..2],
        None => return None,
    };
    let from = lost.unwrap_or(2);
    let sound = from + c[from..].iter().position(heard)?;
    let whose =
        if any(whose, "there you we i") || whose.is_empty() { &["it".to_string()][..] } else { whose };
    let whose = whose.iter().filter(|t| !any(std::slice::from_ref(t), "has have had got get gotten so such"));
    // "In the verse"
    let part = &c[sound + 1..];
    let part = if any(&part[..part.len().min(1)], "in on at during") { part } else { &[] };
    Some(whose.cloned().chain(["lacks".into(), c[sound].clone()]).chain(part.iter().cloned()).collect())
}

/// Asked after a statement, these want to hear that it's right.
const TAGS: [&str; 16] = [
    "no",
    "right",
    "yeah",
    "yes",
    "ok",
    "eh",
    "huh",
    "isnt it",
    "doesnt it",
    "dont you think",
    "verdad",
    "non",
    "nao",
    "ne",
    "hein",
    "or not",
];

/// Whether it's a question that wants an answer: "is it better?" "Can you make it warmer?" asks for warmer, and
/// "why is it so muddy?" says it's muddy.
fn asks_something(piece: &[String], mark: bool) -> bool {
    let from = piece.iter().position(|t| {
        !any(std::slice::from_ref(t), "so and ok okay hey um hmm well now wait also then y e et")
    });
    let c = &piece[from.unwrap_or(0)..];
    let at = |i: usize| c.get(i).map_or("", String::as_str);
    let is = |i: usize, list: &str| list.split(' ').any(|l| l == at(i));
    let has = |list: &[&str]| list.iter().any(|l| run(c, l));
    // "I wonder if it's better"
    let whether = [
        "wonder if",
        "wondering if",
        "sure if",
        "know if",
        "tell if",
        "decide if",
        "me if",
        "see if",
        "se si",
        "sais pas si",
        "sei se",
        "pregunto si",
        "demande si",
        "wonder whether",
        "sure whether",
        "know whether",
        "tell whether",
        "say if",
        "say whether",
    ];
    // "If it gets any brighter I'll scream" isn't a wish. "If it was brighter, it'd be perfect" is.
    let supposing = ["if its", "if it gets", "if it is", "if it goes", "if you go", "if we go"]
        .iter()
        .any(|s| run(&c[..c.len().min(3)], s));
    if has(&whether) || supposing && !any(c, "trouble hassle possible ok okay alright") {
        return true;
    }
    let wants = [
        "any chance",
        "possible to",
        "any way",
        "a way to",
        "mind if",
        "you mind",
        "what if",
        "what about",
        "how about",
        "why not",
        "why dont",
        "shall we",
        "shall i",
        "se puede",
        "da pra",
        "da para",
        "hear how",
        "hear that",
        "hear the",
        "whats with",
        "what happened",
        "too much to ask",
    ];
    let sees = "hear tell notice see say explain show describe";
    // "Isn't it too bright?" says so. "Isn't it better?" asks.
    if is(0, "surely") {
        return any(c, "better mejor mieux melhor");
    }
    if is(0, "can could will") {
        let too = any(c, "too") && is(0, "could");
        return too && is(1, "the my")
            || is(1, "you we i it this that")
                && (any(c, sees) && !has(&wants) || too || is(0, "will") && !is(1, "you"));
    }
    if is(0, "why") && is(1, "did have") && is(2, "you") {
        return true;
    }
    if has(&wants)
        || is(
            0,
            "why wheres where pourquoi puedes podrias podemos puede peux pode podia poderia tu on y maybe",
        )
        || has(&["por que"])
    {
        return false;
    }
    const WHO: &str = "it this that these those they the there you we i my our one he she anything something everything any more \
        less anyone anybody everyone";
    let version = at(1).strip_prefix('v').is_some_and(|n| n.parse::<u8>().is_ok());
    let form = match at(0) {
        "is" | "was" | "were" | "are" | "does" | "did" | "has" | "would" | "should" => {
            // "Is section 4 too harsh?"
            is(1, WHO) || version || is(1, "in at") && is(3, "moment moments")
        }
        "wouldnt" | "shouldnt" | "isnt" => is(1, "more less any") || version,
        // "Do it again" and "have the bass louder" ask for something.
        "do" | "have" => is(1, "you we they i these those") || is(1, "the my") && mark,
        "what" => is(1, "did does do is are was were has have changed would should"),
        "whats" => is(1, "different changed new that this the going your worse better best"),
        "which" => is(1, "one version is do did of") && !is(2, "is") || is(1, "one version") && is(2, "is"),
        "how" => {
            is(1, "is are do does did was far long")
                || is(2, "is does did can should are was") && mark
                || is(1, "much many") && mark
        }
        "que" | "o" => mark && any(c, "hiciste cambiaste fez fizeste mudou cambio"),
        _ => has(&["est ce que", "tu crees", "tu trouves", "voce acha", "quest ce"]),
    };
    if form || !mark {
        return form;
    }
    // "¿Está mejor?" is put like a statement, and so is a short "better?" or "too bright?"
    let verb = is(0, "es esta estan ficou ficaram ta e cest est sont suena suenan sona mejoro melhorou quedo quedaron ca c");
    let request = any(c, "more less please maybe mas mais plus menos moins again back can could make");
    verb && !any(c, "no nao pas") || c.len() <= 4 && !request || !c.iter().any(|t| sound(t)) && !request
}

/// Rewrites "nowhere near" and other ways to say no, so one check for "not" finds them all.
fn turned(mut t: Vec<String>) -> Vec<String> {
    // "No, it's worse" typed without the comma.
    const GOES_ON: &str =
        "no nah its thats it i this you way too go undo much still im now the lets that was";
    while t.len() > 1
        && any(&t[..1], "no nah nope")
        && any(&t[1..2], GOES_ON)
        && !(t[1] == "way" && any(&t[2..t.len().min(3)], "its it is this that thats"))
    {
        t.remove(0);
    }
    if t.len() > 2
        && any(&t[..1], "isnt arent doesnt wasnt werent hasnt dont shouldnt couldnt wouldnt")
        && any(&t[1..2], "it this that the there they these you")
    {
        let you = run(&t[..3], "dont you think");
        if you || t[0] != "dont" || any(&t[1..2], "the these") {
            // "Shouldn't the bass be bigger?" asks for it.
            let asks = any(&t[..1], "shouldnt couldnt wouldnt") && t.iter().any(|t| sound(t));
            let to = if asks { "could" } else { "surely" };
            t.splice(..if you { 3 } else { 1 }, [to.to_string()]);
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < t.len() {
        let rest = &t[i..];
        let soon = |from: usize| rest.iter().skip(from).take(2).any(|t| sound(t));
        let starts =
            |said: &str| said.split(' ').zip(rest).filter(|(a, b)| a == b).count() == said.split(' ').count();
        // "It won't stop booming" and "it keeps rumbling"
        if any(&rest[..1], "wont doesnt never cant wouldnt didnt dont")
            && any(&t[i + 1..t.len().min(i + 2)], "stop stops stopped")
            && soon(2)
        {
            out.push("keeps".into());
            i += 2;
            continue;
        }
        if t[i] == "rumbling" && out.last().is_some_and(|t| t == "keeps") {
            out.push("booming".into());
            i += 1;
            continue;
        }
        // "Barely enough bass" and "hardly loud enough" are "not quite enough". "Hardly harsh enough to notice" isn't.
        let short = rest.iter().take(4).position(|t| t == "enough").filter(|at| {
            let fault = rest.iter().any(|t| is_fault(t));
            any(&rest[..1], "hardly barely scarcely")
                && !fault
                && rest[1..*at].iter().all(|t| t == "even" || sound(t))
        });
        if short.is_some() {
            out.extend(["not".into(), "quite".into()]);
            i += 1 + usize::from(rest[1] == "even");
            continue;
        }
        // "It's no brighter"
        let flat =
            t[i] == "no" && i > 0 && any(&t[i - 1..i], "its is thats sounds was feels") && !any(rest, "than");
        if flat && t.get(i + 1).is_some_and(|t| t.ends_with("er") && kind(t).is_some_and(|k| k.1 != t)) {
            out.push("not".into());
            i += 1;
            continue;
        }
        if starts("no longer") && out.last().is_some_and(|t| t == "is") {
            out.pop();
            out.push("isnt".into());
            i += 2;
            continue;
        }
        let took = match () {
            _ if starts("cant say") || starts("couldnt say") || starts("couldnt call") => 1,
            _ if starts("not that its") || starts("not that it") => 3,
            _ if starts("no way") && any(&t[i + 2..], "too") => {
                2 + usize::from(any(&t[i + 2..i + 3], "its thats"))
            }
            _ if starts("no longer") || starts("ya no") || starts("ja nao") => 2,
            _ if (starts("far from") || starts("anything but")) && soon(2) => 2,
            _ if any(&rest[..1], "hardly barely scarcely apenas") && soon(1) && !any(rest, "enough") => 1,
            _ => 0,
        };
        // "Falta bajo" is about the bass. "Está muy bajo" is about how loud it is.
        let low = any(&rest[..1], "bajo baixo basse")
            && i > 0
            && any(&t[i - 1..i], "falta falte faltan de del do mucho menos sobra sobran sin sem sans");
        if took > 0 {
            out.push("not".into());
        } else {
            out.push(if low || any(&rest[..1], "bajos baixos") { "bass".into() } else { t[i].clone() });
        }
        i += took.max(1);
    }
    let ended = ["no longer", "ya no", "ja nao"].iter().any(|s| run(&t, s));
    if ended && !any(&out, "anymore") {
        out.push("anymore".into());
    }
    out
}

/// "Low frequencies" is the bass, and a guitar that's "too high" is too loud.
fn plainer(tokens: Vec<String>) -> Vec<String> {
    let tokens = turned(tokens);
    let piece = tokens.iter().any(|t| sound(t) || any(std::slice::from_ref(t), PIECES));
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let next = tokens.get(i + 1..i + 2).unwrap_or(&[]);
        let range = match tokens[i].as_str() {
            "low" | "lower" => "bass",
            "mid" | "middle" => "mids",
            "high" | "higher" | "upper" | "top" => "highs",
            _ => "",
        };
        let noun = any(next, "end range frequencies frequency freqs freq register region band notes stuff");
        let mids = any(next, "mid mids middle midrange") && range != "mids";
        let amount = out.last().is_some_and(|t| any(std::slice::from_ref(t), "much more less enough"));
        let ends = next.is_empty() || any(next, "in on at and up here there now for compared than again");
        let word = match range {
            // "She's lost in the guitars"
            "" if any(&tokens[i..=i], "she shes he hes") && any(&tokens, SINKS) => Some("vocal"),
            // "Even brighter" isn't about evenness.
            "" if tokens[i] == "even" && (next.is_empty() || any(next, "in across out over throughout")) => {
                Some("consistent")
            }
            "" => None,
            "bass" if mids => Some("lowmids"),
            "highs" if mids => Some("presence"),
            _ if noun => Some(range),
            _ if !ends || tokens[i] == "middle" || tokens[i] == "top" => None,
            _ if amount && !tokens[i].ends_with("er") => Some(range),
            _ if !piece || out.is_empty() => None,
            _ => match tokens[i].as_str() {
                "low" => Some("quiet"),
                "lower" => Some("quieter"),
                "high" => Some("loud"),
                "higher" => Some("louder"),
                _ => None,
            },
        };
        // "Pouco brilho" is too little of it. "Um pouco" is only a size.
        let few = any(&tokens[i..=i], "poco poca peu pouco pouca");
        let few = few && !any(&out[out.len().saturating_sub(1)..], "un um muy muito tan tao");
        if few && tokens[i + 1..].iter().take(2).any(|t| sound(t)) {
            out.extend(["not".into(), "enough".into()]);
            i += 1;
            continue;
        }
        let soft = tokens[i] == "soft" && any(&tokens, SINGER);
        // "Some low notes boom" is about those, so the notes stay.
        let notes = range == "bass" && any(next, "notes");
        let took = word.is_some() && (mids || noun && !notes);
        out.push(word.map_or_else(|| if soft { "quiet".into() } else { tokens[i].clone() }, String::from));
        i += if took { 2 } else { 1 };
    }
    out
}

/// Words that say how much they like the whole of it.
const HAPPY: &str = "good nailed love loving adore dig perfect great amazing awesome beautiful gorgeous lovely wow happy wonderful brilliant \
    encanta gusta perfecto precioso genial adore jadore jaime parfait superbe magnifique adoro adorei amei lindo perfeito";

/// "It's still dull" and "it's harsh" name a problem, whatever praise is next to them. "It's dark" on its own can be
/// what they like, and "not harsh any more" is a problem that's gone.
pub(crate) fn complains(c: &[String]) -> bool {
    let fault = |t: &String| kind(t).is_some_and(|k| SOUNDS[k.0].1 == Fault);
    let much = "still too bit little sigue todavia aun demasiado muy trop encore toujours demais ainda muito";
    let gone = "not no isnt aint arent aren doesnt dont wouldnt couldnt never none neither nor nothing nothings zero hardly avoid \
        less gone fixed was were wasnt werent used expected without anymore ya pas plus moins menos nao mais sin sans sem";
    c.iter().any(|t| sound(t)) && (c.iter().any(fault) || any(c, much)) && !any(c, gone)
}

/// "Way too boomy and a bit dull" is two complaints with their own sizes, and "more warmth and air"
/// is one wish for two things.
fn at_and(tokens: &[String]) -> Vec<Vec<String>> {
    let sounds = |t: &[String]| t.iter().position(|t| sound(t));
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut start = 0;
    for i in 0..tokens.len() {
        // "Go back to v1 with a bit more air" too.
        let with = tokens[i] == "with"
            && (any(tokens.get(i + 1..i + 2).unwrap_or(&[]), "no too not zero little")
                || any(&tokens[start..i], "back") && any(&tokens[start..i], "go going take"));
        let joins = with || ["and", "y", "et", "e", "plus"].contains(&tokens[i].as_str());
        let (left, right) = (&tokens[start..i], &tokens[i + 1..]);
        if let Some(cut) = side_by_side(tokens, start, i).filter(|_| !joins) {
            out.push(tokens[start..cut].to_vec());
            start = cut;
        }
        if !joins || start >= i {
            continue;
        }
        // "And the vibe is weird" is a thought of its own, even if nothing here can read it. "And it's
        // annoying" is about the same thing.
        // "More air please and a touch less" is a wish and a word about the last change.
        // "It's weak and tone it down"
        // "Too much middle and not enough of the rest"
        let rest = ["not enough of", "too little of"].iter().any(|r| run(&right[..right.len().min(3)], r))
            && any(right, "rest other others everything anything else");
        let eases = eases_that(right).is_some_and(|(_, to)| to == right.len())
            && sounds(left).is_none()
            && left.len() > 1;
        let eases = eases
            && !any(left, "back undo version number original first second last better worse v1 v2 v3 v4 v5");
        if eases || rest || only_amount(right) && asks_apart(left) || only_amount(left) && asks_apart(right) {
            out.push(left.to_vec());
            start = i + 1;
            continue;
        }
        if sounds(right).is_none() {
            let verb =
                any(right, "is are was its feels feel sounds has have needs lost keeps doesnt isnt wont");
            let same = any(
                right,
                "bad worse terrible awful annoying annoys bugging bothers bothering much crazy hate dont",
            );
            // "It's dull and I like number 1 better"
            let choice = any(right, "number version first second original back undo v1 v2 v3 v4 v5")
                && any(right, "like liked prefer better best go undo")
                || ["thanks", "thank", "much better"].iter().any(|s| right.join(" ").starts_with(s));
            let gone = run(left, "no more");
            if (verb && !same || choice || (gone || complains(left)) && any(right, HAPPY))
                && sounds(left).is_some()
            {
                out.push(left.to_vec());
                start = i + 1;
            }
            continue;
        }
        // "Go back to the first one and make it warmer" is two thoughts as well.
        // "It sounds small and the highs hurt" too, but not "the guitars and vocals are harsh".
        let whole = any(left, "is are was its thats sounds feels sound feel seems has lacks back version first last previous original mix");
        let praise = any(left, "nice good great lovely cool beautiful");
        // "Much better and it's harsh", but not "nice and warm"
        let answers = any(
            left,
            "better best love like liked prefer perfect yes yeah ok thanks thank great good nice worse less enough much far sure change difference same both undo off more",
        );
        let clause =
            answers && sounds(right).is_some_and(|at| any(&right[..at], "its is are sounds feels gets"));
        // "Gorgeous and still harsh"
        let clause = clause || any(left, HAPPY) && complains(right);
        if sounds(left).is_none() && (!whole || praise) && !clause {
            continue;
        }
        out.push(left.to_vec());
        start = i + 1;
    }
    out.push(tokens[start..].to_vec());
    // A bare "air" borrows from what's before it, and a bare "the bass" from what's after it.
    for i in 0..out.len() {
        let Some(at) = sounds(&out[i]) else { continue };
        let bare = out[i][..at].iter().all(|t| any(std::slice::from_ref(t), "the some a an la el les le de"));
        if !bare {
            continue;
        }
        if i > 0 && at + 1 == out[i].len() {
            if let Some(n) = sounds(&out[i - 1]).filter(|n| *n > 0) {
                let lead = out[i - 1][..n].to_vec();
                out[i].splice(..at, lead);
            }
        } else if i == 0 && out.len() > 1 && at + 1 == out[i].len() && at > 0 {
            if let Some(n) = sounds(&out[1]) {
                let tail = out[1][n + 1..].to_vec();
                out[0].extend(tail);
            }
        }
    }
    out
}

/// "Bump up the highs", "increase the width"
const RAISE: &str = "raise boost add increase lift bump crank pump";
/// Asks for less of what comes after it.
const LOWERS: &str = "cut reduce lower less ease trim shave soften decrease pare tame dim drop relax lose remove rid take pull dial scale roll \
    tone knock down off out away back enough easy easier menos moins without";
/// "The punch should be softer", "make the warmth more subtle"
const SOFTER: &str = "subtle softer gentler gentle smaller weaker milder calmer lower";
/// Whether "softer", "more subtle" or "less noticeable" starts here.
fn is_softer(c: &[String], i: usize) -> bool {
    let is = |i: usize, list: &str| c.get(i).is_some_and(|t| any(std::slice::from_ref(t), list));
    is(i, SOFTER) || is(i, "more") && is(i + 1, SOFTER) || is(i, "less") && is(i + 1, "obvious noticeable")
}
/// "Trim the bass", "soften the highs"
const EASE: &str = "cut reduce lower ease trim shave soften decrease pare tame dim rein drop relax";
/// These name a sound as a thing. "Bright" on its own is a complaint, and "the brightness" says nothing yet.
const NOUNS: &str = "warmth brightness fullness loudness spread clarity separation definition darkness heaviness calidez calor \
    chaleur claridad clareza clarte nitidez";

/// Asks for more of something, next to a word about the last change.
const EASE_WISH: &str = "more add extra up boost raise increase lift bump crank pump push put throw give need needs want wants like love enough missing \
    mas plus mais ponle sube monte augmente aumenta";

/// "Dial that back a bit", "ease off" and "a little less of that" are about the last change and name no sound. This finds
/// the first one, as its first word and the word after it. "Dial back the bass" and "take it back to v1" aren't in here.
pub(crate) fn eases_that(c: &[String]) -> Option<(usize, usize)> {
    // "Turn it down" is about how loud it is.
    let turned = |(from, to): &(usize, usize)| c[*from] == "turn" && !any(&c[*from..*to], "that this");
    turned_down(c).filter(|at| !turned(at))
}
/// The same, with "turn it down" too.
pub(crate) fn turned_down(c: &[String]) -> Option<(usize, usize)> {
    const THAT: &str = "that it this them those eso esto ca isso isto disso disto";
    const SIZE: &str = "a bit little touch notch hair tad some slightly smidge half most lot of way right un um poco peu pouco poquito \
        pouquinho petit de just then please bitte";
    let is = |i: usize, list: &str| c.get(i).is_some_and(|t| any(std::slice::from_ref(t), list));
    // "Ease off, it needs more air": that "it" starts the next thought.
    let next_one =
        |i: usize| is(i, THAT) && is(i + 1, "needs need could wants should is has sounds feels lacks would");
    let walk = |from: usize| {
        let (mut i, mut that, mut size, mut gone) = (from + 1, false, false, false);
        loop {
            // "Dial that back a bit more bass"
            let sized = c[i.min(c.len())..].iter().take_while(|t| any(std::slice::from_ref(t), SIZE)).count();
            match () {
                _ if next_one(i) => break,
                _ if is(i, THAT) => that = true,
                _ if is(i, "back") => gone |= !is(from, "take bring turn knock put"),
                _ if is(i, "down off away") => gone = true,
                _ if is(i, "in") && is(from, "reel rein") => gone = true,
                _ if is(i, "up") && is(from, "ease let lighten") => gone = true,
                _ if is(i, "on") && is(i + 1, THAT) => {}
                _ if sized > 0 && !is(i + sized, "more less extra mas plus mais") => {
                    size |= any(
                        &c[i..i + sized],
                        "bit little touch some half most lot poco peu pouco poquito pouquinho",
                    );
                    i += sized;
                    continue;
                }
                _ => break,
            }
            i += 1;
        }
        let whole = is(from, "lower reduce halve cut soften trim pare decrease tame baja bajale baisse reduis abaixa diminui reduz");
        let some = is(from, "take") && size && c[from..i].iter().any(|t| t == "back")
            || is(from, "undo quita quitale enleve tira") && size;
        // "The highs should ease off" and "turn the bass back down" name what has to go. "Add some air, ease off" doesn't.
        let ahead = &c[..from];
        let named = ahead.last().is_some_and(|t| sound(t))
            && (!any(ahead, EASE_WISH)
                || (from.saturating_sub(4)..from).any(|i| {
                    is(i, "turn bring take pull push dial scale tone roll cut") && !is(i + 1, "up")
                }));
        let bare = that || !is(from.wrapping_sub(1), "to should could must would") && !named;
        (bare && (gone || that && whole || some || size && is(from, "bajale baisse abaixa"))).then_some(i)
    };
    (0..c.len()).find_map(|from| {
        let lead = "dial pull scale tone roll reel rein walk cut knock step drop draw ease back take bring lower turn undo reduce soften halve \
            lighten let lay hold relax trim shave pare decrease tame put baja bajale quita quitale baisse enleve reduis abaixa tira diminui reduz";
        let go = is(from, "go") && is(from + 1, "easy easier lighter gentler") && is(from + 2, "on") && is(from + 3, THAT);
        let less = is(from, "less menos moins") && is(from + 1, "of de") && is(from + 2, THAT) || is(from, "menos") && is(from + 1, "disso disto");
        let much = is(from, "not") && is(from + 1, "so as that quite") && is(from + 2, "much") && is(from + 3, "of") && is(from + 4, THAT);
        let half = is(from, "half") && (is(from + 1, "of") && is(from + 2, THAT) || is(from + 1, "as") && is(from + 2, "much") && is(from + 3, "of"));
        let after = |n: usize| {
            let end = from + n;
            Some(end + c[end.min(c.len())..].iter().take_while(|t| any(std::slice::from_ref(t), THAT)).count())
        };
        // "That needs to come down a bit", "that was too much"
        let subject = is(from, "that this thats");
        let n = from + 1 + c[(from + 1).min(c.len())..].iter().take_while(|t| any(std::slice::from_ref(t), "needs to should could can has was is a bit little way")).count();
        let falls = is(n, "come go back calm ease") && is(n + 1, "down off back") && n > from + 1;
        let goes = subject && is(n, "go") && is(n - 1, "can") && n + 1 == c.len();
        let strong = is(n, "too") && is(n + 1, "much strong");
        let softer = |i: usize| is_softer(c, i);
        let soft = subject && is(n, "be") && softer(n + 1);
        // "Make that more subtle"
        let m = from + 2 + c[(from + 2).min(c.len())..].iter().take_while(|t| any(std::slice::from_ref(t), SIZE)).count();
        let made = is(from, "make keep") && is(from + 1, "that this") && softer(m);
        // "That's more than I wanted"
        let than = subject && is(n, "more") && is(n + 1, "than") && is(n + 2, "i we") && is(n + 3, "want wanted need needed asked");
        // "Move that back", whatever the verb
        let any_verb = is(from + 1, "that this") && is(from + 2, "back down off") && !sound(&c[from])
            && !is(from, "take bring put get give want have play send like need write is and");
        let to = match () {
            _ if soft => n + 2 + usize::from(is(n + 1, "more less")),
            _ if made => m + 1 + usize::from(is(m, "more less")),
            _ if than => n + 4,
            _ if goes => n + 1,
            _ if subject && falls => after(n + 2 - from)?,
            _ if subject && strong => after(n + 2 - from)?,
            _ if go || much => after(4)?,
            _ if half => after(if is(from + 1, "of") { 2 } else { 4 })?,
            _ if less => after(if is(from + 1, "of de") { 2 } else { 1 })?,
            // "The bass needs to come back down"
            _ if is(from, "back") && is(from.wrapping_sub(1), "come go bring turn take pull put dial") => return None,
            _ if is(from, lead) || any_verb => walk(from)?,
            _ => return None,
        };
        // "A little less of that" takes its size along, and "go easier on that a bit" does too.
        let ahead = c[..from].iter().rev().take_while(|t| any(std::slice::from_ref(t), SIZE)).count();
        let ahead = if less || half || much { ahead } else { 0 };
        let more = c[to..].iter().take_while(|t| any(std::slice::from_ref(t), SIZE)).count();
        // "Shave off a hair more" goes on with it.
        if is(to + more, "more") && to + more + 1 == c.len() || is(to.wrapping_sub(1), "more") && is(from, lead) {
            return None;
        }
        let to = if is(to + more, "more less extra mas plus mais") { to } else { to + more };
        // "Dial it back to v1" and "less of that bass" aren't about the last change.
        // "That's too much of the bass" isn't either.
        let next = c[n..].iter().skip(2).find(|t| !any(std::slice::from_ref(t), "of the that this extra my"));
        let of = strong && is(n + 2, "of the that this extra my") && next.is_some_and(|t| sound(t));
        let named = of
            || c.get(to).is_some_and(|t| sound(t))
            || !(subject && (falls || strong)) && is(to, "the my los las el la les le os as o")
            || is(to, "to on from al than when where")
            // "Less of that extra bass"
            || is(to, "extra") && c.get(to + 1).is_some_and(|t| sound(t))
            || is(to, "a") && is(to + 1, "los las la el les le os as");
        (!named).then_some((from - ahead, to))
    })
}

/// "Muddy" and "harsh" are too much of something. "Thin" and "dull" are too little.
fn too_much(t: &str) -> bool {
    let excess = "muddy boomy harsh spiky boxy nasal bright distorted noise";
    is_fault(t) && kind(t).is_some_and(|k| excess.split(' ').any(|e| e == SOUNDS[k.0].2))
}

/// Whether this can stand next to "dial that back" as a wish of its own. In "the highs, dial that back" and "the highs
/// hurt so dial that back" it's the highs that have to go.
fn asks_apart(c: &[String]) -> bool {
    let bare =
        c.iter().all(|t| sound(t) || any(std::slice::from_ref(t), "the a my these those that this in"));
    c.iter().any(|t| sound(t)) && !bare && !c.iter().any(|t| too_much(t)) && !any(c, "too much loud")
}

/// "A bit too much", "un poco menos": how far it went, and nothing else.
fn only_amount(c: &[String]) -> bool {
    const WORDS: &str = "too much less menos moins trop demasiado demais its it that thats this is was a bit little touch hair way far just nah no \
        also un um poco peu pouco peut es esta cest la ta e muy muito please maybe slightly";
    // "Ok now you went too far", with nothing named
    let ends = ["too much", "too far", "un peu trop", "cest trop"]
        .iter()
        .any(|e| run(&c[c.len().saturating_sub(3)..], e));
    if ends && !c.iter().any(|t| sound(t)) && !any(c, "not isnt never rest") {
        return true;
    }
    !c.is_empty()
        && any(c, "much less menos moins trop demasiado demais")
        && c.iter().all(|t| any(std::slice::from_ref(t), WORDS))
}

/// "Give me more bass and dial that back" is a wish and a word about the last change. Kept together, the "back" would
/// turn the bass down.
fn ease_apart(c: Vec<String>) -> Vec<Vec<String>> {
    let Some((from, to)) = turned_down(&c) else { return vec![c] };
    let joins = "and also then but while you plus y et e tambien aussi tambem so or i can could";
    let trim = |c: &[String]| {
        let end = c.iter().rposition(|t| !any(std::slice::from_ref(t), joins)).map_or(0, |i| i + 1);
        c[..end].to_vec()
    };
    let (before, after) = (trim(&c[..from]), c[to..].to_vec());
    if !asks_apart(&before) && !asks_apart(&after) {
        return vec![c];
    }
    let parts = [before, c[from..to].to_vec(), after];
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

/// Where the second wish starts in "more bass less treble", which has no comma or "and". `i` is at "less".
fn side_by_side(tokens: &[String], start: usize, i: usize) -> Option<usize> {
    const AMOUNT: &str = "more less too not no enough menos mas mais moins plus trop";
    // "Less warmth could use more air": the second one starts with what they ask for.
    let at = |n: usize, list: &str| any(tokens.get(i + n..i + n + 1).unwrap_or(&[]), list);
    let asks = at(0, "give let get") && at(1, "me us")
        || at(0, "add put throw") && at(1, "some more a in")
        || at(0, "make") && at(1, "it")
        || at(0, "bring turn dial pull roll tone ease push scale") && at(1, "up down back off the")
        || at(0, "take") && at(1, "the some")
        || (at(0, RAISE) || at(0, EASE)) && at(1, "the some up off")
        || at(0, "its") && at(1, "missing")
        || at(0, "theres") && at(1, "not")
        || at(0, "still") && at(1, "needs")
        // "The brightness could come down" after a wish
        || at(0, "the") && tokens.get(i + 1).is_some_and(|t| sound(t)) && at(2, "is are was can could needs should")
        || at(0, "i") && at(1, "want need would")
        || at(0, "id im") && at(1, "like love want")
        || at(0, "it this") && at(1, "needs wants lacks could")
        || at(0, "wheres")
        || at(0, "you we") && at(1, "can could")
        || at(0, "im") && at(1, "after")
        || at(0, "there") && at(1, "should could")
        || at(0, "can could") && at(1, "we you i use");
    let (left, right) = (&tokens[start..i], &tokens[i..]);
    if asks && right.iter().any(|t| sound(t)) {
        let last = left.iter().rposition(|t| sound(t))?;
        let filler = "a bit little touch notch hair tad some way much far lot slightly please now then down up back off in out is can come";
        let orders = any(&left[..last], AMOUNT)
            || any(&left[..last], EASE_WISH)
            || any(&left[..last], EASE)
            || any(&left[last + 1..], "much down out")
            || any(&left[..last], "take turn bring dial pull tone roll scale");
        return (orders && left[last + 1..].iter().all(|t| any(std::slice::from_ref(t), filler)))
            .then_some(i);
    }
    let next = &tokens[i + 1..tokens.len().min(i + 5)];
    let not = tokens[i] != "not" || any(next, "enough too so as nearly");
    if !any(&tokens[i..=i], AMOUNT) || !not || !next.iter().any(|t| sound(t)) {
        return None;
    }
    let left = &tokens[start..i];
    let last = left.iter().rposition(|t| sound(t))?;
    // "The bass is too loud" has no amount before the bass, so that's one complaint.
    let amount = any(&left[..last], AMOUNT)
        || any(&left[..last], "dial ease pull tone cut lower reduce scale")
        || tokens[i] == "not" && any(&left[..last], EASE_WISH)
        || any(&left[..last], "take bring turn") && any(&left[last + 1..], "down back")
        || left[last].ends_with("er") && kind(&left[last]).is_some_and(|k| k.1 != left[last]);
    let between = left[last + 1..].iter().all(|t| {
        any(
            std::slice::from_ref(t),
            "a bit little touch some way much far lot slightly un um poco peu pouco please now down back up",
        )
    });
    // "Take the bass down a bit more highs": the "down" goes with the bass.
    let with =
        left[last + 1..].iter().take_while(|t| any(std::slice::from_ref(t), "down back up off some")).count();
    let cut = if tokens[i] == "not" { i } else { start + last + 1 + with };
    (amount && between).then_some(cut)
}

/// Cuts off what they want to hold on to.
fn held(tokens: Vec<String>) -> Thought {
    for h in HOLD {
        let len = h.split(' ').count();
        let Some(at) = (0..tokens.len()).find(|i| run(tokens.get(*i..i + len).unwrap_or(&[]), h)) else {
            continue;
        };
        let hold = noun(&tokens[at + len..]);
        // "I keep reaching for v1"
        let doing = h == "keep" && tokens.get(at + 1).is_some_and(|t| t.ends_with("ing"));
        // "I'd keep the first" is about a version.
        let version = |t: &String| t.strip_prefix('v').is_some_and(|n| n.parse::<u8>().is_ok());
        let version = hold.iter().all(|t| {
            version(t) || any(std::slice::from_ref(t), "first second number version one two 1 2 3 4 original")
        });
        if hold.is_empty() || doing || version {
            continue;
        }
        return Thought { words: tokens[..at].to_vec(), hold, ..Thought::default() };
    }
    // "Without getting harsh" isn't a complaint yet.
    let at = tokens.iter().position(|t| t == "without").filter(|i| {
        any(tokens.get(i + 1..i + 2).unwrap_or(&[]), "getting being making sounding becoming going it adding")
    });
    match at {
        Some(at) => Thought { words: tokens[..at].to_vec(), ..Thought::default() },
        None => Thought { words: tokens, ..Thought::default() },
    }
}

/// The thing named at the start of some words: "the snare in the verse" is "snare".
fn noun(tokens: &[String]) -> Vec<String> {
    let from = tokens.iter().position(|t| !any(std::slice::from_ref(t), SKIP)).unwrap_or(tokens.len());
    let rest = &tokens[from..];
    if any(rest.get(..1).unwrap_or(&[]), NOT_A_THING) {
        return vec![];
    }
    let to = rest.iter().position(|t| any(std::slice::from_ref(t), STOPS)).unwrap_or(rest.len());
    rest[..to.min(3)].to_vec()
}

/// Every "a bit" and "way too" in a thought, as its first and last word and the size.
pub(crate) fn sizes(c: &[String]) -> Vec<(usize, usize, &'static str)> {
    let mut out = Vec::new();
    for (i, t) in c.iter().enumerate() {
        let at = |n: usize| i.checked_sub(n).map_or("", |j| c[j].as_str());
        let next = c.get(i + 1).map_or("", |t| t.as_str());
        let not = any(&c[i.saturating_sub(1)..i], "not dont isnt doesnt no nothing arent");
        let size = match t.as_str() {
            "slightly" | "somewhat" | "smidge" | "smidgen" | "tad" | "hair" | "marginally" | "lil"
            | "poquito" | "pelin" | "pouquinho" | "legerement" | "ligeramente" | "levemente" | "hint"
            | "fraction" | "mildly" | "pinch" | "nudge" | "notch" => "little",
            "touch" if at(1) != "dont" => "little",
            "poco" | "peu" | "pouco" if ["un", "um"].contains(&at(1)) => "little",
            "bit" if ["quite", "good", "fair"].contains(&at(1)) || at(2) == "quite" => "lot",
            "bit" => "little",
            "little" | "litle" | "litte" if !["too", "very", "so"].contains(&at(1)) => "little",
            "quite" if at(1) == "not" => "little",
            "barely" if next == "enough" => "little",
            "super" | "extremely" | "incredibly" | "insanely" | "seriously" | "ridiculously" | "totally"
            | "completely" | "tons" | "ton" | "af" | "lots" | "massively" | "heavily" | "painfully"
            | "beaucoup" | "hugely" | "crazy" | "significantly" => "lot",
            "really" | "very" if !not => "lot",
            "way"
                if !["the", "a", "any", "no", "wrong", "other", "this", "that", "right", "all"]
                    .contains(&at(1))
                    && (["too", "to", "not", "more", "less", "over", "under"].contains(&next)
                        || next.ends_with("er")
                        || sound(next)) =>
            {
                "lot"
            }
            "so" if !any(&c[..i], NOT) && (next == "much" || next == "damn" || sound(next)) => "lot",
            "far" if next == "too" => "lot",
            "much"
                if !["too", "not", "isnt", "how", "as", "that", "this", "very", "arent", "so"]
                    .contains(&at(1))
                    && !any(&c[..i], NOT)
                    && !any(&c[..i], "cant") =>
            {
                "lot"
            }
            "loads" | "heaps" | "plenty" | "twice" => "lot",
            "lot" if ["a", "whole"].contains(&at(1)) => "lot",
            "hell" if at(1) == "as" => "lot",
            "almost" if next == "no" => "lot",
            "nowhere" if next == "near" => "lot",
            "mucho" | "muito" if ["mas", "mais"].contains(&next) => "lot",
            _ => continue,
        };
        // "Much better" is about how it went, not about what to do.
        let last = if ["far", "almost", "nowhere", "so", "barely"].contains(&t.as_str()) { i + 1 } else { i };
        if any(c.get(last + 1..last + 2).unwrap_or(&[]), "better closer improved happier nicer nearer") {
            continue;
        }
        out.push((i, last, size));
    }
    out
}

/// The size said nearest to a word, looking back before looking ahead.
fn size_of(c: &[String], i: usize) -> Option<&'static str> {
    let far = |s: &(usize, usize, &str)| if s.0 < i { 2 * i.saturating_sub(s.1) } else { 2 * (s.0 - i) + 1 };
    sizes(c).into_iter().min_by_key(far).map(|s| s.2)
}

/// Whether a small word says how it sounds now, such as "a bit muddy", "a bit too much bass" or "lacking a bit of
/// air". In "a bit brighter" and "turn the bass down a bit" it's about the change they want. When it isn't clear,
/// this says no.
pub(crate) fn small_flaw(c: &[String], a: Option<&Ask>) -> bool {
    let Some((from, to, _)) = sizes(c).into_iter().find(|s| s.2 == "little") else { return false };
    let is = |i: usize, list: &str| any(c.get(i..i + 1).unwrap_or(&[]), list);
    let has = |list: &str| any(c, list);
    if is(to, "quite enough") && has("enough") || is(to + 1, "too much trop") {
        return true;
    }
    let wants = "want wants wanna need needs would should could id please give wish hoping make let lets svp plait quiero \
        quisiera quero queria gostaria veux voudrais aimerais necesita precisa faudrait faut podria poderia pourrait";
    let asks =
        ["can you", "can we", "can i", "puedes", "puede", "peux tu", "pode", "how about", "what about"];
    if has(wants) || asks.iter().any(|w| run(c, w)) || crate::reply::tells(c) {
        return false;
    }
    if has("demasiado demais demasiada") && !has("mas mais menos") {
        return true;
    }
    if has("lack lacks lacking missing miss sobra sobran falta faltan faltando manque manquent") {
        return true;
    }
    // "A bit darker than my other songs" is how it sounds. "A bit darker" is a wish.
    let more = |t: &String| {
        t.len() > 4 && t.ends_with("er") && !any(std::slice::from_ref(t), "under never after other")
    };
    let next = c.get(to + 1);
    if a.is_some_and(|a| a.less || a.compares)
        || c.iter().any(|t| t.ends_with("er") && says_sound(t))
        || has("more less extra mas plus mais menos moins")
        || next.is_some_and(more)
    {
        return has("than") && any(&c[..from], "its is sounds feels seems are");
    }
    // "Bass down a bit"
    let before = &c[..from - usize::from(from > 0 && is(from - 1, "a un um"))];
    if before.last().is_some_and(|t| any(std::slice::from_ref(t), "up down back off out")) {
        return false;
    }
    let sort = |t: &str| kind(t).map(|k| SOUNDS[k.0].1);
    // "A bit of air" and "a little bass" can be a wish, and so can "smooth the top slightly".
    let of = c.iter().skip(to + 1).find(|t| !any(std::slice::from_ref(*t), "of de d the"));
    let wish = a.is_some_and(|a| sort(a.name) == Some(Quality) && too_little(a.name) == a.problem);
    let of_it = a.is_none() && is(to + 1, "of de d");
    !wish && !of_it && of.is_none_or(|t| sort(t) != Some(Part))
}

/// Reads which way each sound word in a sentence points. Nothing is guessed: a word whose
/// direction isn't clear is left out.
pub fn heard(said: &str) -> Heard {
    heard_after(said, false)
}

/// The same, after a version that turned one bass note down. Then "that note" is the one they mean.
pub(crate) fn heard_after(said: &str, turned_down: bool) -> Heard {
    let mut out = Heard::default();
    let low = format!(" {} ", said.to_lowercase());
    // "Warm but not muddy" is a wish for warm. "Better but still muddy" isn't.
    let both = [" but still ", " but not "].iter().any(|b| {
        low.split_once(b).is_some_and(|(before, _)| {
            let before = words(before);
            before.iter().any(|t| sound(t)) && !any(&before, REPLY)
        })
    });
    let all = thoughts(said);
    for (n, thought) in all.iter().enumerate() {
        let (clause, hold) = (&thought.words, &thought.hold);
        // "Is it too bright?" is for answering, not for changing.
        if thought.asked {
            continue;
        }
        out.keep.extend((!hold.is_empty()).then(|| own_words(said, hold)));
        out.content |= !hold.is_empty();
        // "The vocal sits well, please keep that"
        if hold.is_empty() && keeps_that(clause) {
            let of = all[..=n].iter().rev().find_map(|t| {
                let is = |w: &String| any(std::slice::from_ref(w), IS);
                let named = |w: &[String]| {
                    !w.is_empty() && !any(w, "that thats this it everything mix song one great perfect")
                };
                let at = t.words.iter().position(is)?;
                Some(noun(&t.words[..at])).filter(|w| named(w))
            });
            out.protected.push(n);
            out.keep.extend(of.map(|w| own_words(said, &w)));
            out.content = true;
        }
        match about_one_note(said, clause, turned_down) {
            Some(ask) if ask.problem.is_empty() => {
                out.content = true;
                out.read.push(n);
                continue;
            }
            Some(ask) => {
                out.push(Ask { thought: n, ..ask });
                continue;
            }
            None => {}
        }
        // "The mix is crisp but this isn't" is about what this one lacks.
        let unlike = all.get(n + 1).is_some_and(|c| {
            c.words.len() <= 5 && c.words.last().is_some_and(|t| any(std::slice::from_ref(t), NOT))
        });
        // "When it's loud" and "some moments" say when, so harsh there means only now and then.
        let moments = [
            "when it",
            "when its loud",
            "gets loud",
            "every time",
            "some notes",
            "some words",
            "certain notes",
            "certain words",
            "sometimes",
            "at times",
            "when they",
            "whenever",
            "when she",
            "when he",
            "quand elle",
            "quand il",
            "cuando",
            "quando",
            "loud parts",
            "loud bits",
            "some moments",
            "now and then",
        ]
        .iter()
        .any(|m| run(clause, m));
        let level = any(clause, "level volume loudness") || any(clause, "loud") && player(clause).is_none();
        let jumps = level && any(clause, "jumps jump jumping around swings changes over place");
        let steady = any(clause, STEADY) && (any(clause, WISH) || any(clause, NOT) || any(clause, "more"));
        if jumps || steady {
            out.push(Ask { size: size_of(clause, 0), thought: n, ..ask("uneven", "level") });
        }
        // "I was afraid it'd be muddy, but it isn't"
        let feared = FEARED.iter().any(|w| run(clause, w));
        let fine = feared && any(clause, "not isnt wasnt nowhere")
            || feared
                && all
                    .get(n + 1)
                    .is_some_and(|t| t.words.len() <= 6 && (any(&t.words, NOT) || any(&t.words, PRAISE)));
        let had = out.asks.len();
        // In "the low end is muddy", muddy is the complaint and the low end is where.
        let sorts = |sort: Sort| {
            (clause.iter().enumerate())
                .any(|(i, t)| kind(t).is_some_and(|k| SOUNDS[k.0].1 == sort) && !placed(clause, i))
        };
        let uneven = out.asks.last().is_some_and(|a| a.problem == "uneven" && a.thought == n);
        let (says_how, highs) = (sorts(Fault), any(clause, "highs top cymbals hats"));
        for (i, token) in clause.iter().enumerate() {
            // Most words aren't about a sound.
            let Some((row, name)) = kind(token) else { continue };
            let (names, sort, over, under) = SOUNDS[row];
            // "Murky in the middle" says where, and "too loud" is often about one part.
            if (sort == Part && placed(clause, i))
                || (["loud", "quiet"].contains(&name) && (any(clause, PIECES) || one_note(clause).is_some()))
            {
                out.unclear = true;
                let mixed = "guitar guitars solo piano synth toms strings keys horns backing";
                if sort != Part && any(clause, mixed) {
                    out.one_part.push(n);
                }
                continue;
            }
            // "The highs are too loud" isn't about the whole song.
            let range =
                |t: &String| kind(t).is_some_and(|k| ["highs", "mids", "bass"].contains(&first_name(k.0)));
            if ["loud", "quiet"].contains(&name) && clause[..i].iter().any(range) && out.read.contains(&n) {
                continue;
            }
            // "It's too wide, the middle is empty" is one complaint.
            let same_thing = names.contains("middle") && out.problems.contains(&"wide");
            if same_thing && any(clause, "empty hole missing")
                || uneven && (names.contains("level") || ["loud", "quiet"].contains(&name))
            {
                out.read.push(n);
                continue;
            }
            // In "I want a late-night feel, nothing bright about it" bright is what they don't want. Without the
            // wish it could be what they miss.
            let nothing = any(&clause[..i], "nothing nothings nada rien") && !any(clause, "wrong against");
            if nothing && sort != Part && !over.is_empty() && all[..=n].iter().any(|t| chasing(&t.words)) {
                out.push(Ask { thought: n, ..ask(over, name) });
                continue;
            }
            if nothing && sort == Fault {
                out.content = true;
                out.read.push(n);
                continue;
            }
            if sort != Part && (nothing || about_another(clause, i)) {
                out.unclear = true;
                continue;
            }
            let compares = token.ends_with("er") && !name.ends_with("er") && token != name;
            // "Not brighter, warmer"
            let next = all.get(n + 1).filter(|t| t.words.iter().any(|t| sound(t)));
            let bare = clause.len() <= 3 && clause[0] == "not";
            let its = ["its not", "it isnt", "it is not", "thats not"].iter().any(|s| run(&clause[..i], s));
            let then = all.get(n + 1).map_or(&[][..], |t| &t.words);
            let right = ["just right", "is perfect", "its perfect"].iter().any(|s| run(then, s));
            // "It's not bright, it's harsh" is only about harsh.
            let rather = sort == Quality
                && its
                && (right || next.is_some() && any(&then[..1], "its it thats") && !any(then, NOT));
            // "The bass isn't loud, it's boomy" is only about boomy.
            let fault = |t: &String| kind(t).is_some_and(|k| SOUNDS[k.0].1 == Fault);
            let rather = rather
                || sort == Part
                    && any(&clause[i..], "isnt arent not")
                    && any(&then[..then.len().min(1)], "its it theyre")
                    && then.iter().any(fault)
                    && !any(then, NOT);
            if compares && next.is_some() && bare || rather {
                out.read.push(n);
                continue;
            }
            // "It was too bright, now it's fine", "it's a bit muddy, but that's how I like it"
            let was = any(&clause[..i], "was were era estaba estava cetait etait") && !compares;
            let now = any(&then[..then.len().min(3)], "now ahora agora maintenant") || any(then, "anymore");
            let mine = [
                "how i like",
                "how i want",
                "what i want",
                "what i wanted",
                "like it that way",
                "like it like that",
                "on purpose",
                "meant to be",
            ];
            if was && now
                || mine.iter().any(|m| run(then, m)) && !any(then, NOT) && !any(then, "opposite contrary")
            {
                out.content |= !now || any(then, PRAISE);
                out.read.push(n);
                continue;
            }
            // "I expected it to be brighter" is still a complaint.
            if feared && !compares && !any(clause, "more enough") {
                out.content |= fine;
                out.unclear |= !fine;
                out.read.extend(fine.then_some(n));
                continue;
            }
            if moments && ["loud", "quiet", "vocal", "drums"].contains(&names.split(' ').next().unwrap_or(""))
            {
                continue;
            }
            let over = if moments && over == "harsh" { "spiky" } else { over };
            // A loose low end is too much of it.
            let low = under == "uneven" || over == "uneven";
            let low = low && any(clause, "bass bottom sub") && ["tight", "loose"].contains(&name);
            let (over, under) = match (low, name) {
                (true, "loose") => ("boomy", under),
                (true, _) => (over, "boomy"),
                _ => (over, under),
            };
            // Without lows there's no thin low end.
            let under_bass = over == "thin" && any(clause, "bass bottom sub");
            let over = if under_bass { "light" } else { over };
            let way = match way(clause, i, sort, compares, both) {
                // "It might be muddy, but this isn't"
                Way::Over if unlike && sort == Fault => Way::Fine,
                // "The punch could be gentler" is about the punch, and "that could be gentler" about the last change.
                _ if any(std::slice::from_ref(token), SOFTER)
                    && (clause[..i].iter().enumerate().any(|(j, t)| sound(t) && eased_off(clause, j))
                        || eases_that(clause).is_some_and(|(from, to)| (from..to).contains(&i))) =>
                {
                    Way::Unclear
                }
                _ if wants_the_voice_up(clause, i) => Way::Under,
                // "I like the extra bass" is no wish for more of it.
                _ if sort != Fault && !compares && likes_the_extra(clause, i) => Way::Fine,
                // "Give me more bass" and "tone the bass down" are clear, whatever else is in there.
                // "So much more bass" can be good news, a wish or a complaint.
                _ if sort != Fault
                    && !compares
                    && run(&clause[..i], "so much more")
                    && !any(&clause[..i], "want need needs give like love could should") =>
                {
                    Way::Unclear
                }
                way if sort != Fault && !compares && way != Way::Fine && told_not_to(clause, i) => {
                    Way::Unclear
                }
                _ if sort != Fault && !compares && asked_for(clause, i) => Way::Under,
                _ if sort != Fault && !compares && eased_off(clause, i) => Way::Over,
                // "Warm and clear" is praise. "A bit warm" and "too warm" aren't.
                Way::Over if !unlike && nice(clause, i, name, compares) => Way::Fine,
                way => way,
            };
            // "I want it muddy" is a wish.
            let wants = sort == Fault
                && chasing(clause)
                && !compares
                && !any(clause, "not dont shouldnt less gone fixed out away wont isnt no without");
            let under = if name == "loose" { "stiff" } else { under };
            if sort != Part && liked_it(clause) || wants {
                let size = size_of(clause, i);
                out.liked.push((Ask { size, thought: n, ..ask(over, name) }, under));
                out.read.push(n);
                continue;
            }
            let found = |problem: Problem| Ask {
                size: size_of(clause, i),
                less: i > 0 && clause[i - 1] == "less",
                compares,
                highs,
                said: put(said, clause, i),
                bare: sort == Quality
                    && !compares
                    && size_of(clause, i).is_none()
                    && !any(clause, "too trop demasiado demais enough"),
                thought: n,
                ..ask(problem, name)
            };
            match way {
                Way::Over | Way::Under if says_how && sort == Part => out.unclear = true,
                Way::Over if unlike && sort == Quality => out.push(found(under)),
                Way::Over if !over.is_empty() => out.push(found(over)),
                Way::Under if !under.is_empty() => out.push(found(under)),
                // "A bit less punch" is no problem with a name of its own.
                Way::Over
                    if sort != Fault
                        && !under.is_empty()
                        && (eased_off(clause, i)
                            || any(clause, "less too much down menos moins trop demasiado demais")) =>
                {
                    out.eased.push(found(under))
                }
                Way::Fine => {
                    out.content = true;
                    out.fine.push(found(under));
                    out.read.push(n);
                    // "The bass isn't too loud" doesn't say they love it.
                    if sort != Fault && !any(clause, NOT) && !any(clause, "stop") {
                        out.keep.push(own_words(said, std::slice::from_ref(token)));
                    }
                }
                Way::Unclear => out.unclear = true,
                _ => {}
            }
        }
        // "The guitar is more prominent than the voice", "the balance is off"
        let level = "loud louder quiet quieter prominent dominant present buried";
        let unheard = unheard(clause) && out.asks.len() == had && !any(clause, "difference change");
        if unheard && any(clause, SINGER) {
            out.push(Ask { size: size_of(clause, 0), thought: n, ..ask("buried", "vocal") });
        } else if unheard && player(clause).is_some() && !out.one_part.contains(&n) {
            out.one_part.push(n);
        }
        let settled = any(clause, NOT) && any(clause, "too");
        let work = any(clause, MIX_WORK) || !settled && player(clause).is_some() && any(clause, level);
        if work
            && out.asks.len() == had
            && !out.read.contains(&n)
            && !out.one_part.contains(&n)
            && !any(clause, PRAISE)
        {
            out.one_part.push(n);
        }
        if out.asks.len() == had && thought.hold.is_empty() {
            if out.fine.last().is_none_or(|f| f.thought != n) {
                out.keep.extend(liked(clause));
            }
            // "Darker, just a touch"
            let more = any(clause, "more less again further back far") || any(clause, REPLY);
            if let (Some(s), true) = (sizes(clause).first(), clause.len() <= 5 && !more && n > 0) {
                out.asks
                    .iter_mut()
                    .filter(|a| a.thought == n - 1)
                    .for_each(|a| a.size = a.size.or(Some(s.2)));
            }
        }
    }
    // "The bass booms, but only on one note" and "one note in the bass, it's too loud" are about that note too.
    let only_a_note = |n: usize| {
        let c = &all[n].words;
        let own =
            !out.read.contains(&n) || out.asks.iter().any(|a| a.thought == n && a.problem == "one-note");
        own && !all[n].asked && one_note(c).is_some() && !any(c, NOT) && !c.iter().any(|t| plays(t))
    };
    let near = |a: &Ask| {
        let whole = "all whole overall general everything everywhere mix song master track";
        let low = |n: &usize| turned_down || in_the_bass(&all[*n].words);
        let mut beside =
            (a.thought.saturating_sub(1)..all.len().min(a.thought + 2)).filter(|n| only_a_note(*n));
        beside
            .find(|n| *n == a.thought || a.problem == "boomy" || low(n))
            .filter(|_| !any(&all[a.thought].words, whole))
    };
    let found = out.asks.iter().enumerate().filter(|(_, a)| ["boomy", "loud"].contains(&a.problem));
    if let Some((i, n)) = found.filter_map(|(i, a)| Some((i, near(a)?))).next() {
        let ask = Ask { problem: "one-note", name: "note", ..out.asks.remove(i) };
        // "That note is less boomy, but still too loud"
        out.asks.retain(|a| a.problem != "one-note" || !a.less);
        out.push(ask);
        out.read.push(n);
        out.problems = out.asks.iter().map(|a| a.problem).collect();
    }
    // "Bright, but in a good way"
    if let Some(n) = all.iter().position(|t| run(&t.words, "good way")) {
        let liked = |a: &Ask| a.thought + 1 == n || a.thought == n;
        out.fine.extend(out.asks.iter().filter(|a| liked(a)).cloned());
        out.keep.extend(out.asks.iter().filter(|a| liked(a)).map(|a| a.name.to_string()));
        out.asks.retain(|a| !liked(a));
        out.problems = out.asks.iter().map(|a| a.problem).collect();
        out.content = true;
    }
    out.keep.dedup();
    out.content &= out.problems.is_empty();
    out
}

const NOTES: &str = "note notes nota notas";

/// Where they name one note, or a few: "one note", "some of the bass notes", "the low E", "it booms on the F".
/// The first and last word of it.
pub(crate) fn one_note(c: &[String]) -> Option<(usize, usize)> {
    let is = |i: usize, list: &str| any(c.get(i..i + 1).unwrap_or(&[]), list);
    // "In the key of A", "a flat sound" and "the bass a bit" name no note, so what's around a letter has to fit.
    let letter = |i: usize| {
        let t = c[i].trim_end_matches(|x: char| x.is_ascii_digit());
        let sharp = is(i + 1, "sharp flat") as usize;
        let name = matches!(t, "a" | "b" | "c" | "d" | "e" | "f" | "g" | "ab" | "bb" | "db" | "eb" | "gb");
        let string = is(i + 1 + sharp, "string") as usize;
        let next = i + 1 + sharp + string;
        let goes_on = "note is was isnt doesnt keeps still really just sounds feels gets in on at and when every booms boom booming rings \
            ringing rumbles rumbling sticks stands jumps pokes pops sticking standing jumping poking disappears disappeared got has every hits plays a the too now it its anymore";
        let ends = next == c.len() || is(next, goes_on) && !(t == "a" && is(next, "a the too"));
        let low = i > 0 && is(i - 1, "low bass deep lowest open");
        let lead = if low { i.checked_sub(2) } else { i.checked_sub(1) };
        let led = match lead {
            Some(l) => {
                // "It plays an F", but not "give me a C on bass"
                let plays = l > 0 && is(l, "a an") && is(l - 1, "on plays play hits hit");
                is(l, "the that this every each")
                    || plays
                    || is(l, "on at around hits hit of") && (low || t != "a")
            }
            None => low,
        };
        // "The song is in the key of E", "the end of A"
        let key = lead.is_some_and(|l| is(l, "of") && !low);
        (name && ends && led && !key).then(|| {
            (lead.map_or(0, |l| l + !is(l, "the that this every each") as usize), i + sharp + string)
        })
    };
    // "On that note" can also be a way to go on to something else.
    let saying = |i: usize| i == 2 && run(&c[..3], "on that note");
    let picks = "one single certain that this same particular specific some few couple several lowest another different two three no none una uma une esa essa cette algunas \
        algumas certaines quelques";
    let between = "of the those these low bass bassline deep sub bottom root 808 single particular specific certain little odd loud boomy";
    let noted = |i: usize| {
        // "The bass note", but not "the bass notes"
        let picks = |j: usize| is(j, picks) || !c[i].ends_with('s') && is(j, "the a");
        let from = (0..i).rev().take_while(|j| is(*j + 1, between) || *j + 1 == i).find(|j| picks(*j))?;
        // "On more than one note" and "not just one note"
        let more = from > 0 && is(from - 1, "than not just only") && any(&c[..from], "than not isnt");
        (!more && !saying(i)).then_some((from, i))
    };
    let then = |i: usize| MARKS.iter().any(|m| run(&c[i..c.len().min(i + 4)], m));
    (0..c.len()).find_map(|i| match is(i, NOTES) {
        true => noted(i).or_else(|| then(i).then_some((i, i))),
        false => letter(i),
    })
}

/// "Now the G booms instead", after the A was turned down, is about another note.
pub(crate) fn another_note(c: &[String], before: &str) -> bool {
    let name = |c: &[String]| {
        let (_, to) = one_note(c)?;
        let word = |i: usize| c.get(i).map_or("", |t| t.trim_end_matches(|x: char| x.is_ascii_digit()));
        let to = if word(to) == "string" { to - 1 } else { to };
        Some(match word(to) {
            "flat" => format!("{}b", word(to - 1)),
            "sharp" => format!("{}#", word(to - 1)),
            w => w.into(),
        })
        .filter(|n| n.len() < 3)
    };
    if any(c, "still") {
        return false;
    }
    let was = thoughts(before).iter().find_map(|t| name(&t.words));
    match (name(c), was) {
        (Some(now), Some(was)) => now != was,
        (Some(_), None) => any(c, "now instead"),
        (None, _) => any(c, "another different instead other"),
    }
}

/// Other names for the bass, when it's about a note.
const LOW: &str = "low deep lowest bajo baixo basse 808 bassline";
fn in_the_bass(c: &[String]) -> bool {
    any(c, LOW) || c.iter().any(|t| kind(t).is_some_and(|k| SOUNDS[k.0].2 == "boomy"))
}

/// "One bass note is too loud" and "the low E booms": that note, not all of the bass. After it was turned down, it can
/// also be too quiet. With no problem, it's good news.
fn about_one_note(said: &str, clause: &[String], turned_down: bool) -> Option<Ask> {
    let (from, to) = one_note(clause)?;
    // The rest reads like any other sentence about the bass.
    let mut c: Vec<String> = clause[..from].to_vec();
    let other =
        |t: &String| !any(std::slice::from_ref(t), LOW) && kind(t).is_none_or(|k| first_name(k.0) == "boomy");
    c.extend(clause[from..to].iter().filter(|t| (t.len() > 2 || *t == "no") && other(t)).cloned());
    let elsewhere = |t: &String| any(std::slice::from_ref(t), "bajo baixo basse 808 bassline");
    let rest: Vec<String> =
        clause[to + 1..].iter().map(|t| if elsewhere(t) { "bass".into() } else { t.clone() }).collect();
    // "That note went too far" is about the change.
    if !(turned_down || in_the_bass(clause)) || run(&rest, "too far") {
        return None;
    }
    // "One note on the piano" is for the mix. "Louder than the guitar" and "covers the vocal" only say how loud.
    let over =
        |t: &String| t == "than" || any(std::slice::from_ref(t), COVERS) || t == "masking" || t == "masks";
    let covers = rest.iter().position(over);
    let than = covers.unwrap_or(rest.len());
    let player = |t: &String| plays(t) && t != "bassline";
    if clause[..to].iter().chain(&rest[..than]).any(player) {
        return None;
    }
    let at = c.len();
    c.push("bass".into());
    c.extend(rest[..than].iter().cloned());
    // "One bass note is distorted" is about something else.
    let else_wrong = |t: &String| {
        kind(t).is_some_and(|k| {
            SOUNDS[k.0].1 != Part
                && k.1 != "poke"
                && ![SOUNDS[k.0].2, SOUNDS[k.0].3].iter().any(|p| ["boomy", "loud"].contains(p))
        })
    };
    if c.iter().any(else_wrong) {
        return None;
    }
    let ways: Vec<Way> = (c.iter().enumerate())
        .filter_map(|(i, t)| kind(t).map(|k| (i, k)).filter(|(_, k)| SOUNDS[k.0].2 == "boomy"))
        .map(|(i, k)| way(&c, i, SOUNDS[k.0].1, false, false))
        .collect();
    let outs = "jump jumps jumping stick sticks sticking stand stands standing poke pokes poking pop pops popping leap leaps ring rings";
    let evener = "consistent even evened";
    let out = c.windows(2).any(|w| any(&w[..1], outs) && w[1] == "out")
        || covers.is_some() && !any(&rest, "quieter")
        || any(&c[..at], evener)
        || any(&c, "rumbles rumbling")
        || any(&c, "rings ringing resonates resonating resonance overpowers dominates")
        // "Take a bit more off that note"
        || run(&c, "more off");
    let not = any(&c, NOT);
    let cut = !out && any(&c, "cut took taken off out") && (run(&c, "too much") || run(&c, "too far"));
    let louder = any(&c, "louder") && covers.is_none() && any(&c, "liked loved preferred");
    let problem = match () {
        _ if turned_down && (cut || louder) => "lost-note",
        // "You didn't turn it down enough"
        _ if not && run(&c, "down enough") => "one-note",
        // "It sticks out less", "it isn't as loud"
        _ if out && any(&c, "less")
            || not && (out || run(&c, "as loud") || run(&c, "as boomy") || any(&c, "rumble boom")) =>
        {
            ""
        }
        // "The low E rumbles nicely"
        _ if !not && any(&c, "nicely") => "",
        // "That note is gone" and "I don't hear it anymore" can be good news.
        _ if turned_down
            && (any(&c, "gone disappeared vanished") || any(&c, "hear") && any(&c, "cant dont")) =>
        {
            return None
        }
        _ if ways.contains(&Way::Fine) => return None,
        _ if ways.contains(&Way::Over) || out => "one-note",
        _ if ways.contains(&Way::Under) && turned_down => "lost-note",
        _ => return None,
    };
    let less = c.windows(2).any(|w| w[0] == "less" && is_fault(&w[1]));
    Some(Ask {
        size: size_of(&c, at),
        less,
        said: own_words(said, &clause[from..=to]),
        ..ask(problem, "note")
    })
}

/// A part of the song they named.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Spot {
    /// Ready for `--at`. Empty when they only gave it a name, such as "the chorus".
    pub at: Vec<String>,
    /// How they put it.
    pub said: String,
}

/// What stands for a time or a section while a sentence is read, so it isn't cut up at the colon.
const MARKS: [&str; 6] = [
    "in that moment",
    "at that moment",
    "in this moment",
    "at this moment",
    "in these moments",
    "at these moments",
];

/// Takes the times and section numbers out of a message, and says which mark stands for which.
fn spots(said: &str) -> (String, Vec<(&'static str, Spot)>) {
    let low = said.to_lowercase();
    // Lowercase takes more room in a few alphabets. Then the places wouldn't fit.
    let longer = said.chars().any(|c| c.to_lowercase().map(char::len_utf8).sum::<usize>() != c.len_utf8());
    if longer || !low.contains(|c: char| c.is_ascii_digit()) && !low.contains("section") {
        return (said.into(), vec![]);
    }
    // Words and numbers, with where they stand. "0:42.5" is one of them.
    let mut tokens: Vec<(usize, usize)> = Vec::new();
    let mut from = None;
    for (i, c) in low.char_indices().chain([(low.len(), ' ')]) {
        let digit = low[i..].chars().nth(1).is_some_and(|d| d.is_ascii_digit());
        let inside = c.is_alphanumeric() || from.is_some() && [':', '.'].contains(&c) && digit;
        match from {
            None if inside => from = Some(i),
            Some(f) if !inside => {
                tokens.push((f, i));
                from = None;
            }
            _ => {}
        }
    }
    let word = |i: usize| tokens.get(i).map_or("", |t| &low[t.0..t.1]);
    let is = |i: usize, list: &str| list.split_whitespace().any(|l| l == word(i));
    let gap = |i: usize| match (tokens.get(i), tokens.get(i + 1)) {
        (Some(a), Some(b)) => low[a.1..b.0].trim(),
        _ => "",
    };
    let time = |i: usize| {
        let word = word(i).trim_end_matches("ish");
        let (m, s) = word.split_once(':')?;
        let minutes = (1..3).contains(&m.len()) && m.bytes().all(|b| b.is_ascii_digit());
        let good = minutes && s.split('.').next()?.len() == 2 && s.parse::<f64>().is_ok_and(|s| s < 60.0);
        good.then(|| word.to_string())
    };
    let number = |i: usize| {
        const NAMES: &str = "one two three four five six seven eight nine ten";
        let named = NAMES.split(' ').position(|n| n == word(i)).map(|n| n + 1);
        named.or_else(|| word(i).parse().ok().filter(|n| (1..100).contains(n))).map(|n| n.to_string())
    };
    // One end of a part: what it's called, whether it's a time, and the token after it.
    let point = |i: usize, bare: bool| {
        if let Some(t) = time(i) {
            return Some((t, true, i + 1));
        }
        let section =
            is(i, "section sections") || is(i, "part parts") && !word(i + 1).starts_with(char::is_alphabetic);
        match section {
            true => Some((number(i + 1)?, false, i + 2)),
            false if bare => Some((number(i)?, false, i + 1)),
            false => None,
        }
    };
    let clock = |s: f64| format!("{}:{:02}", s as usize / 60, s as usize % 60);
    let mut out = String::new();
    let mut found: Vec<(&'static str, Spot)> = Vec::new();
    let mut marks = MARKS.iter().filter(|m| !low.contains(**m));
    let (mut i, mut done) = (0, 0);
    while i < tokens.len() {
        let Some(first) = point(i, false) else {
            i += 1;
            continue;
        };
        // "It's 3:20 long" and "a 2:30 song" aren't about a place.
        let length = is(first.2, "long am pm song track version mix master minutes")
            || i > 0 && is(i - 1, "a an lasts runs");
        if length && first.1 {
            i = first.2;
            continue;
        }
        let between = i > 0 && is(i - 1, "between entre");
        let mut at: Vec<String> = Vec::new();
        let mut open = false;
        let mut here = Some(first);
        let mut end = i;
        let mut start = i;
        while let Some((name, timed, next)) = here {
            let joined = ["-", "\u{2013}", "\u{2014}"].contains(&gap(next - 1));
            let to = if joined { next } else { next + 1 + (is(next, "up") && is(next + 1, "to")) as usize };
            let joined = joined
                || is(next, "to until till til through thru a à até")
                || between && is(next, "and y et e");
            let other = joined.then(|| point(to, !timed)).flatten().filter(|o| o.1 == timed);
            if let Some((until, _, after)) = other {
                at.push(format!("{name}-{until}"));
                end = after;
            } else if start > 0 && is(start - 1, "until till til before") && timed {
                at.push(format!("0:00-{name}"));
                end = next;
            } else if start > 0 && is(start - 1, "after since before until till")
                || is(next, "on onwards onward")
            {
                // Where it stops isn't said.
                (open, end) = (true, next + is(next, "on onwards onward") as usize);
            } else if timed {
                let s: f64 = name.split(':').fold(0.0, |sum, n| sum * 60.0 + n.parse::<f64>().unwrap_or(0.0));
                at.push(format!("{}-{}", clock((s - 1.0).max(0.0)), clock(s + 3.0)));
                end = next;
            } else {
                at.push(name);
                end = next;
            }
            // "At 0:42 and at 1:30"
            let mut more = end;
            while is(more, "and y et e also again at around in from") {
                more += 1;
            }
            let listed = more > end || [",", "&", "+"].contains(&gap(end - 1));
            here = if listed { point(more, !timed) } else { None };
            start = more;
        }
        const LEAD: &str = "at around near about from between in during for roughly after since before until till til to by en desde entre vers \
            hacia em ab de the";
        let mut lead = i;
        while lead > 0 && is(lead - 1, LEAD) && gap(lead - 1).is_empty() && lead + 3 > i {
            lead -= 1;
        }
        // "The bit from 2:10 to 2:40"
        if lead > 1 && is(lead - 1, "part bit section area stretch") && is(lead - 2, "the that this") {
            lead -= 2;
        }
        // "The 0:42 part" goes as a whole, but "make the 0:42" leaves nothing out either.
        while is(end, "part mark bit area") && gap(end - 1).is_empty() {
            end += 1;
        }
        let (a, b) = (tokens[lead].0.max(done), tokens[end - 1].1);
        let Some(mark) = marks.next() else { break };
        out.push_str(&said[done..a]);
        out.push_str(mark);
        // "Section 2's too bright"
        let is = ["'s ", "\u{2019}s "].iter().find(|s| said[b..].starts_with(**s));
        out.push_str(is.map_or("", |_| " is"));
        done = b + is.map_or(0, |s| s.len() - 1);
        let at = if open { vec![] } else { at };
        found.push((*mark, Spot { at, said: said[a..b].trim().to_string() }));
        i = end;
    }
    out.push_str(&said[done..]);
    (out, found)
}

/// All of the song but the part that was changed.
pub(crate) const REST: &str = "the rest of the song";
/// "In the second verse" and "the chorus is harsh" say where, but not when that is.
fn named_part(c: &[String]) -> Option<String> {
    let is = |i: usize, list: &str| any(c.get(i..i + 1).unwrap_or(&[]), list);
    let part = |i: &usize| {
        let i = *i;
        let sung = is(i, "chorus choruses verse verses bridge intro outro refrain estribillo estrofa refrao estrofe couplet");
        let order = "first second third fourth last final 1st 2nd 3rd 4th";
        let lead = "the a my this that in during every each both other next whole entire el la los las na no nas le les du au dans un une um \
            uma da do o";
        let led = i > 0 && (is(i - 1, lead) || is(i - 1, order));
        let drop = is(i, "drop drops hook breakdown solo coda interlude ending beginning") && led;
        let ends = is(i, "start end") && i > 1 && is(i - 1, "the") && is(i - 2, "at near toward towards by");
        let piece = is(i, "half third minute minutes part parts section sections bit bits")
            && i > 0
            && (is(i - 1, order) || is(i - 1, "quiet quieter soft softer calm"));
        // "Two parts are too bright", "section B"
        let few = is(i, "parts sections moments spots places")
            && i > 0
            && is(i - 1, "two three some few certain couple several many");
        let letter = |j: usize| {
            is(j, "b c d e f")
                || is(j, "a") && (j + 1 == c.len() || is(j + 1, "is was sounds feels") || j < i)
        };
        let lettered = is(i, "section part") && (letter(i + 1) || i > 0 && letter(i - 1));
        // "Drop the bass", "drop in level", "at the end of the day"
        let other = is(i, "drop drops") && is(i + 1, "in of the off")
            || run(&c[i..], "of the day")
            || is(i, "hook") && is(i + 1, "me it up");
        let says = i > 0 || is(i + 1, "is are sounds feels gets has needs isnt too");
        !other && says && (sung || drop || ends || piece || few || lettered)
    };
    if run(c, "rest of the song")
        || run(c, "rest of the track")
        || run(c, "everywhere else")
        || any(c, "elsewhere")
    {
        return Some(REST.into());
    }
    // "Harsher than the verse" is about another part.
    let than =
        c.iter().position(|t| ["than", "like", "as", "compared"].contains(&t.as_str())).unwrap_or(c.len());
    let at = (0..than).find(part)?;
    const COUNTS: &str = "every each both two three some few certain couple several many";
    const NAMES: &str =
        "first second third fourth last final 1st 2nd 3rd 4th pre next other quiet quieter soft softer calm";
    let letter = is(at, "section part") && at > 0 && is(at - 1, "a b c d e f");
    let from = (0..at).rev().take_while(|j| is(*j, NAMES) || is(*j, COUNTS) || letter && *j + 1 == at).last();
    let own = is(from.unwrap_or(at), "every each both some certain several many")
        || is(at, "estribillo estrofa refrao estrofe couplet");
    let upto = at + (is(at, "section part") && is(at + 1, "a b c d e f")) as usize;
    let name = c[from.unwrap_or(at)..=upto].join(" ");
    Some(if own { name } else { format!("the {name}") })
}

/// Which part of the song each thought is about, for the ones that say.
pub(crate) fn places(said: &str, all: &[Thought]) -> Vec<Option<Spot>> {
    let known = spots(said).1;
    let own = |t: &Thought| {
        let marked = known.iter().find(|(m, _)| run(&t.words, m)).map(|k| k.1.clone());
        marked.or_else(|| named_part(&t.words).map(|said| Spot { at: vec![], said }))
    };
    let mut out: Vec<Option<Spot>> = all.iter().map(own).collect();
    let says = |t: &Thought| t.words.iter().any(|w| sound(w));
    for n in 0..all.len() {
        let c = &all[n].words;
        // "Harsh and dull at 0:42" is about both. "It's thin, and harsh at 0:42" may not be.
        let same = |m: &usize| {
            let first = all[*m].words.first();
            !all[*m].but
                && first
                    .is_some_and(|t| sound(t) || any(std::slice::from_ref(t), "too a bit very so really way"))
        };
        let next = Some(n + 1).filter(|m| *m < all.len() && same(m) && out[*m].is_some() && says(&all[*m]));
        if let (true, None, Some(m)) = (says(&all[n]), &out[n], next) {
            out[n] = out[m].clone();
        }
        // "It's harsh. From 0:42 to 0:50" and "at 0:42, the guitars are harsh"
        let alone = c.len() < 6 && !any(c, IS) && !any(c, PRAISE) && !any(c, "its thats sounds keep leave");
        if says(&all[n]) || out[n].is_none() || !alone {
            continue;
        }
        let near = [n.checked_sub(1), Some(n + 1)].into_iter().flatten();
        if let Some(m) = near.filter(|m| *m < all.len()).find(|m| out[*m].is_none() && says(&all[*m])) {
            out[m] = out[n].clone();
        }
    }
    out
}

/// Puts their own words back where a mark stood.
pub(crate) fn unmarked(said: &str, text: &str) -> String {
    spots(said).1.iter().fold(text.to_string(), |t, (mark, spot)| t.replace(mark, &spot.said.to_lowercase()))
}

/// The words without a mark, for a reply such as "a bit more at 1:10".
pub(crate) fn without_mark(c: &[String]) -> Vec<String> {
    let at = MARKS.iter().find_map(|m| (0..c.len()).find(|i| run(&c[*i..c.len().min(i + 3)], m)));
    at.map_or(c.to_vec(), |i| [&c[..i], &c[i + 3..]].concat())
}

/// "The whole song is still harsh"
pub(crate) fn everywhere(c: &[String]) -> bool {
    named_part(c).is_none()
        && (any(c, "whole entire overall throughout everywhere everything toda todo toute partout")
            || run(c, "all over")
            || run(c, "all the way"))
}

fn ask(problem: Problem, name: &'static str) -> Ask {
    Ask {
        problem,
        name,
        size: None,
        less: false,
        compares: false,
        highs: false,
        bare: false,
        thought: 0,
        said: String::new(),
    }
}

impl Heard {
    fn push(&mut self, ask: Ask) {
        self.read.push(ask.thought);
        match self.asks.iter_mut().find(|a| a.problem == ask.problem) {
            Some(a) => a.size = a.size.or(ask.size),
            None => {
                self.problems.push(ask.problem);
                self.asks.push(ask);
            }
        }
    }
}

const IS: &str = "is are was were feels sounds sits feel sit swell esta quedo quedaron estan est sont ta ficou estao just works";
/// Words that are about the last change, so the sentence is a reply.
pub(crate) const REPLY: &str = "better closer helped there improved nice good great mejor mieux melhor";

const FEARED: [&str; 14] = [
    "was worried",
    "were worried",
    "was afraid",
    "were afraid",
    "was scared",
    "was expecting",
    "feared",
    "expected",
    "thought it would",
    "thought itd",
    "thought it might",
    "thought this would",
    "pensaba que",
    "achei que",
];

/// A sound the way they put it, with what's right before it: "too much bass", "make it darker".
fn put(said: &str, clause: &[String], i: usize) -> String {
    let lead =
        "more less too not no way much so very really enough make it the of a bit little make want isnt";
    let ahead = clause[..i].iter().rev().take(4).take_while(|t| any(std::slice::from_ref(t), lead)).count();
    let from = (i - ahead..i).find(|j| !any(&clause[*j..=*j], "it the of a")).unwrap_or(i);
    own_words(said, &clause[from..=i])
}

/// Says "low end" again if that's how they put it.
fn own_words(said: &str, tokens: &[String]) -> String {
    let low = said.to_lowercase();
    let own = |t: &String| {
        let bare = t.strip_suffix('s').filter(|b| low.contains(&format!("{b}'s"))).unwrap_or(t);
        ONE_WORD
            .iter()
            .find(|(two, one)| t == one && low.contains(two))
            .map_or(bare.into(), |o| o.0.to_string())
    };
    tokens.iter().map(own).collect::<Vec<_>>().join(" ")
}

/// "Please keep that", "don't touch it", "n'y touche pas"
fn keeps_that(clause: &[String]) -> bool {
    let ways = [
        "dont touch",
        "dont change",
        "dont lose",
        "dont mess with",
        "leave",
        "keep",
        "protect",
        "no lo toques",
        "no la toques",
        "no toques",
        "dejala",
        "dejalo",
        "no lo cambies",
        "ny touche",
        "touche pas",
        "touchez pas",
        "garde",
        "gardez",
        "laisse",
        "nao mexe",
        "nao mexa",
        "nao toca",
        "deixa",
        "mantem",
    ];
    let end = "it that this them those these asi igual ca comme pas plus nisso nela nele isso assim como exactly the way is as please like there now a thing alone";
    ways.iter().any(|w| {
        let len = w.split(' ').count();
        (0..clause.len()).any(|i| {
            run(clause.get(i..i + len).unwrap_or(&[]), w)
                && clause[i + len..].iter().all(|t| any(std::slice::from_ref(t), end))
                // "Leave" and "keep" on their own could be about anything.
                && (i + len < clause.len() || !["leave", "keep", "garde", "laisse", "deixa"].contains(w))
        })
    })
}

/// What they like when it isn't a sound word: "love the energy", "the groove is perfect".
fn liked(clause: &[String]) -> Option<String> {
    if any(clause, NOT) {
        return None;
    }
    let after = clause.iter().position(|t| {
        any(std::slice::from_ref(t), "love loving jadore jaime encanta gusta gostei adorei amo adoro")
    });
    let great = clause.iter().position(|t| {
        any(std::slice::from_ref(t), "great killer amazing perfect gorgeous lovely beautiful sick")
    });
    let is = clause.iter().position(|t| any(std::slice::from_ref(t), IS));
    let found = match (after, great, is) {
        (Some(i), ..) => noun(&clause[i + 1..]),
        (None, Some(g), Some(i)) if i < g => noun(&clause[..i]),
        (None, Some(g), None) if clause.len() <= g + 3 => noun(&clause[g + 1..]),
        _ => vec![],
    };
    let empty = "job work song start stuff thanks now overall everything mix master one whole thing sound track so far";
    (!found.is_empty() && !any(&found, empty)).then(|| found.join(" "))
}

/// A doubled or dropped double letter, one letter too many or two swapped, or one letter off a long
/// word. Anything looser would read "could" as "cold" and "thing" as "thin".
fn misspelled(name: &str, token: &str) -> bool {
    if name.chars().next() != token.chars().next() {
        return false;
    }
    let token = &match token.strip_suffix("iness") {
        Some(t) => format!("{t}y"),
        None => token.strip_suffix("ness").unwrap_or(token).to_string(),
    };
    if name == token {
        return true;
    }
    let plain = |w: &str| {
        let mut c: Vec<char> = w.chars().collect();
        c.dedup();
        c.into_iter().collect::<String>().replace("ey", "y")
    };
    let (n, t): (Vec<char>, Vec<char>) = (name.chars().collect(), token.chars().collect());
    let extra = n.len() >= 5
        && t.len() == n.len() + 1
        && t[0] == n[0]
        && !token.ends_with('s')
        && typos(name, token) == 1;
    let swapped = n.len() >= 5
        && n.len() == t.len()
        && token != "quite"
        && (1..n.len()).any(|i| {
            n[i - 1] == t[i]
                && n[i] == t[i - 1]
                && n[i] != t[i]
                && n[..i - 1] == t[..i - 1]
                && n[i + 1..] == t[i + 1..]
        });
    let long = n.len().min(t.len()) >= 7;
    t.len() >= 5 && (plain(name) == plain(token) || extra || swapped || long && typos(name, token) == 1)
}

/// Whether a part is only a place here, as in "in the middle" or "up top".
fn placed(clause: &[String], i: usize) -> bool {
    let place = ["middle", "center", "centre", "top", "bottom"].contains(&clause[i].as_str());
    let before = |n: usize| i.checked_sub(n).map_or("", |j| clause[j].as_str());
    place
        && (before(1) == "up" || (["in", "at"].contains(&before(2)) && before(1) == "the"))
        && !any(clause, "enough nothing no missing hole empty stuck everything more little lot")
}

/// Whether an adjective is about something else than the sound: "a cold barn", "a heavier story", "the crowd
/// went quiet".
fn about_another(clause: &[String], i: usize) -> bool {
    const TONE: &str =
        "tone sounding sounds mess vibe texture character quality color colour feel thing things stuff mush \
        crap shit garbage frequencies thud ring ringing build buildup response image picture field";
    let is = |j: usize, list: &str| clause.get(j).is_some_and(|t| any(std::slice::from_ref(t), list));
    let strange = |j: usize| {
        clause.get(j).is_some_and(|t| {
            !known(t) && !common(t) && !any(std::slice::from_ref(t), TONE) && !t.ends_with("ly")
        })
    };
    let before = |n: usize, list: &str| i >= n && is(i - n, list);
    let article = "a an the that this some his her their our my";
    let named = before(1, article) || before(1, "very really more") && before(2, article);
    let next = i + 1 + is(i + 1, "little old red big") as usize;
    named && strange(next) || before(1, "goes went go going turns turned") && i >= 2 && strange(i - 2)
}

/// "A louder singer", "the lead has to be louder", "bring the voice out", but not "the voice is louder than the band".
fn wants_the_voice_up(c: &[String], i: usize) -> bool {
    let than = c.iter().position(|t| t == "than").unwrap_or(c.len());
    let voice = |t: &String| any(std::slice::from_ref(t), SINGER);
    if !voice(&c[i]) || i > than || c[..than].iter().any(|t| plays(t) && !voice(t)) {
        return false;
    }
    let louder = any(&c[..than], "louder higher closer");
    let bring = any(&c[..i], "bring get pull push let move") && any(&c[i + 1..], "out closer forward");
    // "La voz más adelante", "a voz mais na frente", "la voix plus devant"
    let in_front =
        ["mas adelante", "mas al frente", "mais na frente", "mais a frente", "plus devant", "plus en avant"];
    let bring = bring || in_front.iter().any(|f| run(&c[i + 1..], f));
    let has_to = ["has to", "have to", "must", "deserves to", "ought to"].iter().any(|h| run(&c[..than], h));
    let states =
        "is are was were sounds feels seems got gotten became gets now its theyre esta ta est ya ja deja";
    let other = "too less quieter back down why wheres anymore so";
    (louder || bring) && (has_to || !any(c, states)) && !any(c, NOT) && !any(c, other)
}

/// "I like the extra low end", "the added punch works": what we added, and they're happy with it.
fn likes_the_extra(c: &[String], i: usize) -> bool {
    let is = |i: usize, list: &str| any(c.get(i..i + 1).unwrap_or(&[]), list);
    let Some(at) = c[..i].iter().rposition(|t| any(std::slice::from_ref(t), "extra added more")) else {
        return false;
    };
    let ours = at > 0 && is(at - 1, "the that this all your") && c[at + 1..i].iter().all(|t| !sound(t));
    let likes = "like likes liked love loves loved loving liking dig digging enjoy enjoying enjoyed appreciate into adore";
    let works = "great good nice perfect lovely fine solid cool awesome amazing beautiful gorgeous works working work helps helped help suits fits rocks";
    let wish = any(c, "would id could should if want need needs please back too");
    ours && !wish && !any(c, NOT) && (any(&c[..at], likes) || any(&c[i + 1..], works))
}

/// "I wouldn't cut the bass", "I didn't say add bass", "why tame the highs": what not to do, so nothing to do.
fn told_not_to(c: &[String], i: usize) -> bool {
    let is = |t: &String, list: &str| any(std::slice::from_ref(t), list);
    // "The bass shouldn't come up"
    let after = &c[i + 1..];
    if any(&after[..after.len().min(1)], NOT) && any(after, "come go") && any(after, "up down back") {
        return true;
    }
    let Some(no) = c[..i].iter().position(|t| is(t, NOT) || is(t, "why neednt")) else { return false };
    let so_much = any(c, "so that this") && any(c, "much");
    let away = any(c, "down off out away back");
    let lowers = c[no + 1..i]
        .iter()
        .any(|t| is(t, EASE) || is(t, "lose remove") || away && is(t, "take pull turn dial tone bring back"));
    let raises = c[no + 1..i].iter().any(|t| is(t, RAISE) || is(t, "give bring turn push"));
    // "Why not cut the bass?" and "why don't we add some air?" ask for it.
    let asks = c[no] == "why" && c.get(no + 1).is_some_and(|t| is(t, NOT) || is(t, "cant"));
    // "I didn't ask for more bass" is too much of it.
    let unasked = any(c, "ask asked asking");
    let free = holds_nothing_back(&c[..i]);
    (lowers || raises && !so_much && !unasked) && !free && !asks && !any(c, "too enough")
}

/// "The highs need to come back up", "the bass could come down": whether it has to go up.
fn has_to_go(c: &[String], i: usize) -> Option<bool> {
    let is = |t: &String, list: &str| any(std::slice::from_ref(t), list);
    let after = &c[(i + 1).min(c.len())..];
    let to = after
        .iter()
        .take_while(|t| is(t, "need needs to should could must can would has have be a bit little"))
        .count();
    let verb = after.get(to).filter(|_| (to > 0 || any(&c[..i], "let lets")) && !any(c, NOT))?;
    let way: Vec<String> =
        after[to + 1..].iter().take_while(|t| is(t, "back up down off")).cloned().collect();
    match () {
        _ if is(verb, "cut cutting lowered reduced reducing") => Some(false),
        _ if is(verb, "raised raising boosted boosting") => Some(true),
        _ if is(verb, "back") => any(&way, "down off").then_some(false),
        _ if !is(verb, "come go ease calm settle drop") => None,
        _ if any(&way, "down off") => Some(false),
        _ if any(&way, "up") => Some(true),
        _ if any(&way, "back") && !is(verb, "go") => Some(is(verb, "come")),
        _ => None,
    }
}

/// "Don't hold back on the bass" asks for plenty.
fn holds_nothing_back(c: &[String]) -> bool {
    ["dont hold back", "dont be shy", "dont be afraid of"].iter().any(|w| run(c, w))
}

/// "You cut too much bass", "the highs went down too much"
fn cut_too_much(c: &[String]) -> bool {
    let Some(at) = (1..c.len()).find(|i| c[*i] == "much" && c[*i - 1] == "too") else { return false };
    let ahead = &c[..at - 1];
    let down = any(ahead, "turned went came brought pulled rolled dialed") && any(ahead, "down back");
    let cut = ahead.last().is_some_and(|t| t == "cut") || any(ahead, "cut") && any(ahead, "you we i it");
    (any(ahead, "lost lowered reduced removed took") || down || cut)
        && !any(ahead, NOT)
        && !any(ahead, "its thats still")
}

/// "I want more bass", "raise the highs", "throw in some air": what asks for it is right before the word.
fn asked_for(c: &[String], i: usize) -> bool {
    let is = |i: usize, list: &str| c.get(i).is_some_and(|t| any(std::slice::from_ref(t), list));
    if let Some(up) = has_to_go(c, i) {
        return up;
    }
    if cut_too_much(c)
        || holds_nothing_back(&c[..i])
        || is(i.wrapping_sub(1), "less") && is(i.wrapping_sub(2), "cut reduce lower take")
    {
        return true;
    }
    let at = c[..i]
        .iter()
        .rposition(|t| !any(std::slice::from_ref(t), "the some of a bit little my in up back"))
        .unwrap_or(i);
    // "Highs up a bit"
    if is(i + 1, "up")
        && c[..i].iter().all(|t| any(std::slice::from_ref(t), "and also then but so the"))
        && !any(c, "too turned down")
    {
        return true;
    }
    let some = c[at..i].iter().any(|t| t == "some");
    let up = c[at..i].iter().any(|t| t == "up") || is(i + 1, "up") || is(i + 1, "back") && is(i + 2, "up");
    // "There's more bass now" says what they hear.
    let tells =
        any(&c[..at], "theres there has have got with hear hearing") && !any(&c[..at], "should could id");
    // "Cut the extra bass", "cut some more bass" and "the extra bass" don't ask for it. "Less of that, more bass" does.
    let since = c[..at].iter().rposition(|t| sound(t)).map_or(0, |s| s + 1);
    let lowers =
        c[since..at].iter().rposition(|t| any(std::slice::from_ref(t), LOWERS)).map(|l| since + l + 1);
    // "I'd like the extra bass back"
    let again = is(i + 1, "back") && any(&c[..at], "like want give bring put get need");
    let extra = is(at, "extra")
        && lowers.is_none()
        && (again || !is(at.wrapping_sub(1), "the that this all your those these"));
    let more = is(at, "more")
        && lowers
            .is_none_or(|l| c[l..at].iter().any(|t| !any(std::slice::from_ref(t), "a bit little some even")));
    let more = (more || extra) && !up && !tells
        || is(at, RAISE)
        || is(at, "turn bring push") && up
        || is(at, "missing lacks lacking")
        || is(at, "enough") && any(&c[at.saturating_sub(3)..at], "not isnt arent")
        || some && (is(at, "throw put gimme") || is(at, "me us") && is(at.wrapping_sub(1), "give get"));
    let not = if is(at, "enough") { at.saturating_sub(3) } else { i };
    more && !any(&c[..not], NOT) && !any(&c[..i], "who you why") && !any(c, "than too")
}

/// "Tone the highs down", "ease up on the punch", "not as much warmth": they want less of it.
fn eased_off(c: &[String], i: usize) -> bool {
    let is = |i: usize, list: &str| any(c.get(i..i + 1).unwrap_or(&[]), list);
    if let Some(up) = has_to_go(c, i) {
        return !up;
    }
    let between = "the some of a bit little touch my it on up back off down easy easier lighter gentler as much out away extra that this";
    // "The punch should be softer", "make the warmth more subtle", "hold back on the highs"
    let after = &c[(i + 1).min(c.len())..];
    if !any(c, NOT)
        && (0..after.len()).any(|j| is_softer(after, j))
        && any(c, "should could make need needs want can please")
        && !after.iter().any(|t| sound(t) && !any(std::slice::from_ref(t), SOFTER))
    {
        return true;
    }
    // "Highs down a bit". "Bass down highs up" is two wishes, and nothing says where the first one ends.
    if is(i + 1, "down")
        && !c[i + 1..].iter().any(|t| sound(t))
        && c[..i].iter().all(|t| any(std::slice::from_ref(t), "and also then but so the"))
    {
        return true;
    }
    let Some(at) = c[..i].iter().rposition(|t| !any(std::slice::from_ref(t), between)) else {
        // "Back off the highs"
        return is(0, "back") && is(1, "off") && c.len() > 2;
    };
    // "Ease that back, the air feels lacking" without the comma eases the last change.
    if (at + 1..i).any(|j| is(j, "that this") && is(j + 1, "back down off")) {
        return false;
    }
    let way = |list: &str| any(&c[at + 1..i], list) || any(&c[i + 1..c.len().min(i + 3)], list);
    let down = is(at, "tone take turn dial pull scale knock roll ease drop") && way("down back off")
        || is(at, "bring") && way("down")
        || is(at, "ease let lighten") && way("up")
        || is(at, "go take") && way("easy easier lighter gentler")
        || is(at, EASE)
        || is(at, "remove rid")
        // "Lose some bass" asks for less, and "we lose some bass there" is a loss.
        || is(at, "lose")
            && (at == 0 || !is(at - 1, "you we i it they he she will ill youll well") || any(&c[..at], "can could should"))
        // "Yeah, back off the bass"
        || (at + 1..i).any(|j| is(j, "back") && is(j + 1, "off"))
        || is(at, "lay") && way("off")
        || is(at, "hold") && way("back")
        || is(at, "take") && way("out away");
    // "Turn the highs back up"
    let raised = way("up") && !is(at, "ease let lighten");
    let much = is(at, "not") && is(at + 1, "as so") && is(at + 2, "much") && !any(&c[i..], "as");
    let much = much && c[..at].iter().all(|t| any(std::slice::from_ref(t), "and also then but so please"));
    let ahead = &c[..at];
    let asks = ["can you", "could you", "would you", "will you"].iter().any(|a| run(ahead, a));
    let theirs = any(ahead, "someone somebody who why") || any(ahead, "you") && !asks;
    (much || down && !raised && !theirs && !any(ahead, NOT)) && !any(c, "too than enough")
}

/// Whether they say what they're after.
pub(crate) fn chasing(clause: &[String]) -> bool {
    const AFTER: [&str; 20] = [
        "want it",
        "wanted it",
        "want this",
        "i want",
        "i wanted",
        "it to be",
        "one to be",
        "should be",
        "should feel",
        "im after",
        "after is",
        "going for",
        "looking for",
        "chasing",
        "id love",
        "quiero",
        "busco",
        "je veux",
        "je cherche",
        "quero",
    ];
    AFTER.iter().any(|w| run(clause, w))
}

/// What too little of a sound is called: "dull" for the highs.
pub(crate) fn too_little(name: &str) -> Problem {
    kind(name).map_or("", |k| SOUNDS[k.0].3)
}

/// What too much of a sound is called: "muddy" for warm.
pub(crate) fn too_much_of(name: &str) -> Problem {
    kind(name).map(|k| SOUNDS[k.0].2).filter(|p| !p.is_empty()).unwrap_or("-")
}

/// Whether they say it isn't so.
pub(crate) fn negated(clause: &[String]) -> bool {
    any(clause, NOT) || any(clause, "nor neither lacks lacking lack missing misses")
}

/// Whether they say they liked it that way, as in "I liked it dark", or want it back.
fn liked_it(clause: &[String]) -> bool {
    let liked = "liked loved preferred miss missed enjoyed gustaba encantaba extrano aimais adorais preferais gostava adorava preferia";
    let was = ["when it was", "cuando era", "cuando estaba", "quand cetait", "quando era", "quando estava"];
    let nicer = "nicer nice better good prefer like love mejor mieux melhor";
    let back = any(clause, "back")
        && any(clause, "bring put want give get need")
        && !any(clause, "down no wouldnt shouldnt doesnt");
    (any(clause, liked) || was.iter().any(|w| run(clause, w)) && any(clause, nicer) || back)
        && !any(clause, "before until now than not never didnt dont would id too far")
}

/// Whether a word for something good is all they said about it.
fn nice(clause: &[String], i: usize, name: &str, compares: bool) -> bool {
    let good = "spread spacious warm full rich lush crisp shiny clear smooth tight calido chaud quente";
    let hedged = any(clause, "too trop demasiado demais very really so just kinda kind sort almost overall");
    let strange = clause.iter().any(|t| !known(t) && !common(t));
    any(&[name.into()], good)
        && !strange
        && !compares
        && !hedged
        && sizes(clause).is_empty()
        && !any(&clause[..i], CALM)
        && !any(&clause[..i], NOT)
}

/// "The words are hard to make out"
pub(crate) fn unheard(clause: &[String]) -> bool {
    let ways = [
        "hard to hear",
        "hard to make out",
        "barely hear",
        "hardly hear",
        "cant hear",
        "cant make out",
        "barely audible",
        "no se oye",
        "no se escucha",
        "no se oyen",
        "no oigo",
        "no escucho",
        "nentends plus",
        "nentend plus",
        "nentends pas",
        "nentend pas",
        "entend plus",
        "entend pas",
        "nao da pra ouvir",
        "nao ouco",
        "nao escuto",
        "nao se ouve",
    ];
    ways.iter().any(|w| run(clause, w))
}

/// Whether a word says something about the sound, or about working on it.
fn known(t: &str) -> bool {
    thread_local!(static SEEN: RefCell<HashMap<String, bool>> = RefCell::default());
    if let Some(k) = SEEN.with_borrow(|s| s.get(t).copied()) {
        return k;
    }
    let lists = [
        NOT, WISH, GONE, SINGER, DRUMS, HUGE, COVERS, PIECES, SINKS, SETTLE, STEADY, PRAISE, CALM, OTHERS,
        MIX_WORK, REPLY,
    ];
    let one = [t.to_string()];
    let found = sound(t) || plays(t) || lists.iter().any(|l| any(&one, l));
    SEEN.with_borrow_mut(|s| s.insert(t.into(), found));
    found
}
/// Whether it's one of the everyday words that turn up in any sentence.
fn common(t: &str) -> bool {
    static ALL: OnceLock<std::collections::HashSet<&str>> = OnceLock::new();
    ALL.get_or_init(|| COMMON.split_whitespace().collect()).contains(t)
        || !crate::phrases::says_something(&[t.to_string()])
        || t.parse::<f64>().is_ok()
}

/// Whether a thought is mostly about something else, even with a sound word in it: "the crowd at the wedding went
/// quiet and my cousin cried".
pub(crate) fn mostly_strange(clause: &[String]) -> bool {
    let sized = sizes(clause);
    let ours = |(i, t): &(usize, &String)| known(t) || sized.iter().any(|s| (s.0..=s.1).contains(i));
    let known = clause.iter().enumerate().filter(ours).count();
    let strange = clause.iter().enumerate().filter(|w| !ours(w) && !common(w.1)).count();
    strange >= 4 && strange > known
}

/// The instrument or voice in some words, if there's one.
pub(crate) fn player(clause: &[String]) -> Option<&String> {
    clause.iter().find(|t| plays(t))
}
/// Whether some words only name an instrument or a voice.
pub(crate) fn only_names(clause: &[String]) -> bool {
    player(clause).is_some()
        && clause.iter().all(|t| plays(t) || any(std::slice::from_ref(t), "the and on in my backing"))
}
fn plays(t: &str) -> bool {
    any(&[t.to_string()], PLAYERS) || t.strip_suffix('s').is_some_and(|one| any(&[one.to_string()], PLAYERS))
}

/// Every instrument and voice a complaint is about. "Guitar: too harsh" and "the guitars are harsh,
/// too bright" name it in the thought before.
pub(crate) fn players(all: &[Thought], n: usize) -> Vec<String> {
    let of = |t: &Thought| -> Vec<String> { t.words.iter().filter(|w| plays(w)).cloned().collect() };
    let here = of(&all[n]);
    if !here.is_empty() || n == 0 {
        return here;
    }
    let before = &all[n - 1].words;
    let alone = !before.iter().any(|t| sound(t) && !plays(t));
    let own = any(&all[n].words, "the my mix song whole overall everything it its this master track");
    if alone && !any(before, PRAISE) || !own {
        return of(&all[n - 1]);
    }
    here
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
    let find = |list: &str| before.iter().rposition(|t| any(std::slice::from_ref(t), list));
    // "Not bright, just harsh" takes nothing away from harsh.
    let after = |at: usize, list: &str| any(&before[at..], list);
    const THINKS: &str = "think say call feel believe find mean creo digo crois diria dirais acho";
    let not = find(NOT).filter(|at| !after(*at, JUST) || after(*at, THINKS));
    let supposed = ["if it was", "if it were", "if it had", "if there was", "if there were"];
    let wish = any(clause, WISH) || both || supposed.iter().any(|s| run(clause, s));
    // "Less of that, more bass" without the comma: the nearest one counts.
    // "Cut some more bass" is still a cut.
    let calm = find(CALM).is_some_and(|at| {
        let next = before[at + 1..].iter().find(|t| !any(std::slice::from_ref(t), "a bit little some even"));
        next.is_some_and(|t| t == "more") || !after(at, "more add boost raise increase missing")
    });
    // "Don't make it brighter", but not "it doesn't make it brighter".
    let order = before.iter().enumerate().any(|(j, t)| {
        let stops = t == "stop" && any(&before[j..], "making adding boosting pushing raising turning giving");
        let says = any(std::slice::from_ref(t), "dont not never no nobody shouldnt nao ne wouldnt");
        let has = any(std::slice::from_ref(t), "doesnt didnt") && run(&before[j..], "have to")
            || any(std::slice::from_ref(t), "doesnt didnt") && any(&before[j..], "need want");
        stops
            || any(std::slice::from_ref(t), "shouldnt neednt avoid avoiding")
            || says && any(&before[j..], ORDER) && !run(&before[j..], "have")
            || has
            || says && run(&before[j..], "have to")
    });
    let not_at = not;
    let not = not.is_some();
    let than = clause.iter().position(|t| t == "than");
    // "The reference is wider" is about what this one lacks.
    let theirs = {
        let c = &clause[..than.unwrap_or(clause.len()).min(i)];
        let at = c.iter().rposition(|t| any(std::slice::from_ref(t), OTHERS));
        // "Compared to the reference, it's dark" and "next to others, mine is quiet" are about this one.
        at.is_some_and(|at| {
            !any(&c[at.saturating_sub(3)..at], "to against than like") && !any(&c[at..], "this mine my its")
        })
    };
    // "So much wider" is praise when it's about theirs.
    let too = any(before, "too trop demasiado demasiados demasiada demais sobra sobran")
        || any(&clause[i + 1..], "demais")
        // "So much better" is good news.
        || (!theirs
            && run(clause, "so much")
            && !["better", "nicer"].iter().any(|b| run(clause, &format!("so much {b}"))));
    let past = [
        "used to",
        "antes era",
        "antes estaba",
        "antes tenia",
        "antes sonaba",
        "avant cetait",
        "avant il y avait",
        "antes tinha",
        "antes estava",
    ];
    let wasnt = any(before, "wasnt werent didnt was were")
        && any(clause, "before earlier antes avant")
        && (not || sort == Fault || too);
    if past.iter().any(|p| run(before, p)) || wasnt {
        return match sort {
            Fault if not || calm => Way::Over,
            Fault => Way::Fine,
            _ if too => Way::Fine,
            _ if not || calm => Way::Over,
            _ => Way::Under,
        };
    }
    let minds = [
        "dont like",
        "didnt like",
        "dont love",
        "hate how",
        "no me gusta",
        "jaime pas",
        "nao gosto",
        "not a fan",
        "not keen",
        "not mad about",
        "never liked",
        "never loved",
        "never enjoyed",
        "dont enjoy",
        "didnt enjoy",
        "dont care for",
        "not crazy about",
        "not into",
    ];
    let unasked = ["ask for", "asked for", "asking for"].iter().any(|a| run(before, a)) && not
        || run(before, "didnt want")
        || run(before, "didnt mean");
    if unasked && !calm {
        return Way::Over;
    }
    // "No point in this much bass" and "not wild about how bright it is": it's there, and they want less of it.
    let how = before.iter().rposition(|t| t == "how").filter(|h| {
        let is = any(&clause[i + 1..], "is it sounds feels gets there");
        is && before[*h + 1..].iter().all(|t| any(std::slice::from_ref(t), "much little very"))
    });
    let amount = ["this much", "that much", "so much"].iter().any(|m| run(before, m));
    if (how.is_some() || amount)
        && before[..how.unwrap_or(i)].iter().any(|t| any(std::slice::from_ref(t), NOT) || t == "cant")
    {
        let unhappy = [
            "no point",
            "no reason",
            "no use for",
            "see the point",
            "get the point",
            "get why",
            "see why",
            "understand why",
            "know why",
            "sign up for",
            "not wild",
            "not crazy",
            "not mad about",
            "not happy",
            "not thrilled",
            "not sold",
            "not a fan",
            "not keen",
            "not into",
            "not in love",
            "not convinced",
            "not comfortable",
            "dont like",
            "dont love",
            "dont enjoy",
            "didnt like",
            "didnt love",
            "didnt enjoy",
            "never liked",
            "never loved",
            "never enjoyed",
        ];
        if unhappy.iter().any(|u| run(before, u)) {
            return if any(before, "little") { Way::Under } else { Way::Over };
        }
        // "Not bothered by how dark it is" and "I can't tell how bright it is"
        let fine = ["cant complain", "cant fault", "dont mind"].iter().any(|f| run(clause, f));
        if how.is_some() && !fine {
            return Way::Unclear;
        }
    }
    // "So much warmer now" says it changed. The rest has to say whether they like it.
    let before_ours = than.is_none() || run(clause, "than before") || run(clause, "than it was");
    if compares && !not && !wish && before_ours && i > 1 && run(&before[i - 2..], "so much") {
        return Way::Fine;
    }
    // "I wish it wasn't so bright", "it'd be nice if it weren't so loud"
    let wished = before.iter().position(|t| any(std::slice::from_ref(t), "wish if")).unwrap_or(i);
    if not_at.is_some_and(|at| at > wished) && !any(clause, "enough") {
        return if calm && !any(before, "so") || sort == Part && !any(before, "so much many") {
            Way::Under
        } else {
            Way::Over
        };
    }
    // "I didn't expect it to be this bright" could be good news.
    let surprise = ["didnt expect", "didnt think", "wasnt expecting", "werent expecting"];
    if surprise.iter().any(|s| run(before, s)) {
        return Way::Unclear;
    }
    // "Why isn't it louder?"
    if before.first().is_some_and(|t| t == "why")
        && any(before, "isnt arent dont doesnt cant")
        && sort != Fault
        && !too
    {
        let less = calm || any(before, "so this that");
        return if less { Way::Over } else { Way::Under };
    }
    // "You haven't fixed the mud", "the mud isn't gone"
    let fixed = "fix fixed gone sorted solved cleared disappeared";
    let still = (0..clause.len())
        .any(|j| any(&clause[j..=j], NOT) && any(&clause[j..clause.len().min(j + 5)], fixed));
    if sort == Fault && still {
        return Way::Over;
    }
    // "The mud isn't there any more"
    let away = (i + 1..clause.len()).find(|j| any(&clause[*j..=*j], NOT));
    let away =
        away.is_some_and(|j| any(&clause[j..clause.len().min(j + 4)], "there present audible problem issue"));
    if sort == Fault && away && !any(clause, "only main biggest") {
        return Way::Fine;
    }
    // "What I don't like is the bass" doesn't say which way.
    if minds.iter().any(|m| run(before, m)) && sort == Part && !any(before, "much") {
        return Way::Unclear;
    }
    // "It can't get any louder"
    let most = ["cant get", "cant be", "couldnt be", "couldnt get", "cant go", "cannot get", "cannot be"];
    if compares && most.iter().any(|m| run(before, m)) {
        return Way::Unclear;
    }
    if minds.iter().any(|m| run(before, m)) {
        return if before.last().is_some_and(|t| t == "little") { Way::Under } else { Way::Over };
    }
    let fond = any(clause, "solid fine love keep perfect great nice good thanks happy better encanta jadore jaime gostei adorei amo adoro perfecto parfait perfeito sick gorgeous lovely beautiful awesome amazing killer") || ["i like it", "we like it", "like it a lot", "where i want", "how i want", "i like how", "i like the", "i really like", "we like", "me gusta", "is ok", "is okay", "are ok", "is right", "sounds right", "are right", "sit well", "sits well", "works well", "spot on"].iter().any(|r| run(clause, r))
        || sort != Fault && run(before, "exactly the");
    // "More bass, not more treble"
    if not && i > 1 && run(&before[i - 2..], "not more") && (i == 2 || before.iter().any(|t| sound(t))) {
        return Way::Fine;
    }
    let hands_off = run(clause, "dont touch")
        || run(clause, "dont mind")
        || run(clause, "cant complain")
        || run(clause, "cant fault")
        || run(clause, "dont change")
        || ["nothing", "no problem"]
            .iter()
            .any(|n| run(clause, &format!("{n} wrong with")) || run(clause, &format!("{n} with")));
    // A voice or a drum is only off when something says it's loud or lost.
    let player = any(&clause[i..=i], SINGER) || any(&clause[i..=i], DRUMS);

    if hands_off || (fond && !wish && !too && !any(clause, NOT)) {
        return Way::Fine;
    }
    let enough = any(clause, "enough");
    // "It hasn't lost its warmth", "I don't miss the bass"
    let lost =
        find(NOT).is_some_and(|at| any(&before[at..], "lose lost losing miss")) && !run(before, "dont want");
    if lost || run(&clause[i..], "hasnt gone") || run(&clause[i..], "isnt gone") {
        return Way::Fine;
    }
    // "It doesn't lack bass"
    if not_at.is_some_and(|at| {
        any(&before[at..], "lack lacks lacking shortage falta faltan falte manque manquent")
    }) || run(before, "manque pas")
        || run(before, "manquent pas")
    {
        return Way::Fine;
    }
    // "Not so much treble"
    let much = ["not so much", "not as much", "not that much"].iter().any(|m| run(before, m));
    if sort == Part && much && before[0] == "not" && !any(&clause[i..], "as") {
        return Way::Over;
    }
    // "It was never this harsh"
    if not_at.is_some_and(|at| before[at] == "never" && at + 2 >= i - 1)
        && any(&before[i - 1..], "this so that")
    {
        return Way::Over;
    }
    // "No warmer than this"
    if compares && before.last().is_some_and(|t| t == "no") && (i == 1 || any(clause, "than")) {
        return Way::Fine;
    }
    // "Bass up", "highs down"
    if sort == Part && clause.len() <= i + 2 && i <= 1 && !not {
        match clause.get(i + 1).map(String::as_str) {
            Some("up") => return Way::Under,
            Some("down") => return Way::Over,
            _ => {}
        }
    }
    // "Don't let the bass get too big"
    let so_much = run(before, "so much");
    if order && too && !so_much && not && !enough && any(before, "let make get want") {
        return Way::Fine;
    }
    if order && !enough && (!too || so_much) {
        let more = compares || any(before, "more any extra less add boost raise push cut reduce lower take turn bring mas mais plus menos moins");
        let much = any(before, "so this that") || any(before, "much");
        return match sort {
            _ if much && !compares => Way::Over,
            _ if more => Way::Fine,
            Fault if any(before, "shouldnt should") => Way::Over,
            Fault => Way::Fine,
            // "It doesn't need bass", "it doesn't have to be loud"
            Part if !any(before, "want") => Way::Fine,
            _ if any(before, "doesnt didnt neednt") => Way::Fine,
            _ => Way::Over,
        };
    }
    // "Not so dark please" and "make it not as dark" ask for less. "It's not as dark as theirs" is a complaint.
    if let Some(at) = not_at.filter(|_| sort == Quality && !enough && !too && !compares) {
        let so = any(&before[i - 1..], "so as this that");
        let asks = any(clause, "please") || any(&before[..at], "make want need needs should");
        if asks && (so || at + 1 == i || any(clause, "please")) || so && at == 0 && !any(&clause[i..], "as") {
            return Way::Over;
        }
    }
    // "It's not this bright on my phone" is about somewhere else.
    if not
        && !enough
        && (run(before, "this much") || sort == Quality && before.last().is_some_and(|t| t == "this"))
    {
        return Way::Unclear;
    }
    // "The bass isn't too loud" and "the bass isn't loud"
    let later =
        clause[i + 1..].iter().take(5).position(|t| any(std::slice::from_ref(t), NOT)).map(|j| i + 1 + j);
    if let Some(at) =
        later.filter(|at| sort != Fault && !enough && !clause[i + 1..*at].iter().any(|t| sound(t)))
    {
        let c = &clause[at..];
        if any(c, "too overpower overpowering overbearing overwhelming dominating quiet low weak missing buried lost gone") {
            return Way::Fine;
        }
        if any(c, "loud prominent strong heavy big present audible") {
            return Way::Under;
        }
    }
    // "Brighter, not louder"
    if compares
        && not_at
            .is_some_and(|at| at + 1 == i && before[at] == "not" && before[..at].iter().any(|t| sound(t)))
    {
        return Way::Fine;
    }
    // "It's not the bass"
    if sort == Part
        && i + 1 == clause.len()
        && (run(before, "not the") || run(before, "isnt the"))
        && before.len() <= 4
    {
        return Way::Unclear;
    }
    // "I want bass, not treble"
    if sort == Part
        && not_at
            .is_some_and(|at| at + 1 == i && before[at] == "not" && before[..at].iter().any(|t| sound(t)))
    {
        return Way::Unclear;
    }
    // "Up there with the loud records" is about those.
    if clause.get(i + 1).is_some_and(|t| any(std::slice::from_ref(t), "records others ones")) {
        return Way::Unclear;
    }
    // "As loud as the others" says how it is, or how they'd like it, but not that it's too much.
    if before.last().is_some_and(|t| t == "as") && any(clause, OTHERS) && !not && !wish {
        return Way::Unclear;
    }
    if run(before, "no more") {
        return Way::Over;
    }
    // In a comparison, only what comes before "than" is described, and only if it's clear how.
    if let Some(than) = than {
        let more = compares || any(&clause[..than], "more bigger louder stronger");
        let less = any(&clause[..than], "less smaller quieter weaker");
        if less && run(clause, "than before") && any(clause, "please want need") {
            return Way::Over;
        }
        // "Make it brighter than version one" asks for it.
        if i < than && more != less && any(&clause[..than], WISH) {
            return if more { Way::Under } else { Way::Over };
        }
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
    // "The voice is drowning" is lost. "The voice is drowning out the guitar" isn't.
    let sinks = (clause.iter().enumerate().skip(i + 1)).any(|(j, t)| {
        let next = clause.get(j + 1..j + 2).unwrap_or(&[]);
        any(std::slice::from_ref(t), SINKS) && !any(next, "out the everything all my")
    });
    if any(&clause[i..=i], SINGER) && (sinks || any(&clause[i + 1..], "underneath beneath")) {
        return if any(clause, NOT) { Way::Fine } else { Way::Under };
    }
    if let Some(at) = clause.iter().position(|t| any(std::slice::from_ref(t), COVERS)) {
        if sort == Part {
            // "Drowning in reverb" is too much reverb.
            let within = any(clause.get(at + 1..at + 2).unwrap_or(&[]), "in under by");
            return if (i < at) != within { Way::Over } else { Way::Under };
        }
    }
    // "The opposite of bright"
    if run(before, "opposite of") {
        return Way::Under;
    }
    // "Why is mine quieter?"
    if compares && clause[0] == "why" {
        return Way::Over;
    }
    // "I can't tell the bass from the piano" and "no space around the vocal" are about something else.
    let near =
        i > 1 && any(&clause[i - 2..i - 1], "around behind above over under than") && before[i - 1] == "the";
    if sort == Part && (near || run(clause, "cant tell")) {
        return Way::Unclear;
    }
    if sort == Part && !player && unheard(clause) {
        return Way::Under;
    }
    if any(clause, "enough") {
        // "The vocals aren't loud enough"
        return if not || any(clause, NOT) {
            Way::Under
        } else if wish {
            Way::Unclear
        } else {
            Way::Fine
        };
    }
    if not && too {
        return Way::Fine;
    }
    // How big the picture is says how wide it is.
    if any(clause, "sides stereo width") && any(clause, "small tiny empty") {
        return Way::Under;
    }
    if any(clause, "sides") && any(clause, "open spread bigger") {
        return Way::Under;
    }
    // "Tight" is mostly praise.
    if clause[i] == "tight" && !too && !wish {
        return Way::Unclear;
    }
    // "The singer is miles behind the band", "the snare is like a pillow"
    let (singer, drums) = (any(&clause[i..=i], SINGER), any(&clause[i..=i], DRUMS));
    let behind = any(clause, "behind under underneath sank sunk");
    let limp = any(clause, "soft limp pillow pillows flabby polite molle mou mole blando blanda floja");
    let misses = ["dont hit", "doesnt hit", "arent hitting", "isnt hitting", "dont cut", "doesnt cut"];
    if singer && behind || drums && (limp || misses.iter().any(|m| run(clause, m))) {
        return Way::Under;
    }
    match sort {
        Fault if not && before.last().is_some_and(|t| t == "less") => Way::Over,
        // "Not as harsh, please"
        Fault if not_at == Some(0) && any(clause, "please") && any(&before[i - 1..], "so as that") => {
            Way::Over
        }
        // "Make it not so harsh"
        Fault if not_at.is_some_and(|at| any(&before[..at], "make making") && !run(before, "make sure")) => {
            Way::Over
        }
        // "No punch, harsh" without the comma. "There's no mud" is fine.
        Fault if not_at.is_some_and(|at| i - at <= 3 || !any(&before[at..=at], "no nothing")) => Way::Fine,
        Fault if any(&clause[i + 1..], "gone fixed sorted disappeared vanished cleared") => Way::Fine,
        Fault => Way::Over,
        Quality => {
            if not && wish && run(clause, "be this") {
                return Way::Over;
            }
            if not && wish && (compares || any(before, "more")) {
                return Way::Fine;
            }
            // "It got quieter" says how it is now.
            let became = compares && any(before, "got gotten became turned now") && !wish;
            if too || calm || became || run(&clause[i + 1..], "too much") {
                return Way::Over;
            }
            // "The singer further forward"
            let further = any(before, "further farther") && !any(clause, "its is was sounds now got");
            // "Other people's songs sound full" says that this one doesn't, and "open it out left and
            // right" asks for more without saying so.
            let lacks = theirs
                || further
                || any(before, "more bring push")
                || any(clause, "lost lack lacks lacking missing no manque falta faltan");
            if not || compares || wish || lacks {
                return Way::Under;
            }
            // "The warmth" says nothing yet, unlike "it's warm".
            if any(&clause[i..=i], NOUNS) && !any(before, "all much") {
                return Way::Unclear;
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
            // "More bass, take that down" without the comma
            if away && asks && any(before, "more add extra missing enough") {
                return Way::Unclear;
            }
            // "The vocal needs more air" asks for air.
            let other =
                clause[i + 1..].iter().any(|t| sound(t) && !plays(t) && !is("loud", t) && !is("quiet", t));
            if player && other {
                return Way::Unclear;
            }
            let next = |list: &str| i > 0 && any(&clause[i - 1..i], list);
            let calm = calm && (!player || next(CALM));
            if (away && asks) || calm || (too && (!player || any(clause, "loud prominent present dominant")))
            {
                return Way::Over;
            }
            let after = &clause[i + 1..];
            if any(clause, SETTLE) && !not || wish && after.last().is_some_and(|t| t == "less") {
                return Way::Over;
            }
            let loud = any(after, "loud") || run(after, "too much") || run(after, "too strong");
            if loud && !not && !player && !wish || wish && any(after, "quieter") {
                return Way::Over;
            }
            let grows = any(clause, "piling building stacking adding");
            let over =
                ["takes over", "taking over", "out of control", "stick out", "sticks out", "sticking out"]
                    .iter()
                    .any(|o| run(clause, o));
            if grows || over || (done && any(clause, "up")) {
                return Way::Over;
            }
            let there = run(clause, "isnt there") || run(clause, "arent there") || run(clause, "feel the");
            let up = any(clause, "up") && (asks || wish);
            let raise = up || any(clause, "more raise push boost") || (wish && any(clause, "louder"));
            if not || there || raise || any(before, "cant barely hardly") || any(clause, GONE) {
                return Way::Under;
            }
            // "The bass got too big" and "the low end is enormous now"
            let grown = any(
                clause,
                "too now got gotten gets became become becoming turned way quedo ficou devenu devenue",
            ) && any(clause, "big huge massive enormous giant gigantic enorme gigante")
                && !player
                && !wish;
            if grown {
                return Way::Over;
            }
            // "The vocal is too dry" isn't about how loud it is.
            let huge = |(j, t): (usize, &String)| {
                let much = t != "too" || clause.get(j + 1).is_some_and(|n| n == "much");
                any(std::slice::from_ref(t), HUGE) && (!player || much)
            };
            if next("all") || run(before, "all i hear") || clause.iter().enumerate().any(huge) {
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
const SHOWS: [(Problem, &str, bool); 16] = [
    ("dull", "sizzle", false),
    ("bright", "sizzle", true),
    ("harsh", "bite", true),
    ("buried", "bite", false),
    ("boxy", "boxy range", true),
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
