//! Reads WAV files the way people have them: notes from the DAW in odd places, 24 bits in a 32-bit
//! box, 64-bit float, the kind for big files, and sizes that nobody came back to fill in.
//! It reads from start to end, so a pipe works too.
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

/// A file that can't be used. The text goes after the file's name.
type Result<T> = std::result::Result<T, String>;

/// How a file stores its audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub channels: u16,
    pub rate: u32,
    /// The bits that count. The box they're in can be bigger.
    pub bits: u16,
    pub float: bool,
    /// Bytes for one sample of one channel.
    bytes: usize,
    /// Whether it can be Cool Edit's float, which calls itself 24-bit.
    old_float: bool,
}

/// A WAV file, opened where its audio starts.
pub struct Wav {
    pub layout: Layout,
    /// Bytes of audio, or `None` for everything up to the end.
    size: Option<u64>,
    file: BufReader<File>,
    /// Bytes from here to the end. A pipe doesn't say.
    left: Option<u64>,
}

pub struct Samples {
    /// Full scale is 1. The channels take turns.
    pub samples: Vec<f32>,
    /// The bits that count, now that the audio has been seen.
    pub layout: Layout,
    /// Something they should know about how it was read.
    pub note: Option<String>,
}

/// A plain WAV can't say a bigger size than this.
const FULL: u64 = u32::MAX as u64;
/// Over 4 GB of 16-bit audio. Nothing that a plain WAV can hold comes close in time.
const MOST_SAMPLES: u64 = 1 << 31;
/// Some programs count the 44 bytes before the audio as audio.
const HEADER: u64 = 44;
/// Names that parts of a WAV usually have.
const PARTS: [&[u8]; 12] = [
    b"data", b"fmt ", b"LIST", b"fact", b"bext", b"iXML", b"cue ", b"smpl", b"JUNK", b"junk", b"ds64",
    b"id3 ",
];

fn word(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn long(b: &[u8]) -> u64 {
    b[..4].iter().rev().fold(0, |n, v| n << 8 | *v as u64)
}
fn cannot(e: std::io::Error) -> String {
    format!("can't be read: {e}")
}
/// Up to `n` bytes. There are fewer at the end of the file.
fn some(file: &mut impl Read, n: u64) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    file.take(n).read_to_end(&mut b).map(|_| b).map_err(cannot)
}

impl Wav {
    pub fn open(path: &Path) -> Result<Wav> {
        let file = File::open(path).map_err(cannot)?;
        let about = file.metadata().map_err(cannot)?;
        if about.is_dir() {
            return Err("is a folder, not a WAV file".into());
        }
        let end = about.is_file().then_some(about.len());
        let mut file = BufReader::new(file);
        let head = some(&mut file, 12)?;
        let named = [&b"RIFF"[..], b"RF64", b"BW64"].iter().any(|n| head.starts_with(n));
        if !named || !head.ends_with(b"WAVE") {
            return Err(what_it_is(&head));
        }
        let (mut layout, mut big_size) = (None, None);
        let mut at = head.len() as u64;
        // The first byte of the next part, when it turns out that the last one had no spare byte.
        let mut early = None;
        // Zeros in between count as empty parts, and a gap can be long. It has to end some time.
        for _ in 0..200_000_000 {
            let mut head = [0u8; 8];
            let from = early.take().map_or(0, |first| {
                head[0] = first;
                1
            });
            if fill(&mut file, &mut head[from..])? < 8 - from {
                break;
            }
            at += 8;
            let mut size = long(&head[4..]);
            if &head[..4] == b"data" {
                let layout = layout.ok_or("doesn't say how its audio is stored")?;
                let left = end.map(|end| end.saturating_sub(at));
                let goes_on = |size| goes_on(&mut file, at, size, left);
                let size = how_much(size, big_size, left, goes_on)?;
                return Ok(Wav { layout, size, file, left });
            }
            // These two have a length of their own. Go by it unless theirs leads to another part.
            let ahead = file.fill_buf().map_err(cannot)?;
            let named =
                |at: u64| PARTS.iter().any(|p| ahead.get(at as usize..).is_some_and(|b| b.starts_with(p)));
            let usual = match &head[..4] {
                b"fact" => 4,
                b"fmt " if ahead.starts_with(&[0xFE, 0xFF]) => 40,
                _ => size,
            };
            if size != usual && !named(size + size % 2) {
                size = usual;
            }
            match &head[..4] {
                b"fmt " if size < 1024 => layout = Some(Layout::read(&some(&mut file, size)?)?),
                b"ds64" if size < 1024 => {
                    let b = some(&mut file, size)?;
                    big_size = b.get(8..16).map(|b| long(b) | long(&b[4..]) << 32);
                }
                // Skipping what's in between only works in a real file.
                _ if size == 0 => {}
                _ if end.is_some() && size > 65_536 => file.seek_relative(size as i64).map_err(cannot)?,
                _ => drop(std::io::copy(&mut (&mut file).take(size), &mut std::io::sink()).map_err(cannot)?),
            }
            at += size;
            // Parts start on an even byte, but not every program puts in the spare one.
            if size % 2 == 1 {
                let next = some(&mut file, 1)?;
                at += next.len() as u64;
                // Without it, that was the first letter of the next part. A buffer can end right
                // here, and then only that letter can tell.
                let ahead = file.fill_buf().map_err(cannot)?;
                let spare = match next.first() {
                    Some(0) => ahead.first() != Some(&0),
                    _ => PARTS.iter().any(|part| ahead.starts_with(part)),
                };
                if !spare {
                    at -= next.len() as u64;
                    early = next.first().copied();
                }
            }
        }
        Err("has no audio in it. The export or the copy may have stopped early".into())
    }

