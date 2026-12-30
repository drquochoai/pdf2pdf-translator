# SỔ TAY TRA CỨU NHANH

Dùng như sổ tay của phi công: **thấy gì trên màn hình → tìm đúng dòng → làm theo**. Không cần đọc từ đầu.

> **Nhớ 3 điều**
> 1. Phần đã dịch **luôn được lưu**. Đóng cửa sổ hay mất điện chỉ mất những lượt AI đang trả lời dở.
> 2. Chạy lại **không dịch lại** phần đã xong, không tốn thêm token cho phần đó.
> 3. Không chắc phải làm gì: **cứ để máy chạy**. Phần lớn sự cố máy tự xử lý.

| Tôi cần… | Xem |
|---|---|
| Kiểm trước khi chạy | [A. Trước khi dịch](#a-trước-khi-dịch) |
| Màn hình báo gì đó lạ | [B. Thấy báo gì, làm gì](#b-thấy-báo-gì-làm-gì) |
| Biết máy tự làm gì, chờ bao lâu | [C. Máy tự xử lý](#c-máy-tự-xử-lý) |
| Chỉnh cài đặt | [D. Bảng cài đặt](#d-bảng-cài-đặt) |
| Chọn sẵn bộ cài đặt theo việc | [E. Cài đặt theo tình huống](#e-cài-đặt-theo-tình-huống) |
| Tìm phím bấm | [F. Phím](#f-phím) |
| Tìm file | [G. File nằm ở đâu](#g-file-nằm-ở-đâu) |

---

## A. Trước khi dịch

**Lần đầu, hoặc vừa đổi tài khoản AI**

- [ ] Tab 1: ít nhất một tài khoản đang bật `[x]` và đã đăng nhập
- [ ] Bấm **F6**: có ít nhất một AI báo **PASS**
- [ ] Tab 2: đúng dự án đang mở (dấu `▶`)
- [ ] Tab 4: đánh dấu đúng sách (không đánh dấu gì = dịch **mọi** file)
- [ ] Tab 3, *Trang cần dịch*: thử `1-5` trước; ưng ý thì xóa trống để dịch cả cuốn
- [ ] Bấm **F5**

**Treo máy qua đêm**, thêm:

- [ ] Tab 3, *Chờ hạn mức hồi*: **Có**
- [ ] Laptop: cắm sạc, **không gập máy**
- [ ] Bấm **h**: xem hạn mức còn bao nhiêu, mấy giờ hồi
- [ ] Muốn máy tự tắt khi xong: Tab 3, *Khi dịch xong* = **tắt máy** hoặc **ngủ đông**. Lưu và đóng việc đang làm ở
  chương trình khác trước (máy đóng hết, không hỏi)

---

## B. Thấy báo gì, làm gì

### B1. Cứ để yên, máy tự xử lý

| Thấy trên màn hình | Nghĩa là | Bạn làm |
|---|---|---|
| `hết hạn mức … chờ tới …, rồi tự dịch tiếp` | Gói AI đã dùng hết lượt | Để máy chạy. Muốn nhanh hơn: bật thêm AI ở tab 1 |
| `đã đủ … lần gọi hôm nay — chờ tới …` | Chạm giới hạn mỗi ngày bạn đặt | Để máy chạy, hoặc tăng *Tối đa lần gọi / ngày* |
| `dịch vụ báo quá tải / gọi nhanh quá — nghỉ … giây` | Dịch vụ AI đang đông | Để máy chạy. Gặp hoài: giảm *Số lần gọi cùng lúc* |
| `lỗi 4 lần liên tiếp — nghỉ … giây rồi thử lại` | Mạng rớt hoặc AI trục trặc | Kiểm mạng. Mạng tốt mà vẫn lỗi: đọc "Lỗi cuối", bấm F6 ở màn hình cài đặt |
| `Còn … sách chưa xong … — tự chạy lại sau …` | Còn phần chưa dịch được; máy tự làm lại phần đó | Để máy chạy. Không muốn chờ: `S` |
| `Máy sẽ TẮT MÁY / NGỦ sau 60 giây` | Đã xong, *Khi dịch xong* đang bật | Muốn giữ máy: bấm phím bất kỳ |
| Chạy chậm, ít AI làm cùng lúc | Máy đang bận, chương trình tự nhường | Đóng bớt chương trình khác |

### B2. Cần bạn làm

| Thấy trên màn hình | Làm theo thứ tự |
|---|---|
| `chưa xóa được: chương trình khác đang mở …` (khi xóa dự án) | Đóng file có tên trong câu báo (thường là PDF đang đọc), rồi bấm `Del` lại. Xóa dự án đang mở được: máy tự mở dự án kế bên |
| **Chưa đăng nhập / sai khóa** | 1. Tab 1, chọn tài khoản. 2. Bấm `l` để đăng nhập, hoặc nhập lại *Khóa API*. 3. **F6** phải ra PASS. 4. Đang dịch dở: tắt rồi bật lại tài khoản đó |
| `vẫn lỗi sau 5 lần nghỉ — ngừng AI này` | 1. Đọc "Lỗi cuối" (hay gặp: sai tên model). 2. Sửa ở tab 1. 3. Tắt rồi bật lại tài khoản |
| `quá tải liên tục — tạm ngừng AI này` | 1. Đặt *Số lần gọi cùng lúc* = 1 hoặc 2. 2. Đợi ít phút. 3. Tắt rồi bật lại tài khoản |
| `Không tự chạy lại nữa: …` | Máy đã thử hết cách. Đọc lý do sau dấu hai chấm (chưa đăng nhập, file hỏng, mất file gốc, không AI nào đọc scan…), sửa rồi gõ `r` |
| `CHƯA XONG HẾT` | Gõ `r` để dịch tiếp. Muốn xem trước: gõ `d` |
| `Không dựng PDF vì sách chưa dịch xong` | Như dòng trên. Máy cố ý không ra bản nửa Anh nửa Việt |
| `Không chép được bản dịch … đang mở file đó?` | 1. Đóng file PDF đó trong trình đọc. 2. Chạy lại; phần đã dịch không gửi lại AI |
| Sách có trang scan mà không AI nào đọc scan | Tab 1: bật *Đọc ảnh trang scan* cho một AI xem được ảnh, rồi chạy lại. Hoặc tab 3: *Đọc trang scan* = Không (các trang đó không được dịch) |
| `Dự án … đang được dịch ở một cửa sổ khác` | Quay lại cửa sổ kia. Nếu cửa sổ kia vừa bị tắt ngang: đợi 20 giây rồi chạy lại |
| Cửa sổ đen hiện rồi tắt, hoặc dừng ở chữ **LỖI** | 1. Giải nén **cả** file zip (Extract All) rồi mở `DICH-SACH.bat` trong thư mục đó; đừng mở ngay trong file zip. 2. Vẫn lỗi: xem `nhat-ky-loi.txt` cạnh `DICH-SACH.bat` (ghi ngày giờ, lỗi, dòng bị lỗi) và gửi file đó cho người hỗ trợ. Bản 1 đến 4 bị lỗi này trên máy mới: tải bản mới hơn |
| File cài đặt báo lỗi kèm số dòng | Tab 5 → mở file đó → sửa đúng dòng được báo |
| Không AI nào đang bật, máy đứng yên | Bấm `C`, tab 1, bật ít nhất một tài khoản |
| Không tìm thấy chương trình Claude / Codex / Gemini | Tab 5 → *Cài / cập nhật công cụ AI*. Đã cài rồi: điền *Đường dẫn chương trình* ở tab 1 |

### B3. Kết quả chưa ưng

| Thấy trong PDF | Làm |
|---|---|
| Còn đoạn tiếng Anh | Kéo file `.vi.pdf` thả lên `DICH-SACH.bat`. Máy chỉ dịch đoạn thiếu |
| Chữ nhỏ hơn bản gốc | Bản dịch dài hơn khung. Giữ *Viết gọn đoạn dài* = Có |
| Thuật ngữ chưa đúng ý | Sửa trong **bảng từ** rồi cập nhật sách, không tốn AI: xem mục C2c |
| Chữ trong hình chưa dịch | Tab 3: *Dịch chữ trong hình* = Có, chạy lại |
| Sách có chữ (bôi đen được) mà bản cũ (4 trở về trước) đọc như trang scan, rất chậm | Đã sửa: trang chưa dịch được đọc bằng lớp chữ. Trang scan đã dịch xong được giữ nguyên, không dịch lại |
| Nghi ngờ con số, liều thuốc | **Đối chiếu sách gốc.** Tìm `lech_so` trong nhật ký để biết đoạn máy đã nghi lệch số |

> ⚠ Máy có kiểm số liệu nhưng **không thay được người đọc**. Liều thuốc và chỉ định luôn phải đối chiếu bản gốc.

---

## C. Máy tự xử lý

Các con số dưới đây là cố định, trừ chỗ ghi tên cài đặt.

### C1. Khi AI gặp sự cố

Phần việc đang dở **luôn quay lại hàng đợi**; AI khác đang rảnh sẽ làm tiếp.

| Sự cố | Máy tự làm | Khi nào chịu thua |
|---|---|---|
| **Hết hạn mức gói** (*Chờ hạn mức hồi* = Có) | Chờ tới giờ hồi + 90 giây rồi dịch tiếp | Không bỏ cuộc |
| Hết hạn mức, **không rõ giờ hồi** | Thử lại sau *Nghỉ khi hết hạn mức* (loại API mặc định 60 giây); nếu là 0 thì theo *thử lại sau* (mặc định 30 phút) | Không bỏ cuộc |
| Hết hạn mức (*Chờ hạn mức hồi* = **Không**) | Nếu *Nghỉ khi hết hạn mức* > 0: nghỉ gấp 1, 2, 4 lần số đó | Lần thứ 4; nếu bằng 0 thì ngừng ngay |
| **Đủ số lần gọi trong ngày** | Chờ tới 00:01 hôm sau | Không bỏ cuộc (nếu *Chờ hạn mức hồi* = Có) |
| **Quá tải / gọi nhanh quá** | Nghỉ 20, 40, 80, 160, 300, 300 giây | Lần thứ 7 liên tiếp |
| **Lỗi thường** (mạng, quá giờ, sai model) | Cứ 4 lỗi liên tiếp thì nghỉ: 1, 2, 4, 8, 16 phút | Sau 5 lần nghỉ mà lỗi thêm 4 lần |
| **Chưa đăng nhập, sai khóa** | Không chờ hạn mức | Ngừng ngay; loại API thử lại vài lần rồi ngừng |
| **AI trả lời quá lâu** | Bỏ lượt đó, gửi lại. Thời gian máy ngủ không tính | Tính là một lỗi thường |

- "Ngừng" chỉ trong **lần chạy này**. Tắt rồi bật lại tài khoản là nó làm tiếp ngay.
- Một lần gọi thành công thì bộ đếm lỗi về 0.
- AI **dự phòng** chỉ làm khi mọi AI chính đang nghỉ hoặc ngừng.
- Lần chạy chỉ dừng sớm khi **mọi** AI đang bật đều đã ngừng.

- AI từ chối **một đoạn** (trả lời không đúng dạng) thì chỉ đoạn đó được gửi lại, tài khoản không phải nghỉ; quá 40
  câu trả lời hỏng liên tiếp mới tính là lỗi thường.

**Tự chạy lại tới khi xong** (*Tự chạy lại tới khi xong* = Có, mặc định). Hết lượt mà còn sách chưa xong:

| Vì sao chưa xong | Máy tự làm | Khi nào chịu thua |
|---|---|---|
| Còn đoạn hoặc trang scan chưa dịch được, AI vẫn chạy | Chạy lại phần thiếu sau 5 giây; vòng trước không thêm được gì thì sau 30 giây | 3 vòng liền không thêm được gì |
| Mọi AI ngừng vì mất mạng, quá tải, lỗi liên tiếp | Đợi 5, 10, 20, rồi 30 phút mỗi lần, bật lại các AI đó | 13 vòng liền không thêm được gì (khoảng 6 giờ) |
| Sách báo lỗi (file hỏng, không ghi được…) | Chạy lại 1 lần | Lặp lại đúng lỗi cũ |
| Mất file gốc · chưa đăng nhập · không AI nào đọc scan · hết hạn mức khi *Chờ hạn mức hồi* = Không | Không chạy lại | Ngay (cần bạn xử lý) |

**Máy tìm giờ hồi theo thứ tự:** hỏi thẳng Claude / Codex → đọc câu báo lỗi → không rõ thì thử lại định kỳ.

### C2. Khi bản dịch có vấn đề

| Vấn đề | Máy tự làm | Vẫn không được thì |
|---|---|---|
| AI trả thiếu đoạn | Gửi lại tới 4 lần, từ lần gửi lại thứ 2 chia đôi; sau đó dịch bù 2 vòng | Báo CHƯA XONG |
| **Lệch số liệu** | Gửi lại 1 lần | Giữ bản dịch, ghi `lech_so` vào nhật ký |
| Lẫn chữ lạ, dài hoặc ngắn bất thường | Gửi lại tới 2 lần | Giữ bản dịch, ghi `bat_thuong` vào nhật ký |
| Dịch dài hơn khung | Nhờ AI viết gọn 1 lần (lần chạy sau không hỏi lại) | Giữ bản cũ, thu nhỏ chữ |
| Cùng một số nhưng viết cách khác (`eighth` → `8`, `May 25` → `25/5`, chữ số bị in rời `7 4`) | Không coi là lệch số, không gửi lại | Số bị đổi, thiếu hoặc thừa vẫn gửi lại |
| Bản viết gọn dài hơn hoặc lệch số hơn | Bỏ bản viết gọn | Giữ bản cũ |
| Đọc trang scan lỗi | Thử lại 1 lần | Trang đó tính là chưa xong |
| AI xem trang mẫu lỗi | Bỏ qua, dùng thống kê kiểu chữ và mục lục | Vẫn dịch bình thường |
| Trang có từ 2 bản dịch cũ không khớp chữ gốc | Dịch lại cả trang | |

### C2b. Word, PowerPoint, EPUB, HTML, phụ đề, TXT, Markdown

| Việc | Máy làm thế nào |
|---|---|
| Thêm thư mục | Tự lấy PDF, DOCX, PPTX, EPUB, SRT, VTT. TXT, MD và HTML phải thêm **từng file** (kéo thả file), để không dịch nhầm ghi chú hay trang web lưu kèm |
| Không gửi cho AI | Mốc thời gian, khối mã, link, thẻ, công thức, dòng chỉ có số hay ký hiệu |
| Câu lặp lại trong file | Gửi một lần, dùng cho mọi chỗ |
| Nhiều file nhỏ | Các file vừa trong một lô (mặc định 8.000 ký tự) được gộp chung một lượt gọi |
| Sửa file gốc rồi dịch lại | Chỉ gửi đoạn mới hoặc đã đổi (file phải ở đúng đường dẫn cũ) |
| AI làm mất dấu giữ chỗ của link / mã, hoặc lệch số ô bảng | Hỏi lại tối đa 2 lần; vẫn thiếu thì link / mã được đặt ở cuối câu, dòng bảng giữ nguyên bản gốc |
| `Đoạn …: AI báo không đọc được, giữ nguyên bản gốc.` | AI trả lời kiểu "không thể dịch" thay vì bản dịch: không in câu đó, không hỏi AI khác (dễ bịa nội dung); đoạn giữ chữ gốc, ghi `khong_doc_duoc` trong `nhat-ky.jsonl`. Bạn mở trang đó so với bản gốc |
| Chữ trong PDF in chồng lên nhau thành chuỗi không đọc được | Không gửi AI, giữ nguyên như bản gốc |
| Word (.docx) | Dịch chữ, bảng, khung chữ, chú thích, mục lục, đầu / chân trang; giữ kiểu chữ, đậm / nghiêng, link, hình, công thức. Chữ nằm trong hình, biểu đồ, SmartArt và ghi chú bên lề (comment) không dịch |
| Word có theo dõi thay đổi | Bản dịch lấy chữ sau khi chấp nhận thay đổi, ở những đoạn được dịch |
| Word song ngữ | Đoạn dịch nằm ngay dưới đoạn gốc; mục lục, chú thích, đầu / chân trang chỉ có bản dịch |
| PowerPoint (.pptx) | Dịch chữ trên slide, bảng, SmartArt, biểu đồ, ghi chú người nói; giữ định dạng, hình, hiệu ứng. Bản dịch dài hơn nhiều: chữ trong ô tự nhỏ lại. Không có bản song ngữ. Chữ trong slide mẫu (master) không dịch |
| EPUB | Dịch các chương và mục lục; giữ kiểu chữ, hình, link, số chú thích. Sách có khóa bản quyền (DRM) không đọc được |
| HTML | Dịch chữ của trang; giữ thẻ, mã, kiểu, script. Bỏ qua khối `<pre>`, `<code>` và phần có `translate="no"` |
| EPUB / HTML song ngữ | Câu dịch nằm dưới câu gốc, trong cùng đoạn |
| "file có mật khẩu hoặc là .doc / .ppt cũ" | Mở bằng Word / PowerPoint, bỏ mật khẩu, lưu thành .docx / .pptx |
| Phụ đề dài | Ngắt dòng ở khoảng 42 ký tự; mốc thời gian không đổi |
| Phần đầu file MD (giữa hai dòng `---`) | Giữ nguyên, không dịch |
| Bảng mã | UTF-8, UTF-16 giữ như cũ; file Windows cũ (Tây Âu) được ghi lại thành UTF-8 |
| "không nhận ra bảng mã của file" | Mở bằng Notepad, Lưu thành… với mã UTF-8, thử lại |

Không áp dụng cho các loại này: chọn trang, giới hạn số trang, viết gọn, đọc trang scan, lệnh `xem`.

### C2c. Bảng từ (glossary) — sửa thuật ngữ không tốn AI

Mỗi sách dịch xong, máy tự rút các thuật ngữ lặp lại từ bản gốc và bản dịch, ngay trên máy, không gọi AI.
Mỗi thể loại một bảng riêng: `glossary/bang-tu.tsv` (y khoa), `glossary/<mã thể loại>/bang-tu.tsv` (loại khác).

1. Mở bảng: gõ `t` ở menu sau khi dịch, hoặc tab 5 → *Bảng từ máy tự rút*.
2. Chỉ sửa **cột 1** (cách dịch bạn muốn), giữ các dấu Tab, rồi **lưu**.
3. Quay lại cửa sổ, bấm `Enter`; hoặc tab 5 → *Cập nhật sách theo bảng từ*. Máy thay chữ và dựng lại trọn file, thường vài giây một sách.

| Trong bảng | Nghĩa |
|---|---|
| Cột 1 khác cột 5 (*AI đã dịch*) | Đổi chữ ở cột 5 thành chữ ở cột 1, chỉ ở đoạn mà bản gốc có thuật ngữ đó. Sách dịch sau: AI được dặn dùng chữ ở cột 1 |
| Cột 1 ghi `-` | Ẩn dòng này |
| Ghi chú `x` | Duyệt: mọi cách dịch ở cột 5 đều đổi về cột 1 |
| Thêm dòng mới | Điền cột 1, 2 và 5 |

- Bản dịch gốc của AI được giữ nguyên: trả cột 1 về chữ cũ rồi cập nhật là trở lại như trước.
- Bảng do máy đoán nên có thể lẫn vài dòng thừa. Dòng không sửa thì không ảnh hưởng gì.
- Sách chưa dịch xong thì chưa rút từ và chưa được cập nhật.

### C3. Bảo vệ máy tính

| Việc | Máy tự làm |
|---|---|
| CPU hoặc RAM chạm *Dùng tối đa % máy* | Ngưng mở thêm AI, đợi máy rảnh. Luôn cho ít nhất 1 lượt chạy |
| Đang dịch | Giữ máy không tự ngủ (gập laptop thì vẫn ngủ) |
| Chạy xong, *Khi dịch xong* khác "không làm gì" | Lưu hết, đếm ngược 60 giây (phím bất kỳ = hủy) rồi ngủ / ngủ đông / tắt máy, **đóng cả chương trình khác không hỏi**. Làm cả khi còn sách máy không thể tự dịch tiếp. Bạn tự dừng (`S`, `Ctrl+C`) thì máy vẫn bật |
| AI rảnh, máy còn sức (khoảng 2 GB RAM) | Mở sách kế tiếp, tối đa theo *Dịch gối đầu* |
| Nhiều tài khoản | 5 phút xem hạn mức một lần; tài khoản còn nhiều làm nhiều hơn |
| File cài đặt hỏng khi đang chạy | Giữ cài đặt cũ, chạy tiếp |
| llama.cpp chưa mở | Tự mở và chờ tải model (tối đa 3 giờ); lỗi thì bỏ qua tài khoản đó |

---

## D. Bảng cài đặt

**In đậm** = giá trị mặc định. Sửa trong màn hình cài đặt là tự lưu; cột cuối chỉ dành cho người sửa file bằng tay.

### D1. Sách (tab 3 và 4)

| Cài đặt | Mặc định | Đổi khi nào | Tên trong file `[sach]` |
|---|---|---|---|
| Chọn sách (tab 4) | **trống = mọi file** | Chỉ dịch vài cuốn | `tep` |
| Trang cần dịch | **trống = cả cuốn** | Dịch thử: `1-5,20` | `trang` |
| PDF chỉ gồm trang chọn | **Có** | Không = ra cả cuốn, trang khác giữ bản gốc | `chi_xuat_trang_chon` |
| Thể loại sách | **y-khoa** | Sách không phải y khoa: `van-hoc`, `thieu-nhi`, `luat`, `kinh-te`, `khoa-hoc`, `cong-nghe`, `xa-hoi`, `ky-nang`, `tong-quat`, hoặc tự tạo. Đổi = dịch lại từ đầu; đổi về thì bản cũ vẫn còn | `the_loai` |
| Ghi chú cho AI | **trống** (tối đa 4000 ký tự) | Dặn xưng hô, tên nhân vật, từ muốn dùng. Sửa giữa chừng chỉ áp dụng cho đoạn chưa dịch | `ghi_chu` |
| Ngôn ngữ đích | **vi** | Dịch sang tiếng khác | `ngon_ngu` |
| Dịch chữ trong hình | **Không** | Cần dịch cả nhãn trong hình | `chu_trong_hinh` |
| Đọc trang scan | **Có** | Không = bỏ qua trang scan, đỡ tốn | `doc_trang_scan` |
| Viết gọn đoạn dài | **Có** | Không = đỡ tốn, chữ có thể nhỏ hơn | `viet_gon` |
| AI xem trang mẫu | **Có** | Không = bớt 1 lượt gọi mỗi cuốn | `ai_xem_mau` |
| Số trang mẫu | **10** (1–20) | Ít khi cần. Hiện máy gửi nhiều nhất 8 trang | `so_trang_mau` |
| Song ngữ | **Không** | PDF: trang gốc đứng trước trang dịch. Phụ đề: câu gốc nằm dưới câu dịch. TXT, MD: không áp dụng | `song_ngu` |
| Tối đa số trang / MB (tab 4) | **0 = không giới hạn** | Chỉ dịch file nhỏ | `toi_da_trang`, `toi_da_mb` |
| Từ điển (.tsv) | **trống = mọi file trong `glossary`** (y khoa) hoặc `glossary/<mã thể loại>` (thể loại khác) | Dùng từ điển riêng | `tu_dien` |
| Tài khoản cho dự án này | **trống = các tài khoản đang bật** | Dự án chỉ dùng AI nhất định, kể cả AI đang tắt chung | `tai_khoan` |
| Thư mục làm việc | **work** | Nên để nguyên | `thu_muc_lam_viec` |

### D2. Máy tính (tab 3)

| Cài đặt | Mặc định | Đổi khi nào | Tên trong file `[may]` |
|---|---|---|---|
| Dùng tối đa % máy | **90** (10–95) | Vừa dịch vừa làm việc: 60–70 | `phan_tram` |
| Khi dịch xong | **không làm gì** | Treo máy qua đêm: *ngủ*, *ngủ đông*, *tắt máy*. Nhiều dự án: theo dự án đang mở. Laptop đời mới (Modern Standby) chọn *ngủ* chỉ tắt màn hình rồi để Windows tự ngủ: muốn chắc chắn thì chọn *ngủ đông* hoặc *tắt máy* | `khi_xong` = `khong`, `ngu`, `ngu_dong`, `tat` |
| Giãn cách khởi động (ms) | **1500** (0–60000) | Hay bị "gọi nhanh quá": tăng | `gian_cach_khoi_dong_ms` |
| Dịch gối đầu (số sách) | **3** (1–8) | 1 = xong cuốn này mới sang cuốn khác | `sach_cung_luc` |

### D3. Cách dịch (tab 3)

| Cài đặt | Mặc định | Đổi khi nào | Tên trong file `[dich]` |
|---|---|---|---|
| Cỡ lô (ký tự) | **8000** (từ 500) | AI hay trả thiếu: 4000 | `lo` |
| Tự chia lô nhỏ | **Có** | Nên để nguyên | `lo_tu_dong` |
| Mỗi lần gọi tối đa (giây) | **600** (30–7200) | AI trên máy chạy chậm: tăng | `gioi_han_giay` |
| Cho AI suy nghĩ | **Không** | Nên để nguyên (chậm, tốn nhiều) | `suy_nghi` |
| Bắt JSON đúng khuôn | **Không** | Model yếu hay trả sai dạng | `khuon_json` |
| Chờ hạn mức hồi | **Có** | Không = hết hạn mức thì ngừng | `cho_han_muc` |
| Tự chạy lại tới khi xong | **Có** | Không = hết một lượt thì dừng, bạn tự gõ `r` | `tu_chay_lai` |
| Không rõ giờ hồi: thử lại sau (phút) | **30** (1–1440) | Muốn thử dày hoặc thưa hơn | `kiem_lai_phut` |
| Dùng API key của máy | **Không** | ⚠ Có = **tính tiền theo API**, không dùng gói thuê bao | `dung_api_key` |

### D4. Tài khoản AI (tab 1)

| Cài đặt | Mặc định | Đổi khi nào | Tên trong file `[[ai]]` |
|---|---|---|---|
| Bật | **Có** | Tạm không dùng | `bat` |
| Model | theo từng AI | Dịch kỹ hơn: model lớn hơn (tốn hạn mức hơn) | `model` |
| Số lần gọi cùng lúc | **0 = tự động** | Bị quá tải: 1–2 | `song_song` |
| Tối đa lần gọi / phút, token / phút, lần gọi / ngày | **0 = không giới hạn** | API miễn phí: theo trang giới hạn của dịch vụ | `moi_phut`, `token_moi_phut`, `moi_ngay` |
| Lô lớn nhất (ký tự) | **0 = theo cỡ lô chung** | Model nhỏ: 4000 | `lo_toi_da` |
| Dự phòng | **Không** | AI yếu hoặc ít hạn mức | `du_phong` |
| Đọc ảnh trang scan | **Có** với Claude, Codex, Gemini; **Không** với loại khác | API xem được ảnh: Có | `doc_scan` |
| Nghỉ khi hết hạn mức (giây) | **60** với API; **0** với loại khác | Xem [C1](#c1-khi-ai-gặp-sự-cố) | `nghi_giay` |
| Yêu cầu trả JSON (API) | **Có** | Dịch vụ báo không hỗ trợ: Không | `json` |
| Tên khóa / Khóa API | trống | *Tên khóa* là tên, ví dụ `GROQ_API_KEY`; khóa thật nhập ở *Khóa API* | `khoa` |
| Thư mục đăng nhập | **trống = tài khoản của máy** | Tài khoản thứ 2, 3… (máy tự tạo) | `tai_khoan` |
| Đường dẫn chương trình | **trống = tự tìm** | Máy không tìm thấy | `chuong_trinh` |

Mức **tự động** nhiều nhất: Claude 6, Codex 4, Gemini 3, lệnh riêng 2, API 1. Claude / Codex tự tăng giảm theo
hạn mức còn lại, và không vượt sức máy.

### D5. Sửa khi đang dịch (bấm `C`)

| Có tác dụng sau vài giây | Có tác dụng từ sách sau |
|---|---|
| Bật / tắt tài khoản · số lần gọi cùng lúc · dự phòng · đọc scan · viết gọn · khi dịch xong · tự chạy lại | Tài khoản mới thêm · chọn sách · các cài đặt còn lại |

---

## E. Cài đặt theo tình huống

| Tình huống | Đặt |
|---|---|
| **Dịch thử** | *Trang cần dịch* = `1-5` |
| **Truyện, tiểu thuyết** | *Thể loại sách* = `van-hoc` · *Ghi chú cho AI* = ai gọi ai là gì, tên riêng giữ hay dịch |
| **Không rõ sách loại gì** | *Thể loại sách* = `tong-quat` |
| **Treo qua đêm** | *Chờ hạn mức hồi* = Có · *Dùng tối đa % máy* = 90 · *Khi dịch xong* = tắt máy hoặc ngủ đông · đánh dấu nhiều dự án ở tab 2 |
| **Vừa dịch vừa làm việc** | *Dùng tối đa % máy* = 60 · *Dịch gối đầu* = 1 |
| **Tiết kiệm token** | *Viết gọn* = Không · *AI xem trang mẫu* = Không · *Đọc trang scan* = Không nếu không cần |
| **Nhanh nhất** | Bật mọi AI · *Số lần gọi cùng lúc* = 0 · *Dùng tối đa % máy* = 90–95 |
| **API miễn phí** | *Dự phòng* = Có · *Số lần gọi cùng lúc* = 1 · điền giới hạn phút / ngày · *Lô lớn nhất* = 4000 |
| **Máy yếu** | *Dùng tối đa % máy* = 70 · *Dịch gối đầu* = 1 · *Số lần gọi cùng lúc* = 1–2 |

---

## F. Phím

**Màn hình cài đặt**

| Phím | Việc |
|---|---|
| `F5` | Dịch ngay |
| `F6` | Kiểm tra từng AI |
| `h` | Xem hạn mức |
| `1`–`5`, `Tab` | Đổi tab |
| `↑` `↓` · `←` `→` · `Space` / `Enter` | Chọn dòng · đổi giá trị · bật tắt / nhập |
| `Esc` | Thoát |
| Tab 2: `n` · `a` · `Del` | Dự án mới · thêm nguồn · bỏ ra |
| Tab 1: `a` · `l` · `b` · `t` · `Del` | Thêm · đăng nhập · bật hết · tắt hết · xóa |
| Tab 4: `/` · `c` · `u` | Tìm · đánh dấu hết đang hiện · bỏ hết dấu |
| Tab 4: `p` · `v` · `l` · `e` · `i` · `m` · `t` · `s` | Đánh dấu mọi file PDF · Word · slide (PPTX) · EPUB · HTML · MD · TXT · phụ đề (SRT, VTT) đang hiện; bấm lần nữa = bỏ dấu loại đó. Không còn dấu nào = dịch mọi file |
| Tab 4: bấm chữ `✓ đã dịch`, hoặc `o` | Mở bản dịch để đọc |

**Lúc đang dịch**

| Phím | Việc |
|---|---|
| `P` | Tạm dừng / chạy tiếp |
| `Z` | Đổi việc máy làm khi xong: không làm gì → ngủ → ngủ đông → tắt máy (chỉ cho lần chạy này) |
| `S` | Dừng êm: chờ lượt đang chạy về rồi dừng (bấm lại = hủy) |
| `Ctrl+C` | Lần 1 = dừng êm · lần 2 = thoát ngay |
| Bấm chuột vào sách `✓`, hoặc `↑` `↓` rồi `Enter` / `O` | Mở bản dịch để đọc (việc dịch vẫn chạy) |
| `↑` `↓` rồi `X` | Bỏ / lấy lại một sách |
| `C` | Mở cài đặt |

**Menu sau khi dịch**

| Gõ | Việc |
|---|---|
| `Enter` | Mở thư mục sách đã dịch |
| `r` · `d` · `n` | Dịch tiếp · dựng bản dở dang · mở nhật ký (chỉ hiện khi chưa xong) |
| `t` | Bảng từ: mở để sửa, rồi cập nhật sách (không AI) |
| `s` | Về màn hình cài đặt |
| `x` · `h` · `q` | Thống kê · hạn mức · thoát |

---

## G. File nằm ở đâu

Cách nhanh nhất: **tab 5 Mở nhanh**, bấm là mở.

| Cần | Ở đâu |
|---|---|
| Sách đã dịch | `kho\du-an\<mã>\da-dich` (nếu chưa đổi chỗ kho) |
| Bản dịch từng đoạn, nhật ký | `kho\sach\<mã sách>` — **đừng xóa**, xóa là phải dịch lại |
| Cài đặt của dự án | `cau-hinh.toml` trong thư mục dự án |
| Tài khoản AI | `tai-khoan.toml` cạnh chương trình |
| Khóa API | `khoa-api.env` cạnh chương trình — **đừng gửi cho ai** |
| Từ điển, bảng từ máy rút (`bang-tu.tsv`) | `glossary` (thể loại khác y khoa: `glossary/<mã thể loại>`) |
| Nhật ký lỗi của chương trình | `nhat-ky-loi.txt` cạnh chương trình (chỉ có khi từng lỗi) |
| Thể loại tự tạo | `the-loai/*.toml` cạnh chương trình |
| Bản dịch của thể loại khác y khoa | `the-loai-<mã>` trong thư mục của sách ở kho |
| Nhật ký màn hình của lần chạy cuối | `nhat-ky-lan-chay.txt` cạnh chương trình |
| Thống kê lần chạy cuối | `lan-chay-cuoi.json` cạnh chương trình |

| Tên file kết quả | Nghĩa |
|---|---|
| `ten-sach.vi.pdf` | Bản dịch hoàn chỉnh |
| `ten-sach.vi.trang-1-5.pdf` | Chỉ các trang đã chọn |
| `ten-sach.vi.DO-DANG.pdf` | Bản xem trước, còn đoạn chưa dịch |

**Muốn được hỏi cài AI lại từ đầu:** xóa file `.bo-qua-cai-dat` rồi mở `DICH-SACH.bat`.

---

Cần giải thích kỹ hơn: [HUONG-DAN.md](HUONG-DAN.md) mục 9 · Mới dùng lần đầu: [HUONG-DAN-NHANH.md](../HUONG-DAN-NHANH.md)
