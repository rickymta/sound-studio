# KaraokeStudio Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** App Windows lấy giọng từ micro và nhạc từ VB-CABLE, xử lý, trộn rồi phát ra thiết bị người dùng chọn với độ trễ đủ thấp để hát.

**Architecture:** Lõi Rust gồm DSP thuần (không biết gì về thiết bị), đường âm thanh WASAPI và phần đổi/trả loa mặc định; Tauri chỉ là lớp mỏng nối lõi với giao diện React. Luồng phát là nhịp chính: mỗi nhịp nó kéo giọng và nhạc từ hai ring buffer qua bộ bù lệch đồng hồ, xử lý, trộn, ghi ra loa. Một tiến trình canh riêng trả loa mặc định khi app chết.

**Tech Stack:** Rust 1.90+ edition 2024, `wasapi` 0.28, `windows` 0.62.2 (đúng bản `wasapi` dùng), `rtrb` 0.4, `hound` 3.5, `realfft`, `dirs` 6, `serde`, `thiserror` 2, `cc`; Signalsmith Stretch (C++, MIT); Tauri 2, React 19, TypeScript, Tailwind 4, zustand, vitest; pnpm.

**Spec:** `docs/superpowers/specs/2026-12-25-karaoke-studio-design.md`

## Global Constraints

- Chỉ Windows 11. Giao diện tiếng Việt. Không tài khoản, không gửi dữ liệu ra ngoài. Không push, không phát hành khi người dùng chưa nói.
- Âm thanh nội bộ là `f32`, 48 000 Hz. Giọng mono đến trước echo/vang, sau đó stereo xen kẽ (L, R).
- Luồng phát, luồng micro và mọi hàm `process` trong `karaoke-dsp`: không cấp phát, không khoá, không ghi đĩa, không log.
- Thông số thay đổi được làm mượt 20 ms để không lách tách.
- Mục tiêu trễ micro → loa: dưới 20 ms (loa bo mạch chủ), dưới 25 ms (chiếm riêng), dưới 35 ms (dùng chung nhịp 10 ms).
- Đường nhạc trễ tối đa 60 ms khi tông 0; đổi tông thêm tối đa 100 ms.
- Mỗi lần mở app, tiếng ở trạng thái tắt.
- CABLE và FxSound không được làm thiết bị phát; CABLE Output không được làm micro hát.
- Không đóng gói, không tự cài VB-CABLE. Không tự tắt FxSound hay DeckStudio.
- `unsafe_code = "forbid"` trong `karaoke-dsp`; `unsafe` ở crate khác phải có chú thích `SAFETY`.
- Test cần thiết bị thật đánh dấu `#[ignore = "needs audio hardware"]`. Bước phát tiếng, đổi loa mặc định hoặc cần đặt micro: báo người dùng trước khi chạy.
- App chạy từ phiên Claude ghi HKCU và `%APPDATA%` vào bản sao riêng. Bước kiểm tra RunOnce phải do người dùng mở app.

## Review Focus

1. Bấm Bật/Tắt liên tục, hoặc Bật khi loa mặc định đã là CABLE sau lần lỗi trước: loa cũ đã lưu không bao giờ bị ghi đè bằng CABLE (Task 5).
2. Micro hoặc loa chỉ nhận 44,1 kHz, 16-bit hoặc mono ở chế độ riêng: vẫn chạy đúng cao độ, hoặc lùi về dùng chung (Task 3).
3. Một mẫu NaN/vô cực từ driver: không kẹt lại trong echo/vang làm mất tiếng mãi (Task 7).
4. File cài đặt hoặc mẫu bị hỏng, dở dang hay từ bản mới hơn: app vẫn mở, file hỏng được giữ lại với đuôi `.bad` (Task 9).
5. Thu âm quá 4 giờ, chạm giới hạn 4 GB của WAV: tự sang phần tiếp theo, không hỏng file (Task 12).

## File Structure

```
Cargo.toml, rustfmt.toml, package.json, vite/ts/eslint config   (theo khuôn H:\Work\curl-studio)
crates/karaoke-dsp/src/
  params.rs  smooth.rs  biquad.rs  gate.rs  compressor.rs  echo.rs  reverb.rs
  limiter.rs  howl.rs  duck.rs  drift.rs  voice.rs  music.rs  mixer.rs
crates/pitch-shift/  build.rs  cpp/{shim.cpp,vendor/…}  src/lib.rs
crates/karaoke-audio/src/
  format.rs  devices.rs  stream.rs  engine.rs  recorder.rs  volume.rs
  bin/latency_probe.rs
crates/karaoke-routing/src/
  policy.rs  state.rs  router.rs  runonce.rs  bin/karaoke_guard.rs
src-tauri/src/  lib.rs  main.rs  session.rs  commands.rs  settings.rs  presets.rs  power.rs
src/  App.tsx  lib/{api,types,params}.ts  stores/session.ts
      components/{TopBar,VoicePanel,MusicPanel,MasterPanel,Fader,Meter,Notices}.tsx
```

---

## Phần A: Bản thử, có điểm dừng

### Task 1: Workspace, thông số và ring có bù lệch đồng hồ

**Files:** Create: workspace `Cargo.toml`, `rustfmt.toml`, `.gitignore`, `crates/karaoke-dsp/{Cargo.toml,src/lib.rs,src/params.rs,src/smooth.rs,src/drift.rs}`. Test: trong từng module.

