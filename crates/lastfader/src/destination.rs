//! Where a master is going, and what that asks of the file.
//! Loudness figures other than streaming are starting points, not rules.
use crate::audio::Format;
use crate::error::{Error, Result};
use crate::recipe::Recipe;

/// A lossy format and its bit rate in kbps.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Codec {
    Vorbis(u32),
    Aac(u32),
    Mp3(u32),
}

impl Codec {
    pub fn name(self) -> String {
        match self {
            Codec::Vorbis(rate) => format!("Ogg Vorbis {rate}"),
            Codec::Aac(rate) => format!("AAC {rate}"),
            Codec::Mp3(rate) => format!("MP3 {rate}"),
        }
    }
}

/// Where Spotify, YouTube and Tidal play songs, in LUFS.
pub const PLAYBACK_LUFS: f64 = -14.0;

/// How many dB Spotify changes a file's level, then YouTube and Tidal. All three turn loud
/// songs down. Only Spotify raises quiet ones, until their peaks reach -1 dBTP.
pub fn playback_change(lufs: f64, peak_dbtp: f64) -> (f64, f64) {
    let gap = PLAYBACK_LUFS - lufs;
    (gap.min((-1.0 - peak_dbtp).max(0.0)), gap.min(0.0))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Destination {
    pub key: &'static str,
    pub name: &'static str,
    /// `None` leaves the level to the mix.
    pub target_lufs: Option<f64>,
    /// Never turn a louder mix down to the target.
    pub raise_only: bool,
    pub ceiling_dbtp: f64,
    pub format: Format,
    /// `None` keeps the rate of the mix, up to 48 kHz.
    pub sample_rate_hz: Option<u32>,
    pub limiter: bool,
    pub codecs: &'static [Codec],
    pub listen_for: &'static str,
}

pub const ALL: [Destination; 6] = [
    Destination {
        key: "streaming",
        name: "Streaming",
        target_lufs: Some(-14.0),
        raise_only: false,
        ceiling_dbtp: -1.0,
        format: Format::Pcm24,
        sample_rate_hz: None,
        limiter: true,
        codecs: &[Codec::Vorbis(160), Codec::Aac(256), Codec::Aac(128)],
        listen_for: "Check it next to a song you like on the same service.",
    },
    Destination {
        key: "social",
        name: "Social media",
        target_lufs: Some(-14.0),
        raise_only: false,
        ceiling_dbtp: -1.0,
        format: Format::Pcm24,
        sample_rate_hz: Some(48_000),
        limiter: true,
        codecs: &[Codec::Aac(128)],
        listen_for: "Play it on a phone speaker, held the way people hold one.",
    },
    Destination {
        key: "cd",
        name: "CD",
        target_lufs: Some(-11.0),
        raise_only: true,
        ceiling_dbtp: -0.3,
        format: Format::Pcm16,
        sample_rate_hz: Some(44_100),
        limiter: true,
        codecs: &[],
        listen_for: "Ask the plant whether they want WAV files or a DDP image. This makes WAV files.",
    },
    Destination {
        key: "vinyl",
        name: "Vinyl",
        target_lufs: None,
        raise_only: true,
        ceiling_dbtp: -3.0,
        format: Format::Pcm24,
        sample_rate_hz: None,
        limiter: false,
        codecs: &[],
        listen_for: "Listen for harsh S sounds, which can distort on a record. Tell the cutting engineer the length of each side.",
    },
    Destination {
        key: "club",
        name: "Club",
        target_lufs: Some(-9.0),
        raise_only: true,
        ceiling_dbtp: -0.3,
        format: Format::Pcm24,
        sample_rate_hz: None,
        limiter: true,
        codecs: &[],
        listen_for: "Check the low end on a big system if you can.",
    },
    Destination {
        key: "download",
        name: "Download",
        target_lufs: Some(-11.0),
        raise_only: true,
        ceiling_dbtp: -1.0,
        format: Format::Pcm24,
        sample_rate_hz: None,
        limiter: true,
        codecs: &[Codec::Mp3(320), Codec::Mp3(128)],
        listen_for: "Downloads usually play at full level, so compare it with other files in your library.",
    },
];

pub fn find(key: &str) -> Result<Destination> {
    let k = key.trim().to_lowercase();
    ALL.iter().find(|d| d.key == k).cloned().ok_or_else(|| {
        Error::invalid("unknown_destination", format!("'{key}' is not a destination"))
            .hint(format!("Use: {}", ALL.map(|d| d.key).join(", ")))
    })
}

impl Destination {
    /// The rate to write for a mix made at `source_hz`.
    pub fn rate_for(&self, source_hz: u32) -> u32 {
        self.sample_rate_hz.unwrap_or(source_hz.min(crate::WORK_RATE))
    }

    /// How far to turn a finished file down for its level. Spotify and SoundCloud ask for peaks
    /// under -2 dBTP from anything louder than they play it.
    pub fn turn_down(&self, lufs: f64, peak_dbtp: f64) -> f64 {
        if self.key != "streaming" {
            return 0.0;
        }
        (lufs - PLAYBACK_LUFS).min(peak_dbtp + 2.0).max(0.0)
    }

    /// Keeps the sound of a version and replaces only what the destination decides.
    /// `hands_off` is for songs that were already mastered: no limiting, only level.
    /// `usual_lufs` is how loud records in the song's style are. The master goes that loud if the
    /// limiting stays hidden.
    pub fn apply(
        &self,
        sound: &Recipe,
        hands_off: bool,
        usual_lufs: Option<f64>,
        source_hz: u32,
    ) -> Recipe {
        let mut r = sound.clone();
        r.adapt = None;
        r.provenance = None;
        let d = &mut r.delivery;
        d.target_lufs = self.target_lufs;
        d.raise_only = self.raise_only;
        d.free_to_lufs = usual_lufs.filter(|_| self.limiter);
        d.format = self.format;
        d.sample_rate_hz = self.rate_for(source_hz);
        d.ceiling = true;
        d.ceiling_dbtp = self.ceiling_dbtp;
        r.limiter.enabled = self.limiter && !hands_off;
        r.limiter.drive_db = 0.0;
        r.limiter.internal_limit_db = None;
        if !self.limiter {
            r.clipper.enabled = false;
        }
        r.output.enabled = true;
        r.output.gain_db = 0.0;
        r
    }
}
