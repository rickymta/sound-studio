# audio-io: hand-over (Tasks 2, 3, code of 4)

Branch `claude/audio-io-0b1490`. Nothing that opens a stream has run on real hardware.

## Interfaces: all as in the plan, plus
- `stream::MAX_FILL_FRAMES` (1024): `RenderSource::fill` never gets more frames; longer periods come
  as several calls. Size the engine's scratch buffers with it.
- `SampleKind::bytes()`, `StreamFormat::frame_bytes()`.
- `DeviceInfo`, `DeviceKind`, `Direction`, `OpenMode` are serde camelCase; `AudioError` is Clone + PartialEq, not serde.
- Dropping a `StreamHandle` stops it too.
- `Forbidden` is never returned by `open_*`; `Engine::validate` has to do that check.

## For the engine
- The mic target fill needs the render period, known only after `open_render`, when the source has
  already been handed over. The probe solves it with an atomic target: silence while it is 0, then
  drop the backlog and create the `DriftResampler` (no allocation) on the first fill. See `Input` in latency_probe.rs.
- `CaptureSink` gets the device's own rate and channel count (shared mode can be more than 2).
- `on_error` runs on the stream thread after the device is released; do not wait on other locks there.
  `watch_devices` calls back on its own thread, 200 ms after a burst began; calling `list_devices` there is fine.
- There are two `CableInput` devices ("CABLE Input" and "CABLE In 16ch"); choose the one without "16ch".
- `suggest_mic` follows the plan (default, else first real one). On this PC the default is CABLE
  Output and the first real one is the Razer headset mic, not the fifine.
- Two monitors share the exact name "HKC-MB27T1Q (NVIDIA High Definition Audio)"; only ids tell them apart.
- Exclusive mode of the mic makes other apps lose it while a stream runs.

## Hardware runs (ask the user first; quote names)
    cargo run --release -p karaoke-audio --bin latency-probe -- list
    cargo run --release -p karaoke-audio --bin latency-probe -- measure --mic fifine --out "Speakers (High"
    cargo run --release -p karaoke-audio --bin latency-probe -- measure --mic fifine --out "Razer Audio Controller - Chat"
    cargo run --release -p karaoke-audio --bin latency-probe -- measure --mic fifine --out "Razer Audio Controller - Chat" --shared
    cargo run --release -p karaoke-audio --bin latency-probe -- pass --mic fifine --out "Speakers (High" --music --seconds 600
    cargo run --release -p karaoke-audio --bin latency-probe -- pass --mic fifine --out "Razer Audio Controller - Chat" --music --seconds 600
    cargo run --release -p karaoke-audio --bin latency-probe -- cable-volume
    cargo test -p karaoke-audio --lib opens_every_device -- --ignored --nocapture

- `measure`: 12 s, clicks at -12 dBFS. `pass`: voice at -12 dB unless `--gain <dB>`; can howl.
- `cable-volume`: tone into CABLE Input, sets its volume to 100 % then 50 %, puts it back. Ctrl+C
  skips putting it back; the old value is printed first.
- `opens_every_device`: silent, but takes every device exclusively for 1 s, so other sound cuts out.