**Interfaces — Produces:**
```rust
pub const SAMPLE_RATE: u32 = 48_000;
#[repr(usize)] pub enum ParamId { VoiceGain, GateOn, GateAmount, VoiceLow, VoiceMid, VoiceHigh,
  CompOn, CompAmount, EchoMix, EchoTimeMs, EchoFeedback, ReverbMix, ReverbSize,
  MusicGain, MusicLow, MusicMid, MusicHigh, DuckOn, DuckSensitivity, MusicPitch,
  MasterGain, AntiHowlOn }
pub struct ParamSpec { pub id: ParamId, pub key: &'static str, pub min: f32, pub max: f32, pub default: f32 }
pub fn specs() -> &'static [ParamSpec];
pub fn by_key(key: &str) -> Option<ParamId>;
pub struct ParamStore; // mảng AtomicU32 chứa bit f32
impl ParamStore { pub fn new() -> Self; pub fn get(&self, id: ParamId) -> f32; pub fn set(&self, id: ParamId, v: f32) -> f32 /* giá trị sau khi kẹp */; }
pub struct Smoothed; impl Smoothed { pub fn new(v: f32, ms: f32) -> Self; pub fn set(&mut self, target: f32); pub fn next(&mut self) -> f32; }
pub trait FrameSource { fn available(&self) -> usize; fn pop(&mut self, frame: &mut [f32]) -> bool; }
pub struct DriftResampler; impl DriftResampler {
  pub fn new(channels: usize, nominal_ratio: f64, target_fill: usize) -> Self;
  pub fn pull(&mut self, src: &mut dyn FrameSource, out: &mut [f32]) -> PullStatus; } // Ok | Underrun
```
`key` là camelCase của tên. Khoảng và mặc định:

| Thông số | min..max | mặc định |
|---|---|---|
| VoiceGain, MusicGain (dB) | −60..12 | 0 |
| các dải Low/Mid/High (dB) | −12..12 | 0 |
| GateOn, CompOn, AntiHowlOn | 0..1 | 1 |
| DuckOn | 0..1 | 0 |
| GateAmount, CompAmount | 0..1 | 0.3 |
| DuckSensitivity | 0..1 | 0.5 |
| EchoMix / EchoTimeMs / EchoFeedback | 0..1 / 50..800 / 0..0.85 | 0.05 / 250 / 0.2 |
| ReverbMix / ReverbSize | 0..1 | 0.2 / 0.35 |
| MusicPitch (nửa cung, làm tròn số nguyên) | −6..6 | 0 |
| MasterGain (dB) | −60..6 | −20 |

- [ ] **Step 1: Viết test**
  - `set_clamps`: `set(EchoFeedback, 2.0) == 0.85`; `set(MusicPitch, 1.6) == 2.0`; `set(x, NAN)` giữ nguyên giá trị cũ.
  - `keys_round_trip`: mọi `specs()` có `by_key(key) == Some(id)`, thứ tự khớp `id as usize`.
  - `smoothed_has_no_jump`: từ 0 lên 1, chênh lệch giữa hai mẫu ≤ 0.01, đạt ≥ 0.99 sau 100 ms.
  - `drift_holds_fill`: giả lập nguồn nhanh +200 ppm rồi −200 ppm, mỗi chiều 2 giờ âm thanh, nguồn đến theo khối 144 và kéo ra theo khối 128: không underrun sau giây đầu; mức đệm luôn trong `target_fill` ± 288.
  - `drift_keeps_pitch`: sin 1 kHz qua bộ này lệch dưới 0,1 %, SNR ≥ 60 dB.
  - `ratio_44100`: `nominal_ratio = 44100/48000`, sin 1 kHz vẫn ra 1 kHz ± 0,1 %.
- [ ] **Step 2:** `cargo test -p karaoke-dsp`. Expected: FAIL (chưa có kiểu).
- [ ] **Step 3: Cài đặt.** `DriftResampler`: nội suy Hermite bậc 3 với vị trí phân số; tỉ lệ = `nominal_ratio * (1 + c)`, `c` từ bộ điều khiển PI trên mức đệm đã lọc thông thấp 1 giây, kẹp ±0,5 %. Underrun: phát lặng, nạp lại đủ `target_fill` rồi mới tiếp.
- [ ] **Step 4:** `cargo test -p karaoke-dsp` → PASS; `cargo clippy --workspace -- -D warnings` sạch.
- [ ] **Step 5: Commit** `feat(dsp): params and clock-drift resampler`

### Task 2: Danh sách thiết bị và cách mở

**Files:** Create: `crates/karaoke-audio/{Cargo.toml,src/lib.rs,src/devices.rs}`.

**Interfaces — Produces:**
```rust
pub enum DeviceKind { Normal, CableInput, CableOutput, FxSound, Bluetooth }
pub enum Direction { Capture, Render }
pub struct DeviceInfo { pub id: String, pub name: String, pub direction: Direction, pub kind: DeviceKind,
  pub is_default: bool, pub shared_min_ms: f32, pub exclusive_min_ms: f32 }
pub enum OpenMode { SharedLowLatency, Exclusive }
pub fn list_devices() -> Result<Vec<DeviceInfo>, AudioError>;
pub fn classify(name: &str, enumerator: &str) -> DeviceKind;
pub fn choose_output_mode(shared_min_ms: f32, always_shared: bool) -> OpenMode;
pub fn suggest_mic(d: &[DeviceInfo]) -> Option<&DeviceInfo>;
pub fn suggest_output(d: &[DeviceInfo]) -> Option<&DeviceInfo>;
pub fn watch_devices(on_change: Box<dyn Fn() + Send + Sync>) -> Result<DeviceWatch, AudioError>;
pub enum AudioError { /* thiserror: DeviceGone, FormatUnsupported, InUse, Forbidden(DeviceKind), Windows(String) */ }
```

