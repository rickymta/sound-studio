# Làm đẹp nhạc và chế độ Nghe nhạc: kế hoạch

**Goal:** thay được FxSound trong dùng hằng ngày. **Spec:** `../specs/2026-12-25-lam-dep-nhac-design.md`.
Làm trong một phiên, một người đọc lại độc lập ở cuối.

**Ràng buộc:** luồng âm thanh không cấp phát, không khoá; giao diện tiếng Việt, mã và chú thích tiếng Anh; không chép gì từ FxSound (AGPL).

**Review focus:** mẫu cài đặt cũ thiếu khoá mới; bấm Tắt tiếng khi đang chờ tự bật; đổi chế độ khi micro không mở được; máy ngủ khi đang hát; RunOnce chạy sau app.

- [ ] **1. Hiệu ứng** (`karaoke-dsp`)
  - `params.rs`: bỏ `musicLow/Mid/High`; thêm `musicFxOn`, `musicClarity`, `musicAmbience`, `musicWidth`, `musicBass`, `musicBoost` (0–10), `musicLevelOn`, `musicEq1..10` (±12).
  - `biquad.rs`: `ToneControl<CH, N>::new([Biquad; N], [f32; N])`, `three(..)`.
  - `limiter.rs`: `Limiter::with_ceiling(f32)`.
  - `enhance.rs`: `Exciter`, `Width`, `Leveler`, `Booster`; `music.rs` nối: cân độ to → âm sắc + trầm → trong trẻo → không gian → rộng → mạnh mẽ → âm lượng.
  - Test: mức 0 và nút tắt trả đúng mẫu vào; từng hiệu ứng đổi đúng thứ cần đổi; đỉnh ≤ 1; kéo không lách tách; NaN không kẹt.
- [ ] **2. Micro tuỳ chọn** (`karaoke-audio`): `EngineConfig.mic_id: Option<String>`, `Engine::close_mic()`.
- [ ] **3. Phiên** (`src-tauri`): `Mode::{Listen,Sing}`, `set_mode`, độ to theo chế độ, `Preset.kind`, `music_preset_id`, `listen_when_ready`, `on_sleep/on_wake`.
- [ ] **4. Chạy nền**: khay, đóng thành ẩn, `--background`, tự khởi động, `--restore` bỏ qua khi app còn sống.
- [ ] **5. Giao diện**: nút chế độ, khung Nhạc cao hết cột phải, Tổng nằm dưới Giọng, mẫu nhạc, công tắc Mở cùng Windows, thông báo và hướng dẫn.
- [ ] **6. Kiểm tra**: toàn bộ test, clippy, lint, tsc, ảnh chụp ở 1024×700 và 1200×780, đóng gói, đọc lại độc lập.
