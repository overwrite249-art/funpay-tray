//! Notification sounds are synthesized, so nothing has to be shipped or loaded.
const RATE: u32 = 22_050;

pub const BUILT_IN: [(&str, &str, &str); 5] = [
    ("drop", "Drop", "Крапля"),
    ("chime", "Chime", "Дзвіночок"),
    ("coin", "Coin", "Монетка"),
    ("knock", "Knock", "Стукіт"),
    ("none", "No sound", "Без звуку"),
];

/// A mono 16-bit WAV file for a built-in sound, or `None` for unknown names.
pub fn wav(name: &str, volume: f32) -> Option<Vec<u8>> {
    use std::f32::consts::TAU;
    // (start, length, from Hz, to Hz, decay, gain)
    let notes: &[(f32, f32, f32, f32, f32, f32)] = match name {
        "drop" => &[(0.0, 0.22, 420.0, 980.0, 16.0, 0.9), (0.10, 0.30, 700.0, 1480.0, 14.0, 0.6)],
        "chime" => &[(0.0, 0.9, 880.0, 880.0, 5.0, 0.55), (0.12, 0.9, 1318.5, 1318.5, 5.0, 0.5)],
        "coin" => &[(0.0, 0.09, 987.8, 987.8, 6.0, 0.6), (0.08, 0.5, 1318.5, 1318.5, 8.0, 0.6)],
        "knock" => &[(0.0, 0.12, 190.0, 95.0, 34.0, 1.0), (0.14, 0.14, 190.0, 95.0, 34.0, 0.8)],
        _ => return None,
    };
    let len = notes.iter().map(|n| n.0 + n.1).fold(0.0, f32::max);
    let mut buf = vec![0f32; (len * RATE as f32) as usize + 1];
    for &(start, dur, from, to, decay, gain) in notes {
        let at = (start * RATE as f32) as usize;
        let mut phase = 0.0;
        for i in 0..(dur * RATE as f32) as usize {
            let t = i as f32 / RATE as f32;
            phase += TAU * (from + (to - from) * (t / dur)) / RATE as f32;
            let attack = (t / 0.004).min(1.0);
            let release = ((dur - t) / 0.02).min(1.0);
            let tone = phase.sin() + 0.18 * (phase * 2.0).sin();
            buf[at + i] += tone * attack * release * (-decay * t).exp() * gain;
        }
    }
    let peak = buf.iter().fold(0.01f32, |m, v| m.max(v.abs()));
    let k = volume.clamp(0.0, 1.0) * 0.85 * f32::from(i16::MAX) / peak;
    let bytes = (buf.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&bytes.to_le_bytes());
    for v in buf {
        out.extend_from_slice(&((v * k) as i16).to_le_bytes());
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_sounds_are_valid_and_not_clipped() {
        for (name, ..) in BUILT_IN.iter().filter(|b| b.0 != "none") {
            let w = wav(name, 1.0).unwrap();
            assert_eq!(&w[..4], b"RIFF");
            assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()) as usize, w.len() - 44);
            let peak = w[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap();
            assert!((26_000..32_000).contains(&peak), "{name}: {peak}");
        }
        assert!(wav("none", 1.0).is_none());
    }
}
