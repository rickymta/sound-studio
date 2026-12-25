# karaoke-dsp: Mixer interface (from the ks-dsp session, branch claude/dsp-791bf2)

```rust
pub struct MixBuses<'a> { pub mic: &'a [f32] /* mono */, pub music: &'a mut [f32], pub voice: &'a mut [f32], pub mix: &'a mut [f32] } // stereo interleaved
impl Mixer {
  pub fn new(p: Arc<ParamStore>) -> Self;
  pub fn process(&mut self, b: MixBuses<'_>, voice_ext: f32, music_ext: f32); // linear gains, limited to 0..=1
  pub fn flags(&self) -> Arc<MixFlags>;
}
impl MixFlags { pub fn take_howl_ducked(&self) -> bool; } // true once per event; poll outside the audio thread
```

- `voice` and `music` come out BEFORE MasterGain and the Windows volume; only `mix` has them. So the
  recorder's giong.wav and nhac.wav do not depend on speaker volume, but tron.wav taken from `mix` does.
- `mix` is 48 samples (1 ms, `limiter::LOOKAHEAD`) later than `voice` and `music`; the recorder
  must shift it if the files are to line up exactly.
- Any block length works; NaN/infinite input is replaced inside. Nothing allocates in `process`.
