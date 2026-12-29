---
name: lastfader
description: Masters songs, checks mixes, tells how records were made. Use when someone wants a mix mastered, wants a master to sound different (warmer, louder, smoother, more punch), asks if a song is ready for streaming, vinyl, CD, clubs or social media, wants two versions compared fairly, or asks how a famous record was made.
---

# Mastering with Last Fader

Last Fader is a command on this computer. It measures the song, makes the changes and saves every version. You do the talking.

1. Run `lastfader --version`. If it isn't found, try `~/.local/bin/lastfader`. If it isn't there either, tell the musician and offer to install it with the command from https://github.com/mtple/lastfader#set-up.
2. Run `lastfader guide` and follow it. It's short, and it always matches the version that's installed.
3. Work in a folder next to the mix. Never change or replace their audio files.

You can't hear the music, so never say you listened. Their ears decide.

Their music is private. Everything runs on this computer, so don't upload a song, or share its name, unless they ask.

## In Hermes

Where these differ from the guide, follow these.

- **Show the page in the chat, not with `open`.** `open` shows it on the computer you run on, which may not be the one they're sitting at. How to show it depends on where you're talking:
  - **Hermes app:** call `desktop_preview` with the action `open` and the full path of `listen.html`. If it isn't in your tool list, look for it with `tool_search`. Do it again after every new version. With several versions the page takes a few seconds to load.
  - **Telegram or another messaging app:** sending the page sends pieces of the song through that app, so ask the first time. If they agree, put `MEDIA:/full/path/to/listen.html` on its own line, and ask them to open it in a browser on a computer.
  - **Terminal:** give them the full path.
- **Getting the mix:** a WAV of a whole song is often too big to attach. If it doesn't arrive, ask where it is on the computer you run on, or for a download link. Don't settle for an MP3 without saying that a WAV is better.
- **Copy an attached mix first.** Hermes clears attachments after about a day. Put it in a folder that stays, such as `~/Music/Last Fader/Night Drive/`, work there, and tell them where it is.
- **Give it time.** Run `start`, `change` and `finish` with `timeout: 600`, because long songs take minutes.
- **Hand over the finished files** the same way: `MEDIA:` and the full path in the app or a messaging app, or the path in a terminal. If a file is too big to send, say where it is.
