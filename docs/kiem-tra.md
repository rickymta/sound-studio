# Kiểm tra trên máy thật

Chỉ ghi "Đạt" khi đã làm thật. Phần tự động (`cargo test`, `pnpm test`) không thay được các mục này.

| Mục | Mong đợi | Kết quả |
| --- | --- | --- |
| Trễ trên loa bo mạch chủ | Không quá 20 ms | Đo bằng `latency-probe`: 20,8 ms. Chưa đo lại với app |
| Trễ trên Razer, app giữ riêng | Không quá 20 ms | Đo bằng `latency-probe`: 16,2 ms. Chưa đo lại với app |
| Trễ trên Razer, dùng chung | Không quá 35 ms | Không đạt: 71,0 ms. Chưa đo lại sau khi thử bỏ qua hiệu ứng của driver |
| Chạy liên tục 2 giờ | Không hụt tiếng, trễ không tăng | Chưa làm |
| Tắt tiếng | Loa mặc định và âm lượng CABLE trở lại như cũ | Chưa làm |
| Kết thúc app bằng Task Manager | Loa cũ trở lại | Đạt. Buộc dừng hai lần khi đang phát, loa trở lại sau 0,1 và 0,25 giây |
| Ngủ rồi thức | Tiếng đã tắt, loa cũ trở lại | Chưa làm |
| Đang hát thì khởi động lại Windows (người dùng tự mở app) | Loa cũ trở lại | Chưa làm |
| Rút micro khi đang hát | Nhạc vẫn chạy, có cảnh báo, bật lại giọng được | Chưa làm |
| Rút thiết bị phát | Tiếng tắt, loa cũ trở lại, không tự phát ra loa khác | Chưa làm |
| Đổi loa ngoài ↔ Razer khi đang hát | Dưới 1 giây, đúng âm lượng đã nhớ | Chưa làm |
| Phím âm lượng và phím tắt tiếng | Tác dụng cả giọng lẫn nhạc | Chưa làm |
| Bật FxSound khi đang hát | Cảnh báo đúng | Chưa làm |
| Micro cách loa 1 m, tăng đến khi hú | Giọng được hạ trong 1 giây | Chưa làm |
| Ngân một nốt 5 giây | Không bị hạ nhầm | Chưa làm |
| Thu âm, có đổi loa giữa chừng | Ba file khớp nhau, có khoảng lặng đúng chỗ | Chưa làm |
| Hát thử bốn mẫu | Nghe vừa tai, đã chỉnh theo người dùng | Chưa làm |
| Nghe nhạc: bật, tắt, so sánh Làm đẹp nhạc | Micro không mở (biểu tượng micro của Windows không hiện), nhạc không lách tách | Chưa làm |
| Độ to khi Nghe nhạc so với FxSound | Không nhỏ hơn rõ rệt | Đạt với v0.0.1 trên Razer Chat: người dùng xác nhận mức 20 bằng mức 20 cũ |
| Đổi Nghe nhạc ↔ Hát khi nhạc đang chạy | Ngắt dưới 1 giây, nhạc không át giọng | Chưa làm |
| Đóng cửa sổ, mở lại từ khay, Thoát | Tiếng vẫn chạy; Thoát thì loa cũ trở lại | Chưa làm |
| Mở app sau khi vừa dùng Hát | Vào Nghe nhạc, tự bật tiếng, micro không mở, tai nghe giữ nguyên mức | Chưa làm |
| Bật Mở cùng Windows rồi khởi động lại | App chạy ẩn, tự Nghe nhạc, giữ được loa | Chưa làm |
| Ngủ rồi thức khi Nghe nhạc | Tự bật lại trong 1 phút | Chưa làm |
| Xuyên âm: lõi với micro fifine và plugin DeckStudio, điện thoại giả | Cả hai cùng vào, mức đúng, đóng mở sạch | Đạt. Âm 0,1 từ điện thoại giả giữ đều 25 giây; loa để -60 dB nên chưa nghe bằng tai |
| Xuyên âm với fifine, nghe bằng tai nghe | Nghe rõ người bên cạnh, nhạc hạ khi có tiếng nói | Người dùng nghe bản thử và báo nghe tốt; chưa rõ đã thử micro nào |
| Xuyên âm với điện thoại thật | Nghe được, không lẫn vào nhạc khi tắt xuyên âm | Chưa làm |
| Ctrl+Alt+X khi app ẩn | Bật tắt ngay | Chưa làm |
| Rút rồi cắm lại micro khi xuyên âm | Nhạc vẫn chạy, micro tự nối lại | Chưa làm |
| Bộ cài trên máy chưa có VB-CABLE, chọn Yes | VB-CABLE được cài, trang cuối đề nghị khởi động lại, hai đầu mang tên SoundStudio, app tự bật tiếng | Đạt trong máy ảo Windows 11 22H2, ngày 2026-12-29. `VBCABLE_Setup_x64.exe -i -h` cài im lặng; VB-Audio không ghi hai tham số này trong tài liệu. Chưa phát nhạc thử |
| Cài đè khi đã có VB-CABLE, cả khi v0.0.3 đang chạy | Không hỏi về VB-CABLE, app chạy lại, đầu thu mang tên SoundStudio Output | Đạt trong máy ảo |
| VB-CABLE không cài được | SoundStudio vẫn cài xong; nút trong app cài lại được | Đạt trong máy ảo. Chưa thử bấm No ở câu hỏi quyền của Windows |
| File setup của VB-CABLE bị tráo, hoặc có DLL lạ trong thư mục | Không chạy, nói rõ lý do | Đạt trong máy ảo: setup bị tráo thử từ bộ cài, DLL lạ thử từ nút trong app |
| Cài VB-CABLE bằng nút trong app | Tiếng tắt trong lúc cài, hai đầu mang tên SoundStudio, sau khi khởi động lại app tự bật tiếng | Đạt trong máy ảo. Chạy ba lần; ở một lần, 10 giây sau khi mở app vẫn chưa có tiếng, chưa rõ lý do |
| Loa và micro mặc định khi cài VB-CABLE | Giữ nguyên | Đạt trong máy ảo: Windows không tự đổi, cả lúc cài lẫn sau khi khởi động lại. Cố ý chuyển sang cáp trong lúc cài thì app trả lại trong vài giây. Chưa thử máy chỉ có tai nghe Bluetooth |
| Tắt đầu thu của VB-CABLE trong Windows rồi bấm Cài VB-CABLE | Báo đang bị tắt, có nút mở cài đặt âm thanh | Đạt trong máy ảo |
| Gỡ SoundStudio, cả khi app đang chạy | Hai tên cũ trở lại, VB-CABLE còn nguyên | Đạt trong máy ảo |
