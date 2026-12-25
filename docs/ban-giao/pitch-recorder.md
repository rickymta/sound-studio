# pitch-shift and recorder: hand-over (branch claude/pitch-recorder-21efd6)

## PitchShifter
- Call `set_semitones` per block (cheap if unchanged, clamped to -6..6), then `process` with equal-length interleaved stereo, any block size.
- `latency_frames()` is 0 at key 0, 3840 (80 ms) otherwise, and changes as soon as the key is set.
- Leaving key 0: music goes on unchanged for 80 ms, then a 50 ms crossfade. Returning: only the crossfade.
- Interval is 768, not 960: at 960, 440 Hz at key -5 is 0.54 % off (limit 0.5 %).

## Recorder
- `voice`, `music`, `mix` are all interleaved STEREO, same length.
- `RecorderTap::push_silence(frames)` for output switches; `dropped()` for a live count.
- `Recorder::error()` is set when a recording ended by itself (`DiskFull` -> notice `diskFull`); files are finished by then. `RecordResult.error` also covers an error during the last flush.
- `stop()` waits for the disk: not on an audio thread. Drop the tap off the audio thread too (may free 5.7 MB).
- Dropping `Recorder` ends the recording properly.