- [ ] **Step 1: Viết test** với tên thật trên máy:
  - `"CABLE Input (VB-Audio Virtual Cable)"` và `"CABLE In 16ch (VB-Audio Virtual Cable)"` → `CableInput`; `"CABLE Output (VB-Audio Virtual Cable)"` → `CableOutput`; `"FxSound Speakers (FxSound Audio Enhancer)"` → `FxSound`; enumerator `BTHENUM`/`BTHHFENUM` → `Bluetooth`; `"Microphone (fifine Microphone)"` → `Normal`.
  - `choose_output_mode(2.67, false)` và `(5.0, false)` → Shared; `(10.0, false)` → Exclusive; `(10.0, true)` → Shared.
  - `suggest_mic`: ưu tiên mặc định nếu `Normal`, không thì `Normal` đầu tiên. `suggest_output`: chỉ trả mặc định khi nó `Normal` hoặc `Bluetooth`; mặc định là FxSound/CABLE → `None`.
- [ ] **Step 2:** `cargo test -p karaoke-audio` → FAIL.
- [ ] **Step 3: Cài đặt.** Nhịp dùng chung qua `AudioClient::get_shared_mode_engine_period`, chiếm riêng qua `get_device_period`; theo dõi thiết bị qua `DeviceEnumerator::register_notification_callback`.
- [ ] **Step 4:** Test PASS. Thêm test `#[ignore]` in danh sách; chạy và đối chiếu bảng mục 4 của spec.
- [ ] **Step 5: Commit** `feat(audio): device listing and open-mode rules`

### Task 3: Luồng thu và phát WASAPI

**Files:** Create: `crates/karaoke-audio/src/{format.rs,stream.rs}`.

**Interfaces — Produces:**
```rust
pub enum SampleKind { F32, I32, I24In32, I24, I16 }
pub struct StreamFormat { pub rate: u32, pub channels: u16, pub kind: SampleKind }
pub fn decode_to_f32(fmt: &StreamFormat, bytes: &[u8], out: &mut [f32]) -> usize; // số mẫu
pub fn encode_from_f32(fmt: &StreamFormat, samples: &[f32], out: &mut [u8]) -> usize;
pub fn exclusive_candidates() -> Vec<StreamFormat>; // 48k trước 44.1k; trong mỗi rate: F32, I32, I24In32, I24, I16; stereo trước mono
pub struct Opened { pub mode: OpenMode, pub format: StreamFormat, pub period_frames: u32, pub latency_ms: f32 }
pub trait CaptureSink: Send { fn on_frames(&mut self, interleaved: &[f32], fmt: &StreamFormat); }
pub trait RenderSource: Send { fn fill(&mut self, stereo: &mut [f32]); }
pub struct StreamHandle; impl StreamHandle { pub fn opened(&self) -> &Opened; pub fn stop(self); }
pub fn open_capture(id: &str, prefer: OpenMode, sink: Box<dyn CaptureSink>, on_error: ErrorCallback) -> Result<StreamHandle, AudioError>;
pub fn open_render(id: &str, prefer: OpenMode, source: Box<dyn RenderSource>, on_error: ErrorCallback) -> Result<StreamHandle, AudioError>;
pub type ErrorCallback = Box<dyn Fn(AudioError) + Send + Sync>;
```

- [ ] **Step 1: Viết test** (thuần, không thiết bị)
  - encode rồi decode mọi `SampleKind`: sai số ≤ 1 LSB của định dạng; giá trị ±2.0 bị kẹp ở ±1.0, không tràn vòng; NaN ghi ra 0.
  - `exclusive_candidates()[0]` là 48k/F32/stereo, phần tử cuối là 44.1k/I16/mono.
  - `render_adapter_44100`: `RenderSource` 48k phát ra định dạng 44,1k mono, sin 1 kHz vẫn 1 kHz ± 0,1 %.
- [ ] **Step 2:** Chạy → FAIL.
- [ ] **Step 3: Cài đặt.** Mỗi stream một luồng, chế độ sự kiện, ưu tiên MMCSS "Pro Audio" (`AvSetMmThreadCharacteristicsW`). Chiếm riêng: thử lần lượt `exclusive_candidates()` bằng `is_supported_exclusive_with_quirks`, nhịp = ngắn nhất đã căn chỉnh, gặp `BUFFER_SIZE_NOT_ALIGNED` thì mở lại một lần với kích thước Windows trả về. Mọi thất bại chiếm riêng → lùi về dùng chung, `Opened.mode` phản ánh đúng. Dùng chung: `initialize_shared_audio_stream` với nhịp ngắn nhất. Bộ đệm cấp phát trước khi start. `DEVICE_INVALIDATED` hoặc chờ sự kiện quá 1 giây → gọi `on_error` đúng một lần, luồng kết thúc.
- [ ] **Step 4:** Test PASS. Test `#[ignore]`: mở từng thiết bị thật 1 giây (phát lặng), in `Opened`.
- [ ] **Step 5: Commit** `feat(audio): WASAPI capture and render streams`

### Task 4: Đo trễ thật — ĐIỂM DỪNG

**Files:** Create: `crates/karaoke-audio/src/bin/latency_probe.rs`, `docs/latency.md`.

**Interfaces — Consumes:** Task 1–3. **Produces:** `docs/latency.md` với số đo; hằng `CABLE_APPLIES_VOLUME: bool` (dùng ở Task 6) đặt trong `crates/karaoke-audio/src/lib.rs`.