    /// How much audio is there. A pipe doesn't say.
    pub fn frames(&self) -> Option<u64> {
        let there = self.size.into_iter().chain(self.left).min()?;
        Some(there / (self.layout.bytes as u64 * self.layout.channels as u64))
    }

    pub fn samples(self) -> Result<Samples> {
        let expected = self.frames().unwrap_or(0) * self.layout.channels as u64;
        let Wav { mut layout, size, mut file, left } = self;
        let Layout { bytes, bits, float, channels, .. } = layout;
        let frame = bytes as u64 * channels as u64;
        let long = |samples: u64| {
            let hours = (samples as f64 / channels as f64 / layout.rate.max(1) as f64 / 3600.0).floor();
            format!("is over {hours} hours long, which is too much to work on. Export one song at a time")
        };
        if expected > MOST_SAMPLES {
            return Err(long(expected));
        }
        let mut out: Vec<f32> = Vec::new();
        let no_room = |_| "is too long for this computer's memory. Export one song at a time".to_string();
        // Bits in a bigger box are kept as they are until all of them have been seen.
        let boxed = !float && bytes as u16 * 8 >= bits + 8;
        let mut kept: Vec<i32> = Vec::new();
        if boxed {
            kept.try_reserve_exact(expected as usize).map_err(no_room)?;
        } else {
            out.try_reserve_exact(expected as usize).map_err(no_room)?;
        }
        let mut block = vec![0u8; frame as usize * 8192];
        let mut got = 0u64;
        loop {
            let want = size.map_or(block.len() as u64, |s| (s - got).min(block.len() as u64)) as usize;
            let read = fill(&mut file, &mut block[..want])?;
            got += read as u64;
            // A pipe doesn't say how much is coming.
            if boxed {
                kept.try_reserve(read / bytes).map_err(no_room)?;
            } else {
                out.try_reserve(read / bytes).map_err(no_room)?;
            }
            // A last frame that isn't whole is left off.
            let frames = &block[..read - read % frame as usize];
            if boxed {
                kept.extend(frames.chunks_exact(bytes).map(whole));
            } else {
                decode(layout, frames, &mut out);
            }
            if out.len().max(kept.len()) as u64 > MOST_SAMPLES {
                return Err(long(MOST_SAMPLES));
            }
            if read == 0 || read < want || size == Some(got) {
                break;
            }
        }
        if let Some(size) = size.filter(|size| got + frame.max(HEADER + 1) <= *size) {
            let missing = 100.0 - got as f64 / size as f64 * 100.0;
            return Err(format!(
                "stops early: {:.0}% of the audio is missing. Copy or export it again",
                missing.clamp(1.0, 99.0)
            ));
        }
        let mut note = None;
        if boxed {
            (out, layout, note) = unbox(kept, layout);
        }
        let more = left.unwrap_or(0).saturating_sub(got);
        if more > 0 {
            note = note.or_else(|| left_out(&mut file, got, more, layout));
        }
        Ok(Samples { samples: out, layout, note })
    }
}

