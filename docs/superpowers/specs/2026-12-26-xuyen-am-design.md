# Xuyên âm: nghe xung quanh mà không tháo tai nghe

Người dùng duyệt ngày 2026-12-26 ("Duyệt, làm cả hai"): micro cắm vào máy và micro điện thoại qua DeckStudio.

## Mục đích

Vừa nghe nhạc bằng tai nghe kín vừa nghe được người gọi, chuông cửa, tiếng quanh phòng. Dùng được nhiều micro một lúc.

## Quy tắc

- Chỉ có trong chế độ Nghe nhạc. Chuyển sang Hát, đổi loa, tắt tiếng, máy ngủ hoặc mở lại app đều **tắt** xuyên âm: micro không bao giờ tự mở.
- Bật tắt bằng nút hoặc `Ctrl+Alt+X`, kể cả khi app đang ẩn. Lần đầu phải xác nhận trong app là đang đeo tai nghe; trước đó phím tắt chỉ mở cửa sổ.
- Tối đa 4 nguồn, mỗi nguồn có mức 0–100. Nguồn được nhớ, trạng thái bật thì không. Chưa chọn nguồn nào thì dùng micro của app.
- Micro mở **dùng chung**, để Zoom, Zalo vẫn thu được. Không cho chọn micro Bluetooth: mở nó làm tai nghe tụt xuống chất lượng cuộc gọi.
- Nguồn bị rút thì nhạc và nguồn khác chạy tiếp; cắm lại thì tự nối lại.
- Xử lý: cắt tiếng ù, hạ nhẹ tiếng ồn nền, chặn đỉnh ở −12 dBFS. Không echo, không vang.
- "Hạ nhạc khi có tiếng xung quanh": nhạc nhỏ đi 9 dB. Tiếng ồn đều (quạt) được học và bỏ qua.
- Không ghi vào file thu âm, và việc hạ nhạc cũng không ảnh hưởng file.

## Điện thoại

Đã cân nhắc: (1) DeckStudio gửi thẳng sang SoundStudio; (2) thêm một cáp ảo; (3) để lẫn vào nhạc như cũ. Chọn 1: có mức riêng, không phải cài thêm driver.

- SoundStudio mở named pipe `\\.\pipe\SoundStudio-phone` chỉ khi xuyên âm đang bật và nguồn điện thoại được chọn. Từ chối máy khác trong mạng.
- Plugin micro của DeckStudio thử nối khi điện thoại đang gửi tiếng. Nối được thì gửi vào pipe và **thôi phát vào CABLE**; mất nối thì quay lại CABLE.
- Dữ liệu: 8 byte `DSMIC1\0\0`, rồi mẫu 16-bit little-endian, 48 kHz, một kênh, mỗi 10 ms một khối.

## Không làm

Tự nhận ra tai nghe hay loa, khử tiếng vọng, chuyển đổi giọng nói thành chữ.
