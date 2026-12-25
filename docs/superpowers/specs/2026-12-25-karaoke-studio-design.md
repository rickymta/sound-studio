# KaraokeStudio: thiết kế bản đầu

Ngày: 2026-12-25. Trạng thái: đã duyệt 2026-12-25. "KaraokeStudio" là tên tạm.

Trong tài liệu này, **[Người dùng]** là điều người dùng đã nói hoặc đã chọn, **[Đề xuất]** là lựa chọn của người viết, có thể sửa khi duyệt.

## 1. Mục đích

[Người dùng] Một phần mềm karaoke: lấy tiếng từ micro, phát ra loa cùng nhạc nghe như phòng thu, chỉnh được echo và các phần khác của âm thanh. Nhạc lấy từ YouTube hoặc app bất kỳ. App trộn cả nhạc lẫn giọng. Thiết bị phát là tuỳ chọn, không cố định.

[Đề xuất] Người dùng chính là một người hát ở nhà, trên máy Windows của mình.

**Thành công là:** mở app, bấm **Bật tiếng**, mở một bài trên YouTube là hát được. Giọng ra loa không bị cảm giác đuổi theo, kéo thanh nào nghe đổi ngay thanh đó, tắt app thì Windows trở lại như cũ.

**Thất bại là** (dù chạy được): giọng trễ thấy rõ; loa hú bất ngờ; tắt app hoặc app lỗi mà máy mất tiếng, người dùng không biết vì sao.

## 2. Phạm vi bản đầu

Có:
- Chọn micro, chọn loa, bật/tắt tiếng.
- Chuỗi hiệu ứng giọng, mẫu có sẵn và mẫu tự lưu.
- Chỉnh nhạc: âm lượng, trầm/trung/cao, tự nhỏ nhạc khi hát, đổi tông.
- Chống hú, thu âm.

Không có: chấm điểm, lời bài hát, tách lời khỏi nhạc, chỉnh cao độ giọng tự động (autotune), danh sách bài, plugin VST, nhiều micro, macOS/Linux.

## 3. Các cách đã cân nhắc

1. **Windows trộn:** app chỉ xử lý giọng, YouTube phát thẳng ra loa. Ít việc hơn, app lỗi nhạc vẫn chạy, nhưng không chỉnh được nhạc.
2. **App trộn tất cả (người dùng chọn):** YouTube phát vào loa ảo CABLE Input, app lấy nhạc từ đó, trộn với giọng rồi phát ra loa. Chỉnh được nhạc. Đổi lại phải chuyển loa mặc định và phụ thuộc VB-CABLE.
3. **ASIO hoặc chiếm riêng loa trong khi YouTube vẫn phát thẳng ra loa đó:** loại, vì YouTube mất tiếng.

Người viết từng nghiêng về cách 1; người dùng chọn cách 2 sau khi đã biết điểm đổi lại.

## 4. Điều đã biết về máy của người dùng

Windows báo (nhịp xử lý, chưa phải độ trễ đo thật), tất cả ở 48 kHz:

| Thiết bị | Dùng chung, ngắn nhất | Chiếm riêng, ngắn nhất |
|---|---|---|
| Speakers (High Definition Audio Device) | 2,67 ms | 2,67 ms |
| Speakers (Razer Audio Controller - Game), loa màn hình | 10 ms | 3 ms |
| Microphone (fifine Microphone) | 10 ms | 3 ms |
| CABLE Input | 2,67 ms | 2 ms |
| CABLE Output | 10 ms | 3 ms |

- VB-CABLE đã cài. Không có ASIO.
- Loa mặc định là FxSound Speakers, FxSound đang chạy và phát ra tai nghe Headset Earphone (Razer Audio Controller - Chat), nhịp dùng chung 10 ms, chiếm riêng 3 ms. Micro mặc định là CABLE Output.
- Plugin micro điện thoại của DeckStudio cũng phát vào CABLE Input, và đang chạy.

## 5. Người dùng thấy và làm gì

```
┌ KaraokeStudio ───────────────────────────────────────────┐
│ Micro [fifine ▾]   Loa [Speakers ▾]     Trễ ước tính … ms │
│              [ ▶ Bật tiếng ]     [ ● Thu âm ]             │
├ GIỌNG  ▮▮▮▮▮▯▯▯ ──────────────┬ NHẠC  ▮▮▮▮▯▯▯▯ ───────────┤
│ Mẫu [Phòng thu ▾]  [Lưu mẫu]  │ Âm lượng     ───●───      │
│ Âm lượng     ───●───          │ Trầm/Trung/Cao            │
│ Lọc ồn       [bật] ──●────    │ Tự nhỏ khi hát [tắt]      │
│ Trầm/Trung/Cao                │ Tông   [−]  0  [+]        │
│ Nén          [bật] ──●────    │                           │
│ Echo   lớn / khoảng cách / lặp├ TỔNG  ▮▮▮▮▮▯▯▯ ───────────┤
│ Vang   lớn / cỡ phòng         │ Âm lượng     ───●───      │
│                               │ Chống hú     [bật]        │
└───────────────────────────────┴───────────────────────────┘
```

