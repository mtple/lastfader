# Last Fader

Master a song by talking about how it sounds.

Last Fader is an open-source audio mastering library and command-line tool for musicians and their agents. All it needs is one stereo mix. You listen and say what you hear. Your agent decides what to change. Last Fader measures the song, makes the change, and keeps every version.

> **You:** Master this for streaming and vinyl. I want it warmer, but don't lose the snare.
>
> **Agent:** Here's a first pass next to your original, at the same volume. I added a little low end and left the snare alone.
>
> **You:** The chorus feels smaller than the verse now.
>
> **Agent:** The limiter was holding the chorus back. I eased it off. Here's the new one next to the last one.

**Status: early prototype (M0).** In tests on 33 finished songs that we spoiled on purpose, one request brings back about a third of what was lost ([details](docs/m0-notes.md#how-well-one-request-works)). Those are measurements. Nobody has judged a whole master from the current version by ear.

## Set up

On a Mac or Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/mtple/lastfader/main/install.sh | sh
```

This puts one file, `lastfader`, in `~/.local/bin`. It doesn't need an admin password. Until there's a ready-made download, it builds Last Fader on your computer, which needs [Rust](https://rustup.rs), about 1.6 GB, and takes a few minutes. You can [read the script](install.sh) first.

Then teach your agent about it:

```sh
~/.local/bin/lastfader skill --install                      # Claude Code
~/.local/bin/lastfader skill --install ~/.hermes/skills     # Hermes
~/.local/bin/lastfader skill --install some/folder          # another agent's skills folder
```

A Mac doesn't look in `~/.local/bin` by itself. To type only `lastfader`, add the line that the installer shows. Your agent finds it either way.

Start a new conversation and say *"Help me master mix.wav."* An agent without skills works too: say *"Run `lastfader guide`, then help me master mix.wav."* It only has to be able to run commands on your computer.

If [FFmpeg](https://ffmpeg.org) is installed, FLAC, MP3, M4A and Ogg files work as well as WAV and AIFF, and `finish` also checks what streaming's lossy copies do to your master.

To remove everything, delete `~/.local/bin/lastfader` and `~/.claude/skills/lastfader`. If you installed Rust only for this, `rustup self uninstall` removes that too.

## What the agent runs

```sh
lastfader analyze mix.wav --style "psychedelic rock"
lastfader start mix.wav --out mysong --for streaming,vinyl --sound warmer
lastfader means "the chorus feels small"
lastfader change mysong --sound open --said "the chorus feels small" --meant "less limiting"
lastfader change mysong --at 4 --sound louder=0.5 --said "the chorus should lift"
lastfader pick mysong v2 --said "that's the one"
lastfader status mysong
lastfader finish mysong
```

Add `--json` to any command for one JSON object on stdout.

**`analyze`** splits the song into sections and describes each one: loudness, punch, tone and width. Then it says what stands out, such as "The mids build up from 1:35 to 2:12" or "A few peaks rise up to 3 dB above the rest, around 0:42." It also puts the song next to 65 finished songs in 13 genres, in eleven readings from low end to width, and says how unusual each one is. Finished songs differ a lot, so unusual doesn't mean wrong. And it looks for signs that a file has already been mastered.

Add `--against master.wav` to compare two files. It says whether they're the same mix, and if not, what moved and when: "From 2:10 to 2:36, part of the mids and upper-mids gets louder on its own, by up to 3.1 dB."

Add `--style` to see how loud and dense it is next to released records in that style. If it's already denser than nine in ten of them, it says to ask for a version without the limiter.

**`means`** looks up what musicians usually mean by something, in English, Spanish, French or Portuguese: what to check, what to try first, the other likely meaning, and whether it's really a mix fix. Add `--song mysong` to see whether the readings back it up. Then it also reads replies such as "better, but still a bit muddy" and "too far" against what was tried. It says which words it didn't understand. It's a second opinion: an agent that understands the musician should trust that first.

**`start`** and **`change`** each save a new version and say what changed in plain words, such as "The limiter takes 2.9 dB off the biggest moments in section 2 (0:20 to 0:51)" or "You can probably hear the limiter, most around 2:53." They also update `mysong/listen.html`, an offline player that switches between your original, the version you picked and the newest at matched volume. For a new export of the same song, `start new.wav --out mysong-2 --like mysong` uses the settings of the version you picked. The page plays 40 seconds. **`listen`** moves it with `--start 1:10`, or puts the whole song on it with `--whole`.

**`pick`** saves which version you chose, so `change` and `finish` never go on with one you turned down.

**`status`** has everything said so far, so a different agent can pick up the song tomorrow.

**`finish`** makes one checked file per destination. Add `--title "Night Drive"` if the song didn't have its name yet.

### Sound words

warmer, brighter, airier, darker, fuller, heavier, leaner, evener-bass, clearer, forward, less-harsh, less-boxy, less-nasal, less-hollow, smoother, punchier, tighter, looser, open, wider, narrower, louder, quieter

Tone words, from warmer to less-hollow, read the song and decide how far to go and where, usually about 2.5 dB. `brighter=little` goes half as far. `brighter=back` takes back most of the last `brighter`, and works for every word. With a number, such as `warmer=0.5`, they're a fixed step of about 1 dB. `smoother`, `tighter`, `wider` and `narrower` fit themselves to the song in the same way. `evener-bass` finds the bass note that's louder than the others. The other words are small steps, and `punchier=2` is a bigger one. `--at` changes the level or the tone of only one part of the song, or tells `evener-bass` when the note booms. Use `--set compressor.attack_ms=40` for exact control. The tone words follow what listeners did with an EQ when given the word. If the EQ adds up to more than mastering usually does, a note says it may be better made in the mix.

Without any words, a mix only gets its loudness and peaks set. If it has more deep bass, under 35 Hz, than any of 65 finished songs, a note says so and offers a cut.

### Where the song starts

| You have | Use |
|---|---|
| A finished mix | `start` as shown above |
| A rough mix | `--starting-point rough` |
| Your own master | `--starting-point mastered`, which leaves the sound alone |
| Your own master and the mix without a limiter | Start from the mix and add `--my-master mine.wav` |

Add `--reference song.wav` to compare with a song you like.

### "Make it sound like..."

```sh
lastfader like "come together"
lastfader like --sounds "dry, warm"
```

The first looks up how a famous record sounds and how it was made, with sources. It also separates what mastering can do from what has to happen in the mix or the recording. Any part of the title, artist, album or year will find it. The second finds records described a certain way. It knows 112 records so far. [Add more](crates/lastfader/records/README.md).

It helps your agent understand what you mean. It can't turn a song into that record, because most of a record's sound comes from the playing, the recording and the mix.

### Look something up

```sh
lastfader facts vinyl bass
lastfader facts "can people hear limiting"
lastfader facts motown
```

About 800 facts with sources: how records were made and mastered since the 1920s, what engineers do, what services and plants ask for, and what people can hear. [Add or fix one](crates/lastfader/facts/README.md).

### What's normal for a style

```sh
lastfader styles "psychedelic rock"
lastfader styles 1994
```

This gives the loudness and density of released records in a style or from a year, and what to protect and avoid, with sources. Near names such as "psych" and "dnb" work. It's estimated from the tags in people's own music files up to 2017 ([AcousticBrainz](https://acousticbrainz.org), CC0). It describes records. It isn't a target.

### Where the song is going

| Destination | Loudness | Peaks | File | Also checked |
|---|---|---|---|---|
| streaming | about −14 LUFS or louder | −1 dB, or −2 dB if louder | 24-bit, 44.1 or 48 kHz | Ogg Vorbis and AAC copies |
| social | about −14 LUFS or louder | −1 dB | 24-bit, 48 kHz | AAC copy, mono, phone speakers |
| cd | at least −11 LUFS | −0.3 dB | 16-bit, 44.1 kHz | |
| vinyl | left alone, no limiter | −3 dB | 24-bit, 44.1 or 48 kHz | bass that cancels, S sounds, side length, earlier limiting |
| club | −9 LUFS | −0.3 dB | 24-bit, 44.1 or 48 kHz | mono |
| download | at least −11 LUFS | −1 dB | 24-bit, 44.1 or 48 kHz | MP3 copies |

The streaming numbers follow [Spotify's guidance](https://support.spotify.com/artists/article/loudness-normalization/). The other loudness figures are starting points. If the limiter would be heard before a master gets there, Last Fader stops short and says so.

Where the table says "at least", a master goes further, up to the middle of released records in its style, as long as nobody should hear the limiting. Add `--sound louder` or `quieter` to decide for yourself.

## Is it really better?

The page plays versions at matched volume, or at their real volume when you're deciding how loud to go. Matched volume helps you judge the sound, but names still influence you. For a blind check:

```sh
lastfader compare mysong/v1 mysong/v2 --blind --out mysong/blind-1
lastfader reveal mysong/blind-1 --pick 2
```

`render`, `revise` and `compare --identify` go further, with five fixed starting sounds and a five-round hearing test.

## The limiter

A limiter makes a song louder by holding its peaks down, and that's usually where a master loses its smoothness. Last Fader's own limiter looks for the change that the music hides best. On eight mixes, half of them made by computer, pushed to the loudness of a loud release, our estimate of what can be heard was about a fifth of what FFmpeg's limiter left at the same loudness, and hits lost less than half as much of their edge. A separate model from Google preferred it on all eight. Those are measurements, and the first blind listen went the other way: one musician compared no limiting, FFmpeg's limiter and this one, and picked FFmpeg's. One pick out of three can be chance, but don't take the numbers as proof. FFmpeg's also evens out the level as it works, which may be what he liked. `tighter` adds that on purpose. [How it works](docs/m0-notes.md#the-limiter).

## Your music stays yours

Nothing is uploaded, and your original is never changed. A song folder holds playable copies of your music and what you said about it, so treat it as private. Your agent's own settings decide what it sends to its provider.

## Development

```sh
cargo build --release --locked
cargo test --release --workspace --locked
```

See [docs/m0-notes.md](docs/m0-notes.md) for how it works, where the numbers come from and what's missing. [climb/](climb/README.md) measures whether a change really makes it better.

## License

[Apache License 2.0](LICENSE)