/// A whole number at the top of 32 bits, whatever its size.
fn whole(b: &[u8]) -> i32 {
    let mut top = [0u8; 4];
    top[4 - b.len()..].copy_from_slice(b);
    i32::from_le_bytes(top)
}

fn decode(l: Layout, b: &[u8], out: &mut Vec<f32>) {
    let each = b.chunks_exact(l.bytes);
    match (l.float, l.bytes) {
        (true, 4) => out.extend(each.map(|b| f32::from_le_bytes(b.try_into().expect("4 bytes")))),
        (true, _) => out.extend(each.map(|b| f64::from_le_bytes(b.try_into().expect("8 bytes")) as f32)),
        // One byte counts from 0 to 255, with silence at 128.
        (false, 1) => out.extend(each.map(|b| (b[0] as f32 - 128.0) / 128.0)),
        (false, _) => out.extend(each.map(|b| (whole(b) as f64 / (1u64 << 31) as f64) as f32)),
    }
}

/// Reads until the block is full or the file ends.
fn fill(file: &mut impl Read, block: &mut [u8]) -> Result<usize> {
    let mut n = 0;
    while n < block.len() {
        match file.read(&mut block[n..]) {
            Ok(0) => break,
            Ok(more) => n += more,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(cannot(e)),
        }
    }
    Ok(n)
}

/// How many bytes of audio there are, or `None` for everything up to the end. `goes_on` says
/// whether there's more audio right after that many bytes.
fn how_much(
    said: u64,
    big: Option<u64>,
    left: Option<u64>,
    mut goes_on: impl FnMut(u64) -> Result<bool>,
) -> Result<Option<u64>> {
    if said == FULL {
        // The kind for big files says the real size at the start, once it's known.
        return Ok(big.filter(|b| (1..i64::MAX as u64).contains(b)));
    }
    // What programs write while they don't know the size yet. Close to 2 GB it can be real too.
    let made_up = matches!(said, 0x7FFF_F000..=0x8000_0000 | 0xFFFF_F000..=FULL);
    let Some(left) = left else { return Ok((!made_up).then_some(said)) };
    if made_up {
        return Ok(if left > said && !goes_on(said)? { Some(said) } else { None });
    }
    if said == 0 && left > 0 && goes_on(0)? {
        return Err(
            "never got its length filled in, so the program may have stopped early. Export it again".into()
        );
    }
    // Past 4 GB, a plain WAV only says how much is left over.
    let rounds = left.saturating_sub(said) / (FULL + 1);
    if rounds > 0 && goes_on(said)? {
        return Ok(Some(said + rounds * (FULL + 1)));
    }
    Ok(Some(said))
}

/// Whether a part of a WAV can start here: a name in plain letters, and a size that fits.
fn is_part(head: &[u8], left: u64) -> bool {
    head.len() >= 8 && head[..4].iter().all(|b| (32..127).contains(b)) && long(&head[4..]) + 8 <= left
}

/// Whether the audio goes on after `size` bytes of it. Only asked of real files.
fn goes_on(file: &mut BufReader<File>, at: u64, size: u64, left: Option<u64>) -> Result<bool> {
    let left = left.unwrap_or(0).saturating_sub(size);
    if left < 8 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(at + size)).map_err(cannot)?;
    let next = some(file, 9)?;
    file.seek(SeekFrom::Start(at)).map_err(cannot)?;
    Ok(!(is_part(&next, left) || next.len() > 8 && is_part(&next[1..], left - 1) || is_tag(&next)))
}

/// Players put these at the end of a file.
fn is_tag(b: &[u8]) -> bool {
    [&b"ID3"[..], b"TAG", b"APETAGEX"].iter().any(|t| b.starts_with(t))
}

