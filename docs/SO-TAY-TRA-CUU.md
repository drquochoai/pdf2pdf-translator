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
- [ ] Tab 0: đúng dự án đang mở (dấu `▶`)
- [ ] Tab 3: đánh dấu đúng sách (không đánh dấu gì = dịch **mọi** file)
- [ ] Tab 2, *Trang cần dịch*: thử `1-5` trước; ưng ý thì xóa trống để dịch cả cuốn
- [ ] Bấm **F5**

**Treo máy qua đêm**, thêm:

- [ ] Tab 2, *Chờ hạn mức hồi*: **Có**
- [ ] Laptop: cắm sạc, **không gập máy**
- [ ] Bấm **h**: xem hạn mức còn bao nhiêu, mấy giờ hồi

---

## B. Thấy báo gì, làm gì

### B1. Cứ để yên, máy tự xử lý

| Thấy trên màn hình | Nghĩa là | Bạn làm |
|---|---|---|
| `hết hạn mức … chờ tới …, rồi tự dịch tiếp` | Gói AI đã dùng hết lượt | Để máy chạy. Muốn nhanh hơn: bật thêm AI ở tab 1 |
| `đã đủ … lần gọi hôm nay — chờ tới …` | Chạm giới hạn mỗi ngày bạn đặt | Để máy chạy, hoặc tăng *Tối đa lần gọi / ngày* |
| `dịch vụ báo quá tải / gọi nhanh quá — nghỉ … giây` | Dịch vụ AI đang đông | Để máy chạy. Gặp hoài: giảm *Số lần gọi cùng lúc* |
| `lỗi 4 lần liên tiếp — nghỉ … giây rồi thử lại` | Mạng rớt hoặc AI trục trặc | Kiểm mạng. Mạng tốt mà vẫn lỗi: đọc "Lỗi cuối", bấm F6 ở màn hình cài đặt |
| Chạy chậm, ít AI làm cùng lúc | Máy đang bận, chương trình tự nhường | Đóng bớt chương trình khác |

### B2. Cần bạn làm

| Thấy trên màn hình | Làm theo thứ tự |
|---|---|
| **Chưa đăng nhập / sai khóa** | 1. Tab 1, chọn tài khoản. 2. Bấm `l` để đăng nhập, hoặc nhập lại *Khóa API*. 3. **F6** phải ra PASS. 4. Đang dịch dở: tắt rồi bật lại tài khoản đó |
| `vẫn lỗi sau 5 lần nghỉ — ngừng AI này` | 1. Đọc "Lỗi cuối" (hay gặp: sai tên model). 2. Sửa ở tab 1. 3. Tắt rồi bật lại tài khoản |
| `quá tải liên tục — tạm ngừng AI này` | 1. Đặt *Số lần gọi cùng lúc* = 1 hoặc 2. 2. Đợi ít phút. 3. Tắt rồi bật lại tài khoản |
| `CHƯA XONG HẾT` | Gõ `r` để dịch tiếp. Muốn xem trước: gõ `d` |
| `Không dựng PDF vì sách chưa dịch xong` | Như dòng trên. Máy cố ý không ra bản nửa Anh nửa Việt |
| `Không chép được bản dịch … đang mở file đó?` | 1. Đóng file PDF đó trong trình đọc. 2. Chạy lại; phần đã dịch không gửi lại AI |
| Sách có trang scan mà không AI nào đọc scan | Tab 1: bật *Đọc ảnh trang scan* cho một AI xem được ảnh, rồi chạy lại. Hoặc tab 2: *Đọc trang scan* = Không (các trang đó không được dịch) |
| `Dự án … đang được dịch ở một cửa sổ khác` | Quay lại cửa sổ kia. Nếu cửa sổ kia vừa bị tắt ngang: đợi 20 giây rồi chạy lại |
| File cài đặt báo lỗi kèm số dòng | Tab 4 → mở file đó → sửa đúng dòng được báo |
| Không AI nào đang bật, máy đứng yên | Bấm `C`, tab 1, bật ít nhất một tài khoản |
| Không tìm thấy chương trình Claude / Codex / Gemini | Tab 4 → *Cài / cập nhật công cụ AI*. Đã cài rồi: điền *Đường dẫn chương trình* ở tab 1 |

### B3. Kết quả chưa ưng

