//! Converts between the sample formats devices use and the app's own `f32`.

use wasapi::{SampleType, WaveFormat};

use crate::devices::AudioError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleKind {
    F32,
    I32,
    /// 24 valid bits at the top of a 32-bit word.
    I24In32,
    /// 24 bits packed in three bytes.
    I24,
    I16,
}

impl SampleKind {
    /// Best first.
    const ALL: [Self; 5] = [Self::F32, Self::I32, Self::I24In32, Self::I24, Self::I16];

    /// Size of one sample.
    pub fn bytes(self) -> usize {
        match self {
            Self::F32 | Self::I32 | Self::I24In32 => 4,
            Self::I24 => 3,
            Self::I16 => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamFormat {
    pub rate: u32,
    pub channels: u16,
    pub kind: SampleKind,
}

impl StreamFormat {
    /// Size of one frame: one sample for every channel.
    pub fn frame_bytes(&self) -> usize {
        self.kind.bytes() * usize::from(self.channels)
    }

    pub(crate) fn to_wave(self) -> WaveFormat {
        let (stored, valid, kind) = match self.kind {
            SampleKind::F32 => (32, 32, SampleType::Float),
            SampleKind::I32 => (32, 32, SampleType::Int),
            SampleKind::I24In32 => (32, 24, SampleType::Int),
            SampleKind::I24 => (24, 24, SampleType::Int),
            SampleKind::I16 => (16, 16, SampleType::Int),
        };
        let channels = usize::from(self.channels);
        WaveFormat::new(stored, valid, kind, self.rate as usize, channels, None)
    }

    pub(crate) fn from_wave(wave: &WaveFormat) -> Result<Self, AudioError> {
        let bits = (wave.get_bitspersample(), wave.get_validbitspersample());
        let kind = match (wave.get_subformat()?, bits) {
            (SampleType::Float, (32, _)) => SampleKind::F32,
            (SampleType::Int, (32, 32)) => SampleKind::I32,
            (SampleType::Int, (32, 24)) => SampleKind::I24In32,
            (SampleType::Int, (24, 24)) => SampleKind::I24,
            (SampleType::Int, (16, 16)) => SampleKind::I16,
            _ => return Err(AudioError::FormatUnsupported),
        };
        Ok(Self {
            rate: wave.get_samplespersec(),
            channels: wave.get_nchannels(),
            kind,
        })
    }
}

const I16_SCALE: f32 = 32_768.0;
const I24_SCALE: f32 = 8_388_608.0;
const I32_SCALE: f64 = 2_147_483_648.0;

/// Reads device samples. Returns how many were written to `out`. Values that are not numbers
/// become silence, because one of them would stick in every effect with a memory.
pub fn decode_to_f32(fmt: &StreamFormat, bytes: &[u8], out: &mut [f32]) -> usize {
    match fmt.kind {
        SampleKind::F32 => decode(bytes, out, |b| {
            let x = f32::from_le_bytes(b);
            if x.is_finite() { x } else { 0.0 }
        }),
        SampleKind::I32 | SampleKind::I24In32 => decode(bytes, out, |b| {
            (f64::from(i32::from_le_bytes(b)) / I32_SCALE) as f32
        }),
        SampleKind::I24 => decode(bytes, out, |[a, b, c]| {
            // Placed at the top of the word, so the shift back down carries the sign.
            (i32::from_le_bytes([0, a, b, c]) >> 8) as f32 / I24_SCALE
        }),
        SampleKind::I16 => decode(bytes, out, |b| f32::from(i16::from_le_bytes(b)) / I16_SCALE),
    }
}

fn decode<const N: usize>(bytes: &[u8], out: &mut [f32], read: impl Fn([u8; N]) -> f32) -> usize {
    let (words, _) = bytes.as_chunks::<N>();
    for (x, &word) in out.iter_mut().zip(words) {
        *x = read(word);
    }
    out.len().min(words.len())
}

/// Writes device samples. Returns how many were written. Anything beyond ±1 is clamped, and
/// values that are not numbers become silence.
pub fn encode_from_f32(fmt: &StreamFormat, samples: &[f32], out: &mut [u8]) -> usize {
    // Float to integer casts saturate, so +1.0 becomes the largest value instead of wrapping.
    let i24 = |x: f32| ((x * I24_SCALE).round() as i32).min(0x7F_FFFF);
    match fmt.kind {
        SampleKind::F32 => encode(samples, out, f32::to_le_bytes),
        SampleKind::I32 => encode(samples, out, |x| {
            ((f64::from(x) * I32_SCALE).round() as i32).to_le_bytes()
        }),
        SampleKind::I24In32 => encode(samples, out, |x| (i24(x) << 8).to_le_bytes()),
        SampleKind::I24 => encode(samples, out, |x| {
            let [a, b, c, _] = i24(x).to_le_bytes();
            [a, b, c]
        }),
        SampleKind::I16 => encode(samples, out, |x| {
            ((x * I16_SCALE).round() as i16).to_le_bytes()
        }),
    }
}

fn encode<const N: usize>(
    samples: &[f32],
    out: &mut [u8],
    write: impl Fn(f32) -> [u8; N],
) -> usize {
    let (words, _) = out.as_chunks_mut::<N>();
    for (word, &x) in words.iter_mut().zip(samples) {
        *word = write(if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) });
    }
    samples.len().min(words.len())
}

/// Formats to try when taking a device for the app alone, best first.
pub fn exclusive_candidates() -> Vec<StreamFormat> {
    let mut all = Vec::new();
    for rate in [48_000, 44_100] {
        for channels in [2, 1] {
            all.extend(SampleKind::ALL.map(|kind| StreamFormat {
                rate,
                channels,
                kind,
            }));
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [SampleKind; 5] = [
        SampleKind::F32,
        SampleKind::I32,
        SampleKind::I24In32,
        SampleKind::I24,
        SampleKind::I16,
    ];

    fn stereo(kind: SampleKind) -> StreamFormat {
        StreamFormat {
            rate: 48_000,
            channels: 2,
            kind,
        }
    }

    fn round_trip(kind: SampleKind, samples: &[f32]) -> Vec<f32> {
        let mut bytes = vec![0; samples.len() * kind.bytes()];
        assert_eq!(
            encode_from_f32(&stereo(kind), samples, &mut bytes),
            samples.len()
        );
        let mut back = vec![9.0; samples.len()];
        assert_eq!(
            decode_to_f32(&stereo(kind), &bytes, &mut back),
            samples.len()
        );
        back
    }

    #[test]
    fn round_trip_is_within_one_step() {
        let samples: Vec<f32> = (-1000..=1000).map(|i| i as f32 / 1000.0).collect();
        for kind in KINDS {
            let step = match kind {
                SampleKind::F32 => 0.0,
                // An f32 holds 24 significant bits, so it cannot be more exact than that.
                SampleKind::I32 | SampleKind::I24In32 | SampleKind::I24 => 1.0 / 8_388_608.0,
                SampleKind::I16 => 1.0 / 32_768.0,
            };
            for (a, b) in samples.iter().zip(round_trip(kind, &samples)) {
                assert!((a - b).abs() <= step, "{kind:?}: {a} became {b}");
            }
        }
    }

    #[test]
    fn too_loud_is_clamped_and_never_wraps() {
        for kind in KINDS {
            let back = round_trip(kind, &[2.0, -2.0, f32::INFINITY, f32::NEG_INFINITY]);
            for (value, sign) in back.iter().zip([1.0, -1.0, 1.0, -1.0]) {
                assert!((value - sign).abs() <= 1.0 / 32_768.0, "{kind:?}: {value}");
            }
        }
    }

    #[test]
    fn nan_is_written_as_silence() {
        for kind in KINDS {
            assert_eq!(round_trip(kind, &[f32::NAN, 0.5])[0], 0.0, "{kind:?}");
        }
    }

    #[test]
    fn nan_from_a_driver_is_read_as_silence() {
        let bytes: Vec<u8> = [f32::NAN, f32::INFINITY, 0.25]
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect();
        let mut out = [9.0; 3];
        decode_to_f32(&stereo(SampleKind::F32), &bytes, &mut out);
        assert_eq!(out, [0.0, 0.0, 0.25]);
    }

    #[test]
    fn byte_layout_matches_windows() {
        let encode = |kind: SampleKind| {
            let mut bytes = vec![0; kind.bytes()];
            encode_from_f32(&stereo(kind), &[0.5], &mut bytes);
            bytes
        };
        assert_eq!(encode(SampleKind::I16), [0x00, 0x40]);
        assert_eq!(encode(SampleKind::I24), [0x00, 0x00, 0x40]);
        // The 24 valid bits sit at the top of the 32.
        assert_eq!(encode(SampleKind::I24In32), [0x00, 0x00, 0x00, 0x40]);
        assert_eq!(encode(SampleKind::I32), [0x00, 0x00, 0x00, 0x40]);
    }

    #[test]
    fn the_shorter_side_decides_how_much_is_converted() {
        let mut bytes = [0; 5];
        assert_eq!(
            encode_from_f32(&stereo(SampleKind::I16), &[0.1; 9], &mut bytes),
            2
        );
        let mut out = [0.0; 1];
        assert_eq!(decode_to_f32(&stereo(SampleKind::I16), &bytes, &mut out), 1);
    }

    #[test]
    fn best_exclusive_format_comes_first() {
        let all = exclusive_candidates();
        assert_eq!(all.len(), 20);
        assert_eq!(all[0], stereo(SampleKind::F32));
        let last = StreamFormat {
            rate: 44_100,
            channels: 1,
            kind: SampleKind::I16,
        };
        assert_eq!(all[19], last);
        assert!(all[..10].iter().all(|f| f.rate == 48_000));
        // Losing a channel is worse than losing bits.
        assert!(all[..5].iter().all(|f| f.channels == 2));
    }

    #[test]
    fn windows_formats_convert_both_ways() {
        for format in exclusive_candidates() {
            assert_eq!(StreamFormat::from_wave(&format.to_wave()), Ok(format));
        }
    }
}
