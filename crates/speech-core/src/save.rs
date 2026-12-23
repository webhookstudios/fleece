//! Speech as sound files.

use crate::RATE;

fn whole_numbers(samples: &[f32]) -> impl Iterator<Item = i16> + '_ {
    samples.iter().map(|s| (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
}

/// A WAV file: 16-bit, one channel. Larger, with nothing lost.
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // plain samples
    out.extend(1u16.to_le_bytes()); // one channel
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(whole_numbers(samples).flat_map(i16::to_le_bytes));
    out
}

/// An MP3 file: small, and plays anywhere.
pub fn mp3(samples: &[f32]) -> Result<Vec<u8>, String> {
    let err = |e: shine_rs::EncoderError| format!("Couldn't make the MP3: {e}");
    let config = shine_rs::Mp3EncoderConfig::new().sample_rate(RATE).bitrate(96).channels(1).stereo_mode(shine_rs::StereoMode::Mono);
    let mut encoder = shine_rs::Mp3Encoder::new(config).map_err(err)?;
    let pcm: Vec<i16> = whole_numbers(samples).collect();
    if pcm.is_empty() {
        return Err("There is nothing to save yet.".into());
    }
    let mut out = encoder.encode_interleaved(&pcm).map_err(err)?.concat();
    out.extend(encoder.finish().map_err(err)?);
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn makes_both_kinds() {
        let tone: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.115).sin() * 0.4).collect();
        let wav = super::wav(&tone);
        assert_eq!((&wav[..4], wav.len()), (&b"RIFF"[..], 44 + 48_000));
        let mp3 = super::mp3(&tone).unwrap();
        assert!(mp3[0] == 0xff && mp3[1] & 0xe0 == 0xe0, "starts with an MP3 frame");
        // A second at 96 kbit/s is 12,000 bytes.
        assert!((11_000..14_000).contains(&mp3.len()), "{}", mp3.len());
        assert!(super::mp3(&[]).is_err());
    }
}