[Đề xuất] Bố cục trên chỉ là phác thảo; giao diện tiếng Việt, cùng kiểu với các app Studio khác.

**Lần đầu mở:** app gợi ý micro thật đầu tiên không phải CABLE và loa đang là mặc định của Windows; nếu đó là FxSound hay CABLE thì để trống và yêu cầu chọn. Có nút **Thử loa** phát một tiếng ngắn, vì nhịp ngắn không có nghĩa là loa đang được cắm. Người dùng đổi được, app nhớ lựa chọn. Chưa có VB-CABLE thì app nói rõ và mở trang tải chính thức của VB-Audio; app không đóng gói hay tự cài driver.

**Bật tiếng:**
1. App ghi lại loa mặc định hiện tại xuống đĩa, rồi chuyển loa mặc định của Windows sang CABLE Input.
2. Nhạc từ mọi app dùng loa mặc định đi vào app; âm lượng tăng dần trong khoảng nửa giây.
3. App nào đã chọn cứng một loa khác thì không đi qua CABLE. App có một dòng hướng dẫn khi đã bật mà phần Nhạc không có tín hiệu.

**Đổi thiết bị phát khi đang hát:** chọn thiết bị khác trong danh sách là chuyển ngay, tiếng ngắt không quá 1 giây, không phải tắt bật lại. Danh sách tự cập nhật khi cắm hoặc rút. Mỗi thiết bị nhớ riêng âm lượng Tổng và trạng thái Chống hú, để chuyển từ tai nghe sang loa không bị to bất ngờ. Thiết bị dùng lần đầu bắt đầu ở âm lượng thấp, Chống hú bật.

**Tắt tiếng hoặc đóng app:** nhỏ dần, ngừng phát, trả loa mặc định cũ. Mỗi lần mở app, tiếng luôn ở trạng thái tắt.

## 6. Hành vi chi tiết

### Giọng
Thứ tự: lọc ồn (gate) → cắt tiếng ù trầm → trầm/trung/cao → nén → echo và vang → âm lượng. Micro lấy một kênh, phát ra hai bên.

| Mục | Khoảng chỉnh |
|---|---|
| Echo | độ lớn 0–100%, khoảng cách 50–800 ms, lặp 0–85% (không bao giờ tự lặp mãi) |
| Vang | độ lớn 0–100%, cỡ phòng nhỏ → lớn |
| Trầm/Trung/Cao | ±12 dB mỗi dải |

Nén và lọc ồn mỗi thứ chỉ có một thanh "mức độ". Kéo thanh không gây tiếng lách tách. Bốn mẫu có sẵn: Phòng thu (ít vang, gần như không echo), Karaoke (echo rõ), Ballad (vang dài), Sân khấu (vang rộng, echo vừa). Mẫu chỉ lưu phần Giọng. Mẫu có sẵn không bị ghi đè; mẫu tự lưu đổi tên và xoá được.

### Nhạc
- Đổi tông từ −6 đến +6 nửa cung, không đổi tốc độ. Ở 0 thì bỏ qua bộ đổi tông. Khi khác 0, nhạc được phép trễ thêm tối đa 100 ms; vì vậy hình trên YouTube có thể sớm hơn tiếng một chút. Giọng không bị trễ thêm.
- Tự nhỏ khi hát: mặc định tắt, giảm nhạc tối đa 6 dB khi có giọng. Chỉ coi là có giọng khi tiếng vào micro cao hơn hẳn mức nhạc đang phát lọt vào, có một thanh độ nhạy. Qua loa ngoài vẫn có thể nhận nhầm; điều này được chấp nhận ở bản đầu.
- Khi tông bằng 0, đường nhạc trễ tổng cộng không quá 60 ms.

### Tổng và chống hú
- Bộ chặn đỉnh luôn bật, không cho vỡ tiếng.
- Chống hú: phát hiện một tần số tăng vọt kéo dài và cắt hẹp tại đó. Nếu vẫn tăng thì hạ nhanh âm lượng giọng và báo trên màn hình. Khi phân vân thì ưu tiên giữ nguyên nốt ngân dài, vì đã có bước hạ âm lượng làm lưới an toàn. Đây là giảm bớt, không phải bảo đảm; hướng dẫn trong app nhắc đặt micro xa loa và không hướng vào loa.
- Loa phát nhạc sẽ lọt vào micro và có thể bị echo theo. Lọc ồn giảm phần này; bản đầu không khử tiếng vọng.