| Thấy trong PDF | Làm |
|---|---|
| Còn đoạn tiếng Anh | Kéo file `.vi.pdf` thả lên `DICH-SACH.bat`. Máy chỉ dịch đoạn thiếu |
| Chữ nhỏ hơn bản gốc | Bản dịch dài hơn khung. Giữ *Viết gọn đoạn dài* = Có |
| Thuật ngữ chưa đúng ý | Thêm vào từ điển (tab 4 → *Từ điển thuật ngữ*). Đoạn đã dịch không tự gửi lại AI |
| Chữ trong hình chưa dịch | Tab 2: *Dịch chữ trong hình* = Có, chạy lại |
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

**Máy tìm giờ hồi theo thứ tự:** hỏi thẳng Claude / Codex → đọc câu báo lỗi → không rõ thì thử lại định kỳ.

### C2. Khi bản dịch có vấn đề

| Vấn đề | Máy tự làm | Vẫn không được thì |
|---|---|---|
| AI trả thiếu đoạn | Gửi lại tới 4 lần, từ lần gửi lại thứ 2 chia đôi; sau đó dịch bù 2 vòng | Báo CHƯA XONG |
| **Lệch số liệu** | Gửi lại 1 lần | Giữ bản dịch, ghi `lech_so` vào nhật ký |
| Lẫn chữ lạ, dài hoặc ngắn bất thường | Gửi lại tới 2 lần | Giữ bản dịch, ghi `bat_thuong` vào nhật ký |
| Dịch dài hơn khung | Nhờ AI viết gọn 1 lần | Giữ bản cũ, thu nhỏ chữ |
| Bản viết gọn dài hơn hoặc lệch số hơn | Bỏ bản viết gọn | Giữ bản cũ |
| Đọc trang scan lỗi | Thử lại 1 lần | Trang đó tính là chưa xong |
| AI xem trang mẫu lỗi | Bỏ qua, dùng thống kê kiểu chữ và mục lục | Vẫn dịch bình thường |
| Trang có từ 2 bản dịch cũ không khớp chữ gốc | Dịch lại cả trang | |

### C3. Bảo vệ máy tính

| Việc | Máy tự làm |
|---|---|
| CPU hoặc RAM chạm *Dùng tối đa % máy* | Ngưng mở thêm AI, đợi máy rảnh. Luôn cho ít nhất 1 lượt chạy |
| Đang dịch | Giữ máy không tự ngủ (gập laptop thì vẫn ngủ) |
| AI rảnh, máy còn sức (khoảng 2 GB RAM) | Mở sách kế tiếp, tối đa theo *Dịch gối đầu* |
| Nhiều tài khoản | 5 phút xem hạn mức một lần; tài khoản còn nhiều làm nhiều hơn |
| File cài đặt hỏng khi đang chạy | Giữ cài đặt cũ, chạy tiếp |
| llama.cpp chưa mở | Tự mở và chờ tải model (tối đa 3 giờ); lỗi thì bỏ qua tài khoản đó |

---

## D. Bảng cài đặt

**In đậm** = giá trị mặc định. Sửa trong màn hình cài đặt là tự lưu; cột cuối chỉ dành cho người sửa file bằng tay.

### D1. Sách (tab 2 và 3)

| Cài đặt | Mặc định | Đổi khi nào | Tên trong file `[sach]` |
|---|---|---|---|
| Chọn sách (tab 3) | **trống = mọi file** | Chỉ dịch vài cuốn | `tep` |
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
| Song ngữ | **Không** | Muốn trang gốc đứng trước trang dịch | `song_ngu` |
| Tối đa số trang / MB (tab 3) | **0 = không giới hạn** | Chỉ dịch file nhỏ | `toi_da_trang`, `toi_da_mb` |
| Từ điển (.tsv) | **trống = mọi file trong `glossary`** (y khoa) hoặc `glossary/<mã thể loại>` (thể loại khác) | Dùng từ điển riêng | `tu_dien` |
| Tài khoản cho dự án này | **trống = các tài khoản đang bật** | Dự án chỉ dùng AI nhất định, kể cả AI đang tắt chung | `tai_khoan` |
| Thư mục làm việc | **work** | Nên để nguyên | `thu_muc_lam_viec` |

### D2. Máy tính (tab 2)

| Cài đặt | Mặc định | Đổi khi nào | Tên trong file `[may]` |
|---|---|---|---|
| Dùng tối đa % máy | **90** (10–95) | Vừa dịch vừa làm việc: 60–70 | `phan_tram` |
| Giãn cách khởi động (ms) | **1500** (0–60000) | Hay bị "gọi nhanh quá": tăng | `gian_cach_khoi_dong_ms` |
| Dịch gối đầu (số sách) | **3** (1–8) | 1 = xong cuốn này mới sang cuốn khác | `sach_cung_luc` |

