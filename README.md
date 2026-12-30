# PDF2PDF Translator

**Dịch nguyên một cuốn sách PDF sang ngôn ngữ khác mà vẫn giữ y nguyên trang sách (hình, bảng, bố cục).**
PDF vào, PDF ra. Dùng tài khoản AI bạn đã có (Claude, ChatGPT/Codex, Gemini), không cần biết lập trình.
Dịch được cả Word (DOCX), PowerPoint (PPTX), EPUB, HTML, phụ đề (SRT, VTT), file chữ (TXT) và Markdown (MD), giữ nguyên cấu trúc file.
Dịch xong có **bảng từ**: sửa một thuật ngữ, cả sách được cập nhật trong vài giây, không tốn AI.

*Translate a whole PDF book into another language, keeping every page layout. PDF in, PDF out.*

---

## Cần có gì?

| Cần | Ghi chú |
|---|---|
| Máy tính **Windows 10 hoặc 11** | |
| **Node.js** | Tải ở https://nodejs.org (bản LTS), bấm cài, cứ bấm Next. |
| **Một tài khoản AI** (ít nhất một) | **Claude** (gói Pro/Max) · hoặc **ChatGPT** (Plus trở lên, dùng Codex) · hoặc **Google** (Gemini CLI) |

Không cần khóa API, không trả thêm tiền: chương trình dùng gói thuê bao bạn đang có.

---

## Cách dùng (tải bản dựng sẵn — dễ nhất)

**Bước 1. Tải chương trình**
Vào trang [Releases](../../releases/latest), tải file `pdf2pdf-translator-...-windows.zip`.
Bấm chuột phải vào file → **Extract All** (Giải nén tất cả) → **Extract**.

**Bước 2. Cài AI (chỉ làm một lần)**
Bấm phím Windows, gõ `PowerShell`, Enter. Dán dòng dưới rồi Enter:
```
npm i -g @anthropic-ai/claude-code
```
Gõ `claude` rồi Enter, chọn **đăng nhập bằng tài khoản Claude**. Xong thì đóng cửa sổ.
(Dùng ChatGPT thay cho Claude: `npm i -g @openai/codex`, rồi `codex login`.)

**Bước 3. Bỏ sách vào**
Mở thư mục vừa giải nén, vào thư mục **`sach`**, chép file PDF cần dịch vào đó.

**Bước 4. Bấm đúp `DICH-SACH.bat`**
Màn hình cài đặt hiện ra. Bấm **F6** để **kiểm tra** AI có chạy không (thấy PASS là được).
Sau đó bấm **F5** để dịch. Cứ để máy chạy, không cần làm gì.
(Cửa sổ báo LỖI: xem file `nhat-ky-loi.txt` cạnh `DICH-SACH.bat`.)

**Bước 5. Lấy sách đã dịch**
Dịch xong, bấm **Enter** để mở thư mục bản dịch. Sách tiếng Việt có tên dạng `ten-sach.vi.pdf`.

> **Tắt máy, cúp điện hay AI báo "hết hạn mức" giữa chừng?** Không mất gì. Đợi một lúc, bấm đúp lại
> `DICH-SACH.bat`, F5. Máy dịch tiếp phần còn thiếu, không dịch lại phần đã xong.

---

## Đổi ngôn ngữ đích, chọn trang

Bấm đúp `DICH-SACH.bat`: màn hình cài đặt hiện ra (bấm chuột hoặc phím mũi tên, sửa là tự lưu). Tab **3 Phiên, Phần cứng & Dịch**:

- **Ngôn ngữ đích**: `vi` tiếng Việt, `en` tiếng Anh, `fr` tiếng Pháp, `ru` tiếng Nga, `de` tiếng Đức…
- **Trang cần dịch**: trống = cả cuốn; `1,3,5` hoặc `10-20` = chỉ các trang đó. Phần này ra **file riêng**
  (`ten-sach.vi.trang-1,3,5.pdf`), không bao giờ ghi đè bản dịch cả cuốn. Mặc định file này **chỉ gồm các trang
  đã chọn** (dòng *PDF chỉ gồm trang chọn*); tắt dòng đó để ra cả cuốn, trang không chọn giữ bản gốc.
- Có cả Claude lẫn ChatGPT, hay nhiều tài khoản? Tab **Tài khoản AI**: bấm `+ Thêm` hoặc bật ô `[ ]`. Các AI **dịch
  cùng lúc**, nhanh hơn. Tài khoản dùng chung cho mọi thư mục sách.

- Treo máy qua đêm: dòng *Khi dịch xong* = ngủ, ngủ đông hoặc tắt máy. Sách chưa xong thì máy tự chạy lại phần thiếu trước.

Bấm **F6** để kiểm tra, **F5** để dịch.

**Sách gốc** viết bằng tiếng gì cũng được: Anh, Pháp, Nga, Trung, Nhật, Đức…
**Ngôn ngữ đích** hiện hỗ trợ chữ Latinh, Kirin, Hy Lạp (Việt, Anh, Pháp, Nga, Đức, Tây Ban Nha…).
Chưa hỗ trợ dịch *sang* tiếng Trung, Nhật, Hàn, Ả Rập.
Chương trình được tinh chỉnh kỹ nhất cho **sách y khoa, khoa học**: giữ đúng từng con số, đơn vị, liều thuốc.
Sách loại khác: chọn **Thể loại sách** ở tab 3 (truyện, thiếu nhi, luật, kinh tế, khoa học, công nghệ thông tin,
lịch sử – xã hội, kỹ năng, tổng quát), hoặc tự tạo thể loại riêng.

---

## Cách dùng khi tải mã nguồn (git clone)

Cần thêm **Rust**: tải ở https://rustup.rs, bấm cài, cứ Enter.
```
git clone https://github.com/drquochoai/pdf2pdf-translator.git
cd pdf2pdf-translator
```
Rồi làm từ **Bước 2** ở trên. Lần đầu bấm `DICH-SACH.bat`, máy tự dựng chương trình (mất vài phút).

Dùng dòng lệnh: `target\release\pdf2pdf.exe --help`.
**Sổ tay tra cứu** (báo lỗi gì → làm gì, mọi cài đặt, máy tự xử lý ra sao): [docs/SO-TAY-TRA-CUU.md](docs/SO-TAY-TRA-CUU.md).
Hướng dẫn đầy đủ: [docs/HUONG-DAN.md](docs/HUONG-DAN.md) · hướng dẫn nhanh: [HUONG-DAN-NHANH.md](HUONG-DAN-NHANH.md).
Câu hỏi thường gặp (menu sau khi dịch, thống kê, dịch nốt sách còn sót chữ, thử vài trang, để máy chạy qua đêm…):
[HUONG-DAN-NHANH.md → Câu hỏi thường gặp](HUONG-DAN-NHANH.md#câu-hỏi-thường-gặp--bấm-vào-câu-hỏi-để-mở).

---

## Giấy phép

MIT hoặc Apache-2.0. Phần đọc/dựng PDF (`crates/base`) lấy từ Open Document Translate 1.8.0 (MIT OR Apache-2.0).
