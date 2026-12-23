# Dịch sách PDF — 5 bước

Không cần gõ lệnh. Chỉ cần **chép file PDF vào một thư mục** và **bấm đúp một file**.

---

## Bước 1 — Cài đặt (chỉ làm MỘT lần, có thể nhờ người biết máy làm giúp)

1. Tải bản dựng sẵn ở trang **Releases** trên GitHub (`pdf2pdf-translator-...-windows.zip`), giải nén.
   (Tải mã nguồn bằng git thì cài thêm **Rust**: vào https://rustup.rs, tải về, bấm cài, cứ Enter.)
2. Cài **Node.js**: vào https://nodejs.org, tải bản LTS, bấm cài.
3. Mở **PowerShell** (bấm phím Windows, gõ `PowerShell`, Enter), dán dòng này rồi Enter:
   ```
   npm i -g @anthropic-ai/claude-code
   ```
4. Vẫn trong cửa sổ đó, gõ `claude` rồi Enter, chọn **đăng nhập bằng tài khoản Claude** (gói Pro/Max).
   Đăng nhập xong thì đóng cửa sổ.

> Dùng mã nguồn: lần đầu bấm `DICH-SACH.bat`, máy mất vài phút để dựng chương trình. Bản tải sẵn thì chạy ngay.

## Bước 2 — Bỏ sách vào thư mục `sach`

Mở thư mục `pdf2pdf-translator`, vào thư mục **`sach`**, chép các file PDF muốn dịch vào đó.

(Sách nằm ở thư mục khác cũng được: **kéo thư mục đó, hoặc một file PDF, thả lên `DICH-SACH.bat`**.)

## Bước 3 — Bấm đúp `DICH-SACH.bat`

Một cửa sổ đen hiện ra, liệt kê các file PDF trong thư mục.

**Lần đầu với thư mục này**, máy hỏi lấy cài đặt ở đâu:

| Máy hỏi | Bạn gõ |
|---|---|
| Chưa có file cài đặt | **Enter** = mặc định (Claude, dùng tối đa 80% sức máy) · `2` = chép của dự án trước · `3` = chép từ chỗ khác |
| Mở file cài đặt để sửa? | **Enter** = không · `c` = mở bằng Notepad |

Cài đặt được lưu thành file **`cau-hinh.toml`** ngay trong thư mục sách. Mỗi thư mục sách (mỗi dự án) có
file riêng; lần sau máy dùng luôn, không hỏi lại.

## Bước 4 — Bấm Enter để dịch

Máy in tóm tắt cài đặt rồi hỏi:

| Gõ | Để làm gì |
|---|---|
| **Enter** | dịch ngay |
| `s` | mở file cài đặt bằng Notepad để sửa (sửa xong lưu, đóng Notepad) |
| `t` | **kiểm tra**: máy đọc file cài đặt, báo lỗi chính tả, đo sức máy và **gọi thử từng AI một câu** — AI nào PASS là dùng được |
| `q` | thoát |

Xong. Máy tự dịch từ đầu tới cuối, hết file này sang file khác. Cứ để đó, không cần làm gì.

### Muốn dịch nhanh hơn: bật thêm AI

Có cả Claude lẫn Codex (hoặc Gemini, hoặc một API miễn phí)? Gõ `s`, tìm khối của AI đó, đổi `bat = false`
thành `bat = true`, lưu, gõ `t` để kiểm tra. Mọi AI đang bật **dịch cùng lúc và tự chia việc**: AI nào rảnh
thì lấy phần kế tiếp. Một AI hết hạn mức thì AI khác làm tiếp. Giải thích từng dòng có sẵn trong file cài đặt;
chi tiết: [docs/HUONG-DAN.md](docs/HUONG-DAN.md) mục 9.

## Bước 5 — Lấy sách đã dịch

Dịch xong, thư mục **`sach\da-dich`** tự mở ra. Sách tiếng Việt có tên dạng `ten-sach.vi.pdf`.

---

## Bị dừng giữa chừng? Không mất gì cả

Mọi trang đã dịch **được lưu ngay**. Tắt máy, cúp điện, hay **mọi AI** đều báo **"hết hạn mức"** (Claude
giới hạn số lượng mỗi vài giờ) đều không sao:

1. Đợi một lúc (nếu hết hạn mức thì đợi vài giờ).
2. Bấm đúp lại `DICH-SACH.bat`.
3. Bấm **Enter**.

Máy chỉ dịch tiếp phần còn thiếu, không dịch lại phần đã xong, không tốn thêm.

Muốn dịch file khác hoặc trang khác: gõ `s`, sửa dòng `tep = [...]` hoặc `trang = "..."` ở đầu file cài đặt.

## Hỏi nhanh

- **Dịch thêm trang cho cuốn đã dịch một phần?** Gõ `s`, sửa `trang = "..."`. Trang cũ vẫn giữ.
- **File cài đặt báo lỗi?** Máy nói rõ dòng nào sai (ví dụ gõ nhầm tên). Gõ `s` sửa đúng dòng đó.
- **Cửa sổ báo chữ đỏ, chưa đăng nhập?** Làm lại Bước 1, mục 4.
- **Muốn xem chi tiết hơn?** Hướng dẫn đầy đủ: [docs/HUONG-DAN.md](docs/HUONG-DAN.md).