Lệnh con: `list`; `measure --mic <tên> --out <tên> [--shared]`; `pass --mic <tên> --out <tên> [--music]` (chuyển thẳng, để nghe thử); `cable-volume`.

- [ ] **Step 1: Test** `finds_click_offset`: tiếng tách giả lập đặt ở mẫu 700 trong nhiễu −40 dBFS → hàm `find_offset(signal: &[f32], click: &[f32]) -> Option<usize>` trả 700 ± 2; chỉ nhiễu → `None`. Chạy → FAIL.
- [ ] **Step 2: Cài đặt.** `measure`: trong `RenderSource::fill`, chèn tiếng tách và tìm nó trong mẫu micro được kéo ra ở chính luồng phát; khoảng cách đó là trọn đường micro → loa cộng quãng không khí. Lặp 20 lần, in trung vị, nhỏ nhất, lớn nhất, số underrun. Test → PASS.
- [ ] **Step 3: Nhờ người dùng** đặt fifine sát loa, giảm âm lượng, tắt FxSound và micro DeckStudio; rồi đo: fifine → Speakers bo mạch chủ; fifine → Razer chiếm riêng; fifine → Razer `--shared`. Chạy `pass --music` 10 phút mỗi thiết bị, underrun phải bằng 0.
- [ ] **Step 4: Đo CABLE.** `cable-volume`: phát sin vào CABLE Input ở mức endpoint 100 % rồi 50 %, so mức ở CABLE Output; ghi kết quả vào `CABLE_APPLIES_VOLUME`; trả mức cũ.
- [ ] **Step 5: FxSound.** Người dùng bật FxSound, đổi loa mặc định sang CABLE Input bằng tay trong Cài đặt Windows; ghi FxSound có giành lại không và phát ra đâu.
- [ ] **Step 6: Quyết định.** Ghi vào `docs/latency.md`. Trong mục tiêu: tiếp tục. Vượt ≤ 10 ms: tiếp tục, báo số. Vượt > 10 ms: **dừng, báo người dùng**.
- [ ] **Step 7: Commit** `feat(audio): latency probe and measured results`

---

## Phần B: Loa mặc định

### Task 5: Đổi và trả loa mặc định, tiến trình canh

**Files:** Create: `crates/karaoke-routing/{Cargo.toml,src/{lib,policy,state,router,runonce}.rs,src/bin/karaoke_guard.rs}`.

**Interfaces — Produces:**
```rust
pub enum RouteRole { Console, Multimedia }
pub trait Endpoints { fn default_render(&self, r: RouteRole) -> Option<String>; fn exists(&self, id: &str) -> bool;
  fn set_default(&self, id: &str, r: RouteRole) -> Result<(), RouteError>;
  fn volume(&self, id: &str) -> Option<(f32, bool)>; fn set_volume(&self, id: &str, scalar: f32, mute: bool) -> Result<(), RouteError>; }
pub struct WindowsEndpoints;
#[derive(Serialize, Deserialize)] pub struct SavedRoute { pub console: String, pub multimedia: String, pub cable: String,
  pub cable_scalar: f32, pub cable_mute: bool, pub fallback: String }
pub struct Router<E: Endpoints>; impl<E: Endpoints> Router<E> {
  pub fn new(e: E, state_file: PathBuf) -> Self;
  pub fn take(&self, cable: &str, fallback: &str) -> Result<(), RouteError>;
  pub fn restore(&self) -> Result<Restored, RouteError>;   // Restored { Done, NothingSaved, UserChanged }
  pub fn is_ours(&self) -> bool; pub fn reclaim(&self) -> Result<(), RouteError>; pub fn set_fallback(&self, id: &str); }
pub fn arm_runonce(guard: &Path) -> Result<(), RouteError>; pub fn disarm_runonce() -> Result<(), RouteError>;
pub fn state_file() -> PathBuf; // %LOCALAPPDATA%\KaraokeStudio\route.json
```
`karaoke_guard.exe --pid <n>`: chờ tiến trình đó kết thúc rồi `restore()` và `disarm_runonce()`. `karaoke_guard.exe --restore`: `restore()` ngay. Không hiện cửa sổ.

- [ ] **Step 1: Viết test** với `FakeEndpoints`
  - `take_then_restore`: hai vai trò về đúng hai loa cũ (khác nhau), mức CABLE về như cũ, file trạng thái bị xoá.
  - `take_twice_keeps_original`: gọi `take` hai lần → vẫn trả về loa gốc.
  - `take_when_default_already_cable`: chưa có trạng thái và mặc định đã là CABLE → lưu `fallback`, không lưu CABLE.
  - `take_after_crash`: có file trạng thái cũ → giữ nguyên loa cũ trong file.
  - `user_changed`: vai trò không còn là CABLE → không đụng vai trò đó, trả `UserChanged`, vẫn xoá file.
  - `old_device_gone` → dùng `fallback`.
  - `state_written_before_switch`: `set_default` báo lỗi → file trạng thái đã có, và vai trò đã đổi được trả lại.
  - `corrupt_state`: JSON hỏng và mặc định là CABLE → `restore` chọn thiết bị phát thật đầu tiên không phải CABLE/FxSound (thêm `fn first_real_render(&self) -> Option<String>` vào `Endpoints`).
