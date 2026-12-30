//! Last Fader's library: audio I/O, recipes, metering, matched previews and the
//! contract that every processing backend implements.
//!
//! The library never prints, never touches the network and never modifies its input.

pub mod aiff;
pub mod audio;
pub mod declip;
pub mod deep;
pub mod describe;
pub mod destination;
pub mod dsp;
pub mod error;
pub mod facts;
pub mod faults;
pub mod finished;
pub mod fit;
pub mod fixtures;
pub mod harm;
pub mod heard;
pub mod limiter;
pub mod meter;
pub mod mono;
pub mod native;
pub mod note;
pub mod phrases;
pub mod preview;
pub mod recipe;
pub mod records;
pub mod relate;
pub mod render;
pub mod reply;
pub mod resample;
pub mod sound;
pub mod styles;
pub mod tame;
pub mod tone;
pub mod vinyl;
mod wav;
pub mod words;

pub use audio::{read_wav, write_wav, Audio, Format, WavInfo};
pub use error::{Error, Result};
pub use meter::{measure, Measurement};
pub use native::Native;
pub use recipe::Recipe;
pub use render::{render, Backend, Rendered};

pub const WORK_RATE: u32 = 48_000;
pub const SCHEMA_VERSION: u32 = 1;
