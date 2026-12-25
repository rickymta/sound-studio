# Làm đẹp nhạc và chế độ Nghe nhạc: thiết kế

Người dùng duyệt ngày 2026-12-25 ("Duyệt, làm đi"). Bổ sung cho `2026-12-25-karaoke-studio-design.md`.

## Vì sao

FxSound và KaraokeStudio cùng giành loa mặc định của Windows. Người dùng muốn bỏ hẳn FxSound, nên app này phải làm đẹp tiếng cho mọi thứ trên máy cả khi không hát, không chỉ lúc hát.

## Mục tiêu

- Nghe nhạc: xử lý tiếng máy mà không mở micro.
- Hiệu ứng tương đương FxSound, nghe gần giống là đạt.
- Chạy nền ở khay hệ thống; tuỳ chọn mở cùng Windows.

**Không làm:** đọc file mẫu của FxSound; driver riêng (vẫn dùng VB-CABLE); hiệu ứng mới cho giọng.

**Không được xảy ra:** hiệu ứng làm giọng trễ thêm; tắt hiệu ứng mà nhạc vẫn bị đổi; nhạc to lên làm chìm giọng khi hát; micro bị mở khi chỉ nghe nhạc.

## Cách làm đã cân nhắc

| Cách | Được | Mất |
|---|---|---|
| **Tự viết theo nguyên lý (đã chọn)** | Giữ MIT, hợp bộ trộn đang có | Không giống hệt |
| Chép mã FxSound | Giống nhất | AGPL-3.0 buộc cả app theo AGPL, mã C cũ |

Chỉ tham khảo tài liệu công khai của họ về nguyên lý. Không chép mã, số liệu hay mẫu.

## Hành vi

**Chế độ.** Hai nút **Nghe nhạc** và **Hát** ở thanh trên; đổi được cả khi đang bật. Nghe nhạc không mở micro, khung Giọng mờ đi, không cần chọn micro. Nghe nhạc luôn dùng chung loa vì không cần trễ thấp và app khác vẫn phát được. Hát như cũ.

**Độ to theo chế độ.** Âm lượng nhạc và Mạnh mẽ nhớ riêng cho từng chế độ: Nghe nhạc bắt đầu ở 0 dB và mức 5, Hát ở −8 dB và 0. Nhờ vậy nghe nhạc đủ to mà lúc hát nhạc không át giọng.

**Một âm lượng duy nhất.** Tổng là âm lượng Windows của loa đang chọn; app không có mức giảm riêng, mà cộng cố định 4,5 dB (nghe to thêm khoảng 3 dB, phần còn lại do bộ chặn đỉnh giữ), vì người dùng so thấy 24–26 ở đây mới bằng 20 với FxSound. Khi bật tiếng, phím âm lượng chỉnh CABLE Input, nên app giữ CABLE Input và loa luôn cùng một mức theo cả hai chiều. Mức sẵn có của CABLE không bao giờ được chép sang loa lúc bật, vì nó thường ở 100 %. Trước đó có ba tầng chồng nhau (loa 20 %, Tổng −6 dB, phím) nên người dùng nghe nhỏ hơn hẳn FxSound.

**Cảnh báo** là toast chồng dọc ở góc phải dưới, tự ẩn sau 7, 10 hoặc 15 giây tuỳ mức độ, đứng lại khi trỏ chuột vào hoặc khi cửa sổ đang ẩn. Không cảnh báo nào được đẩy bố cục trang.

**Làm đẹp nhạc** (khung Nhạc), một nút bật/tắt chung để so sánh:

| Mục | Khoảng | Việc |
|---|---|---|
| Trong trẻo | 0–10 | thêm chi tiết dải cao |
| Không gian | 0–10 | vang nhẹ |
| Rộng | 0–10 | tách trái phải |
| Trầm sâu | 0–10 | nâng quanh 80 Hz, tới +12 dB |
| Mạnh mẽ | 0–10 | to hơn tới +12 dB, đỉnh không vượt 0 dBFS |
| Âm sắc 10 dải | ±12 dB | 31 Hz đến 16 kHz, thay 3 dải cũ |
| Tự cân độ to | bật/tắt | kéo các bài về cùng độ to, thay đổi chậm; mặc định tắt |

Mức 0 hoặc nút tắt thì nhạc đi qua nguyên vẹn, chỉ trễ 1 ms. Kéo thanh không gây lách tách.

**Mẫu nhạc:** Tự nhiên (mặc định), Pop, Bolero, Trầm mạnh, Lời thoại; lưu, đổi tên, xoá mẫu riêng như mẫu giọng. Mẫu không chứa Âm lượng, Mạnh mẽ, Tự cân độ to và Tông.

**Mở app** luôn vào Nghe nhạc và tự bật tiếng, kể cả khi lần trước đang Hát.

**Chạy nền.** Đóng cửa sổ là thu xuống khay; menu khay có Mở và Thoát. Thoát thì trả loa. Tuỳ chọn **Mở cùng Windows**, mặc định tắt: mở ẩn, tự bật Nghe nhạc, thử lại tối đa một phút vì loa có thể lên chậm. Đang nghe nhạc mà máy ngủ thì khi thức tự bật lại; đang hát thì không, vì tiếng micro bật lên bất ngờ có thể hú.

**Báo "chưa có nhạc"** không hiện khi Nghe nhạc, vì máy im là bình thường. Báo Bluetooth và trễ cũng chỉ hiện khi Hát.

**Trả loa lúc đăng nhập.** Windows chạy mục RunOnce sau mục tự khởi động, nên `karaoke-guard --restore` phải bỏ qua khi app đang giữ loa còn sống.
