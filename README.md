# Last Fader

An open-source audio mastering library and command-line tool for musicians and their agents.

Make five versions of a mix, compare them blind at matched volume, pick one, and change one thing at a time. Every version renders from your original file, and the saved folder is all another agent needs to carry on.

**Status: early prototype (M0).** The commands, saved sessions and listening page are written in Rust. FFmpeg supplies the audio effects for now, behind a development feature. Native effects come next.

## Try it

You need [Rust](https://rustup.rs) and [FFmpeg](https://ffmpeg.org), plus a stereo WAV at 44.1 or 48 kHz.

```sh
cargo build --locked --release -p lastfader-cli --features prototype-ffmpeg
alias lastfader="$PWD/target/release/lastfader"

lastfader render mix.wav --variations 5 --out takes
lastfader compare takes --blind --out listen
```

Open `listen/index.html` and choose a number. Then find out what it was:

```sh
lastfader reveal listen --pick 3
```

If it was take B, ease its compression and check whether you can hear the difference:

```sh
lastfader revise takes/B --set compressor.ratio=1.75 --out gentler
lastfader compare takes/B gentler/A --blind --passage-from listen \
  --identify less-compression --trials 5 --out review
lastfader reveal review --picks 21121 --heard yes
```

Add `--json` to any command for one JSON object on stdout. Run `lastfader <command> --help` for examples.

No mix handy? `lastfader fixtures --out fx` writes synthetic test audio. It checks the software and says nothing about how the sounds work on real music.

## The five starting sounds

| Take | Sound | What it does |
|---|---|---|
| A | Limiter alone | Drives a limiter 3 dB past the ceiling |
| B | Forward | Presence EQ and clearly audible compression |
| C | Warm | Shelf EQ and light compression |
| D | Wider | 1 dB more side signal |
| E | Clipped | Shaves 4 dB off the loudest peaks, then restores the level |

Each one measures the loudest 30 seconds of your mix and sets its threshold or drive to fit. The exact numbers are saved in `takes/recipes/`.

## What's in a takes folder

| File | Contents |
|---|---|
| `audio/0002.wav` | Take B. 48 kHz, 24-bit, checked against a −1 dB true-peak ceiling |
| `recipes/0002.toml` | Every setting needed to render it again |
| `traces/0002.csv` | How much the compressor turned the music down, every 10 ms |
| `result.json` | Everything the command reported |
| `run.json` | The environment and the path to your original. Keep this private |

`listen/index.html` contains playable copies of your music, so treat it as private too. `listen/private/key.json` says which number is which. Leave it closed until you've chosen.

Nothing is uploaded, and your original is never changed.

## Development

```sh
cargo test --workspace --features lastfader-cli/prototype-ffmpeg
```

See [docs/m0-notes.md](docs/m0-notes.md) for decisions, FFmpeg quirks and known gaps.

## License

[Apache License 2.0](LICENSE)