### Phím âm lượng của Windows
[Đề xuất] Khi bật tiếng, loa mặc định là CABLE Input nên phím âm lượng và phím tắt tiếng sẽ chỉ tác động vào đó. App áp mức này cho âm lượng **Tổng** (cả giọng lẫn nhạc) và không áp hai lần cho nhạc. Nhờ vậy, khi loa hú, bấm phím tắt tiếng là im ngay. Mức cũ của CABLE Input được ghi lại và trả về khi tắt tiếng.

### Thu âm
Bấm Thu âm khi đang bật tiếng. Mỗi lần thu tạo một thư mục theo ngày giờ trong `Music\KaraokeStudio`, gồm `giong.wav` (đã qua hiệu ứng), `nhac.wav` (đã qua chỉnh nhạc) và `tron.wav`, 48 kHz, 24-bit, stereo, cùng độ dài và khớp thời điểm. Ổ đĩa chậm không được làm gián đoạn tiếng đang phát. Ổ đầy hoặc lỗi ghi thì dừng thu, giữ phần đã có, báo rõ; hát vẫn tiếp tục.

## 7. Âm thanh chạy thế nào

```
YouTube → loa mặc định = CABLE Input
                 CABLE Output → bộ đệm nhạc → tông → chỉnh nhạc ─┐
fifine (chiếm riêng) → hiệu ứng giọng ───────────────────────────┴→ trộn → chặn đỉnh → loa
```

- **Micro:** WASAPI chiếm riêng; thiết bị không cho thì lùi về dùng chung và hiện độ trễ tương ứng. Khi bật tiếng, app khác không dùng được micro đó.
- **Thiết bị phát:** app tự chọn cách mở theo từng thiết bị. Nhịp dùng chung từ 5 ms trở xuống (loa bo mạch chủ) thì dùng chung. Dài hơn (Razer, loa màn hình) thì chiếm riêng, vì dùng chung sẽ trễ thêm; lúc đó app khác không phát thẳng ra thiết bị ấy được, nhưng tiếng qua loa mặc định vẫn đến vì đã đi qua app. Không chiếm riêng được thì lùi về dùng chung và báo trễ cao hơn. Có tuỳ chọn "Luôn dùng chung".
- **Thiết bị trễ cao** như tai nghe Bluetooth vẫn chọn được, kèm cảnh báo không hợp để nghe giọng mình khi hát.
- **Nhạc:** thu từ CABLE Output, dùng chung. Đường nhạc được đệm rộng hơn vì trễ nhạc không ảnh hưởng cảm giác hát.
- **Ba thiết bị có ba đồng hồ riêng.** Loa là nhịp chính; micro và nhạc được bù lệch liên tục để hát hàng giờ không bị rè hay trễ dần.
- Luồng xử lý âm thanh không cấp phát bộ nhớ, không khoá, không ghi đĩa.

**Mục tiêu trễ:** từ micro đến loa dưới 20 ms với fifine và loa bo mạch chủ, dưới 25 ms với Razer hoặc loa màn hình khi chiếm riêng, dưới 35 ms khi phải dùng chung nhịp 10 ms. Con số trên màn hình là ước tính, ghi rõ như vậy.

**Việc đầu tiên khi làm** là bản thử không giao diện gồm fifine → loa, kèm nhạc qua CABLE, và đo trễ thật (phát tiếng "tách" ra loa, thu lại bằng micro). Đo cả loa bo mạch chủ lẫn tai nghe Razer (áp tai nghe vào micro để thu). Trong mục tiêu thì làm tiếp; vượt mục tiêu tới 10 ms thì làm tiếp nhưng báo số đo; vượt hơn nữa thì dừng và báo người dùng. Bản thử này cũng kiểm tra FxSound phản ứng thế nào khi loa mặc định đổi sang CABLE Input.

## 8. Trả lại Windows như cũ

Đây là rủi ro lớn nhất của cách này, vì app chết là máy mất tiếng.

