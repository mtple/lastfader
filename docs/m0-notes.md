# M0 notes

## The design

The conversation is the interface. The musician listens and talks, the agent interprets, and Last Fader measures and makes the change.

- **Do as little as the song needs, and say why.** With no sound words, the first version only sets loudness and peaks.
- **Interpret first.** The agent makes its best guess at a vague request and says what it took it to mean. `--said` and `--meant` save both.
- **Say so when the readings don't explain it.** The musician's ears win.
- **Two inputs.** Where the song is going sets loudness, peaks and file format. How it should sound sets everything else. `finish` keeps the second and swaps the first.
- **The blind test is a check, not the way in.** It's there when someone wonders if a change is really better.

[agent-guide.md](../crates/lastfader-cli/assets/agent-guide.md) is what `lastfader guide` prints.

## Starting guesses to check by ear

None of these have been tuned on real music.

- The size of one step for each sound word, in `sound.rs`, and of the fitted moves, in `tone.rs`
- Stopping at 6 dB of limiting on the busiest 1% of moments. Engineers we read about stay between 0 and 6.
- Where a low cut stops, 50 Hz, in `deep.rs`
- How much of the limiter counts as hidden, slight, noticeable or heavy, in `harm.rs`
- How far something has to jump out before `smoother` touches it, in `tame.rs`, and how much `smoother`, `tighter` and `wider` do without a number, in `fit.rs`
- Loudness for CD, club and download
- When a change is big enough to mention, in `describe.rs`
- When an EQ move is big enough to mention, in `song.rs`
- The first moves in `phrases.toml`, and how close a phrase has to be to count
- The warnings for vinyl, mono and phone speakers
- What counts as a fault, in `faults.rs`
- When a file counts as already mastered

## Where this build differs from the coding handoff

The handoff and the later plan disagreed in places. This build follows the later plan, plus the fixes agreed in review.

| Topic | Handoff | This build |
|---|---|---|
| Saving a choice | Download `choice.json`, then `--choice` | Say the number, then `--pick 3` |
| Checking a revision | Compare B, the revision and the original | Blind five-round test with `--identify`, then `--picks` |
| Take B's compression | 1.5:1, 1 to 2 dB | 3:1, aiming for 6 dB on the loudest moments, so easing it can be heard |
| Take A | No gain boost | Driven 3 dB into the limiter. Without drive it leaves a mix with headroom unchanged, so A would be a copy of the original |
| Compressor gain record | Not available from FFmpeg | Measured by dividing the compressor's output by its input |
| Effects | FFmpeg first, native later | All native now. FFmpeg is optional and only checks lossy copies |

## What stands out in one mix

`stands_out` judges a song only against itself: its loudest part, tone that builds up or thins out in places, upper-mid spikes, a few peaks far above the rest, a lean to one side, and what's lost in mono. The limits for mentioning something are guesses, checked by reading the output for ten mixes. Two of them now come from [65 finished songs](#next-to-finished-songs): a lean to one side is mentioned from 1.5 dB, which one song in ten has, and mono from 1.7 dB lost, which fewer than one in twenty have. They used to fire on a quarter and a third of those songs.

Tone in one place is read in the seven ranges below. On three whole finished songs, sections differ from the rest of the song by 3 dB or more in up to 22 places, so only the three biggest are shown.

## Next to finished songs