/// Says so when there's more audio after the part that was read. `got` is how long that was.
fn left_out(file: &mut BufReader<File>, got: u64, more: u64, l: Layout) -> Option<String> {
    let rate = l.bytes as u64 * l.channels as u64 * l.rate as u64;
    let seconds = |bytes: u64| bytes as f64 / rate as f64;
    let mut left = more;
    let next = file.fill_buf().ok()?;
    let is_known = |b: &[u8], left| is_part(b, left) || is_tag(b);
    if got % 2 == 1 && next.len() > 8 && is_known(&next[1..], left - 1) {
        file.consume(1);
        left -= 1;
    } else if !is_known(next, left) {
        // Audio that goes on does so in whole frames.
        let frame = l.bytes as u64 * l.channels as u64;
        let mut after = Vec::new();
        some(file, (frame - got % frame) % frame).ok()?;
        decode(l, &some(file, rate).ok()?, &mut after);
        return (seconds(left) >= 1.0 && is_music(&after, l.channels as usize)).then(|| {
            format!(
                "There are {:.0} more seconds in the file after the end it gives for the audio. They're not used. If the song stops too soon, export it again.",
                seconds(left)
            )
        });
    }
    for _ in 0..1000 {
        let head = some(file, 8).ok()?;
        if !is_part(&head, left) {
            return None;
        }
        let size = long(&head[4..]);
        if head.starts_with(b"data") && size > 0 {
            return Some(format!(
                "The file has a second piece of audio, {:.1} seconds long, that isn't used. If part of the song is missing, export it again.",
                seconds(size)
            ));
        }
        let skip = size + size % 2;
        file.seek_relative(skip as i64).ok()?;
        left = left.checked_sub(8 + skip)?;
    }
    None
}

/// Whether these samples are music, and not a picture or something else read as samples. In music
/// each sample is close to the one before it. In the rest they jump about.
fn is_music(samples: &[f32], channels: usize) -> bool {
    let mean = samples.iter().map(|s| *s as f64).sum::<f64>() / samples.len() as f64;
    let size: f64 = samples.iter().map(|s| (*s as f64 - mean).abs()).sum();
    let steps: f64 =
        samples.iter().zip(samples.iter().skip(channels)).map(|(a, b)| (*b as f64 - *a as f64).abs()).sum();
    steps > 0.0 && steps < size
}

/// Finds where the bits are in a bigger box. They belong at the top, but programs also put them at
/// the bottom, with or without a sign above them. Only the audio itself can tell.
fn unbox(mut all: Vec<i32>, mut layout: Layout) -> (Vec<f32>, Layout, Option<String>) {
    let (box_bits, bits) = (layout.bytes as u32 * 8, layout.bits as u32);
    if layout.old_float && is_old_float(&all) {
        layout.float = true;
        layout.bits = 32;
        // Its full scale is that of 16-bit audio.
        return (all.into_iter().map(|v| f32::from_bits(v as u32) / 32768.0).collect(), layout, None);
    }
    let count = |f: &dyn Fn(i32) -> bool| all.iter().filter(|v| **v != 0 && f(**v)).count();
    let down = 32 - box_bits;
    let sound = count(&|_| true);
    let low = count(&|v| v.trailing_zeros() < 32 - bits);
    let uses_bottom = low > 0;
    // Sound that uses the lowest bits is at the bottom even when a few peaks don't fit there, as some
    // programs let them go over. When they're over 12 dB too high, it's quiet audio at the top.
    let far = count(&|v| (v >> down).unsigned_abs() >> (bits + 1) != 0) > 0;
    let peaks_over = low > sound / 2 && !far;
    let few = if peaks_over { sound / 100 } else { 0 };
    // Full scale itself is one more than fits, and it's written that way a lot.
    let full = |v: i32| v >> down == 1 << (bits - 1);
    let over = count(&|v| !matches!(v >> (down + bits - 1), 0 | -1) && !full(v));
    let over = over.min(count(&|v| (v as u32 >> down) >> bits != 0));
    // Quiet audio at the top can look the same as audio at the bottom that has nothing in its
    // lowest bits. For 24 bits it has always counted as the bottom, so songs keep their sound.
    let mut note = None;
    if over <= few && (uses_bottom || bits == 24) {
        all.iter_mut().for_each(|v| *v = ((*v as u32 >> down) << (32 - bits)) as i32);
    } else if peaks_over && over <= sound / 5 {
        // Quiet audio at the top, or loud audio at the bottom with many peaks over. Nothing can tell.
        note = Some(format!("This file could be meant to sound {:.0} dB louder than this. It doesn't say how its audio is stored, and that can't be worked out. If it seems far too quiet, export it again as 24-bit or 32-bit float.", 6.0206 * (box_bits - bits) as f64));
    }
    (all.into_iter().map(|v| (v as f64 / (1u64 << 31) as f64) as f32).collect(), layout, note)
}

