# The climb

Last Fader gets better here one proven change at a time. A change stays only if the score goes up on songs it was tuned on, and later on songs it wasn't.

## How it works

1. Take finished songs you're allowed to use. No music is kept in this repo.
2. Spoil each one in twelve known ways, such as muddy, harsh or narrow, by 1.2 to 7 dB, and pair it with what a musician might say.
3. Let Last Fader look up the words and make the first move it suggests, once.
4. Measure how much closer the result is to the finished song. 100 is all the way back, 0 is no better, and below 0 is worse.

```sh
pip install numpy scipy soundfile    # and FFmpeg
python bench.py make my-songs tests
python bench.py run ../target/release/lastfader tests now.json
python bench.py compare before.json now.json
```

`score.py` counts in steps of about the smallest change people can hear. We built it to catch tricks that fooled our first score, such as clicks, gaps and pumping. `musician.py` stands in for a musician, so a fresh Claude can master a song in conversation with nobody around.

## Rules

- **Don't tune on hidden songs.** `make` hides a third. Add `--hidden` only for a final check, and use new songs after a few looks.
- **Say why in one sentence.** The damage here is made with ordinary filters. A change that only knows those filters is cheating.
- **Small differences are luck.** With 12 songs, ignore a change under about 3 points in the total, or 9 for one kind. `compare` works it out.
- **The score isn't a listener.** It agrees with 776 public quality ratings on large damage (rank agreement 0.72, where the best possible is about 0.8 to 0.9). It's unproven on small, tasteful differences, so people have to listen now and then.
- **Old songs keep their sound.** Saved recipes must render the same.

## What we've learned

| Date | Change | Songs it wasn't tuned on |
|---|---|---|
| Dec 26, 2026 | Start | 5 |
| Dec 26, 2026 | First moves of about 2.5 dB, placed by the song's own tone. Words for harsh, boxy and nasal. A lookup that knows a complaint from a wish. `smoother`, `tighter` and `wider` fitted to the song | 23 |

The number is the strict total on 33 public-domain songs, 132 tests.

- **Size mattered most.** Moving 2.5 dB repairs about 52% of a tone problem in simulation, and 1 dB repairs 29%. Reading the song adds about 2 points.
- **Averages mislead.** Moving a song toward the usual tone of finished songs made most tests worse, and so did matching it to a well-chosen reference.
- **Readings can't find the problem alone.** The most unusual reading is the real problem about 1 time in 8. The musician's words have to lead.
- **More limiting barely changed how people rated songs** in the public ratings, so the limiter isn't where the big gains are.

## Real mixes and their released masters

The second climb compares Last Fader with released masters of the same mixes: seven songs by one electronic act and seven by six other artists, all openly licensed. With nothing asked for, it lands about as far from the master as the mix was, because the engineers changed little that anyone could guess.

- **Edges help where averages mislead.** When a mix is outside nearly every finished song, the engineer usually moves it back: 8 of 9 readings, and none further out.
- **A rule that looked good failed on new songs.** Cutting deep bass that no finished song has brought two of the first seven mixes much closer to their masters. On the seven new pairs it fired once, on a bass note the master had kept, and made that one worse. It's now a question for the musician and not a default.
- **Evening out and widening by default didn't help,** and no other way of getting loud beat the limiter.

## Not tested yet

- More kinds of real mixes next to their masters. Nearly all of ours are electronic
- How loud people like it, which only listening can tell
- Problems under 2 dB, where the first move is too big
- Two problems at once, sharp S sounds, one bass note that's too loud, a mix that's too wide
- Whether people prefer the result