`against_finished` puts a song beside 65 finished songs in 13 genres, five from each. The songs are the undamaged ones in the [Perceived Music Quality Dataset](https://github.com/carlthome/pmqd), which has three clips of about 4 seconds from each. Last Fader measured them itself, so the numbers compare.

**The ranges.** Five bands couldn't tell body from boxy, or nasal from piercing. The seven ranges follow where books and engineers in `facts/` put the words: muddy around 200 to 350 Hz, boxy at 300 to 600, honky from 550 Hz to 1 kHz, harsh at 2 to 4 kHz, S sounds at 5 to 10. The sources overlap, so an edge can be off by a third of an octave. The other four are width, spikes, swing and peaks over loudness. Punch and bass width are left out, because they mostly move with spikes and width.

**How sure the numbers are.** Reshuffling the songs moves the middle by 0.3 to 0.8 dB, and by 1.2 dB above 10 kHz. The edges of the span move by 0.2 to 1 dB, except the low edge of the top three ranges, which moves by 2 to 3. So the output only says "usual", "1 in 6" or "1 in 20". On 12 other finished songs, 73% of the readings were inside a span that should hold 68%. The five older bands agree with the average of 772 number ones, from [Pestana and others, 2013](https://joshreiss.github.io/documents/2013/Pestana%20Ma%20Reiss%20-%20AES135.pdf), within 1.7 dB.

**What it can't do.** Two songs in three are within 2 to 4 dB of the middle below 5 kHz, and within 6 to 9 dB above that. Most complaints are about 2 to 4 dB, so they fit inside the normal spread. We spoiled 12 finished songs in 12 ways, 1.2 to 7 dB each:

| | New table | Before |
|---|---|---|
| The most unusual reading was the real problem | 12% | 10% |
| The right reading stood out, in the right direction | 33% | 16% |
| Reading only the numbers, Claude named the problem out of 13, 40 files each | 8 | 3 |

The same readings stand out on 16% of the undamaged songs, so 33% is twice the usual rate. Guessing gets about 8% in the first row and 3 of 40 in the last, and the gap between 8 and 3 can be luck. Even a model that knew exactly how each song was spoiled named the right one of eight only 23% of the time from average tone. So the musician's words come first, and the output says so.

What we tried that wasn't better: judging a range against its neighbours or against what the other ranges predict, comparing with songs in the same genre (four songs each is too few), and naming the frequency that stands out most.

`AVERAGE_HIT_DB` stays, because the size of the tone words was checked with it.

## Loudness on social media

TikTok and Instagram level videos as they play, so a louder file doesn't stay louder there.

- **Instagram and Facebook:** Meta's engineers [describe](https://engineering.fb.com/2023/04/11/video-engineering/high-quality-audio-xhe-aac-codec-meta/) bringing Reels and Stories to one loudness on the listener's device, and adjusting the dynamics to suit speakers or headphones.
- **TikTok:** each video carries a loudness reading, and developers who measured downloads ([one](https://github.com/jonatyum/telegram-downloader-bot/pull/42), [two](https://github.com/andersonrocharsrr-code/Clausclan/pull/296)) found that the app sets its volume from it. Both measured quiet videos being turned up. We haven't seen a measurement of a loud one being turned down.

Neither company publishes the level. Those two developers assume −14 and −11 LUFS. Last Fader aims for −14 on social, and there's no reason to limit harder for it.

## Too much deep bass

When a mix has more under 35 Hz than any of 65 finished songs, against its own loudness, `deep.rs` finds the low cut that would bring it back to the most any of them has (12.5 dB under the loudness). The cut is 24 dB an octave and sits between 20 and 50 Hz. Last Fader only offers it, in a note.

- **Why it matters:** most speakers can't play it, but it counts towards loudness, so everything else ends up quieter. Greg Calbi's [main complaint about home mixes](https://tapeop.com/tutorials/68/mastering-focus) is too much of it.
- **Why it isn't automatic:** we built it that way first, and it failed on a song kept out of the tuning. On the first seven real mixes, it brought one from 6.9 steps away from its released master to 2.5 and another from 4.0 to 3.3. Then came seven new pairs. It fired on one, where the deep bass was a note that the master had kept, and the cut took it from 4.2 steps to 5.1. In the file, the note it should keep and the ones it should cut look the same: both sit around 31 to 35 Hz, about as loud as each other. So the musician has to say.
- **When there's no note:** with `--starting-point mastered`, or when they ask for `heavier` or `fuller`.
- **A clipped mix shows the same signs as a master.** We exported seven mixes 3 to 6 dB too loud, and all of them read as likely mastered. In [218,000 files from a checking service](https://zenodo.org/records/13683186), 28% of mixes are louder than -13 LUFS or have peaks under 10.5 dB over the loudness. So the file can't settle it, and `--starting-point mix` does.

**The edges tell more than the average.** On those seven pairs, the masters brought back 8 of the 9 tone and width readings that were outside the span of nearly all finished songs, and pushed none further out. Bringing back the treble or the width as well made almost no difference to the score, so nothing is brought back without asking.

## What tone and level changes real masters make

The same seven pairs, whole songs. One of them probably comes from a different mix, so the ranges below are for the other six.

- **Tone:** between 80 Hz and 12 kHz, the usual change in a third of an octave is 0.1 to 0.3 dB. Three lost 1.4 to 2.5 dB above 8 kHz. The deep bass was cut on four.
- **Level:** quiet sections came up 0.8 to 2.6 dB against loud ones. Inside sections, moments were evened out by about 1.15:1, and mostly slower than half a second.
- **Width:** within about 1 dB above 200 Hz, except highs that were wider than the middle, which came down 3 to 4 dB. Nobody made the bass more mono.
- **Loudness:** -9.5 to -13.3 LUFS. Last Fader stops 2.7 dB quieter, and 1.9 dB of that is because its peaks stay under -1 dB. Peaks over loudness are only 0.9 dB apart.

**Ordinary mixes end up louder.** Those seven are quieter and spikier than most. A middle mix in the [checking service's files](https://zenodo.org/records/13683186) sits at -17 LUFS with peaks 14.3 dB over its loudness, and a middle master at -11.1 and 11.3, or 11.9 for masters that aren't clipped. We gave the seven mixes ordinary peaks and level, and Last Fader took them to -13.5 on average, with peaks 12.5 dB over. Smooth finished pieces went as far as -9.8, where records in general sit. So it stops where the music stops hiding the limiter, and it's still less dense than two masters in three. We left that alone: nothing we have shows that a denser master is better, and streaming plays them all at one level.

**Evening out by default didn't hold up.** `tighter` and seven other gentle compressors brought movement no closer to the masters. Those that don't give sections their level back did bring the sections closer to where the masters have them, on six of seven songs, by a third of a dB on average. That's small, and it makes a chorus lift less, so it's left to the musician.

## What the tone words do

The shapes come from two public sets of EQ settings that people saved under a word: [SAFE](https://github.com/notadev111/semantic-eq), mostly plug-in users, and [SocialEQ](https://github.com/interactiveaudiolab/audealize_api), mostly untrained listeners. We averaged them per person into Last Fader's five bands. The sizes are ours: about 1 dB per step in the main band, where those people moved much more.

| Word | What people did | How far to trust it |
|---|---|---|
| warmer | Raised 120 to 500 Hz and lowered everything above 2 kHz. Below 120 Hz they split evenly, so it's left alone | 35 people, and they agreed loosely |
| brighter | Took out lows more than they added top, and peaked at 2 to 6 kHz | 28 people, 96% close to the average |
| clearer | Took out lows and low-mids, with a small lift at 2 to 6 kHz. We leave the lows alone, since clear isn't thin | 12 people |
| airier | The only words that end highest above 6 kHz | 13 people |
| fuller | Centred on 120 to 500 Hz, with lows in one set and not the other. We lift both, or only the body when the bass takes up too much of the level | 13 people |
| heavier | Raised everything below 500 Hz | 40 people in SocialEQ. In SAFE, the nearest words barely agree |

Small moves the other way keep each word close to level: within about 0.5 dB on a song with the tone of the average hit. Saved recipes hold settings, not words, so songs made before this sound the same.

The table is what a word with a number does, such as `brighter=1`. Without a number, `tone.rs` fits the word to the song.

## Fitting smoother, tighter and wider to the song

With a number these are fixed steps, as before. Without one, `fit.rs` works them out from the song and saves the result in the recipe, so a later change or a new render keeps it.

**The size can't be read off a song.** We measured 195 finished recordings, four seconds each. How far the upper range jumps differs by about 5 dB between them, and 3 dB spikes change it by 1. Width differs by 4 to 5 dB, and loud and quiet moments are anything from 3 to 12 dB apart. So each rule starts from a modest size, and the song decides where it goes and what's safe.

- **`smoother`** takes half off whatever a range does above the level it passes a tenth of the time, 4 dB at most. It leans toward 4 kHz, where ears are most sensitive, and toward ranges that grow more than their neighbours when they're loud, compared with those recordings. The old step called the loudest fifth of any song too much, so it always found something: it took 0.4 dB off finished songs on average, and now it's 0.1 or less. It takes a third off spikes of 4 dB and a quarter off spikes of 8 dB, and saying it again takes more.
- **`tighter`** is 1.2:1 from just under the quiet moments, at 30 and 150 ms. An engineer in our facts did a live jazz album that way, at 1.1:1 to 1.2:1 with very low thresholds. The old step only pushed down the loudest moments. When loud and quiet moments had been stretched apart, it repaired 22% of that, and this repairs 44%, for the same amount of change to a finished song.
- **`wider`** adds 1.5 dB at the sides, plus 0.2 for each dB the song is narrower than usual (less if it's wider), between 0.5 and 4. Bass under 150 Hz stays put. Each of four ranges stops when its sides are 1 dB under the middle, like the widest tenth of finished music, because past that it fades on a single speaker. `narrower` is the same thing backwards, without that stop.

These come from songs spoiled on purpose, in several ways each. Nobody has judged them by ear yet.


## Fitting a tone word to the song

- **Size:** about 2.5 dB at first, never less than 1.5 or more than 3. That comes from spoiling finished songs by 1.2 to 7 dB in one range and seeing which size repairs the most: always 1 dB repaired 29%, 2 dB 48%, 2.5 dB 52% and 3 dB 51%. In a trial with five songs and a scripted musician, the accepted moves were about 2 to 3.3 dB. 3 dB is also where the engineers below stop.
- **What the song adds:** its average tone is compared with its own neighbouring ranges and with the usual slope of 65 finished songs. A bump where the word cuts means a bigger cut, placed closer to the bump. This adds only about 2 points, because finished songs differ from each other nearly as much as rough ones do. A full statistical model of those songs did no better, and neither did loud against quiet moments or how much each range moves.
- **One part only:** with `--at`, the word is fitted to that part, and its filter fades in and out with it. A gain that fades along keeps the part as loud as it was, so the limiter's drive hardly changes and the rest of the song keeps its level. Over 30 changes on five songs, the rest moved by 0.25 dB at most, and the part by 0.27. Without that gain, the rest moved by up to 2.1 dB. On 12 songs nothing was tuned on, `less-harsh` on a chorus that had turned harsh repaired 40 to 50% of it, even with the ends 0.7 seconds off. The same word on the whole song repaired under a fifth, and `smoother` 6% or less. Without the gain it would be about 5 points more, because a part that turns harsh also gets louder. In 18 real mixes where one guitar turned harsh for a while, it repaired up to a quarter of what a master can reach, and the others nothing. `louder` and `quieter` do move the rest, and it says by how much.
- **Asking again** goes 0.7 as far as the last time, on the same filter: about 2.5, 4.3 and 5.5 dB in total after one, two and three requests. `brighter` and `airier` go a whole step every time: about 2.5, 5 and 7.5. In simulated conversations on 77 songs, that brought dull songs 0.14 steps closer and left the rest alone. In 24 scripted conversations about dull mixes, on songs kept back for checking, it was 0.05 closer after three versions. A whole step for every word left more songs worse than they started, because it goes further wrong when the word is the wrong one. **The opposite word** takes back half of the last move. Two opposite words in the same change, such as `forward` and `less-harsh`, each get their own filter, because then both complaints are true at once. In scripted conversations about mixes with two such faults (8 pairs, both orders), that left 0.44 fewer steps after three versions on 12 songs, and 0.42 fewer on 12 others, than letting the second word take back half of the first. No pair came out worse on average. Both filters at 0.7 of the size did less, and moving the second one an octave away did only 0.05 better. **`=back`** takes back two thirds of the last time the word was used, and leaves what other words did to the same setting. Asking for a word again says the version before wasn't enough, so "too far" lies between those two. When they say "too far" again right after that, it takes two thirds of all that's left. In simulated conversations on 45 songs kept back for checking, after a word was used twice or more, that landed 1.0 dB from the best amount, against 1.7 for a share of everything the word ever did. That older rule went back past a version they'd already called not enough 87% of the time, and this one almost never did. After `heavier` twice it's the other way round, because there the word itself was usually wrong. With the real program on 21 other songs, it landed 0.8 audible steps closer when the version before had still fallen short (27 moments, closer in 26). When that version was already about right and they asked for more anyway, it landed 0.2 further off (87 moments that a script made on purpose, so that says nothing about how common they are). That second group came first, and the other was added after seeing five tries. Whole conversations come out the same with both rules, since it's rare. In 21,000 simulated conversations, anything from half to 0.8 did equally well for "too far", and 0.9 was best for "way too far". The older rule did as well as the opposite word in 240 scripted conversations on 24 songs, and `=back` also works for words without an opposite.
- **`fuller` has a second filter.** Its low shelf lifts the bass too, and versions are played at the same loudness. When the bass takes up much of the level, more of it turns everything else down, and there's less body than before. That happened on 12 of 33 finished songs kept back for checking, and on 27 of them with 4 dB too much bass. There `fuller` lifts only 150 to 350 Hz, which added body on all of them, and a note asks about the bass. Where the shelf adds body, nothing changes. Where a bass-heavy song lacks bass and body, the shelf was the better answer by 0.16 dB, so it takes `heavier` as well. A smaller lift around the body on top of the shelf didn't help boomy songs. In scripted conversations on 24 songs, 18 boomy ones used the word, and they ended 5.5 audible steps from the finished song before and 2.0 now. The mixes were 3.1 away. No other tone word lowers the range it's meant to lift.
- **"Not enough air"** can mean the very top, or a song that's dull from about 4 kHz up, where `airier` doesn't reach. `means` says `brighter` at once when 5 to 10 kHz is under the middle finished song and further down, for its usual spread, than what's over 10 kHz. After an `airier` that wasn't enough it always says `brighter`, half a step at first, because some of the lift is there already. In simulated conversations on 45 songs kept back for checking, with someone who always says "air", dull songs ended 0.8 steps off after four versions, where `airier` every time left 2.1. Starting with half a step instead of a whole one kept over 90% of that gain after three versions, and all but 2% after four. Slightly dull songs ended equally close. Songs lacking only the very top ended at 0.84, where it was 0.69. The first rule speaks up on about one in five of those. How often people mean each one is a guess. If "still not enough air" came from songs lacking only the very top five to seven times as often as from dull ones, going on with `airier` would be better.
- **Each word gets its own filter,** in `eq.bands`, so one complaint doesn't undo another. The recipe holds the frequency and size, not the word's meaning, so a saved song keeps its sound if the rule changes.
- **`less-boxy` and `less-nasal` are separate** because charts put boxy at about 300 to 600 Hz ([iZotope](https://www.izotope.com/en/learn/eq-cheat-sheet)) and nasal at about 500 Hz to 1.5 kHz, or higher ([Sound on Sound](https://www.soundonsound.com/techniques/using-eq)). They don't all agree, so each word covers a range and the song picks the spot.
- **`less-hollow` fills a missing middle,** a wide bell between 400 Hz and 1.4 kHz. Nothing reached that before: `warmer` stops at 350 Hz and `forward` starts at 1.6 kHz. So "it's hollow" used to get `forward`, and people kept saying it was hollow, or that it had become harsh. In 80 scripted conversations on 22 songs kept back for checking, all about a missing middle, three versions left the song 1.3 audible steps off, where `forward` left 2.3. The mixes were 2.7 away. We made 42 of those dips ourselves with a filter much like the word's own, so they flatter it. In the other 38, where the middle was missing because of something else, such as too much bass, it was 1.5 against 2.1. In 216 conversations about all kinds of problems, 13 changed. Twelve ended closer, and one 0.1 further off: a buried vocal that they also called short of midrange, where `forward` alone had been enough. Those are songs we worked on. Of the 80, 6 went on to call it boxy or nasal, and then `means` takes back part of it.

Nobody has judged these moves by ear yet.

## One loud bass note

**`evener-bass`** listens to every quarter tone from 48 to 210 Hz and picks the note that gets loudest over the others when it plays. How often a note plays doesn't count, so the song's main note isn't cut for being the main note. The cut is a narrow bell, 0.7 dB for each dB over 3, 3 dB at most and 0.5 at least. Asking again goes further.

- We raised one note by 4 or 8 dB in 67 openly licensed songs, in four ways, and picked the rule on half of them. On the other half it found the right note six times in ten: 48% of the time at 4 dB and 75% at 8 dB. That's why it says which note it found.
- It repairs 36% of an 8 dB resonance and 19% of a 4 dB one. `leaner` made those worse, because it cuts every note. When only the player hits a note harder, neither helps, and the bass track has to be fixed.
- On 14 songs where somebody else had raised one bass note by 1 to 7 dB, it turned down the right one on 8, did nothing on 5 where little stood out, and picked the wrong one once. The strict score went from 1.09 steps off to 0.72, and `leaner` made it 1.40. On 18 songs with nothing wrong it moved 0.18 steps on average. The most was 1.25, on a song where one note really is almost 8 dB over the others.
- It stops at 3 dB because bigger cuts repaired little more and did the most harm when nothing was wrong. With 6 dB, the worst of 34 finished songs we hadn't used moved twice as far. Counting from 4 dB would do less than half the harm to good songs, but it missed one of the eight right notes above.
- When the cut would be under 0.5 dB, it says no note stands out, because nobody would hear it. On the half we picked rules on, that loses 5 of the 160 right notes and repairs the same. If they've said when it booms, it cuts by 0.5 dB instead.
- It doesn't look under 48 Hz, so it misses the low E of a bass guitar at 41 Hz. We tried 38 Hz. It cut the right low note 8 times in 24 and something wrong down there 15 times, a stricter limit lost both alike, and how long a sound holds doesn't tell a note from a kick. So it says when the strongest pitch under 48 Hz is louder than every note above it. On songs we hadn't used, that was 5 of 8 with a low note raised by 8 dB, and 3 of 34 left as they were.
- Other words don't move its filter or take it back, because it's about one note.
- A filter that only cuts while the note is loud did no better, so there's no new effect. Comparing a note with the loudest one nearby, instead of with the average, looked better on the first half and did worse on the other, so we left it.

**`narrower`** stayed as it is. On 17 songs whose sides had been raised it helped every time. Reading each range on its own didn't do better. It can't bring back what cancels in mono, because it only turns the sides down.

Nobody has judged these by ear yet.

## When a change is worth a note

**A big EQ move.** Every version starts from the original mix, so its EQ is the whole change. A note appears when any part of the curve is more than 4 dB from its own middle, once, and again only if it grows by another 1 dB. It never stops anything.

- Bob Ludwig [calls 3 dB a lot](https://glidemagazine.com/142887/interview-bob-ludwig-master/), Brian Lucey [rarely goes past it](https://www.puremix.com/blog/brian-lucey-limiting-and-saturation), and Jesse Skeens and Mark Mynett [send bigger problems back to the mix](https://www.routledge.com/rsc/downloads/The_Art_of_Mastering_in_Music_-_Final.pdf). In 21 published figures from new masters, the middle one was 1.3 dB.
- Stuart Hawkes [added 3 dB and 1 dB near 10 kHz](https://www.musicradar.com/how-to/watch-a-track-being-mastered-by-a-pro-from-start-to-finish) to a dull mix. It's the biggest we've found, so the note starts there.
- It used to start at 3 dB and say the move was better made in the mix. In a trial with five songs and a scripted musician it fired on two, both on moves that were asked for and kept. The sources say that 3 dB is a lot. They don't say it's wrong when it was asked for.

**Side effects.** Every version is played at the same volume, so a cut in one place brings up everything else. When a range comes out 1 dB or more louder though no filter was meant for it, a note says so once. It names a word from that change, and only if taking the word back would bring the range back. Otherwise it says nothing, because then there's no good advice to give. In a trial conversation, `less-boxy` brought the low end up 1.2 dB, nothing said so, and the musician's next complaint was the bass. Several cuts can also do it together: in another, four sensible ones below 1.1 kHz made a song bright. The note is measured at the same volume, because the findings compare each range with the middle one, and a cut that also moves its neighbors can move the middle too. Over 434 versions in simulated conversations, a range that had come up at least 1 dB this way was the next complaint 3 times out of 10. Under 1 dB it was about 2 in 100. That's only ten cases in a few songs, and we wrote the musician.

**Two versions alike.** A note appears when a new version differs from the one before by less than 0.2 dB in tone, with nothing else changed. That's a weighted average over seven ranges, where ranges with little in them count for less. On nine pairs from trial conversations it was about half of what our listening score gives, so 0.2 is well under one step that people can hear. It's still our guess.

**Which version won.** `finish` and `change` used to take the newest version. In twelve trial conversations, the newest was one the musician had turned down in eight, and in one of them `finish` really made the wrong master. Now `pick` saves the choice, and without one, both commands ask when more than one way they went is still open.

**A lot of changes at once.** The note counts ideas: each sound word is one, and so is each effect or EQ band, however many of its settings move. It fires at four. It used to count settings, so one dip with a frequency, a width and a gain counted as three. In the same trial, versions with up to three ideas all went well. That's five songs, so four is still our guess.

## Styles and years

`styles.toml` holds loudness and density for released records. The numbers come only from [AcousticBrainz](https://acousticbrainz.org), which is public domain (CC0): the genre, year and ReplayGain tags in people's own lossless files. That's 44,335 studio tracks from 2000 to 2017, and more by year from 1983.

- **They're estimates.** Loudness comes from ReplayGain, not from a LUFS meter, and genre is whatever people typed.
- **Density uses the highest sample, not true peak,** so it's compared with Last Fader's sample-peak reading. Only about one track in seven had what it needs, so many styles borrow their density from all styles. The output says so.
- **A style with fewer than 80 tracks or 25 artists has no numbers.** It borrows the nearest style's and says which. That choice is ours.
- **The advice** comes from interviews and papers, linked in the file, in our words. Where no source says it, it's marked as our guess. Vocal levels are from [Gerdes and Siedenburg, 2023](https://www.geidai.ac.jp/~marui/course_enshu_2024/gerdes_siedenburg_202304.pdf). Width habits are from [one mastering company's measurements](https://freshlybakedstudios.com/blog/stereo-width-by-genre), so they're described without numbers.

None of this is a target. It answers "is this usual?"

## Already too dense

`starting_point` compares a file's peaks over loudness with its style, or with all styles. Closer than nine in ten records means denser, and the advice is to add no level and ask for a version without the limiter. Flattened peaks can't be put back: Rush [remixed Vapor Trails](https://pwrwindows.2112.net/vaportrailsremixed.html) eleven years later to fix it.

## What people mean

`phrases.toml` has 189 complaints and requests with 617 wordings, in English, Spanish, French and Portuguese. Each has a source for the meaning, and `sure` says how good it is. The moves are ours, use only what Last Fader can do, and haven't been tested by ear. When something needs a change to one section, one instrument or a bit of distortion, it says to do it in the mix.

"It's dark" and "make it darker" share a word and want opposite moves, so `heard.rs` reads which way a sentence points before any wording is compared, and a wording that points the other way is never offered. After that, matching is by shared words. When no sound word says which way it points, the answer is marked as not sure, because those matches were right about half the time.

On 195 sentences built from words in forum threads, articles and studies, and kept aside while we tuned, the first move went the right way for 64% and the wrong way for 4%. Before, it was 42% and 9%. On 40 harder ones about direction, it was 72% and 12%, up from 50% and 25%. Claude wrote and labelled the sentences, so these compare versions. They don't say how often a musician would agree.

`means` gives a move for each complaint in the sentence, with its size. With a song folder, `reply.rs` reads what they said against the versions they've heard, so "too far" takes back the last word and "it's thin now" takes back the move that caused it. Two things matter more than getting everything: `not_read` lists the parts nothing understood, and "number 1 is better" gives both candidates when it could be either. After `pick`, it's the one they picked, unless the number can't be right. When most of a message is in `not_read`, there's no move at all: on our test sentences, one familiar word in a story about something else gave the right move less than half the time. A wrong move costs a whole round, and a wrong version costs the song.

`--song` adds what the song's readings say, but the words pick the move. We spoiled 12 songs in known ways and tried to tell two meanings apart by the readings. For boomy against muddy, and steady against momentary harshness, that was no better than a coin. Songs differ from each other more than most problems change them. The Spanish, French and Portuguese entries are the weakest part, because few real requests are published.

## Files in and out

- **Header:** Spotify [only takes WAV files with the plain header](https://support.spotify.com/artists/article/audio-file-formats/). Most libraries write another one for 24-bit, so Last Fader writes its own.
- **Sample rate:** Spotify also asks for the rate you mixed at, so a 44.1 kHz mix stays at 44.1. Work happens at 48 kHz, so higher rates come out at 48. Nothing we've read shows that anyone can hear the difference.
- **Peaks on loud songs:** [Spotify](https://support.spotify.com/artists/article/loudness-normalization/) and [SoundCloud](https://help.soundcloud.com/hc/en-us/articles/360053660014-Will-SoundCloud-play-my-track-at-the-level-it-s-mastered) ask for −2 dBTP when a song is louder than −14 LUFS. `finish` measures the finished file and turns it down. `--ceiling` skips that. In [54 hits from 2024](https://www.izotope.com/community/blog/mastering-trends), 43 went over 0 dBTP, so higher peaks get a note, not a refusal.
- **Lossy copies:** the low bit rates are what people hear for free: [Vorbis 160 and AAC 128](https://support.spotify.com/ie/article/audio-quality/) on Spotify, [MP3 128](https://get.bandcamp.help/en/articles/15263076-what-format-quality-are-the-streams-on-bandcamp) on Bandcamp and [AAC 128](https://docs.x.com/x-api/media/quickstart/best-practices) in videos on X. If a copy clips, the file is turned down, which is [how Bob Ludwig did it](https://performermag.com/new-music-and-video/interviews-and-features/interview-with-mastering-engineer-bob-ludwig/). FFmpeg's AAC encoder isn't Apple's, so results elsewhere can differ.

## Faults in a file

`faults.rs` looks at the file as it was exported. All of its limits are judgement, and it's set to miss things rather than raise false alarms.

| Fault | What it takes |
|---|---|
| Upside down | Sides that oppose each other above 300 Hz and strongly in the bass, or in the bass alone |
| Missing side | A side that stops dead for half a second or more while the other plays on, in up to 4 places |
| Dropout | A gap of 1 to 60 ms with the same level on both sides of it. Longer gaps are usually on purpose |
| Click | A jump at least 8 to 20 times bigger than anything near it, in up to 8 places. More than that is crackle or a buzzy synth |
| Clipping | Flat tops at a side's highest level. One of them lasts at least 0.25 ms, or together they hold ten times more samples than the levels just under them. A very fast limiter leaves a few short ones |
| Offset | At least 1% of full scale, steady from start to end |
| Lossy copy | A drop of 30 dB or more within about 600 Hz, somewhere from 16 to 19 kHz |

**On real songs:** lossy copy was right on all seven files it named, which stop dead at 15 to 16 kHz by 34 to 61 dB. It missed two from the same source, with softer walls of 27 and 28 dB, and named none of 65 other finished songs. It's worded as something to ask about, since a lossy copy can still be mastered.

**Endings** aren't faults, but get a note when the last moment is less than 30 dB under the song's loudness. The old limit was -60 dB for every song, and it fired on a real fade that ended 33 dB under. When the last moment is within 15 dB, the music is still playing, which is normal for a clip, and the note says so.

On four synthetic songs in 106 versions, it reported only files that really were clipped. It was also quiet on dark, very wide, sparse and hard-limited signals. It misses clipping that was saved as an MP3 or resampled afterwards, clicks under bright drums, a side that's missing from the very start, MP3 at 320 and some AAC.

## Checks in `finish`

- **Vinyl bass:** only bass that cancels counts, because [Rashad Becker](https://roberthenke.com/interviews/mastering.html) and [Scott Hull](https://reverb.com/news/what-artists-get-wrong-with-their-vinyl-releases-a-conversation-with-masterdisks-scott-hull) worry about phase, not width. Hull says it matters under about 200 Hz, and [Hanaton](https://hanaton.hu/en/audio/) and [Zwart Goud](https://zwartgoud.squarespace.com/resources) ask for mono below there. Our choices: a warning at 3 dB more side than middle, and centering only when it costs less than half of the song's bass.
- **S sounds:** three times to listen to and no verdict, because no source gives a limit.
- **Side length:** 18 and 22 minutes sit in the middle of what plants and cutters say, such as [Gotta Groove](https://www.gottagrooverecords.com/vinyl-mastering), [United](https://www.urpressing.com/client-resources/faq/audio/) and [Chicago Mastering](https://chicagomasteringservice.com/?p=29).
- **Playback level:** Spotify [says](https://support.spotify.com/artists/article/loudness-normalization/) how it raises and lowers songs. [YouTube](https://www.meterplugs.com/blog/2019/09/18/youtube-changes-loudness-reference-to-14-lufs.html) and [Tidal](https://meterplugs.com/blog/2016/10/07/tidal-adds-loudness-normalization.html) were measured by others, Tidal back in 2016.
- **Mono by band:** many clubs [play in mono](https://www.redbullmusicacademy.com/lectures/mike-grinser/). A part panned to one side loses 3 dB, so a note starts above that. The warning at 6 dB is judgement.
- **Which file to upload:** songs picked inside the apps come from the distributor, for [Instagram](https://developers.secure.facebook.com/docs/music-rights-manager/ddex-documentation/), [TikTok](https://help.awal.com/hc/en-us/articles/7880034367379-How-can-I-set-the-preview-time-for-my-releases-on-TikTok) and [Shorts](https://support.google.com/youtube/answer/12815646?hl=en).
- **Preview:** some distributors [let you choose the start](https://support.distrokid.com/hc/en-us/articles/360040206913-Can-I-Choose-the-Start-Time-for-Audio-Previews-in-Streaming-Services). The loudest 30 seconds is only a guess at the hook.

## Facts

`facts/` holds about 800 claims from public sources, collected in December 2026: papers, standards, interviews with mastering engineers, plants' and services' own pages, and measured releases. Most pages were read through a tool that summarizes them, so a number can be wrong, and the advice next to each fact is ours. Search counts what a fact is about first, then who says it, then its text, and rare words count more.

## Same mix or a different one

Mastering changes everything playing at a moment together. Turning up one instrument only moves the frequencies it uses, while it plays. `relate.rs` measures 19 narrow ranges 20 times a second in both files, takes out one EQ for the whole song and one level for each moment, and looks at what's left.

An earlier version compared waveforms instead. It called almost every change to a single instrument "same mix".

Measured on known changes, with thresholds tuned on some songs and checked on two held back:

| | Changes heard | Same mix, called a different one |
|---|---|---|
| Two held-back synthetic songs, changes that should be audible | 20 of 22 | 0 of 22, and 2 "possibly" |
| Real songs with known edits | 39 of 52 | 0 of 5 |

What it misses: changes under about 1 dB, single drum hits, timing changes and effects such as tremolo. What fools it: extreme compression or saturation, and stereo widening, which really does lift instruments at the sides.

## The effects

All effects are Last Fader's own, so there's nothing to install and the same input gives the same output.

- **EQ:** standard filters. The shelves are a little steeper than the textbook ones, because early versions of songs were made with FFmpeg's shelves and should keep their sound.
- **Compressor:** one gain for both sides, a soft knee, and bass below 80 Hz counts for less, so a kick doesn't pump the song. It's off unless someone asks. In a [blind test with 130 people](https://repository.uwl.ac.uk/3324/), light compression at 1.8:1 was picked more often than chance and hard limiting less. `tighter` is lighter still, at 1.5:1, with a 10 ms attack and an 80 ms release. It gives every section back the level it lost, so moments get more even and the chorus still lifts.
- **`smoother`:** watches nine narrow ranges from 2 to 12.7 kHz and turns one down only while it's louder than it is in four moments out of five. On nine mixes ([the test songs](#the-test-songs)), one step took 1 to 2 dB off the harshest moments, and ordinary moments stayed as sharp as before, within 1%. The average level of the highs still fell by 0.3 to 1.7 dB, because those moments hold much of it. An earlier version was a plain EQ cut, which made everything darker.
- **`--at`:** moves are in place before their part starts and let go over 0.8 seconds. When two parts are less than 1.2 seconds apart, the first hands over to the second, so the two never add up in between. Songs saved before that keep the old way.
- **Changing the sample rate:** flat to 20 kHz. A trip to 44.1 kHz and back leaves an error more than 100 dB down.
- **`flip`:** turns the right side over when one side of a mix is upside down. It's off unless someone asks, and it's exact: a mix with its right side flipped comes out the same as the mix without the fault, bit for bit. If the left side was the wrong one, the whole song comes out upside down, which hardly anyone can hear. A recipe only mentions it when it's on, and an older version refuses to open one that does.
- **`declip`:** rebuilds wave tops that were cut flat, for a clipped mix that can't be exported again. It's off unless someone asks, and it's a guess. Each cut sample is predicted from the 128 samples on both sides, never lower than the cut ([Janssen, Veldhuis and Vries, 1986](https://doi.org/10.1109/TASSP.1986.1164824)). It first repairs waves in the same song that weren't cut, to see how much of a prediction to keep. We clipped 12 finished songs that it wasn't tuned on:

  | Pushed over the top by | Steps from the clean song, clipped | Repaired |
  |---|---|---|
  | 1 dB | 0.59 | 0.40 |
  | 3 dB | 2.88 | 1.63 |
  | 6 dB | 8.36 | 5.58 |

  From 2 dB up, all 12 came closer. At 3 and 6 dB we also mastered them to -14 and -9 LUFS, and all 12 were still closer. The peaks grow back by a few dB, so the limiter has more to do. Files that aren't clipped stay the same, bit for bit. So do soft-clipped files and files saved as an MP3 or resampled after clipping, because no flat tops are left to find. A song whose waves were flat on purpose can come out worse: one went from 3.2 to 5.2 steps at 1 dB. Nobody has listened yet.

## The limiter

Making a song louder means holding its peaks down. A normal limiter turns everything down for a moment, so a kick can dull the voice under it. Clipping only touches the peak, but adds a buzz.

`limiter.rs` does two things. Peaks more than 3 dB over the limit get a quick, smooth gain change. The rest is reshaped: out of every change that keeps the wave under the limit, it finds the one whose difference sits where the music already covers it, and puts nothing above 20 kHz. The idea is perception-based clipping, from [Defraene and others, 2012](https://doi.org/10.1109/TASL.2012.2210875). They solved it in short blocks for live use. This isn't live, so it solves whole passages.

Eight mixes, 16 seconds each, four of them real songs by one musician and four made by computer, pushed to between −8 and −10 LUFS with peaks at −1 dBTP:

| | FFmpeg `alimiter`, as we had it | Last Fader |
|---|---|---|
| Heard, by our estimate | 0.097 | 0.021 |
| Edge lost on hits | 2.9% | 1.3% |
| [ViSQOL](https://github.com/google/visqol), a separate model of how people grade audio, in a [Python version](https://github.com/talker93/visqol-python) (5 is best) | 4.56 | 4.72 |

It did better on all eight by our estimate and by ViSQOL. Our estimate uses the same idea of covering as the limiter does, so it flatters it. ViSQOL doesn't, but it hardly tells good limiting from plain clipping. Only listening settles it, and the [first blind listen](#listening-evidence) didn't agree.

What didn't help: slower release times, turning the bass down on its own, a phase shift to lower the peaks, and holding the gain between peaks. Some limiters pick the best of several gain curves for each moment by what the ear would notice. That's [patented](https://patents.google.com/patent/US9225310B1/en), so this one doesn't.

**Splitting the work doesn't help.** We tried 26 other ways to get seven real mixes as loud as their released masters: slow, fast and parallel compression, soft and hard clipping, two gain stages, turning the bass down first, and limiting lows and highs apart. For an ordinary mix, which needs about 3 dB off its peaks, none lost less than today's way by more than 0.01 steps, where one step is about the smallest change people hear. At 6 to 9 dB the best gained 0.2 steps. Compressing first loses more, and so does clipping. On mixes that arrive clipped, more clipping is the one thing to avoid.

## How audible the limiter is

`harm.rs` compares the sound before and after limiting. It takes away EQ, level and slow gain moves, then asks how much of what's left the music covers.

| Estimate | Word |
|---|---|
| Under 0.008 | hidden |
| Under 0.03 | slight |
| Under 0.08 | noticeable |
| Above | heavy |

The scale hangs on one musician, who thought a version at 0.011 was a little less smooth than one at 0. He knew which was which, so that's weak evidence. It doesn't notice a loss of contrast between sections, which `findings` reports separately. It also ignores slow level moves on purpose, because they aren't damage. Some people like them, so `level_swing_db` and the "evenness" finding report those: how far apart loud and quiet moments are inside a section, a tenth of a second at a time.

**The scale is probably too strict.** One 256k AAC copy of a mix, which most people can't tell from the original, reads 0.14 on average, and 0.08 already counts as heavy. Our limiter at the loudness of seven released masters reads 0.07, and the masters themselves 0.40 to 0.97, part of it from file coding. So Last Fader may be stopping earlier than it needs to. Only listening can settle that, so the limits stay as they are for now.

## How loud to go

1. Reach the destination's loudness, as long as the estimate stays under 0.03.
2. Go on to the middle of released records in the song's style, but only while the estimate stays under 0.004. That's loudness for free.
3. Add what the musician asked for with `louder` or `quieter`. Asking for more allows the limiter to be heard more, up to heavy and no further.

The limiter is judged on the loudest 20 seconds, where it works hardest.

## Hearing test

`--identify` warns when two takes never differ by more than 1 dB in any 50 ms after matching. That number is a starting guess to adjust from real listening.

The suggested pass mark is 12 of 15 across three songs. Guessing gets there about 2% of the time. If you change the test and try again, start a new set of 15.

## Not built yet

- Matching a reference automatically. It's measured, and the agent decides what to do with it.
- Telling harsh S sounds from cymbals. `finish` lists the strongest bursts of highs on vinyl.
- Finished files above 48 kHz, FLAC, and trimming silence at the start
- DDP images, album sequencing and song spacing
- Saturation and unlinked channels
- A published JSON Schema
- Testing on Windows, or in Safari

## Speed

About 25 seconds for a new version of a five-minute song, and about two minutes for finished files for all six destinations, on a 2-core cloud machine. Songs over five minutes are finished one or two files at a time to save memory. Most of it is trying the limiter at different levels. `declip` adds about 20 seconds to each new version of a three-minute song that was pushed 3 dB over, and about a minute at 6 dB.

## How well one request works

We take finished songs, spoil each in one known way by 1.2 to 7 dB, and say what a musician might say, such as "it's muddy". Last Fader looks it up, makes the first move it suggests, once, and we measure how much closer the result is to the finished song. 100 is all the way back, 0 is no better, and below 0 is worse. The strict score counts in steps of about the smallest change people can hear, and it's harder to fool.

| Songs | Before this work | Now |
|---|---|---|
| 5 songs kept out of the tuning, 60 tests | 10, strict 18 | 49, strict 41 |
| 33 songs nobody had touched, 132 tests, public domain | 6, strict 5 | 35, strict 23 |

- **The lower row is the honest one.** Those songs are more varied, from old recordings to home demos.
- **Problems under 2 dB still get worse, not better.** The first move is about 2.5 dB, which is too much for them. `=little` is there for when someone says "just a little".
- **Momentary harshness, unevenness and narrow mixes** barely gain on the strict score, or lose.
- **Aiming at an average doesn't work.** Moving a song toward the usual tone of finished songs, or matching it to a well-chosen reference, left it further from its finished version in most tests. Finished songs differ from each other by more than the problems do. What the musician says is worth more than any table.
- **In conversation it matters less.** A Claude that hadn't seen the tool mastered five songs for a scripted musician. With the old version it took 14 plays, some with exact settings. With the new one it took 11, using only sound words. They ended up about equally close: 42% and 45% repaired, or 34% and 30% on the strict score.
- **Not tested here:** reaching a loudness from a real mix with tall peaks, and whether people prefer any of it.

## The test songs

Nearly all the measurements here come from the same short list: four songs by one musician, one of them in two different mixes, and four songs made by computer. Most readings use 16 to 30 seconds of each. That's enough to find mistakes, but not to say how Last Fader does on music in general. The exceptions are [the repair tests](#how-well-one-request-works), which have songs of their own.

## Listening evidence

One musician has compared a few versions of one song. Those versions were made with FFmpeg's effects, before Last Fader had its own. From the current effects he has only heard the limiter, on one clip. He has done one blind test, on 22 seconds at matched volume: no limiting, FFmpeg's limiter and Last Fader's, the last two pushed 6.5 dB louder. Asked which was smoothest, he picked FFmpeg's.

A guess would land there one time in three, so it settles nothing. It does go against our estimate, which scored FFmpeg's 0.043 and ours 0.010. So we looked for what the estimate had missed.

FFmpeg's limiter recovers slowly, so it also works as a gentle compressor. On nine mixes pushed loud ([the test songs](#the-test-songs)), it brought loud and quiet moments 3 dB closer together on average. Ours did 0.5 dB. That evenness may be what sounded smooth. It has a price: on his song, FFmpeg's limiter also pulled the quiet and loud sections 0.8 LU closer.

`tighter` now gives the evenness on its own. On the same song at the same loudness:

| | Moments closer by | Sections closer by | Damage, by our estimate |
|---|---|---|---|
| FFmpeg's limiter | 0.8 dB | 0.8 LU | 0.043 |
| Last Fader's | under 0.4 dB | under 0.5 LU | 0.010 |
| Last Fader's with `tighter` | 0.7 dB | under 0.5 LU | 0.014 |

Nobody has listened to the last one yet, and nothing turns it on by default.
