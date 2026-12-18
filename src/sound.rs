//! Short chime for newly unlocked badges. Synthesized at runtime (no sound file in the
//! program) and played asynchronously, so the game does not stutter. Off with
//! `badge_sound: false` in config.json or on the statistics page.

use std::sync::OnceLock;

const RATE: u32 = 44_100;

/// A mono 16-bit WAV with bell-like notes: (frequency in Hz, start in seconds).
fn wav(notes: &[(f32, f32)], seconds: f32) -> Vec<u8> {
    let n = (RATE as f32 * seconds) as usize;
    let mut samples = vec![0f32; n];
    for &(freq, start) in notes {
        let from = (start * RATE as f32) as usize;
        for (i, s) in samples.iter_mut().enumerate().skip(from) {
            let t = (i - from) as f32 / RATE as f32;
            let attack = (t / 0.004).min(1.0);
            let envelope = attack * (-t / 0.22).exp();
            let w = std::f32::consts::TAU * freq * t;
            *s += envelope * (w.sin() + 0.35 * (2.0 * w).sin() + 0.12 * (3.0 * w).sin());
        }
    }
    let peak = samples.iter().fold(0f32, |m, s| m.max(s.abs())).max(1e-6);
    let data: Vec<u8> = samples.iter().flat_map(|s| ((s / peak * 0.32 * i16::MAX as f32) as i16).to_le_bytes()).collect();
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    out
}

/// Two quick rising notes for an ordinary badge.
fn small() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| wav(&[(1318.5, 0.0), (1975.5, 0.09)], 0.8))
}

/// A rising arpeggio for epic and legendary badges, high milestones and level ups.
fn big() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| wav(&[(1046.5, 0.0), (1318.5, 0.08), (1568.0, 0.16), (2093.0, 0.24), (2637.0, 0.32)], 1.3))
}

/// Plays the chime without waiting. The WAV lives in a static, so it outlives the playback.
pub fn chime(special: bool) {
    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    let wav = if special { big() } else { small() };
    unsafe {
        let _ = PlaySoundW(windows::core::PCWSTR(wav.as_ptr() as *const u16), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn wav_header() {
        let w = super::small();
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize, w.len() - 8);
        assert!(super::big().len() > w.len());
    }
}