### D3. Cách dịch (tab 2)

| Cài đặt | Mặc định | Đổi khi nào | Tên trong file `[dich]` |
|---|---|---|---|
| Cỡ lô (ký tự) | **8000** (từ 500) | AI hay trả thiếu: 4000 | `lo` |
| Tự chia lô nhỏ | **Có** | Nên để nguyên | `lo_tu_dong` |
| Mỗi lần gọi tối đa (giây) | **600** (30–7200) | AI trên máy chạy chậm: tăng | `gioi_han_giay` |
| Cho AI suy nghĩ | **Không** | Nên để nguyên (chậm, tốn nhiều) | `suy_nghi` |
| Bắt JSON đúng khuôn | **Không** | Model yếu hay trả sai dạng | `khuon_json` |
| Chờ hạn mức hồi | **Có** | Không = hết hạn mức thì ngừng | `cho_han_muc` |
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
| Bật / tắt tài khoản · số lần gọi cùng lúc · dự phòng · đọc scan · viết gọn | Tài khoản mới thêm · chọn sách · các cài đặt còn lại |

---

## E. Cài đặt theo tình huống

| Tình huống | Đặt |
|---|---|
| **Dịch thử** | *Trang cần dịch* = `1-5` |
| **Truyện, tiểu thuyết** | *Thể loại sách* = `van-hoc` · *Ghi chú cho AI* = ai gọi ai là gì, tên riêng giữ hay dịch |
| **Không rõ sách loại gì** | *Thể loại sách* = `tong-quat` |
| **Treo qua đêm** | *Chờ hạn mức hồi* = Có · *Dùng tối đa % máy* = 90 · đánh dấu nhiều dự án ở tab 0 |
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
| `0`–`4`, `Tab` | Đổi tab |
| `↑` `↓` · `←` `→` · `Space` / `Enter` | Chọn dòng · đổi giá trị · bật tắt / nhập |
| `Esc` | Thoát |
| Tab 0: `n` · `a` · `Del` | Dự án mới · thêm nguồn · bỏ ra |
| Tab 1: `a` · `l` · `b` · `t` · `Del` | Thêm · đăng nhập · bật hết · tắt hết · xóa |
| Tab 3: `/` · `c` · `u` | Tìm · đánh dấu hết đang hiện · bỏ hết dấu |
| Tab 3: bấm chữ `✓ đã dịch`, hoặc `o` | Mở bản dịch để đọc |

**Lúc đang dịch**

| Phím | Việc |
|---|---|
| `P` | Tạm dừng / chạy tiếp |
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
| `s` | Về màn hình cài đặt |
| `x` · `h` · `q` | Thống kê · hạn mức · thoát |

---

## G. File nằm ở đâu

Cách nhanh nhất: **tab 4 Mở nhanh**, bấm là mở.

| Cần | Ở đâu |
|---|---|
| Sách đã dịch | `kho\du-an\<mã>\da-dich` (nếu chưa đổi chỗ kho) |
| Bản dịch từng đoạn, nhật ký | `kho\sach\<mã sách>` — **đừng xóa**, xóa là phải dịch lại |
| Cài đặt của dự án | `cau-hinh.toml` trong thư mục dự án |
| Tài khoản AI | `tai-khoan.toml` cạnh chương trình |
| Khóa API | `khoa-api.env` cạnh chương trình — **đừng gửi cho ai** |
| Từ điển | `glossary` (thể loại khác y khoa: `glossary/<mã thể loại>`) |
| Thể loại tự tạo | `the-loai/*.toml` cạnh chương trình |
| Bản dịch của thể loại khác y khoa | `the-loai-<mã>` trong thư mục của sách ở kho |
| Thống kê lần chạy cuối | `lan-chay-cuoi.json` cạnh chương trình |

| Tên file kết quả | Nghĩa |
|---|---|
| `ten-sach.vi.pdf` | Bản dịch hoàn chỉnh |
| `ten-sach.vi.trang-1-5.pdf` | Chỉ các trang đã chọn |
| `ten-sach.vi.DO-DANG.pdf` | Bản xem trước, còn đoạn chưa dịch |

**Muốn được hỏi cài AI lại từ đầu:** xóa file `.bo-qua-cai-dat` rồi mở `DICH-SACH.bat`.

---

Cần giải thích kỹ hơn: [HUONG-DAN.md](HUONG-DAN.md) mục 9 · Mới dùng lần đầu: [HUONG-DAN-NHANH.md](../HUONG-DAN-NHANH.md)
