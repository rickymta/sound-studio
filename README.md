# KaraokeStudio

Hát karaoke trên Windows với nhạc từ bất kỳ app nào: YouTube, Spotify, trình phát video. App thu micro, thêm echo, vang, chỉnh âm sắc, trộn với nhạc rồi phát ra loa bạn chọn. Khi không hát, chế độ Nghe nhạc làm đẹp mọi tiếng của máy mà không mở micro.

- Hướng dẫn sử dụng: [docs/huong-dan.md](docs/huong-dan.md)
- Độ trễ đã đo: [docs/latency.md](docs/latency.md)
- Kết quả kiểm tra trên máy thật: [docs/kiem-tra.md](docs/kiem-tra.md)

## Cần có

- Windows 10 hoặc 11, 64-bit
- [VB-CABLE](https://vb-audio.com/Cable/), cài riêng; app không kèm và không tự cài

## Chạy từ mã nguồn

Cần Rust 1.90 trở lên, Node.js, pnpm và bộ công cụ C++ của Visual Studio.

```powershell
pnpm install
pnpm app:dev
```

Tạo bộ cài (nằm trong `target/release/bundle/nsis`):

```powershell
pnpm app:build
```

Kiểm tra:

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
pnpm test
pnpm lint
```

`pnpm dev` mở riêng giao diện trong trình duyệt với dữ liệu giả, không phát ra tiếng.

## Cấu trúc

| Thư mục | Việc |
| --- | --- |
| `crates/karaoke-dsp` | Hiệu ứng giọng và nhạc, trộn, chống hú, bù lệch đồng hồ giữa hai thiết bị |
| `crates/pitch-shift` | Đổi tông nhạc |
| `crates/karaoke-audio` | Thiết bị âm thanh, engine, thu ra file |
| `crates/karaoke-routing` | Chuyển loa mặc định sang CABLE và trả lại, kể cả khi app chết (`karaoke-guard`) |
| `src-tauri` | Bật/tắt, cài đặt, mẫu, lệnh cho giao diện |
| `src` | Giao diện React |
