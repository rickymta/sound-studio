# Độ trễ đo thật

Đo ngày 2026-12-25 bằng `latency-probe measure`, bản release, trên máy của người dùng. Micro: fifine, chiếm riêng, 48 kHz mono 16-bit, nhịp 3 ms. Mỗi lượt 20 tiếng "tách". Số đo gồm cả quãng không khí từ loa đến micro (34 cm thêm 1 ms) và chưa có bộ chặn đỉnh (thêm 1 ms).

| Thiết bị phát | Cách mở | Trung vị | Ngắn nhất – dài nhất | Dự tính | Mục tiêu | Nghe được | Ngắt tiếng |
|---|---|---|---|---|---|---|---|
| Speakers (bo mạch chủ) | dùng chung, nhịp 2,67 ms | **20,8 ms** | 20,6 – 20,8 | 16,3 | dưới 20 | 18/20 | 0 |
| Razer Chat | chiếm riêng, nhịp 3 ms | **16,2 ms** | 16,0 – 16,4 | 15,0 | dưới 25 | 20/20 | 0 |
| Razer Chat | dùng chung, nhịp 10 ms | **71,0 ms** | 66,4 – 80,5 | 36,0 | dưới 35 | 20/20 | 0 |

Âm lượng khi đo: loa bo mạch chủ 40 %, Razer 50 %; đã trả về mức cũ. Ở 8 %, loa bo mạch chủ quá nhỏ, micro không nghe được tiếng nào.

## Nhận xét

- Hai cách app tự chọn cho hai thiết bị này (bo mạch chủ dùng chung, Razer chiếm riêng) đều dùng được để hát.
- Razer dùng chung vượt mục tiêu 36 ms, quá mức dừng 10 ms của kế hoạch. Cách này chỉ dùng khi không chiếm riêng được hoặc người dùng bật "Luôn dùng chung".
- Chưa rõ vì sao dùng chung chậm hơn dự tính 35 ms. App chỉ xếp hàng một nhịp, nên phần thêm nằm sau app: có thể là hiệu ứng của Windows hoặc driver Razer. Chưa kiểm chứng. Cách thử: mở luồng ở chế độ Raw để bỏ qua các hiệu ứng đó rồi đo lại.
- `latency_ms` ước tính thấp hơn thực tế trong mọi lượt, nhiều nhất là ở chế độ dùng chung.
- VB-CABLE không áp âm lượng Windows vào tiếng đi qua: ở 100 % và 50 % mức nhận được như nhau (0,1000). Từ v0.0.1 app không áp mức này nữa mà chuyển nó sang loa đang chọn, để chỉ có một âm lượng.
- Khi app giữ riêng Razer hoặc loa màn hình, Windows không áp âm lượng của chính thiết bị đó (chỉ áp tắt tiếng). Engine đọc và tự áp mức này, để chuyển từ dùng chung sang giữ riêng không bị to lên đột ngột.

## Bộ đệm nhạc bị cạn (2026-12-26)

Với CABLE nhịp 10 ms và Razer dùng chung nhịp 10 ms, bộ đệm 20 ms vừa bằng hai nhịp nên không có dự phòng. Engine thật chạy 80 giây trên cổng Razer Game: cạn 214 lần; loa bo mạch chủ (nhịp 2,67 ms): 0 lần. Sau khi cộng thêm 20 ms cho nhạc, và 5 ms cho giọng khi loa có nhịp dài, chạy 90 giây: 0 lần ở cả hai loa. Đổi lại, nhạc trễ thêm 20 ms so với hình.

## Loa bị ngắt từng nhịp (2026-12-26)

Khi dùng chung loa, app chỉ xếp sẵn một nhịp. Trên cổng Razer Chat, lúc nghe nhạc thật, tiếng ra có khoảng 210 khoảng lặng dài đúng 10 ms trong 86 giây, dù nhạc hai bên khoảng lặng vẫn liền nhau. Chạy song song 85 giây, mỗi cách ba lượt: xếp một nhịp mất 208 – 211 nhịp, xếp hai nhịp mất 0. Cổng Razer Game gần như không bị (0 – 1), nên phải đo trên đúng cổng đang nghe.

Nay luôn xếp hai nhịp. Các số đo dùng chung ở bảng trên có trước thay đổi này; loa nhịp 10 ms sẽ trễ thêm 10 ms, loa nhịp 2,67 ms thêm 0,3 ms.

## Thu loopback so với CABLE Output (2026-12-29)

Chạy `latency-probe loopback` trên máy của người dùng, SoundStudio tắt tiếng. Một luồng phát vào CABLE Input, hai luồng thu cùng lúc: loopback của chính CABLE Input và CABLE Output. Trễ tính từ lúc app giao tiếng "tách" cho Windows tới lúc bên thu nhận được.

| Cách thu | Trung vị | Ngắn nhất – dài nhất | Chỗ gãy trong 30 giây |
|---|---|---|---|
| CABLE Output | 72,5 ms | 68,2 – 82,0 | 0 |
| Loopback của CABLE Input | 109,2 ms | 104,7 – 117,4 | 0 |

- Loopback trên VB-CABLE trễ thêm 36,7 ms, quá mức 5 ms của kế hoạch. Vì vậy với VB-CABLE app vẫn thu từ CABLE Output.
- Âm lượng 50 % hay tắt tiếng của CABLE Input không làm đổi mức thu ở cả hai cách. Im 3 giây rồi phát lại vẫn thu được.
- Số này gồm cả trễ bên trong driver VB-CABLE, nên không nói gì về loa riêng của SoundStudio; loa đó phải đo riêng bằng cùng lệnh này.

## Chưa làm

- Nghe thử 10 phút mỗi thiết bị kèm nhạc (`pass --music`).
- Phản ứng của FxSound khi loa mặc định đổi sang CABLE Input.