- [ ] **Step 2:** `cargo test -p karaoke-routing` → FAIL.
- [ ] **Step 3: Cài đặt.** `IPolicyConfig` khai bằng `windows::core::interface`: IID `f8679f50-850a-41cf-9c72-430f290290c8`, CLSID `870af99c-171d-4f9e-af0d-e63df40c2bc9`; `SetDefaultEndpoint(PCWSTR, ERole)` là phương thức thứ 11 sau IUnknown, mười phương thức trước khai giữ chỗ. Không đụng `eCommunications` và micro. Ghi file kiểu tạm-rồi-đổi-tên. RunOnce: `HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce`, giá trị `KaraokeStudioRestore` = `"<guard>" --restore`.
- [ ] **Step 4:** Test PASS.
- [ ] **Step 5: Trên máy thật** (báo người dùng trước): test `#[ignore]` `take` → kiểm tra mặc định là CABLE Input → `restore`. Rồi chạy tiến trình mẫu có guard, kết thúc nó bằng Task ID của chính nó, loa trở lại trong 2 giây.
- [ ] **Step 6: Commit** `feat(routing): switch and always restore the default speaker`

---

## Phần C: Âm thanh

### Task 6: Engine đầy đủ đường đi

**Files:** Create: `crates/karaoke-dsp/src/{biquad,limiter,mixer}.rs`, `crates/karaoke-audio/src/{engine,volume}.rs`.

**Interfaces — Produces:**
```rust
pub struct Biquad; // low_shelf/peak/high_shelf/high_pass(freq, q, gain_db), notch(freq, q, depth_db); process(&mut self, x: f32) -> f32
pub struct Limiter; impl Limiter { pub fn new() -> Self; pub fn process(&mut self, stereo: &mut [f32]); } // trần −1 dBFS, nhìn trước 1 ms
pub struct MixBuses<'a> { pub mic: &'a [f32], pub music: &'a mut [f32], pub voice: &'a mut [f32], pub mix: &'a mut [f32] }
pub struct Mixer; impl Mixer { pub fn new(p: Arc<ParamStore>) -> Self; pub fn process(&mut self, b: MixBuses<'_>, external_gain: f32); pub fn flags(&self) -> Arc<MixFlags>; }
pub struct Meters { pub mic: f32, pub voice: f32, pub music: f32, pub master: f32 } // đỉnh, 0..1
pub struct EngineConfig { pub mic_id: String, pub cable_output_id: String, pub output_id: String, pub always_shared: bool }
pub enum EngineEvent { MicLost, OutputLost, MusicLost, HowlDucked }
pub struct EngineStatus { pub latency_ms: f32, pub mic: Opened, pub output: Opened, pub underruns: u64 }
pub struct Engine; impl Engine { pub fn start(c: EngineConfig, p: Arc<ParamStore>, ev: Sender<EngineEvent>) -> Result<Self, AudioError>;
  pub fn switch_output(&mut self, id: &str) -> Result<(), AudioError>; pub fn reopen_mic(&mut self, id: &str) -> Result<(), AudioError>;
  pub fn meters(&self) -> Meters; pub fn status(&self) -> EngineStatus; pub fn stop(self); }
pub fn follow_cable_volume(cable_input_id: &str, gain: Arc<AtomicU32>) -> Result<VolumeFollow, AudioError>;
```

- [ ] **Step 1: Viết test**
  - `limiter_never_exceeds`: nhiễu và xung ở +20 dBFS → mọi mẫu ≤ 0.8913; tín hiệu −6 dBFS đi qua không đổi (chỉ trễ 48 mẫu).
  - `biquad_gain`: low shelf +12 dB ở 150 Hz cho sin 40 Hz tăng 12 ± 1 dB, sin 5 kHz đổi < 0,5 dB.
  - `mixer_sums`: gain 0 dB, mọi hiệu ứng tắt → mix = giọng (hai bên) + nhạc, ± 1e-4.
  - `external_gain_zero_is_silent`: giọng và nhạc đều lặng hoàn toàn sau 20 ms.
  - `forbidden_devices`: `validate(&EngineConfig, &[DeviceInfo]) -> Result<(), AudioError>` (gọi đầu tiên trong `Engine::start`) trả `Forbidden` khi loa là CABLE Input/FxSound hoặc micro là CABLE Output.
- [ ] **Step 2:** Chạy → FAIL.
- [ ] **Step 3: Cài đặt.** Micro lấy kênh to hơn trong hai kênh ở 1 giây đầu rồi giữ. Đệm đích: micro 1 nhịp thu + 1 nhịp phát, nhạc 20 ms. Khởi động và kết thúc có fade 500 ms / 50 ms. `switch_output`: giữ luồng micro và nhạc, đóng cái cũ, mở cái mới; thất bại → `OutputLost`. Phím âm lượng: đọc mức dB và mute của CABLE Input mỗi 20 ms; mute → `external_gain = 0`; nếu `CABLE_APPLIES_VOLUME` thì chỉ nhân mức vào giọng, ngược lại nhân cả hai. `latency_ms` = trễ thu + đệm micro + trễ phát + 1 ms.
- [ ] **Step 4:** Test PASS. Trên máy (báo người dùng): hát 10 phút, underrun 0; `switch_output` giữa loa và Razer dưới 1 giây; rút Razer → `OutputLost`.
- [ ] **Step 5: Commit** `feat(audio): mixing engine with live output switching`

### Task 7: Hiệu ứng giọng

**Files:** Create: `crates/karaoke-dsp/src/{gate,compressor,echo,reverb,voice}.rs`. Modify: `mixer.rs`.

**Interfaces — Produces:** `VoiceChain::new(Arc<ParamStore>)`, `VoiceChain::process(&mut self, mic: &[f32], stereo_out: &mut [f32])`.

