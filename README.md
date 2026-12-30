# SoundStudio

Phần mềm âm thanh cho Windows, gồm hai việc trong một app:

- **Nghe nhạc:** làm đẹp và làm to mọi tiếng của máy, từ YouTube, Spotify, phim, game. Micro chỉ mở khi bạn bật **Xuyên âm**.
- **Xuyên âm:** đang đeo tai nghe vẫn nghe được người bên cạnh, qua micro của máy và cả micro điện thoại.
- **Hát:** thu micro, thêm echo, vang, nén, chỉnh âm sắc, trộn với nhạc đang phát từ bất kỳ app nào rồi đưa ra loa bạn chọn.

Miễn phí, mã nguồn mở, không quảng cáo, không cần tài khoản, không gửi dữ liệu đi đâu.

![SoundStudio đang ở chế độ Nghe nhạc](docs/images/nghe-nhac.png)

**Mục lục:** [Tính năng](#tính-năng) · [Có gì mới](#có-gì-mới) · [Cài đặt](#cài-đặt) · [Bắt đầu nhanh](#bắt-đầu-nhanh) · [Âm lượng](#âm-lượng) · [Nghe nhạc](#nghe-nhạc) · [Hát](#hát) · [Mẫu](#mẫu) · [Thu âm](#thu-âm) · [Chạy nền](#chạy-nền) · [Cảnh báo](#cảnh-báo) · [Cách hoạt động](#cách-hoạt-động) · [Khi có trục trặc](#khi-có-trục-trặc) · [Giới hạn](#giới-hạn-đã-biết) · [Phát triển](#phát-triển)

## Tính năng

- **Dùng được với mọi app:** YouTube, Spotify, phim, game. Không cần chỉnh gì trong từng app.
- **Làm đẹp nhạc:** Trong trẻo, Không gian, Rộng, Trầm sâu, Mạnh mẽ, 10 dải âm sắc và Tự cân độ to.
- **Hiệu ứng giọng hát:** lọc ồn, nén, âm sắc, echo, vang, chống hú, tự hạ nhạc khi bạn hát, đổi tông nhạc.
- **Một âm lượng duy nhất** cho app, bàn phím và Windows. Lăn chuột trên thanh Tổng để tăng giảm.
- **Loa nào cũng được:** chọn loa hoặc tai nghe tuỳ ý, đổi ngay khi đang phát.
- **Mẫu có sẵn và mẫu tự lưu**, riêng cho giọng và nhạc.
- **Thu âm** ra ba file khớp nhau: giọng, nhạc và bản trộn.
- **Chạy nền:** mở app là có tiếng ngay, đóng cửa sổ thì nằm ở khay, có thể mở cùng Windows.
- **Tự trả lại loa cũ**, kể cả khi app bị tắt đột ngột.

## Có gì mới

Bản **v0.0.4**:

- **Kèm sẵn VB-CABLE** nguyên gốc của VB-Audio: máy chưa có thì bộ cài hỏi để cài luôn, không phải tải thêm. Xem [cài đặt](#cài-đặt).
- **Tên dễ nhận ra:** trong danh sách micro của Windows, CABLE Output nay hiện là **SoundStudio Output**.

Các bản trước: xem [CHANGELOG.md](CHANGELOG.md).

## Cài đặt

Cần Windows 10 hoặc 11, bản 64-bit.

1. Tải `SoundStudio_x.y.z_windows-x64-setup.exe` ở trang [Releases](https://github.com/rickymta/sound-studio/releases) và chạy.
2. Máy chưa có **VB-CABLE** thì bộ cài hỏi để cài luôn, không phải tải thêm. Bấm **Yes**, đồng ý khi Windows hỏi quyền quản trị, rồi **khởi động lại máy**. Nếu đã có VB-CABLE, bộ cài không đụng tới. Bỏ qua bước này thì SoundStudio vẫn được cài; khi cần, mở app và bấm **Cài VB-CABLE**.
3. Bộ cài chưa có chữ ký số nên Windows SmartScreen có thể cảnh báo. Bấm **More info → Run anyway** nếu bạn tải từ đúng trang trên. Muốn chắc hơn, so mã SHA-256 với `SHA256SUMS.txt` đi kèm bản phát hành:

   ```powershell
   Get-FileHash .\SoundStudio_0.0.4_windows-x64-setup.exe
   ```

4. Nếu đang dùng **FxSound**, hãy thoát hẳn và tắt mục tự mở cùng Windows của nó. Hai app sẽ giành nhau loa mặc định.

VB-CABLE là "sợi dây ảo" đưa tiếng của các app khác vào SoundStudio. Đây là phần mềm riêng của VB-Audio ([www.vb-cable.com](https://www.vb-cable.com)), được kèm nguyên gốc theo [điều khoản phân phối](https://vb-audio.com/Services/licensing.htm) của họ. VB-CABLE là **donationware**: dùng miễn phí, mọi ủng hộ cho [tác giả](https://vb-audio.com/Cable/) đều được hoan nghênh (*VB-CABLE is a donationware, all participations are welcome*). Triển khai trong công ty, cơ quan hay tổ chức, nơi người dùng không tự nhận ra hoặc ủng hộ VB-CABLE được, thì phải mua giấy phép của VB-Audio.

Gỡ SoundStudio thì VB-CABLE vẫn ở lại, vì chương trình khác có thể đang dùng. Không cần nữa thì gỡ riêng trong Cài đặt Windows → Ứng dụng.

## Bắt đầu nhanh

1. Mở SoundStudio. App vào **Nghe nhạc** và tự bật tiếng.
2. Ở ô **Loa**, chọn loa hoặc tai nghe của bạn. **Thử loa** phát một tiếng ngắn để biết đúng thiết bị chưa; nút này chỉ dùng được khi đang tắt tiếng.
3. Mở nhạc ở app bất kỳ.
4. Muốn hát, bấm **Hát** rồi chọn **Micro**.

Khi bật tiếng, app chuyển loa mặc định của Windows sang **SoundStudio (VB-Audio Virtual Cable)**. Để dễ nhận ra, app đặt lại tên hai đầu của VB-CABLE:

| Danh sách của Windows | Tên của VB-CABLE | Tên bạn thấy |
| --- | --- | --- |
| Loa (đầu ra) | CABLE Input | **SoundStudio** (VB-Audio Virtual Cable) |
| Micro (đầu vào) | CABLE Output | **SoundStudio Output** (VB-Audio Virtual Cable) |

**SoundStudio Output** không phải micro thật: khi SoundStudio đang bật, người nghe qua nó sẽ nghe thấy nhạc. Chỉ chọn nó làm micro khi DeckStudio bảo vậy.

Gỡ app thì tên cũ trở lại, còn tên do bạn tự đặt thì app không đụng tới. Khi tắt tiếng hoặc thoát, app trả lại loa cũ.

## Âm lượng

Chỉ có **một** âm lượng. Thanh **Tổng**, phím âm lượng trên bàn phím và âm lượng của loa trong Windows luôn là cùng một số.

- Kéo thanh **Tổng** ở góc trái dưới, hoặc trỏ chuột vào rồi **lăn chuột** (mỗi nấc 2).
- Phím tắt tiếng làm im cả giọng lẫn nhạc.
- Mỗi loa giữ mức riêng do Windows nhớ. Tắt app thì loa giữ nguyên mức vừa chỉnh.

> App khuếch đại thêm nên cùng một con số sẽ to hơn khi không dùng app. Lần đầu, hãy để tai nghe xa tai rồi tăng dần.

## Nghe nhạc

Khung **Nhạc** xử lý mọi tiếng của máy. Công tắc **Làm đẹp nhạc** tắt hết hiệu ứng để bạn so với tiếng gốc.

| Mục | Tác dụng |
| --- | --- |
| Trong trẻo | Thêm chi tiết ở dải cao |
| Không gian | Thêm chút vang như trong phòng |
| Rộng | Tách hai bên trái phải |
| Trầm sâu | Tăng tiếng trầm quanh 80 Hz |
| Mạnh mẽ | Làm nhạc to hơn mà không vỡ tiếng |
| 10 dải từ 31 Hz đến 16 kHz | Chỉnh từng dải, tối đa 12 dB mỗi chiều |
| Tự cân độ to | Kéo các bài về cùng độ to, thay đổi chậm. Nên tắt khi nghe nhạc cổ điển hoặc xem phim |
| Tông | Nâng hoặc hạ tông nhạc, tối đa 6 nửa cung |

### Xuyên âm

Nghe tiếng xung quanh qua micro mà không cần tháo tai nghe. Chỉ có khi Nghe nhạc.

1. Đeo tai nghe. **Đừng dùng với loa ngoài**: micro thu lại tiếng loa và sẽ hú rất to.
2. Chọn một hoặc nhiều micro (tối đa 4), mỗi micro có **Mức nghe** riêng.
3. Bật **Nghe xung quanh**, hoặc bấm **Ctrl+Alt+X** ở bất cứ đâu, kể cả khi app đang ẩn.

- **Hạ nhạc khi có tiếng** làm nhạc nhỏ lại khi có người nói hay chuông reo. Tiếng ồn đều như quạt thì không.
- Tiếng xung quanh không vào file thu âm. Zoom, Zalo vẫn dùng được cùng micro đó.
- Đổi loa, chuyển sang Hát, tắt tiếng, máy ngủ hoặc mở lại app thì xuyên âm tự tắt. Micro không bao giờ tự mở.
- Micro Bluetooth không có trong danh sách, vì mở nó sẽ làm nhạc trong tai nghe xuống chất lượng cuộc gọi.
- **Dùng điện thoại làm micro:** cần [DeckStudio](https://github.com/rickymta/deck-studio) từ v0.0.7. Bật micro điện thoại trong DeckStudio rồi chọn **Điện thoại** ở đây. Khi đang chọn, app khác không dùng được micro điện thoại đó.

**Âm lượng nhạc** và **Mạnh mẽ** được nhớ riêng cho Nghe nhạc và Hát, để khi hát nhạc không át giọng.

## Hát

![Chế độ Hát với mẫu Karaoke, đang thu âm](docs/images/hat.png)

| Mục | Tác dụng |
| --- | --- |
| Lọc ồn | Bớt tiếng ồn khi bạn không hát |
| Nén | Giữ giọng đều, chỗ nhỏ rõ hơn, chỗ to bớt gắt |
| Âm sắc | Trầm, Trung, Cao của giọng |
| Echo | Tiếng nhắc lại: độ lớn, khoảng cách, số lần lặp |
| Vang | Như hát trong phòng: độ lớn, cỡ phòng |
| Tự nhỏ khi hát | Hạ nhạc xuống mỗi khi bạn cất giọng |
| Chống hú | Tự hạ giọng khi loa bắt đầu hú |
| Luôn dùng chung loa | Cho app khác phát cùng loa khi hát, đổi lại giọng trễ hơn |

Nhấp đúp vào một thanh để về mức ban đầu (trừ thanh Tổng).

### Để giọng về tai nhanh

- Dùng micro và loa hoặc tai nghe **có dây**. Bluetooth chậm, khó hát đúng nhịp.
- Tắt **Luôn dùng chung loa** và đóng các app đang phát ra cùng thiết bị.

Số đo trên một máy thật, từ loa đến micro: 16 ms với tai nghe USB do app giữ riêng, 21 ms với loa bo mạch chủ dùng chung. Cũng tai nghe USB đó khi dùng chung là 71 ms ở v0.0.1; từ v0.0.2 ước tính thêm khoảng 15 ms, đổi lấy tiếng không bị ngắt. Chi tiết ở [docs/latency.md](docs/latency.md).

### Để không bị hú

- Để micro xa loa và không hướng vào loa. Đeo tai nghe thì hầu như không hú.
- Tăng âm lượng từ từ. Bắt đầu hú thì giảm **Âm lượng** giọng trước.
- Giữ **Chống hú** bật khi dùng loa ngoài. App nhớ mục này riêng cho từng loa.

## Mẫu

- **Giọng:** Phòng thu, Karaoke, Ballad, Sân khấu.
- **Nhạc:** Tự nhiên, Pop, Bolero, Trầm mạnh, Lời thoại.

Chỉnh xong bấm **Lưu mẫu** để giữ mẫu của riêng bạn. Mẫu chỉ đổi chất âm, không đổi âm lượng.

## Thu âm

Bấm **Thu âm** khi đang bật tiếng. Mỗi lần thu là một thư mục trong `Nhạc\SoundStudio`, có ba file khớp nhau:

- `giong.wav`: chỉ giọng, đã có hiệu ứng
- `nhac.wav`: chỉ nhạc
- `tron.wav`: cả hai

Mức thu không đổi theo âm lượng loa.

## Chạy nền

- Đóng cửa sổ thì tiếng **vẫn chạy**, app nằm ở khay cạnh đồng hồ. Muốn tắt hẳn, bấm chuột phải vào biểu tượng rồi chọn **Thoát**.
- **Mở cùng Windows** cho app chạy ẩn sau khi đăng nhập và tự bật Nghe nhạc.
- Máy ngủ dậy thì Nghe nhạc tự bật lại. Đang hát thì không, để micro không bất ngờ gây hú.

## Cảnh báo

Khi có việc cần để ý, app hiện thông báo ở góc phải dưới, nhiều thông báo thì xếp chồng lên nhau. Chúng tự ẩn sau 7 đến 15 giây. Trỏ chuột vào để giữ lại, hoặc bấm nút ngay trong đó để xử lý.

![Hai thông báo xếp chồng ở góc phải dưới](docs/images/canh-bao.png)

## Cách hoạt động

```text
YouTube, Spotify, game…  →  SoundStudio (VB-CABLE)  →  hiệu ứng nhạc  ─┐
                                                                       ├→  trộn  →  chặn đỉnh  →  loa bạn chọn
Micro (Hát, Xuyên âm)    ───────────────────────────→  hiệu ứng giọng ─┘
```

Khi tiếng đang bật, một chương trình nhỏ tên `sound-guard` chạy kèm. Nếu app bị tắt đột ngột, nó trả lại loa mặc định ngay. Nếu mất điện, nó làm việc đó ở lần đăng nhập kế tiếp.

Cài đặt và mẫu nằm ở `%APPDATA%\SoundStudio`. App không có phần nào gửi dữ liệu qua mạng.

## Khi có trục trặc

**Không nghe thấy nhạc.** App phát nhạc có thể đang chọn riêng một loa. Mở Cài đặt Windows → Hệ thống → Âm thanh → Bộ trộn âm lượng, đặt app đó về "Mặc định".

**App báo không tự chuyển được loa.** Bấm biểu tượng loa trên thanh tác vụ và chọn **SoundStudio (VB-Audio Virtual Cable)**. Dùng xong nhớ chọn lại loa cũ.

**Thoát app rồi mà máy im tiếng.** Loa mặc định vẫn là SoundStudio (VB-Audio Virtual Cable). Mở lại SoundStudio rồi chọn **Thoát** ở khay, hoặc tự chọn loa trên thanh tác vụ. Nếu loa mặc định là "FxSound Speakers" mà FxSound đang tắt thì máy cũng im: hãy chọn loa thật của bạn.

**Báo một app khác đã giành lại loa.** Thường là FxSound hoặc phần mềm của tai nghe. Thoát app đó rồi bấm **Chuyển lại**.

**Đèn Giọng không nhảy.** Kiểm tra nút tắt tiếng trên micro, và mục Cài đặt Windows → Quyền riêng tư → Micro.

**App khác bỗng không ra tiếng khi đang hát.** App đang giữ riêng loa nên chỉ tiếng đi qua SoundStudio mới nghe được. Bật **Luôn dùng chung loa** nếu cần cả hai.

**Đang gọi Zoom mà người bên kia nghe thấy nhạc.** App gọi đang dùng **SoundStudio Output** làm micro. Hãy chọn micro thật.

## Giới hạn đã biết

- Đây là bản đầu tiên, mới được dùng thử trên một máy. Những gì đã và chưa kiểm tra trên máy thật được ghi ở [docs/kiem-tra.md](docs/kiem-tra.md).
- Chỉ có bản Windows 64-bit, giao diện tiếng Việt, và chưa tự cập nhật.
- Bộ cài chưa có chữ ký số.
- Khi đổi tông, nhạc trễ thêm một chút nên hình trên YouTube có thể đi trước tiếng.
- Luồng âm thanh mở liên tục có thể khiến máy không tự ngủ. Tắt tiếng trước khi để máy nghỉ.

Gặp lỗi hoặc có góp ý, hãy mở [issue](https://github.com/rickymta/sound-studio/issues) và ghi rõ tên micro, loa và phiên bản Windows.

## Phát triển

Cần Rust 1.90 trở lên, Node.js, pnpm 9 và bộ công cụ C++ của Visual Studio.

```powershell
pnpm install
pnpm app:dev      # chạy app
pnpm app:build    # tạo bộ cài trong target/release/bundle/nsis; lần đầu tải VB-CABLE (1,3 MB) từ vb-audio.com
pnpm dev          # chỉ giao diện, trong trình duyệt, dữ liệu giả, không phát tiếng
```

Kiểm tra trước khi gửi thay đổi:

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
pnpm test
pnpm lint
```

| Thư mục | Việc |
| --- | --- |
| `crates/sound-dsp` | Hiệu ứng giọng và nhạc, trộn, chống hú, bù lệch đồng hồ giữa hai thiết bị |
| `crates/pitch-shift` | Đổi tông nhạc |
| `crates/sound-audio` | Thiết bị âm thanh, engine, thu ra file |
| `crates/sound-routing` | Chuyển loa mặc định sang CABLE và trả lại, kể cả khi app chết (`sound-guard`) |
| `src-tauri` | Bật tắt, cài đặt, mẫu, lệnh cho giao diện |
| `src` | Giao diện React |

Tài liệu thiết kế trong `docs/superpowers` và `docs/ban-giao` được viết khi app còn tên KaraokeStudio.

## Giấy phép

[MIT](LICENSE) © 2026 SoundStudio contributors. Phần đổi tông dùng [Signalsmith Stretch](https://github.com/Signalsmith-Audio/signalsmith-stretch) và Signalsmith Linear, cũng theo MIT; xem [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt). Bộ cài kèm VB-CABLE nguyên gốc của VB-Audio; VB-CABLE không theo giấy phép MIT.

SoundStudio không liên quan đến FxSound hay VB-Audio.