- Đổi loa mặc định dùng giao diện `IPolicyConfig` mà Microsoft không công bố. Nó có thể hỏng sau một bản Windows mới; khi đó app mở trang Âm thanh của Windows và hướng dẫn đổi bằng tay.
- Chỉ đổi loa cho vai trò mặc định và đa phương tiện, không đụng loa gọi điện và không đụng micro mặc định.
- Một tiến trình canh nhỏ chạy cùng app khi bật tiếng: app chết bất ngờ thì nó trả loa cũ rồi thoát.
- [Đề xuất] Mất điện hoặc Windows khởi động lại khi đang bật tiếng: lúc bật tiếng, app đặt một mục chạy một lần khi đăng nhập (RunOnce của người dùng hiện tại) để trả loa cũ, và xoá mục đó khi tắt tiếng. App không tự khởi động cùng Windows.
- Chỉ trả lại nếu loa mặc định vẫn đang là CABLE Input. Người dùng đã tự đổi sang loa khác thì tôn trọng lựa chọn đó.
- Loa cũ không còn thì chuyển sang loa đang chọn trong app.

## 9. Các tình huống vướng

| Tình huống | App làm gì |
|---|---|
| FxSound hoặc app khác giành lại loa mặc định | Báo và có nút "Chuyển lại"; không tự giành qua giành lại. Hướng dẫn tắt FxSound khi hát; lúc đó nhạc không có hiệu ứng của FxSound, dùng phần chỉnh Nhạc trong app thay thế. |
| Loa đang chọn là CABLE hoặc FxSound | Cấm cả hai. CABLE tạo vòng lặp; FxSound thêm trễ và cũng có thể tạo vòng lặp nếu nó phát theo loa mặc định. |
| Micro đang chọn là CABLE Output | Cấm, vì đó là đường nhạc. |
| DeckStudio đang phát micro điện thoại vào CABLE | Tiếng điện thoại sẽ lẫn vào nhạc. App phát hiện có chương trình `deckstudio-microphone` đang chạy thì nhắc tắt plugin đó; không tự tắt. |
| Zoom hoặc app khác đang thu CABLE Output | Người nghe bên kia nghe thấy nhạc. Ghi trong hướng dẫn. |
| Rút micro khi đang hát | Nhạc tiếp tục, giọng tắt, báo; cắm lại thì phải bấm bật giọng. |
| Rút thiết bị phát khi đang hát | Ngừng phát, trả loa mặc định, báo. Không tự nhảy sang loa khác, để tránh hú bất ngờ. |
| Máy ngủ rồi thức | Về trạng thái tắt tiếng, loa mặc định đã trả lại. |

## 10. Cách làm

- [Đề xuất] Rust + Tauri 2 + React/TypeScript, cùng nền với CurlStudio. Chỉ Windows 11. Dự án riêng tại `H:\Work\karaoke-studio`, giao diện mỏng trên một lõi Rust.
- Lõi tách ba phần: hiệu ứng (hàm thuần trên mảng mẫu, thử được không cần thiết bị), đường âm thanh WASAPI, và việc đổi/trả loa mặc định.
- Cài đặt và mẫu lưu trên máy. Không tài khoản, không gửi dữ liệu ra ngoài.
- Chưa đẩy lên GitHub hay phát hành cho đến khi người dùng nói.

**Để người làm quyết:** thuật toán vang, thư viện đổi tông (giấy phép phải cho phép dùng trong app đóng lẫn mở), cách bù lệch đồng hồ, thông số cụ thể của từng mẫu, chi tiết giao diện.

## 11. Kiểm tra

- Thử tự động: từng hiệu ứng với tín hiệu mẫu (echo đúng khoảng cách, không tự lặp mãi, chặn đỉnh không vượt ngưỡng, đổi tông đúng cao độ), bù lệch đồng hồ giả lập nhiều giờ, luật trả loa mặc định.
- Trên máy thật: đo trễ; chạy liên tục 2 giờ không rè, trễ không tăng; tắt ngang app thì loa trở lại; rút micro và loa; thu âm khớp ba file; khởi động lại Windows khi đang bật tiếng thì loa trở lại.
- Đổi qua lại loa ngoài và tai nghe Razer khi đang hát: tiếng trở lại trong 1 giây, âm lượng đúng mức đã nhớ của từng thiết bị.
- Chống hú: micro cách loa 1 m, âm lượng hát bình thường, tăng dần đến khi hú. App phải kéo tiếng hú xuống trong 1 giây, và một nốt ngân 5 giây không bị hạ âm lượng.
- Người dùng hát thử và chỉnh bốn mẫu theo tai trước khi coi là xong.

## 12. Thứ tự

1. Bản thử và đo trễ, có điểm dừng ở mục 7.
2. Đổi/trả loa mặc định và tiến trình canh.
3. Hiệu ứng giọng, chặn đỉnh, chống hú.
4. Giao diện và mẫu.
5. Chỉnh nhạc, đổi tông.
6. Thu âm.