Trị số: high-pass 80 Hz; EQ 150 Hz shelf / 1,5 kHz Q 0,8 / 6 kHz shelf. Gate: ngưỡng −70 + 35·a dBFS, mở 2 ms, giữ 150 ms, đóng 200 ms. Nén: tỉ lệ 1 + 5·a, ngưỡng −12 − 18·a dB, bù 6·a dB, 5/120 ms. Echo: phần lặp lọc thông thấp 5 kHz, đổi khoảng cách không lách tách. Vang: FDN 8 đường stereo, RT60 từ 0,4 đến 3,5 s theo cỡ phòng, pre-delay 15 ms.

- [ ] **Step 1: Viết test**
  - `echo_timing`: xung, EchoTime 300, feedback 0,5, mix 1 → đỉnh tại 14 400 và 28 800 ± 2 mẫu, đỉnh sau thấp hơn đỉnh trước.
  - `echo_dies`: feedback 0,85, 800 ms → sau 60 s dưới −60 dBFS.
  - `reverb_rt60`: size 0 và 1 → 0,4 và 3,5 s ± 25 %; năng lượng giảm đều.
  - `gate`: nhiễu −60 dBFS với a = 0,5 giảm ≥ 30 dB; sin −20 dBFS qua đủ ± 0,5 dB.
  - `compressor_levels`: chênh 20 dB ở đầu vào (−30/−10), a = 1 → chênh ≤ 10 dB.
  - `nan_recovers`: một mẫu NaN và một ∞ → đầu ra luôn hữu hạn, 1 s sau tiếng bình thường trở lại.
  - `param_sweep_no_click`: quét mọi thông số khi phát sin → chênh lệch hai mẫu liền nhau ≤ 2 lần mức của sin.
- [ ] **Step 2:** → FAIL. **Step 3:** Cài đặt; mẫu không hữu hạn ở đầu vào thay bằng 0, số quá nhỏ về 0. **Step 4:** → PASS.
- [ ] **Step 5:** Benchmark: khối 128 mẫu xử lý dưới 0,3 ms ở bản release.
- [ ] **Step 6: Commit** `feat(dsp): voice effects`

### Task 8: Chống hú

**Files:** Create: `crates/karaoke-dsp/src/howl.rs`. Modify: `voice.rs`, `mixer.rs`.

**Interfaces — Produces:** `HowlGuard::process(&mut self, voice: &mut [f32]) -> HowlAction` với `enum HowlAction { None, Notched { hz: f32 }, Ducked }`; `Ducked` → `EngineEvent::HowlDucked`.

Luật: FFT 2048, bước 512, Hann, trên giọng mono trước echo. Là hú khi cả ba đúng liên tục 150 ms: một đỉnh hơn trung bình phổ ≥ 25 dB; hài bậc 2 và 3 thấp hơn đỉnh ≥ 25 dB (giọng hát có hài, tiếng hú thì gần như không); đỉnh tăng ≥ 3 dB trong 150 ms đó hoặc đã trên −6 dBFS. Khi hú: notch Q 30 tại đó, −12 rồi −24 dB, tối đa 6 notch, gỡ sau 30 s yên. Vẫn tăng 300 ms sau notch, hoặc hết notch: hạ giọng 20 dB trong 20 ms, giữ 2 s, trở lại trong 2 s.

- [ ] **Step 1: Viết test**
  - `closed_loop_howl`: mô phỏng phòng (trễ 15 ms, cộng hưởng 1,2 kHz, vòng +3 dB) mồi bằng nhiễu → trong 1 s tiếng hú đã giảm và không tăng lại.
  - `held_note_untouched`: nốt 220 Hz có 8 hài giảm dần, rung 5 Hz, 5 s, to dần 6 dB → không `Ducked`, mức đổi < 1 dB.
  - `off_bypasses`: AntiHowlOn = 0 → đầu ra giống hệt đầu vào.
- [ ] **Step 2:** → FAIL. **Step 3:** Cài đặt với `realfft`, kế hoạch và bộ đệm cấp phát trước. **Step 4:** → PASS.
- [ ] **Step 5: Commit** `feat(dsp): feedback guard`

---

## Phần D: Ứng dụng

### Task 9: Lớp Tauri, cài đặt và mẫu

**Files:** Create: `src-tauri/**` theo khuôn CurlStudio (bỏ dev-bridge), `src-tauri/src/{session,commands,settings,presets,power}.rs`. `karaoke_guard` đóng gói kiểu sidecar (`externalBin`).

**Interfaces — Consumes:** `Engine`, `Router`, `list_devices`, `ParamStore`. **Produces** (lệnh Tauri, JSON camelCase):
```
get_state() -> AppState   set_param(key, value) -> number   select_mic(id)   select_output(id)
set_always_shared(on)     start()  stop()   enable_voice()   test_output(id)   reclaim_default()
apply_preset(id)  save_preset(name) -> Preset  rename_preset(id, name)  delete_preset(id)
open_link("cable" | "sound-settings" | "recordings")
sự kiện: "state" (AppState, khi đổi), "meters" (Meters, 20 lần/giây khi đang bật)
AppState { running, voiceOn, micId, outputId, devices, params, presets, presetId, alwaysShared,
  latencyMs, cableInstalled, notices: Notice[], recording }
Notice = "cableMissing"|"defaultTaken"|"fxsoundRunning"|"deckstudioMic"|"noMusic"|"bluetooth"
  |"sharedFallback"|"micLost"|"outputLost"|"howlDucked"|"policyFailed"|"diskFull"|"recordError"
```
Mẫu có sẵn (thứ tự: gate, comp, low, mid, high, echoMix, echoTime, echoFb, revMix, revSize):

