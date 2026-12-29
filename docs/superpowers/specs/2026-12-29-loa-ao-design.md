# Loa ảo của SoundStudio: thiết kế

Trạng thái: chờ duyệt. Người dùng đã chọn hướng "chỉ một loa ảo, không có micro ảo" ngày 2026-12-29.

## Vì sao

SoundStudio lấy tiếng của các app khác qua VB-CABLE. Hai điều gây phiền:

- Người dùng phải tự cài phần mềm của hãng khác rồi khởi động lại máy trước khi dùng được app.
- VB-CABLE có thêm một micro ảo, **CABLE Output**. App gọi có thể chọn nhầm nó, và người bên kia nghe thấy nhạc.

## Đạt khi

- Windows có một loa tên **SoundStudio (Virtual Speaker)** và không có thêm micro nào.
- App khác phát vào loa đó thì SoundStudio nhận đủ tiếng, không mất và không lặp mẫu, trễ không quá VB-CABLE 5 ms (đo trên cùng máy).
- Không có loa này thì app chạy với VB-CABLE như hiện nay.
- Driver qua hết phần kiểm thử bên dưới **trong máy ảo**.

**Không làm:** Windows 10, ARM64, âm thanh vòm, micro ảo, thay driver micro của DeckStudio, ký và phát hành driver.

## Các cách đã xét

| Cách | Được | Mất |
|---|---|---|
| **Một loa ảo (đã chọn)** | Không còn micro thừa | Phải sửa chỗ app lấy tiếng |
| Cáp đủ hai đầu như VB-CABLE | App gần như không đổi | Vẫn có micro để chọn nhầm |
| Không có driver | Không cần chữ ký | Không tạo được loa mới; app khác vẫn phát ra loa thật song song với tiếng đã xử lý |

Lấy tiếng ra khỏi loa ảo có hai đường:

| Đường | Được | Mất |
|---|---|---|
| **Thu loopback của Windows (đề xuất)** | Driver chỉ nhận rồi bỏ tiếng: không có bộ đệm riêng, không có lệnh riêng, ít chỗ để làm treo máy. Phần app thử được ngay hôm nay với CABLE Input | Không thu được app phát kiểu chiếm riêng (exclusive) |
| Lệnh riêng của driver, như micro DeckStudio | Thu được cả kiểu chiếm riêng | Thêm mã trong kernel và thêm một giao tiếp phải giữ tương thích |

Đây là điểm đổi so với lúc trao đổi: khi đó mình nói app lấy tiếng qua "đường riêng" của driver. Với người dùng hai đường giống nhau, nên chọn đường
ít mã kernel hơn. Bước 1 đo để xác nhận; chỉ quay lại lệnh riêng nếu loopback không đạt mục tiêu trễ hoặc mất tiếng.

## Driver

- WaveRT/PortCls, một tệp C++, dựng từ khung của driver micro DeckStudio (`drivers/microphone` ở repo deck-studio) vì cùng tác giả và cùng công cụ.
- Thiết bị `ROOT\SoundStudioSpeaker`. Một đầu phát, 48 kHz, 2 kênh; 16 bit và 24 bit trong 32 bit. App phát kiểu khác thì Windows tự đổi.
- Không có phần cứng nên vị trí phát tính theo đồng hồ hệ thống. Tiếng ghi vào bộ đệm của Windows thì để đó, không ai đọc.
- **Có nút âm lượng và tắt tiếng nhưng chỉ nhớ giá trị, không áp vào tiếng.** Nếu driver không khai hai nút này, Windows sẽ tự giảm tiếng bằng
  phần mềm. SoundStudio đã chuyển âm lượng của loa ảo sang loa thật, nên khi đó tiếng bị giảm hai lần.
- Tắt sẵn quyền chiếm riêng của loa này nếu INF làm được. Không được thì ghi vào giới hạn đã biết.
- Giới hạn cỡ bộ đệm và kiểm tra độ dài thật của vùng nhớ, như đã rút ra từ driver micro.

## App

- `DeviceKind` có thêm `Speaker` cho loa của mình, nhận ra bằng mã phần cứng chứ không bằng tên, vì người dùng đổi tên được.
- `find_cable` trả về nguồn nhạc: loa của mình nếu có, không thì VB-CABLE. Nguồn gồm thiết bị để đặt làm mặc định và cách thu: loopback trên
  chính loa đó, hoặc CABLE Output như cũ. `sound-routing` phải chọn cùng một thiết bị; hai nơi dùng chung một phép chọn.
- Không ai phát gì thì loopback có thể không trả mẫu nào. Phần thu tự thêm khoảng lặng theo đồng hồ, để bộ trộn thấy như một dòng liên tục.
- Loa của mình không bao giờ được chọn làm loa nghe: tiếng sẽ quay vòng.
- Đổi tên thiết bị (`name_cable`) chỉ còn áp cho VB-CABLE.
- Thông báo "Máy chưa có VB-CABLE" giữ nguyên cho tới khi driver có chữ ký.
- Mã thiết bị đổi khi cài bản driver khác. `SavedRoute` đã xử lý trường hợp này cho VB-CABLE; thêm kiểm thử cho loa mới.

## Cài và gỡ

- Chương trình riêng `sound-driver.exe` với `--install` và `--uninstall`, theo cách đã thử ở micro DeckStudio: cài đè được, driver không đổi thì
  không cài lại, giữ nguyên loa mặc định, gỡ không được thì báo lỗi.
- Trước khi gỡ, trả loa mặc định về loa thật nếu nó đang là loa ảo.
- Chưa có chữ ký thì chương trình này và driver **không nằm trong bản cài**, và không được cài lên máy chính.

## Chữ ký

Giống driver micro: Windows chỉ nạp driver kernel do Microsoft ký, và việc đó cần chứng chỉ EV cùng tài khoản công ty. Hiện chưa có. Một tài khoản dùng
được cho cả hai driver. Trong lúc chờ, driver chỉ chạy trong máy ảo ở chế độ thử.

## Kiểm thử

Trong máy ảo đã dựng cho driver micro, Driver Verifier bật:

- phát tiếng 1 kHz vào loa ảo, thu loopback: đúng độ to, không mất mẫu; đo trễ và so với VB-CABLE;
- nhiều app phát cùng lúc; app phát dừng rồi phát lại; không ai phát;
- chỉnh âm lượng và tắt tiếng của loa ảo: tiếng thu được không đổi;
- phát và thu liền 1 giờ; mở/đóng và cài/gỡ mỗi thứ 200 lần; ngủ rồi dậy; gỡ khi đang phát; xin bộ đệm cỡ vô lý;
- SoundStudio thật chạy với loa ảo, và chạy khi có cả loa ảo lẫn VB-CABLE.

Không màn hình xanh; một lần sập là chưa đạt. Trên máy chính chỉ thử phần app với loopback của CABLE Input, và báo người dùng trước vì tiếng trong máy bị ảnh hưởng.

## Thứ tự

1. **Đo loopback** trên CABLE Input bằng `latency-probe`, so với CABLE Output: trễ, mất tiếng, khoảng lặng. Kết quả quyết định đường lấy tiếng.
2. App lấy nhạc được bằng cả hai cách thu, chưa có driver.
3. Driver loa trong máy ảo.
4. Cài và gỡ; SoundStudio thật trong máy ảo.
5. Kiểm thử độ bền, ghi kết quả.
6. Ký và phát hành: chờ chứng chỉ.

## Để người làm tự quyết

Tên tệp và mã GUID; cách chia mã dùng chung với driver micro (chép sang hay tách ra); nhịp đọc loopback; cách tắt quyền chiếm riêng.
