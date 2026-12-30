//! Saves an AIFF file as a WAV, with every sample as it was. Logic and older Macs write these.
//! Both kinds of file hold plain samples. The bytes of each one only come in the other order.
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Result, Seek, SeekFrom, Write};
use std::path::Path;

/// What the file says it holds.
pub struct Aiff {
    pub rate: u32,
    pub frames: u64,
}

/// How the samples are stored.
struct Layout {
    channels: u16,
    /// Bytes for one sample of one channel.
    bytes: u16,
    float: bool,
    /// Whether the bytes are in the same order as in a WAV.
    turned: bool,
    /// Whether one byte counts from 0 to 255, with silence at 128, as in a WAV.
    unsigned: bool,
}

/// Writes the samples that are there, which can be fewer than the file says. `None` for a kind
/// that holds something other than plain samples, or that can't be made out.
pub fn to_wav(from: &Path, to: &Path) -> Result<Option<Aiff>> {
    let mut file = BufReader::new(File::open(from)?);
    let end = file.get_ref().metadata()?.len();
    let Some((about, layout, start, size)) = find(&mut file, end)? else { return Ok(None) };
    let frame = layout.channels as u64 * layout.bytes as u64;
    let there = size.min(end.saturating_sub(start)) / frame;
    // One that was never closed has no length yet.
    let about = Aiff { frames: if about.frames == 0 { there } else { about.frames }, ..about };
    let size = there.min(about.frames) * frame;
    let Some(all) = u32::try_from(size).ok().and_then(|s| s.checked_add(36 + 1)) else { return Ok(None) };
    let mut out = BufWriter::new(File::create(to)?);
    out.write_all(b"RIFF")?;
    out.write_all(&(all - 1 + size as u32 % 2).to_le_bytes())?;
    out.write_all(b"WAVEfmt \x10\0\0\0")?;
    out.write_all(&(if layout.float { 3u16 } else { 1 }).to_le_bytes())?;
    out.write_all(&layout.channels.to_le_bytes())?;
    out.write_all(&about.rate.to_le_bytes())?;
    out.write_all(&(about.rate.saturating_mul(frame as u32)).to_le_bytes())?;
    out.write_all(&(frame as u16).to_le_bytes())?;
    out.write_all(&(layout.bytes * 8).to_le_bytes())?;
    out.write_all(b"data")?;
    out.write_all(&(size as u32).to_le_bytes())?;
    file.seek(SeekFrom::Start(start))?;
    let mut left = size as usize;
    let mut block = vec![0u8; frame as usize * 8192];
    while left > 0 {
        let b = &mut block[..left.min(frame as usize * 8192)];
        file.read_exact(b)?;
        if layout.bytes == 1 && !layout.unsigned {
            b.iter_mut().for_each(|v| *v ^= 0x80);
        } else if !layout.turned {
            b.chunks_exact_mut(layout.bytes as usize).for_each(|s| s.reverse());
        }
        out.write_all(b)?;
        left -= b.len();
    }
    if size % 2 == 1 {
        out.write_all(&[0])?;
    }
    out.flush()?;
    Ok(Some(about))
}

/// Goes through the parts of the file: how the audio is stored, where it starts and its bytes.
fn find(file: &mut BufReader<File>, end: u64) -> Result<Option<(Aiff, Layout, u64, u64)>> {
    let mut head = [0u8; 12];
    file.read_exact(&mut head)?;
    let packed = &head[8..] == b"AIFC";
    let (mut about, mut audio) = (None, None);
    let mut at = 12;
    // Sizes come from the file, so a damaged one can point anywhere. This always moves on.
    while (about.is_none() || audio.is_none()) && at + 8 <= end {
        let mut head = [0u8; 8];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut head)?;
        let size = long(&head[4..]);
        match &head[..4] {
            b"COMM" => {
                let mut b = vec![];
                file.take(size.min(22)).read_to_end(&mut b)?;
                let Some(found) = stored(&b, packed) else { return Ok(None) };
                about = Some(found);
            }
            b"SSND" if at + 16 <= end => {
                let mut b = [0u8; 4];
                file.read_exact(&mut b)?;
                // One that was never closed has no size yet, and goes on to the end.
                let size = if size <= 8 { u64::MAX } else { size - 8 };
                audio = Some((at + 16 + long(&b), size.saturating_sub(long(&b))));
            }
            _ => {}
        }
        at += 8 + size + size % 2;
    }
    Ok(about.zip(audio).map(|((about, layout), (start, size))| (about, layout, start, size)))
}

fn long(b: &[u8]) -> u64 {
    b[..4].iter().fold(0, |n, v| n << 8 | *v as u64)
}

fn stored(b: &[u8], packed: bool) -> Option<(Aiff, Layout)> {
    let word = |at: usize| Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?));
    let (channels, bits) = (word(0)?, word(6)?);
    let frames = long(b.get(2..6)?);
    // The rate is a number with 80 bits: a power of two, then 64 bits to multiply it with.
    let power = (word(8)? & 0x7FFF) as i32 - 16383 - 63;
    let rate = u64::from_be_bytes(b.get(10..18)?.try_into().ok()?) as f64 * 2f64.powi(power);
    let kind = if packed { b.get(18..22)? } else { b"NONE" };
    // 20 bits are at the top of three bytes.
    let whole = bits.div_ceil(8);
    let (bytes, float, turned) = match kind {
        b"NONE" | b"twos" => (whole, false, false),
        b"sowt" => (whole, false, true),
        b"in24" => (3, false, false),
        b"in32" => (4, false, false),
        b"42ni" => (3, false, true),
        b"23ni" => (4, false, true),
        b"fl32" | b"FL32" => (4, true, false),
        b"fl64" | b"FL64" => (8, true, false),
        b"raw " => (1, false, true),
        _ => return None,
    };
    let fine = (1..=64).contains(&channels) && (1..=8).contains(&bytes) && (float || bytes <= 4);
    let layout = Layout { channels, bytes, float, turned, unsigned: kind == b"raw " };
    (fine && (1.0..1e7).contains(&rate)).then(|| (Aiff { rate: rate.round() as u32, frames }, layout))
}