| id | giá trị |
|---|---|
| `studio` Phòng thu | 0.3, 0.4, 0, 1, 2, 0.05, 250, 0.2, 0.18, 0.3 |
| `karaoke` Karaoke | 0.3, 0.5, 1, 1, 2, 0.35, 320, 0.45, 0.25, 0.45 |
| `ballad` Ballad | 0.25, 0.4, 1, 0, 2, 0.15, 420, 0.3, 0.4, 0.75 |
| `stage` Sân khấu | 0.35, 0.5, 0, 2, 3, 0.22, 380, 0.35, 0.38, 0.9 |

Mẫu gồm mọi thông số giọng trừ `VoiceGain`; `GateOn`, `CompOn` = 1.

- [ ] **Step 1: Viết test** (`session` nhận trait cho engine và router để dùng bản giả)
  - `starts_off`: mở app → `running == false`, dù lần trước đang bật.
  - `start_order`: `take` chỉ chạy sau khi engine mở được; engine lỗi → loa mặc định không đổi. `stop` và lỗi giữa chừng luôn gọi `restore`.
  - `rapid_toggle`: 20 lần start/stop từ nhiều luồng → chạy tuần tự, kết thúc đúng trạng thái cuối, `restore` đủ.
  - `mic_lost`: nhạc chạy tiếp, `voiceOn == false`; cắm lại không tự bật, `enable_voice` mới bật.
  - `output_lost`: dừng, `restore`, notice `outputLost`, không tự chọn thiết bị khác.
  - `per_device_master`: MasterGain và AntiHowlOn nhớ theo id thiết bị; thiết bị mới → −20 dB và bật.
  - `settings_corrupt`: JSON hỏng hoặc `version` lớn hơn → mở với mặc định, file cũ đổi thành `.bad`.
  - `presets`: không sửa/xoá được mẫu có sẵn; tên trống hoặc trùng bị từ chối bằng câu tiếng Việt.
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3: Cài đặt.** `start`: engine → `arm_runonce` → chạy guard → `take`. `stop`: fade → `restore` → `disarm_runonce` → kết thúc guard qua handle tiến trình con của app. Khi mở app: còn file trạng thái thì `restore` trước. Đóng cửa sổ và `PowerRegisterSuspendResumeNotification` (sắp ngủ) → `stop`. `noMusic` khi đang bật mà nhạc lặng 10 s; `defaultTaken` khi `!is_ours()`, kiểm mỗi giây; FxSound và `deckstudio-microphone` dò theo tên tiến trình lúc bật. Cài đặt ở `%APPDATA%\KaraokeStudio\{settings,presets}.json`, ghi trễ 500 ms, tạm-rồi-đổi-tên.
- [ ] **Step 4:** `cargo test --workspace` → PASS.
- [ ] **Step 5: Commit** `feat(app): session, settings and presets`

### Task 10: Giao diện

**Files:** Create: `src/**` như File Structure, `index.html`, cấu hình vite/ts/eslint/tailwind theo CurlStudio. Test: `src/**/*.test.tsx`.

**Interfaces — Consumes:** lệnh và sự kiện Task 9. **Produces:** `src/lib/api.ts` bọc mọi lệnh; `useSession` (zustand).

- [ ] **Step 1: Viết test** (vitest, `api.ts` giả)
  - Nhãn đúng: "Bật tiếng" ↔ "Tắt tiếng"; thiếu micro hoặc loa → nút tắt, kèm "Hãy chọn micro và loa".
  - Danh sách loa không có CABLE/FxSound, danh sách micro không có CABLE Output; Bluetooth có chữ "trễ cao".
  - Kéo fader gửi `set_param` tối đa một lần mỗi khung hình, giá trị cuối luôn được gửi; nhấp đúp về mặc định; phím mũi tên chỉnh được.
  - Độ trễ hiện "Trễ ước tính 14 ms".
  - Mỗi `Notice` có câu tiếng Việt và đúng nút: `defaultTaken` → "Chuyển lại"; `cableMissing` → "Mở trang tải"; `policyFailed` → "Mở cài đặt âm thanh"; `micLost` → "Bật lại giọng".
  - Đổi mẫu cập nhật mọi fader; chỉnh tay sau đó hiện "(đã chỉnh)".
- [ ] **Step 2:** `pnpm test` → FAIL.
- [ ] **Step 3: Cài đặt** theo phác thảo mục 5 của spec: thanh trên, ba khung Giọng / Nhạc / Tổng, chủ đề tối, đọc được ở 1024×700. Meter vẽ bằng `requestAnimationFrame`, không render lại React. Trợ giúp ngắn về hú: micro xa loa, không hướng vào loa; và Zoom đang thu CABLE sẽ nghe thấy nhạc.
- [ ] **Step 4:** `pnpm test`, `pnpm lint`, `npx tsc -p tsconfig.app.json --noEmit` → sạch.
- [ ] **Step 5:** `pnpm tauri dev`, chụp ảnh trạng thái tắt, đang bật và có cảnh báo; xem lại bằng mắt.
- [ ] **Step 6: Commit** `feat(ui): main screen`

### Task 11: Chỉnh nhạc, tự nhỏ khi hát, đổi tông

**Files:** Create: `crates/pitch-shift/**`, `crates/karaoke-dsp/src/{music,duck}.rs`. Modify: `engine.rs`, `mixer.rs`.

