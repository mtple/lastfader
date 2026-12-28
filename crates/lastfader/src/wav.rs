//! Reads WAV files the way people have them: notes from the DAW in odd places, 24 bits in a 32-bit
//! box, 64-bit float, the kind for big files, and sizes that nobody came back to fill in.
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};
use std::path::Path;

/// A file that can't be used. The text goes after the file's name.
type Result<T> = std::result::Result<T, String>;

/// How a file stores its audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub channels: u16,
    pub rate: u32,
    pub bits: u16,
    pub float: bool,
    /// Bytes for one sample of one channel. There can be more than the bits need.
    bytes: usize,
}

/// A WAV file, opened where its audio starts.
pub struct Wav {
    pub layout: Layout,
    frames: usize,
    file: BufReader<File>,
}

/// Plain WAV sizes stop here. Programs also write it when they don't know the size yet.
const FULL: u64 = u32::MAX as u64;

fn word(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn long(b: &[u8]) -> u64 {
    b[..4].iter().rev().fold(0, |n, v| n << 8 | *v as u64)
}
fn cannot(e: std::io::Error) -> String {
    format!("can't be read: {e}")
}

impl Wav {
    pub fn open(path: &Path) -> Result<Wav> {
        let file = File::open(path).map_err(cannot)?;
        let about = file.metadata().map_err(cannot)?;
        if about.is_dir() {
            return Err("is a folder, not a WAV file".into());
        }
        let end = about.len();
        let mut file = BufReader::new(file);
        let some = |file: &mut BufReader<File>, n: u64| {
            let mut b = Vec::new();
            file.take(n).read_to_end(&mut b).map(|_| b).map_err(cannot)
        };
        let head = some(&mut file, 12)?;
        let big = head.starts_with(b"RF64") || head.starts_with(b"BW64");
        if !(big || head.starts_with(b"RIFF")) || !head.ends_with(b"WAVE") {
            return Err(what_it_is(&head));
        }
        let unfinished = long(&head[4..]) + 8 < end;
        let (mut layout, mut big_size) = (None, None);
        loop {
            // Parts start on an even byte, but not every program fills in the odd one.
            if file.stream_position().map_err(cannot)? % 2 == 1
                && file.fill_buf().map_err(cannot)?.first() == Some(&0)
            {
                file.consume(1);
            }
            let head = some(&mut file, 8)?;
            if head.len() < 8 {
                return Err("has no audio in it. The export or the copy may have stopped early".into());
            }
            let left = end.saturating_sub(file.stream_position().map_err(cannot)?);
            let mut size = long(&head[4..]);
            match &head[..4] {
                b"data" => {
                    let layout: Layout = layout.ok_or("doesn't say how its audio is stored")?;
                    if big && size == FULL {
                        size = big_size.unwrap_or(size);
                    }
                    // A program that never knew the size, or stopped before it could fill it in.
                    let made_up = matches!(size, 0x7FFF_F000..=0x7FFF_FFFF | 0xFFFF_F000..=FULL);
                    if (size > left && made_up) || (size == 0 && unfinished) {
                        size = left;
                    }
                    // Past 4 GB, a plain WAV only says how much is left over.
                    while !big && size + FULL < left {
                        size += FULL + 1;
                    }
                    let frame = layout.bytes as u64 * layout.channels as u64;
                    if left + frame <= size {
                        return Err(format!(
                            "stops early: {:.0}% of the audio is missing. Copy or export it again",
                            (100.0 - left as f64 / size as f64 * 100.0).max(1.0)
                        ));
                    }
                    return Ok(Wav { layout, frames: (size.min(left) / frame) as usize, file });
                }
                b"fmt " if size < 1024 => layout = Some(Layout::read(&some(&mut file, size)?)?),
                b"ds64" if size < 1024 => {
                    let b = some(&mut file, size)?;
                    big_size = b.get(8..16).map(|b| long(b) | long(&b[4..]) << 32);
                }
                _ => file.seek_relative(size as i64).map_err(cannot)?,
            }
        }
    }

    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Every sample, with full scale at 1. The channels take turns.
    pub fn samples(mut self) -> Result<Vec<f32>> {
        let Layout { bytes, bits, float, channels, .. } = self.layout;
        let count = self.frames * channels as usize;
        let mut out: Vec<f32> = Vec::with_capacity(count);
        let mut block = vec![0u8; bytes * 16_384];
        // Whole numbers go to the top of 32 bits first, whatever their size.
        let whole = |b: &[u8]| {
            let mut top = [0u8; 4];
            top[4 - bytes..].copy_from_slice(b);
            i32::from_le_bytes(top)
        };
        let mut bottom_used = false;
        while out.len() < count {
            let block = &mut block[..bytes * (count - out.len()).min(16_384)];
            self.file.read_exact(block).map_err(cannot)?;
            let each = block.chunks_exact(bytes);
            match (float, bytes) {
                (true, 4) => out.extend(each.map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes")))),
                (true, _) => {
                    out.extend(each.map(|b| f64::from_le_bytes(b.try_into().expect("8 bytes")) as f32))
                }
                // One byte counts from 0 to 255, with silence at 128.
                (false, 1) => out.extend(block.iter().map(|b| (*b as f32 - 128.0) / 128.0)),
                (false, _) => {
                    bottom_used |= bytes == 4 && block.chunks_exact(4).any(|b| b[0] != 0);
                    out.extend(each.map(|b| (whole(b) as f64 / (1u64 << 31) as f64) as f32));
                }
            }
        }
        // 24 bits in a 32-bit box belong at the top of it, but some programs put them at the bottom.
        if bits == 24 && bottom_used && out.iter().all(|s| s.abs() <= 1.0 / 256.0) {
            out.iter_mut().for_each(|s| *s *= 256.0);
        }
        Ok(out)
    }
}

impl Layout {
    fn read(b: &[u8]) -> Result<Layout> {
        if b.len() < 16 {
            return Err("doesn't say how its audio is stored".into());
        }
        let (mut tag, channels, rate, mut bits) =
            (word(b), word(&b[2..]), long(&b[4..]) as u32, word(&b[14..]));
        let mut bytes = bits.div_ceil(8) as usize;
        // The longer header has the real kind further on, and says how many of the bits are used.
        if tag == 0xFFFE && b.len() >= 26 {
            tag = word(&b[24..]);
            bits = Some(word(&b[18..])).filter(|used| (1..=bits).contains(used)).unwrap_or(bits);
        }
        if bits == 24 && word(&b[12..]) as u32 == channels as u32 * 4 {
            bytes = 4;
        }
        let float = tag == 3;
        if channels == 0 || !matches!((tag, bytes), (1, 1..=4) | (3, 4 | 8)) {
            return Err(match tag {
                1 | 3 => format!("says it has {channels} channels of {bits}-bit audio, which can't be right"),
                _ => "is a WAV with compressed audio inside".into(),
            });
        }
        Ok(Layout { channels, rate, bits, float, bytes })
    }
}

/// What a file is when it isn't a WAV, whatever its name says.
fn what_it_is(head: &[u8]) -> String {
    let is = match head {
        [] => return "is empty. The export or the copy may have failed".into(),
        [b'F', b'O', b'R', b'M', ..] => "an AIFF file",
        [b'f', b'L', b'a', b'C', ..] => "a FLAC file",
        [b'O', b'g', b'g', b'S', ..] => "an Ogg file",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "an M4A or MP4 file",
        [b'I', b'D', b'3', ..] => "an MP3 file",
        [0xFF, b, ..] if *b >= 0xE0 => "an MP3 file",
        _ => return "isn't a WAV file".into(),
    };
    format!("is {is}, not a WAV")
}
