//! Times a transcription: `cargo run --release -p creso-speech --example transcribe -- MODEL PCM`.
//! `PCM` is raw signed 16-bit little-endian mono audio at 16 kHz.

use std::{io::Write as _, path::PathBuf, time::Instant};

use creso_speech::{SpeechLanguage, Transcriber};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(model), Some(pcm)) = (args.next(), args.next()) else {
        return Err("usage: transcribe MODEL PCM".into());
    };
    let samples: Vec<i16> = std::fs::read(pcm)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| i16::from_le_bytes(*bytes))
        .collect();
    let transcriber = Transcriber::new(model);
    let mut out = std::io::stdout().lock();
    let start = Instant::now();
    transcriber.preload()?;
    writeln!(out, "load: {:.2?}", start.elapsed())?;
    for _ in 0..2 {
        let start = Instant::now();
        let text = transcriber.transcribe::<&str>(&samples, SpeechLanguage::Auto, &[])?;
        writeln!(out, "transcribe: {:.2?}: {text}", start.elapsed())?;
    }
    Ok(())
}