**Interfaces — Produces:**
```rust
pub struct PitchShifter; impl PitchShifter { pub fn new() -> Self; pub fn set_semitones(&mut self, n: i32);
  pub fn process(&mut self, stereo_in: &[f32], stereo_out: &mut [f32]); pub fn latency_frames(&self) -> usize; }
pub struct Ducker; // process(&mut self, mic: &[f32], music: &mut [f32], on: bool, sensitivity: f32)
```

- [ ] **Step 1: Viết test**
  - `pitch_accuracy`: sin 440 Hz với −6..6 → `440·2^(n/12)` ± 0,5 %; số khung ra bằng số khung vào.
  - `latency_limit`: `latency_frames() <= 4800`.
  - `duck`: giọng −15 dBFS khi nhạc lọt −35 → nhạc giảm 6 ± 0,5 dB trong 200 ms, về lại trong 1,5 s; chỉ có nhạc lọt vào micro ở mức đều → không giảm sau 5 s làm quen.
  - `pitch_toggle_no_click`: 0 → 3 → 0 giao thoa 50 ms, không nhảy bậc.
- [ ] **Step 2:** → FAIL.
- [ ] **Step 3: Cài đặt.** `pitch-shift`: chép header Signalsmith Stretch và Linear kèm giấy phép MIT vào `cpp/vendor`, `shim.cpp` với `extern "C"` tự viết, biên dịch bằng `cc` C++14; **không dùng crate `signalsmith-stretch`** vì nó cần libclang, máy này không có. Khối 3840, bước 960. Chạy ở luồng nhạc trước ring, không ở luồng phát; tông 0 bỏ qua hoàn toàn. EQ nhạc 120 Hz / 1 kHz Q 0,7 / 8 kHz. Ducker học độ lọt = mức thấp chạy chậm của (micro − nhạc) dB; có giọng khi micro vượt nhạc + độ lọt + (18 − 12·độ nhạy) dB; 50/600 ms.
- [ ] **Step 4:** → PASS. Đo trên máy: nhạc trễ ≤ 60 ms ở tông 0.
- [ ] **Step 5: Commit** `feat(music): tone, ducking and key change`

### Task 12: Thu âm

**Files:** Create: `crates/karaoke-audio/src/recorder.rs`. Modify: `engine.rs`, `session.rs`, `commands.rs`, `TopBar.tsx`.

**Interfaces — Produces:** `Recorder::start(dir: &Path) -> Result<(Recorder, RecorderTap), RecordError>`; `RecorderTap::push(&mut self, voice: &[f32], music: &[f32], mix: &[f32])` (gọi từ luồng phát); `Recorder::stop(self) -> RecordResult { folder, seconds, dropped }`; lệnh `record_start`, `record_stop`.

- [ ] **Step 1: Viết test**
  - `three_files_aligned`: `giong.wav`, `nhac.wav`, `tron.wav`, 48k/24-bit/stereo, cùng số khung, xung ở cùng vị trí.
  - `slow_disk`: writer giả ngủ 2 s → `push` không chặn, không mất khung (ring 5 s).
  - `disk_full`: writer lỗi giữa chừng → file mở lại được với phần đã có, notice `diskFull`, engine vẫn chạy.
  - `rollover`: vượt giới hạn khung (đặt nhỏ trong test) → `giong-2.wav`…, tổng số khung đủ. Giới hạn thật: 3,9 GB mỗi file.
  - `same_second_folder`: hai lần thu cùng giây → hai thư mục khác nhau.
- [ ] **Step 2:** → FAIL. **Step 3:** Cài đặt: luồng ghi riêng, `hound`, cập nhật header mỗi 5 s để app chết vẫn giữ được file; thư mục `Music\KaraokeStudio\yyyy-MM-dd HH-mm-ss`. Đổi loa khi đang thu: thu tiếp, chèn khoảng lặng đúng độ dài. Tắt tiếng thì tự dừng thu. **Step 4:** → PASS, gồm test giao diện: nút "Thu âm" chỉ bật khi `running`, hiện thời lượng, xong có "Mở thư mục".
- [ ] **Step 5: Commit** `feat(record): voice, music and mix files`

### Task 13: Kiểm tra trọn vẹn trên máy

**Files:** Create: `README.md`, `docs/huong-dan.md`, `docs/kiem-tra.md`.

- [ ] **Step 1:** `cargo test --workspace`, `cargo clippy --workspace -- -D warnings`, `pnpm test`, `pnpm lint`, `pnpm tauri build` → sạch, có bộ cài.
- [ ] **Step 2: Cùng người dùng**, ghi từng kết quả vào `docs/kiem-tra.md`:
  - Đo lại trễ trên loa bo mạch chủ và Razer. Chạy liên tục 2 giờ: underrun 0, trễ không tăng.
  - Kết thúc app bằng Task Manager → loa trở lại. Ngủ rồi thức → tiếng tắt, loa cũ. Người dùng tự mở app, bật tiếng, khởi động lại Windows → loa cũ.
  - Rút micro; rút thiết bị phát; đổi loa ngoài ↔ Razer dưới 1 giây, đúng âm lượng đã nhớ.
  - Phím tắt tiếng làm im cả giọng. Bật FxSound khi đang hát → có cảnh báo đúng.
  - Hú: micro cách loa 1 m, tăng dần đến khi hú → giảm trong 1 giây; ngân 5 giây không bị hạ.
- [ ] **Step 3:** Người dùng hát thử bốn mẫu; chỉnh bảng Task 9 theo tai họ.
- [ ] **Step 4:** Viết hướng dẫn: cài VB-CABLE, tắt FxSound và micro DeckStudio, tránh hú, đổi loa mặc định bằng tay khi cần.
- [ ] **Step 5: Commit** `docs: user guide and verification results`