/// Whether these bits are floats with full scale at 32768. Audio swings through zero all the time,
/// and near it whole numbers read as floats are impossibly small or not numbers at all.
fn is_old_float(all: &[i32]) -> bool {
    let (mut sound, mut fits, mut top) = (0u64, 0u64, 0f32);
    for v in all.iter().filter(|v| **v != 0) {
        let f = f32::from_bits(*v as u32).abs();
        sound += 1;
        if (1e-9..=1e6).contains(&f) {
            fits += 1;
            top = top.max(f);
        }
    }
    // Fades end in numbers that are too small to hear, so a few may not fit.
    top > 100.0 && fits as f64 > sound as f64 * 0.99
}

impl Layout {
    fn read(b: &[u8]) -> Result<Layout> {
        if b.len() < 16 {
            return Err("doesn't say how its audio is stored".into());
        }
        let (mut tag, channels, rate) = (word(b), word(&b[2..]), long(&b[4..]) as u32);
        let (frame, box_bits) = (word(&b[12..]), word(&b[14..]));
        let mut used = 0;
        let extended = tag == 0xFFFE;
        // The longer header has the real kind further on, and says how many of the bits are used.
        if extended {
            if b.len() < 26 {
                return Err("doesn't say how its audio is stored".into());
            }
            tag = word(&b[24..]);
            used = word(&b[18..]);
        }
        if !matches!(tag, 1 | 3) {
            return Err("is a WAV with compressed audio inside".into());
        }
        if channels == 0 || box_bits == 0 {
            return Err(format!(
                "says it has {channels} channels of {box_bits}-bit audio, which can't be right"
            ));
        }
        // Bytes for a sample from every channel. That's how the audio is laid out, so it counts for
        // more than the bits.
        let bytes = if frame == 0 { box_bits.div_ceil(8) } else { frame / channels };
        let float = tag == 3;
        let fits = match bytes {
            _ if frame % channels != 0 => false,
            1..=4 if !float => box_bits <= bytes * 8,
            4 => box_bits <= 32,
            8 => float && box_bits == 64,
            _ => false,
        };
        if !fits {
            return Err(format!(
                "says it has {channels} channels of {box_bits}-bit audio in {frame} bytes, which doesn't add up"
            ));
        }
        let bits = match used {
            _ if float => bytes * 8,
            used if (1..=bytes * 8).contains(&used) => used,
            _ => box_bits,
        };
        let old_float = !float && !extended && (bits, bytes) == (24, 4);
        Ok(Layout { channels, rate, bits, float, bytes: bytes as usize, old_float })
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_files_keep_all_their_audio() {
        let gb = 1u64 << 30;
        let size = |said, big, left, more| how_much(said, big, left, |_| Ok(more)).unwrap();
        // A pipe never knew the size, however long it ran.
        assert_eq!(size(FULL, None, Some(5 * gb), true), None);
        assert_eq!(size(0x7FFF_FFFF, None, Some(5 * gb), true), None);
        assert_eq!(size(0x7FFF_FFFF, None, None, true), None);
        // A real size close to 2 GB, with a note after it.
        assert_eq!(size(0x7FFF_F800, None, Some(2 * gb + 90), false), Some(0x7FFF_F800));
        // The kind for big files, and a plain one that went past 4 GB.
        assert_eq!(size(FULL, Some(5 * gb), Some(5 * gb + 90), false), Some(5 * gb));
        assert_eq!(size(gb, None, Some(5 * gb + 90), true), Some(5 * gb));
        assert_eq!(size(gb, None, Some(gb + 90), true), Some(gb));
    }
}
