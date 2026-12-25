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

Dịch xong, cửa sổ in **bảng thống kê** (thời gian, số trang, số đoạn, token…) và một **menu** để làm tiếp:
bấm **Enter** là mở thư mục **`sach\da-dich`**. Sách tiếng Việt có tên dạng `ten-sach.vi.pdf`.
Các phím khác của menu: xem [Câu hỏi thường gặp](#câu-hỏi-thường-gặp--bấm-vào-câu-hỏi-để-mở) ngay bên dưới.

---

## Bị dừng giữa chừng? Không mất gì cả

Mọi trang đã dịch **được lưu ngay**. Tắt máy, cúp điện, hay **mọi AI** đều báo **"hết hạn mức"** (Claude
giới hạn số lượng mỗi vài giờ) đều không sao:

1. Đợi một lúc (nếu hết hạn mức thì đợi vài giờ).
2. Nếu cửa sổ còn mở: gõ `r`. Nếu đã đóng: bấm đúp lại `DICH-SACH.bat`, bấm **Enter**.

Máy chỉ dịch tiếp phần còn thiếu, không dịch lại phần đã xong, không tốn thêm.

Muốn dịch file khác hoặc trang khác: gõ `s`, sửa dòng `tep = [...]` hoặc `trang = "..."` ở đầu file cài đặt.

---

## Câu hỏi thường gặp — bấm vào câu hỏi để mở

<details>
<summary><b>Dịch xong, cửa sổ hiện menu — mỗi phím để làm gì?</b></summary>

<br>

Dịch xong, cửa sổ **không tự đóng**. Dòng đầu cho biết kết quả: **xanh "DỊCH XONG — KHÔNG CÓ LỖI"**, hoặc
**vàng "CHƯA XONG HẾT"** kèm tên sách thiếu bao nhiêu đoạn, ở bao nhiêu trang.

| Gõ | Để làm gì |
|---|---|
| **Enter** | mở thư mục sách đã dịch (`da-dich`) |
| `r` | **chạy lại**: dịch tiếp phần còn thiếu *(chỉ hiện khi có lỗi)* |
| `d` | dựng **bản dở dang** để xem trước *(chỉ hiện khi có lỗi)* |
| `n` | mở nhật ký của sách chưa xong *(chỉ hiện khi có lỗi)* |
| `f` | dịch **file khác** trong thư mục này, chọn theo số: `2` hoặc `1,3,5` |
| `a` | dịch lại / dịch tiếp **tất cả** file trong thư mục |
| `k` | dịch **thư mục hoặc file khác**: dán đường dẫn, hoặc kéo thả vào cửa sổ |
| `x` | xem lại thống kê lần chạy vừa rồi |
| `s` | sửa cài đặt |
| `q` | thoát |

Menu hiện lại sau mỗi lần chạy, nên dịch xong file này thì chọn luôn file khác, không phải mở lại
`DICH-SACH.bat`. Khi gõ `f`, danh sách ghi rõ file nào **[đã có bản dịch]**, file nào **[chưa dịch]**.
</details>

<details>
<summary><b>Dịch mất bao lâu, tốn bao nhiêu token? Xem ở đâu?</b></summary>

<br>

Dịch xong, cửa sổ in **THỐNG KÊ LẦN CHẠY**:

- **Thời gian** chạy (ví dụ `2 giờ 42 phút 05 giây`), giờ bắt đầu, giờ kết thúc.
- Từng sách: **XONG / CHƯA XONG / LỖI**, số trang (trong đó bao nhiêu trang scan), số đoạn
  (dịch mới · đã có từ trước · còn thiếu), số ký tự gốc, số lần gọi AI (bao nhiêu lần lỗi), token vào/ra,
  tiền quy đổi (USD), tốc độ (đoạn/phút), file PDF và dung lượng.
- **Tổng**: token vào (mới · đọc cache · ghi cache), token ra, USD quy đổi, token/phút, và số liệu từng AI.

Đã đóng cửa sổ? Mở file **`da-dich\thong-ke.json`** (bằng Notepad), hoặc chạy lại rồi gõ `x` ở menu.

> Tiền USD chỉ là **quy đổi** để so sánh. Dùng gói thuê bao Claude/ChatGPT (đăng nhập tài khoản) thì không bị trừ tiền.
</details>

<details>
<summary><b>Sách dịch xong mà vẫn còn đoạn tiếng Anh. Làm sao dịch nốt mà không tốn token phần đã dịch?</b></summary>

<br>

**Kéo file PDF đã dịch** (ví dụ `ten-sach.vi.pdf` trong `da-dich`) **thả lên `DICH-SACH.bat`**, rồi bấm Enter.

Máy tự tìm sách gốc `ten-sach.pdf`: ở cùng thư mục, ở thư mục chứa `da-dich`, hoặc trong `sach`. Không thấy
thì máy hỏi, bạn dán đường dẫn file gốc vào. Sau đó máy:

1. **giữ nguyên** mọi đoạn đã dịch, không gửi lại cho AI;
2. **lấy lại** các bản dịch AI đã gửi trước đây mà bản cũ lỡ bỏ sót (không tốn token);
3. chỉ gửi AI **những đoạn thật sự còn thiếu**;
4. **dựng lại** PDF.

Thả bản `.vi.DO-DANG.pdf` hoặc `.vi.trang-….pdf` cũng được. Cách khác: bấm đúp `DICH-SACH.bat`, bấm Enter
như thường. Máy cũng chỉ dịch phần còn thiếu.

> Bản dịch đã lưu nằm trong thư mục `work` **trên máy đã dịch**. Sang máy khác thì phải dịch lại phần đó.
</details>

<details>
<summary><b>Máy báo "Không dựng PDF vì sách chưa dịch xong". Sao không ra file?</b></summary>

<br>

Đây là cố ý. Nếu còn đoạn chưa dịch được (AI hết hạn mức, mạng rớt lâu…), máy **không xuất PDF** để tránh
một cuốn sách lẫn lộn tiếng Anh với tiếng Việt. Trước khi chịu dừng, máy đã:

- gửi lại mỗi phần AI trả thiếu tới **4 lần** (mỗi lần chia nhỏ hơn);
- gom các đoạn còn thiếu dịch bù thêm **2 vòng**.

Bạn có 2 cách:

- **Dịch nốt**: gõ `r` ở menu (hoặc đợi vài giờ nếu hết hạn mức rồi gõ `r`).
- **Muốn xem trước dù chưa xong**: gõ `d`. Máy dựng bản dở dang tên **`ten-sach.vi.DO-DANG.pdf`**, trong đó
  đoạn chưa dịch giữ chữ gốc. File này không đè lên bản dịch chính.
</details>

<details>
<summary><b>Chỉ muốn thử vài trang. Làm sao ra một file PDF gọn chỉ gồm các trang đó?</b></summary>

<br>

Gõ `s` để mở file cài đặt, sửa dòng `trang`:

```toml
trang = "10-15,20"

# Khi chỉ dịch vài trang: true = PDF kết quả CHỈ gồm các trang đó; false = cả cuốn, trang không chọn giữ bản gốc.
chi_xuat_trang_chon = true
```

- **`true`** (mặc định): ra file gọn **chỉ gồm các trang đã chọn**, tên `ten-sach.vi.trang-10-15,20.pdf`. Hay dùng khi thử.
- **`false`**: ra file **cả cuốn**; trang được chọn là bản dịch, các trang khác giữ bản gốc.

File theo trang **không bao giờ đè** lên bản dịch cả cuốn. Muốn dịch cả cuốn lại thì để `trang = ""`.
Những trang đã thử thì không phải dịch lại.
</details>

<details>
<summary><b>Dịch xong một file, muốn dịch tiếp file khác hoặc thư mục khác ngay?</b></summary>

<br>

Ở menu sau khi dịch:

- `f`: hiện danh sách PDF trong thư mục, gõ số file cần dịch (`3`, hoặc nhiều file: `1,3,5`).
- `a`: dịch tất cả file trong thư mục. File nào xong rồi thì chỉ dựng lại, không tốn token.
- `k`: dán đường dẫn (hoặc kéo thả) **thư mục khác** hoặc **một file PDF khác**. Máy chuyển sang dự án đó,
  dùng file cài đặt riêng của thư mục đó.
</details>

<details>
<summary><b>Để máy dịch qua đêm, máy có ngủ giữa chừng không? Mạng rớt thì sao?</b></summary>

<br>

- Trong lúc dịch, máy **không tự ngủ**. Màn hình vẫn tắt được như bình thường. Dịch xong, máy trở lại chế độ cũ.
- Nếu máy vẫn bị ngủ (gập laptop, bấm Sleep), lúc thức dậy chương trình **không tính** thời gian ngủ là AI bị treo.
- **Mạng rớt, AI lỗi vài lần liên tiếp**: AI đó nghỉ 1, 2, 4, 8 rồi 16 phút và thử lại. Chỉ khi vẫn lỗi sau
  khoảng nửa tiếng mới tạm ngừng AI đó. Phần đã dịch luôn được lưu.
- Laptop nên **cắm sạc** khi dịch sách dày.
</details>

<details>
<summary><b>Dịch lại có tốn token cho phần đã dịch không?</b></summary>

<br>

**Không.** Mỗi đoạn đã dịch được lưu kèm "dấu vân tay" của chữ gốc. Chạy lại bao nhiêu lần, máy cũng chỉ gửi
AI những đoạn chưa có bản dịch, hoặc đoạn có chữ gốc đã thay đổi.

Ngoài ra, trước mỗi lần dịch, máy tự **lấy lại** các bản dịch AI đã gửi trước đây mà bản cũ lỡ bỏ (ví dụ AI
ghi sai mã đoạn). Máy chỉ lấy khi chắc chắn chúng khớp đúng đoạn: độ dài hợp lý, số liệu y hệt.
</details>

<details>
<summary><b>Dịch thêm trang cho cuốn đã dịch một phần? File cài đặt báo lỗi? Chưa đăng nhập?</b></summary>

<br>

- **Dịch thêm trang**: gõ `s`, sửa `trang = "..."`. Trang cũ vẫn giữ.
- **File cài đặt báo lỗi**: máy nói rõ dòng nào sai (ví dụ gõ nhầm tên). Gõ `s`, sửa đúng dòng đó.
- **Cửa sổ báo chữ đỏ, chưa đăng nhập**: làm lại Bước 1, mục 4.
- **Muốn xem chi tiết hơn**: hướng dẫn đầy đủ ở [docs/HUONG-DAN.md](docs/HUONG-DAN.md).
</details>
