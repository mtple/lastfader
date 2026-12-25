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

- The size of one step for each sound word, in `sound.rs`
- Stopping at 4 dB of limiting on the busiest 1% of moments
- Loudness for CD, club and download
- When a change is big enough to mention, in `describe.rs`
- When an EQ move is big enough to belong in the mix, in `sound.rs`
- The first moves in `phrases.toml`, and how close a phrase has to be to count
- The warnings for wide bass on vinyl, mono and phone speakers
- When a file counts as already mastered

Bass width on vinyl is measured and flagged, not changed, because mastering engineers [disagree about centering it](https://www.soundonsound.com/sound-advice/q-how-does-mastering-differ-vinyl-and-digital-releases).

## Where this build differs from the coding handoff

The handoff and the later plan disagreed in places. This build follows the later plan, plus the fixes agreed in review.

| Topic | Handoff | This build |
|---|---|---|
| Saving a choice | Download `choice.json`, then `--choice` | Say the number, then `--pick 3` |
| Checking a revision | Compare B, the revision and the original | Blind five-round test with `--identify`, then `--picks` |
| Take B's compression | 1.5:1, 1 to 2 dB | 3:1, aiming for 6 dB on the loudest moments, so easing it can be heard |
| Take A | No gain boost | Driven 3 dB into the limiter. Without drive it leaves a mix with headroom unchanged, so A would be a copy of the original |
| Compressor gain record | Not available from FFmpeg | Measured by dividing the compressor's output by its input |

## What stands out in one mix

`stands_out` judges a song only against itself: its loudest part, tone that builds up or thins out in places, upper-mid spikes, a few peaks far above the rest, a lean to one side, and what's lost in mono. The limits for mentioning something are guesses, checked by reading the output for ten mixes.

## Tone against hit records

`against_hits` compares a song with the average of 772 US and UK number ones from the 1950s to about 2010, from [Pestana and others, 2013](https://joshreiss.github.io/documents/2013/Pestana%20Ma%20Reiss%20-%20AES135.pdf). The paper only shows the curve as a picture, so the points were traced, with about 1 dB of reading error, then converted to Last Fader's five bands. Noise shaped like the curve reads within 0.1 dB of the converted numbers.

It's a place to start, not a target. The paper gives no spread between songs, so the limits for mentioning a difference come from how far genres and decades differ. The paper's own figures disagree by about 2 dB below 120 Hz. In the same study, hits around 1970 were clearly darker than the average, and hits after 1980 a little brighter.

Measuring a few hundred legally owned tracks with Last Fader itself would give real ranges.

## Loudness on social media

TikTok and Instagram level videos as they play, so a louder file doesn't stay louder there.

- **Instagram and Facebook:** Meta's engineers [describe](https://engineering.fb.com/2023/04/11/video-engineering/high-quality-audio-xhe-aac-codec-meta/) bringing Reels and Stories to one loudness on the listener's device, and adjusting the dynamics to suit speakers or headphones.
- **TikTok:** each video carries a loudness reading, and developers who measured downloads ([one](https://github.com/jonatyum/telegram-downloader-bot/pull/42), [two](https://github.com/andersonrocharsrr-code/Clausclan/pull/296)) found that the app sets its volume from it. Both measured quiet videos being turned up. We haven't seen a measurement of a loud one being turned down.

Neither company publishes the level. Those two developers assume −14 and −11 LUFS. Last Fader aims for −14 on social, and there's no reason to limit harder for it.

## What the tone words do

The shapes come from two public sets of EQ settings that people saved under a word: [SAFE](https://github.com/notadev111/semantic-eq), mostly plug-in users, and [SocialEQ](https://github.com/interactiveaudiolab/audealize_api), mostly untrained listeners. We averaged them per person into Last Fader's five bands. The sizes are ours: about 1 dB per step in the main band, where those people moved much more.

| Word | What people did | How far to trust it |
|---|---|---|
| warmer | Raised 120 to 500 Hz and lowered everything above 2 kHz. Below 120 Hz they split evenly, so it's left alone | 35 people, and they agreed loosely |
| brighter | Took out lows more than they added top, and peaked at 2 to 6 kHz | 28 people, 96% close to the average |
| clearer | Took out lows and low-mids, with a small lift at 2 to 6 kHz. We leave the lows alone, since clear isn't thin | 12 people |
| airier | The only words that end highest above 6 kHz | 13 people |
| fuller | Centred on 120 to 500 Hz, with lows in one set and not the other. We lift both | 13 people |
| heavier | Raised everything below 500 Hz | 40 people in SocialEQ. In SAFE, the nearest words barely agree |

Small moves the other way keep each word close to level: within about 0.5 dB on a song with the tone of the average hit. Saved recipes hold settings, not words, so songs made before this sound the same.

## When an EQ move is too big

Every version starts from the original mix, so its EQ is the whole change. A note appears when any band moves by more than 3 dB, or when two bands end up 4 dB or more apart. It never stops anything.

Bob Ludwig [calls 3 dB a lot](https://glidemagazine.com/142887/interview-bob-ludwig-master/), Brian Lucey [rarely goes past it](https://www.puremix.com/blog/brian-lucey-limiting-and-saturation), and Jesse Skeens and Mark Mynett [send bigger problems back to the mix](https://www.routledge.com/rsc/downloads/The_Art_of_Mastering_in_Music_-_Final.pdf). In 21 published figures from new masters, the middle one was 1.3 dB. The 4 dB is our guess.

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

`phrases.toml` has 179 complaints and requests with 580 wordings, in English, Spanish, French and Portuguese. Each has a source for the meaning, and `sure` says how good it is. The moves are ours, use only what Last Fader can do, and haven't been tested by ear. When something needs a change to one section, one instrument or a bit of distortion, it says to do it in the mix.

Matching is by shared words, so rare words count more, small typos are forgiven, and asking for more isn't taken for a complaint about too much. If nothing is close, it says so. The Spanish, French and Portuguese entries are the weakest part, because few real requests are published.

## Same mix or a different one

Mastering changes everything playing at a moment together. Turning up one instrument only moves the frequencies it uses, while it plays. `relate.rs` measures 19 narrow ranges 20 times a second in both files, takes out one EQ for the whole song and one level for each moment, and looks at what's left.

An earlier version compared waveforms instead. It called almost every change to a single instrument "same mix".

Measured on known changes, with thresholds tuned on some songs and checked on two held back:

| | Changes heard | Same mix, called a different one |
|---|---|---|
| Two held-back synthetic songs, changes that should be audible | 20 of 22 | 0 of 22, and 2 "possibly" |
| Real songs with known edits | 39 of 52 | 0 of 5 |

What it misses: changes under about 1 dB, single drum hits, timing changes and effects such as tremolo. What fools it: extreme compression or saturation, and stereo widening, which really does lift instruments at the sides.

## FFmpeg quirks the adapter handles

- `alimiter` raises the level automatically unless `level=0`, and delays the audio by 5 ms unless `latency=1`.
- `alimiter` only sees sample peaks. It runs at 192 kHz, starts 0.7 dB under the ceiling, and drops further if the finished file still measures over.
- `asoftclip`'s own oversampling delays and smears the signal, so the adapter resamples around it instead.
- `acompressor` smooths the waveform before measuring it. A steady sine reads about 1 dB below its peak. A native compressor with a true peak detector will need its threshold remapped to match.
- `acompressor` attack and release times are roughly the time to finish 98% of a change, not one time constant.
- Resampling to 192 kHz and back removes a little content just below 24 kHz. The limiter is skipped when there's nothing for it to catch.

## Hearing test

`--identify` warns when two takes never differ by more than 1 dB in any 50 ms after matching. That number is a starting guess to adjust from real listening.

The suggested pass mark is 12 of 15 across three songs. Guessing gets there about 2% of the time. If you change the test and try again, start a new set of 15.

## Not built yet

- Native EQ, compression, clipping and limiting. Punch, mono bass and output gain are native already.
- Changing one section on its own, such as lifting just the chorus
- Matching a reference automatically. It's measured, and the agent decides what to do with it.
- Finding harsh S sounds. `finish` reminds people to listen for them on vinyl.
- DDP images, album sequencing and song spacing
- Saturation and unlinked channels
- A published JSON Schema
- Testing on macOS and Windows, or in Safari

## Speed

About 10 seconds for a new version and 15 seconds per finished file, for a 100-second song on a 2-core cloud machine. Most of that is limiting at 192 kHz.

## Listening evidence

One musician has compared a few versions of one song. No blind tests yet.
