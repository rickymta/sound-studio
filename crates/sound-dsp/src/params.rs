//! Every adjustable value, shared lock-free between the interface and the audio threads.

use std::sync::atomic::{AtomicU32, Ordering};

#[repr(usize)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamId {
    VoiceGain,
    GateOn,
    GateAmount,
    VoiceLow,
    VoiceMid,
    VoiceHigh,
    CompOn,
    CompAmount,
    EchoMix,
    EchoTimeMs,
    EchoFeedback,
    ReverbMix,
    ReverbSize,
    MusicGain,
    MusicFxOn,
    MusicClarity,
    MusicAmbience,
    MusicWidth,
    MusicBass,
    MusicBoost,
    MusicLevelOn,
    MusicEq1,
    MusicEq2,
    MusicEq3,
    MusicEq4,
    MusicEq5,
    MusicEq6,
    MusicEq7,
    MusicEq8,
    MusicEq9,
    MusicEq10,
    DuckOn,
    DuckSensitivity,
    MusicPitch,
    MasterGain,
    AntiHowlOn,
    AmbientDuckOn,
}

#[derive(Clone, Copy, Debug)]
pub struct ParamSpec {
    pub id: ParamId,
    /// Name used by the interface and in saved files.
    pub key: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
}

const fn spec(id: ParamId, key: &'static str, min: f32, max: f32, default: f32) -> ParamSpec {
    ParamSpec {
        id,
        key,
        min,
        max,
        default,
    }
}

const COUNT: usize = 37;

/// In the order of `ParamId`. The three volumes start where a singer at arm's length and finished
/// music are about equally loud, a little below what Windows alone would play.
static SPECS: [ParamSpec; COUNT] = [
    spec(ParamId::VoiceGain, "voiceGain", -60.0, 12.0, 6.0),
    spec(ParamId::GateOn, "gateOn", 0.0, 1.0, 1.0),
    spec(ParamId::GateAmount, "gateAmount", 0.0, 1.0, 0.3),
    spec(ParamId::VoiceLow, "voiceLow", -12.0, 12.0, 0.0),
    spec(ParamId::VoiceMid, "voiceMid", -12.0, 12.0, 0.0),
    spec(ParamId::VoiceHigh, "voiceHigh", -12.0, 12.0, 0.0),
    spec(ParamId::CompOn, "compOn", 0.0, 1.0, 1.0),
    spec(ParamId::CompAmount, "compAmount", 0.0, 1.0, 0.3),
    spec(ParamId::EchoMix, "echoMix", 0.0, 1.0, 0.05),
    spec(ParamId::EchoTimeMs, "echoTimeMs", 50.0, 800.0, 250.0),
    spec(ParamId::EchoFeedback, "echoFeedback", 0.0, 0.85, 0.2),
    spec(ParamId::ReverbMix, "reverbMix", 0.0, 1.0, 0.2),
    spec(ParamId::ReverbSize, "reverbSize", 0.0, 1.0, 0.35),
    spec(ParamId::MusicGain, "musicGain", -60.0, 12.0, -8.0),
    spec(ParamId::MusicFxOn, "musicFxOn", 0.0, 1.0, 1.0),
    spec(ParamId::MusicClarity, "musicClarity", 0.0, 10.0, 3.0),
    spec(ParamId::MusicAmbience, "musicAmbience", 0.0, 10.0, 0.0),
    spec(ParamId::MusicWidth, "musicWidth", 0.0, 10.0, 2.0),
    spec(ParamId::MusicBass, "musicBass", 0.0, 10.0, 2.0),
    spec(ParamId::MusicBoost, "musicBoost", 0.0, 10.0, 0.0),
    spec(ParamId::MusicLevelOn, "musicLevelOn", 0.0, 1.0, 0.0),
    spec(ParamId::MusicEq1, "musicEq1", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq2, "musicEq2", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq3, "musicEq3", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq4, "musicEq4", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq5, "musicEq5", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq6, "musicEq6", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq7, "musicEq7", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq8, "musicEq8", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq9, "musicEq9", -12.0, 12.0, 0.0),
    spec(ParamId::MusicEq10, "musicEq10", -12.0, 12.0, 0.0),
    spec(ParamId::DuckOn, "duckOn", 0.0, 1.0, 0.0),
    spec(ParamId::DuckSensitivity, "duckSensitivity", 0.0, 1.0, 0.5),
    spec(ParamId::MusicPitch, "musicPitch", -6.0, 6.0, 0.0),
    // Not on screen. The user compared: 25 % here was as loud as 20 % with FxSound, which is
    // 3 dB, and the limiter takes back a little.
    spec(ParamId::MasterGain, "masterGain", -60.0, 6.0, 4.5),
    spec(ParamId::AntiHowlOn, "antiHowlOn", 0.0, 1.0, 1.0),
    spec(ParamId::AmbientDuckOn, "ambientDuckOn", 0.0, 1.0, 1.0),
];

pub fn specs() -> &'static [ParamSpec] {
    &SPECS
}

pub fn by_key(key: &str) -> Option<ParamId> {
    SPECS.iter().find(|s| s.key == key).map(|s| s.id)
}

/// Current values. Reading and writing never block.
pub struct ParamStore {
    values: [AtomicU32; COUNT],
}

impl ParamStore {
    pub fn new() -> Self {
        Self {
            values: std::array::from_fn(|i| AtomicU32::new(SPECS[i].default.to_bits())),
        }
    }

    pub fn get(&self, id: ParamId) -> f32 {
        f32::from_bits(self.values[id as usize].load(Ordering::Relaxed))
    }

    pub fn is_on(&self, id: ParamId) -> bool {
        self.get(id) >= 0.5
    }

    /// Stores `v` limited to the allowed range and returns what was stored.
    /// Switches and the key change snap to whole numbers. NaN changes nothing.
    pub fn set(&self, id: ParamId, v: f32) -> f32 {
        if v.is_nan() {
            return self.get(id);
        }
        let s = &SPECS[id as usize];
        let mut v = v.clamp(s.min, s.max);
        if matches!(
            id,
            ParamId::GateOn
                | ParamId::CompOn
                | ParamId::DuckOn
                | ParamId::MusicFxOn
                | ParamId::MusicLevelOn
                | ParamId::AntiHowlOn
                | ParamId::MusicPitch
        ) {
            v = v.round();
        }
        self.values[id as usize].store(v.to_bits(), Ordering::Relaxed);
        v
    }
}

impl Default for ParamStore {
    fn default() -> Self {
        Self::new()
    }
}

pub fn db_to_gain(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_clamps() {
        let p = ParamStore::new();
        assert_eq!(p.set(ParamId::EchoFeedback, 2.0), 0.85);
        assert_eq!(p.set(ParamId::MusicPitch, 1.6), 2.0);
        p.set(ParamId::EchoMix, 0.4);
        assert_eq!(p.set(ParamId::EchoMix, f32::NAN), 0.4);
        assert_eq!(p.set(ParamId::VoiceGain, f32::INFINITY), 12.0);
    }

    #[test]
    fn keys_round_trip() {
        for (i, s) in specs().iter().enumerate() {
            assert_eq!(s.id as usize, i, "{} is out of order", s.key);
            assert_eq!(by_key(s.key), Some(s.id));
            assert!(s.min <= s.default && s.default <= s.max);
        }
        assert_eq!(by_key("nope"), None);
    }
}
