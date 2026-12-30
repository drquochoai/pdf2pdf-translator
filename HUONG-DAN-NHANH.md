# Dịch sách PDF — 5 bước

> **Đang gặp báo lỗi, hay muốn biết một cài đặt để làm gì?** Mở [Sổ tay tra cứu](docs/SO-TAY-TRA-CUU.md).

Không cần gõ lệnh. Chỉ cần **chép file PDF vào một thư mục** và **bấm đúp một file**.

---

## Bước 1 — Cài đặt (chỉ làm MỘT lần, có thể nhờ người biết máy làm giúp)

1. Tải bản dựng sẵn ở trang **Releases** trên GitHub (`pdf2pdf-translator-...-windows.zip`), giải nén
   **cả file** (chuột phải → Extract All). Cửa sổ báo LỖI: xem `nhat-ky-loi.txt` cạnh `DICH-SACH.bat`.
   (Tải mã nguồn bằng git thì cài thêm **Rust**: vào https://rustup.rs, tải về, bấm cài, cứ Enter.)
2. Bấm đúp `DICH-SACH.bat`. **Máy mới chưa có AI nào** (Claude Code / Codex / Gemini CLI): cửa sổ tự hỏi
   cài cái nào (gõ số, Enter) — tự cài Claude Code, hoặc Node.js + Codex / Gemini. Gõ `0` = bỏ qua, lần sau
   không hỏi nữa (muốn cài thêm sau: tab **5 Mở nhanh** → *Cài thêm AI*).
3. Màn hình cài đặt hiện ra: nếu chưa đăng nhập, máy mở sẵn cửa sổ đăng nhập — chọn **đăng nhập bằng tài
   khoản Claude** (gói Pro/Max) rồi đóng cửa sổ đó.

> Dùng mã nguồn: lần đầu bấm `DICH-SACH.bat`, máy mất vài phút để dựng chương trình. Bản tải sẵn thì chạy ngay.

## Bước 2 — Sách để ở đâu cũng được (dự án)

Sách được gom theo **dự án** (ví dụ *Phẫu thuật mạch máu*, *Phẫu thuật lồng ngực*). Một dự án gồm nhiều thư mục /
file PDF **ở bất cứ đâu trên máy** — chương trình chỉ ghi đường dẫn, **không chép file**. Lần đầu, thư mục `sach`
cạnh chương trình tự thành một dự án; muốn thêm: ở tab **2 Dự án**, **kéo thả thư mục (lấy cả thư mục con) hoặc file
PDF vào cửa sổ**, hoặc kéo thả lên `DICH-SACH.bat`. Thư mục: tự lấy PDF, Word (DOCX), PowerPoint (PPTX), EPUB và phụ đề (SRT, VTT); file TXT, MD, HTML thì kéo thả từng file.

## Bước 3 — Bấm đúp `DICH-SACH.bat`

Màn hình **cài đặt** hiện ra: bấm chuột hoặc dùng phím mũi tên, **sửa xong là tự lưu** (không cần Notepad).
Có 5 tab (bấm vào tên tab, hoặc phím `Tab` / `1` `2` `3` `4` `5`). Tab 3–5 là của **dự án đang mở**:

| Tab | Có gì |
|---|---|
| **1 Tài khoản AI** | mọi tài khoản Claude / Codex / Gemini / API, **dùng chung cho mọi thư mục sách** trên máy. Bấm ô `[ ]` để bật/tắt, chọn model trong danh sách, `+ Thêm` tài khoản mới (máy tự mở cửa sổ đăng nhập), `Xóa`, `Bật hết` / `Tắt hết` |
| **2 Dự án** | mọi dự án, mỗi dự án: % đã dịch, số sách xong / dở, lần chạy cuối. **Enter / bấm tên** = mở dự án (`▶`). **`n`** = dự án mới (gõ tên, Enter). Bấm ô `[ ]` = **đánh dấu để F5 dịch nối tiếp nhiều dự án** (ví dụ để máy chạy cả đêm). Bên phải: tên dự án, các thư mục / file nguồn (`Del` = bỏ khỏi dự án, file giữ nguyên), **`a` / + Thêm** thư mục hoặc PDF (dán đường dẫn hoặc kéo thả). Sách đã dịch ở dự án khác — kể cả đã đổi tên, dời chỗ — được nhận ra, **không dịch lại** |
| **3 Phiên, Phần cứng & Dịch** | dự án này dùng tài khoản nào (không đánh dấu = các tài khoản đang bật chung), trang nào, ngôn ngữ, song ngữ…; cả máy được dùng tối đa bao nhiêu % (tính cả chương trình chạy nền; mặc định 90), cỡ lô (mặc định 8000 ký tự ≈ 2–3 trang), **Chờ hạn mức hồi**… |
| **4 Chọn sách** | danh sách file PDF như một Explorer nhỏ: cột tên / số trang / MB / ngày sửa / trạng thái (**✓ đã dịch** xanh lá, **dở 57%** vàng, `≈` = ước tính, xanh dương = chưa dịch). **Tìm theo tên** (phím `/`), **sắp xếp** (bấm tiêu đề cột), đánh dấu file cần dịch (không đánh dấu = mọi file; **đánh dấu / bỏ dấu cả một loại**: `p` PDF, `v` Word, `m` MD, `t` TXT, `s` phụ đề), **Tối đa số trang / MB** (0 = không giới hạn; file lớn hơn hiện màu xám và bị bỏ qua — chỉ dịch các file nhỏ). **Kéo thả** file hoặc thư mục PDF vào cửa sổ để thêm vào dự án (không chép); **Del** = bỏ khỏi dự án (file và phần đã dịch vẫn giữ); `= file trùng` = cùng một file với sách khác của dự án, chỉ dịch một lần |
| **5 Mở nhanh** | 1 click mở: sách đã dịch của dự án, thư mục dự án, **kho sách**, thư mục chương trình, từ điển, file cài đặt, khóa API, hướng dẫn. **Hạn mức** và *Cài thêm AI* mở **cửa sổ riêng** (màn hình cài đặt vẫn giữ). Bên dưới là từng sách: bấm tên sách đã dịch = mở bằng trình đọc PDF; nút `[Gốc]` `[Nhật ký]` |

## Bước 4 — Bấm F5 để dịch

| Phím / nút | Để làm gì |
|---|---|
| **F5** / nút **▶ DỊCH NGAY** | dịch dự án đang mở (cùng các dự án đã đánh dấu ở tab 2, lần lượt — nút đổi thành **DỊCH n DỰ ÁN**) |
| **F6** / nút **Kiểm tra** | đọc cài đặt, đo sức máy, **gọi thử từng AI một câu**: AI nào PASS là dùng được |
| **h** / nút **Hạn mức** | mỗi tài khoản Claude / Codex đã dùng bao nhiêu % hạn mức 5 giờ và tuần, **mấy giờ hồi** |
| **Esc** | thoát |

Tài khoản lưu ở **`tai-khoan.toml`** cạnh `pdf2pdf.exe`: thêm một lần, mọi dự án đều dùng được. Cài đặt
riêng của dự án lưu ở **`cau-hinh.toml`** trong thư mục dự án (`kho\du-an\<mã>`; tab 5 → *File cài đặt dự án này*). (File cài đặt cũ có các khối `[[ai]]`: lần đầu mở,
máy tự chuyển chúng sang `tai-khoan.toml`.) 

Xong. Máy tự dịch từ đầu tới cuối, hết file này sang file khác. Cứ để đó, không cần làm gì.

### Muốn dịch nhanh hơn: bật thêm AI

Có cả Claude lẫn Codex (hoặc Gemini, hoặc một API miễn phí), hoặc nhiều tài khoản cùng loại? Ở tab
**Tài khoản AI**, bấm `+ Thêm` (hoặc bấm ô `[ ]` của tài khoản có sẵn để bật), rồi **F6** để kiểm tra. Mọi AI đang bật **dịch cùng lúc và tự chia việc**: AI nào rảnh
thì lấy phần kế tiếp. Một AI hết hạn mức thì AI khác làm tiếp. Dòng nào đang chọn thì có giải thích ngay dưới màn hình;
chi tiết: [docs/HUONG-DAN.md](docs/HUONG-DAN.md) mục 9.

## Bước 5 — Lấy sách đã dịch

Dịch xong, cửa sổ in **bảng thống kê** (thời gian, số trang, số đoạn, token…) và một **menu** để làm tiếp:
bấm **Enter** là mở thư mục **sách đã dịch** của dự án (`kho\du-an\<mã>\da-dich`, chia theo thư mục con như
nguồn). Sách tiếng Việt có tên dạng `ten-sach.vi.pdf`. Gõ **`s`** để về màn hình cài đặt (dự án khác, thêm sách…).
Gõ **`t`** để sửa **bảng từ**: đổi cách dịch một thuật ngữ rồi cập nhật cả sách, không tốn AI.
Các phím khác của menu: xem [Câu hỏi thường gặp](#câu-hỏi-thường-gặp--bấm-vào-câu-hỏi-để-mở) ngay bên dưới.

---

## Bị dừng giữa chừng? Không mất gì cả

Mọi trang đã dịch **được lưu ngay**.

**Treo máy qua đêm:** cứ để chạy. AI nào hết hạn mức (phiên 5 giờ hoặc hạn mức tuần) thì máy **hỏi giờ hồi**
(Claude: đọc thẳng hạn mức của tài khoản, như lệnh `/usage`; Codex: đọc từ nhật ký Codex; AI khác: theo câu báo
lỗi, không rõ thì cứ 30 phút thử lại), **chờ tới đúng giờ đó rồi tự dịch tiếp**. Trong lúc dịch máy không tự ngủ.
Tắt được ở tab 3 (*Chờ hạn mức hồi*): khi tắt, AI hết hạn mức thì ngừng luôn.

Mất mạng, AI quá tải hay còn đoạn chưa dịch được: máy **tự chạy lại** phần thiếu, chỉ dừng khi cần bạn xử lý.

**Tự tắt máy khi xong:** tab 3, *Khi dịch xong* = ngủ, ngủ đông hoặc tắt máy (đang dịch thì bấm `Z`). Máy đếm ngược
60 giây, bấm phím bất kỳ để hủy. **Hãy lưu việc ở các chương trình khác trước:** máy đóng hết mà không hỏi.

Tắt máy, cúp điện, hay đóng cửa sổ khi đang chờ hạn mức đều không sao:

1. Đợi một lúc (nếu hết hạn mức thì đợi vài giờ).
2. Nếu cửa sổ còn mở: gõ `r`. Nếu đã đóng: bấm đúp lại `DICH-SACH.bat`, bấm **F5** (dự án mở lần trước tự mở lại).

Máy chỉ dịch tiếp phần còn thiếu, không dịch lại phần đã xong, không tốn thêm.

Muốn dịch file khác hoặc trang khác: gõ `s` để về màn hình cài đặt, chọn sách ở tab 4 hoặc sửa *Trang cần dịch* ở tab 3.

---

## Câu hỏi thường gặp — bấm vào câu hỏi để mở

<details>
<summary><b>Dịch xong, cửa sổ hiện menu — mỗi phím để làm gì?</b></summary>

<br>

Dịch xong, cửa sổ **không tự đóng**. Dòng đầu cho biết kết quả: **xanh "DỊCH XONG — KHÔNG CÓ LỖI"**, hoặc
**vàng "CHƯA XONG HẾT"** kèm tên sách thiếu bao nhiêu đoạn, ở bao nhiêu trang.

| Gõ | Để làm gì |
|---|---|
| **Enter** | mở thư mục sách đã dịch của (các) dự án vừa chạy |
| `r` | **chạy lại**: dịch tiếp phần còn thiếu *(chỉ hiện khi có lỗi)* |
| `d` | dựng **bản dở dang** để xem trước *(chỉ hiện khi có lỗi)* |
| `n` | mở nhật ký của sách chưa xong *(chỉ hiện khi có lỗi)* |
| `s` | **về màn hình cài đặt**: chọn sách / dự án khác, thêm sách, rồi F5 |
| `x` | xem lại thống kê lần chạy vừa rồi |
| `h` | xem hạn mức Claude / Codex |
| `q` | thoát |

Menu hiện lại sau mỗi lần chạy; `s` đưa về màn hình cài đặt nên không phải mở lại `DICH-SACH.bat`.
</details>

<details>
<summary><b>Dịch truyện, sách luật, kinh tế, thiếu nhi… thì chỉnh gì?</b></summary>

<br>

Tab **3**, dòng **Thể loại sách**: chọn loại gần nhất. Mặc định là *Y khoa*; không rõ thì chọn *Tổng quát*.
Nên để mỗi loại sách một dự án, vì thể loại áp dụng cho cả dự án.

- **Ghi chú cho AI** (dòng ngay dưới): dặn riêng cho bộ sách. Với truyện nên ghi xưng hô, ví dụ:
  `Tom – Lan: cậu – tớ. Tom – bà Mary: cháu – bà. Giữ nguyên tên người.`
  Nhiều phần được dịch cùng lúc, nên không ghi thì xưng hô có thể lệch giữa các chương.
- **＋ Tạo thể loại riêng…** (cuối danh sách): chép từ thể loại đang chọn rồi mở Notepad để bạn sửa.
- **Đổi thể loại = dịch lại từ đầu** (tốn token). Bản cũ không mất: chọn lại thể loại cũ là thấy.
- Nên thử vài trang trước (*Trang cần dịch* = `1-5`).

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

Đã đóng cửa sổ? Mở file **`lan-chay-cuoi.json`** cạnh `DICH-SACH.bat` (hoặc `da-dich\thong-ke.json` của dự án;
tab 5 → *Thống kê lần chạy vừa rồi*), hoặc chạy lại rồi gõ `x` ở menu.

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

Gõ `s` để về màn hình cài đặt, tab 3, điền *Trang cần dịch*. Trong file cài đặt, đó là dòng `trang`:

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

Ở menu sau khi dịch, gõ `s` để về màn hình cài đặt, rồi:

- **file khác**: tab 4, đánh dấu file cần dịch (bỏ hết dấu = mọi file; file xong rồi không tốn token);
- **dự án khác**: tab 2, bấm tên dự án;
- **thư mục / PDF mới**: tab 2, kéo thả vào cửa sổ.

Bấm **F5** để dịch.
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

- **Dịch thêm trang**: gõ `s`, tab 3, sửa *Trang cần dịch*. Trang cũ vẫn giữ.
- **File cài đặt báo lỗi**: máy nói rõ dòng nào sai (ví dụ gõ nhầm tên). Mở file đó (tab 5), sửa đúng dòng.
- **Cửa sổ báo chữ đỏ, chưa đăng nhập**: làm lại Bước 1, mục 3.
- **Muốn xem chi tiết hơn**: hướng dẫn đầy đủ ở [docs/HUONG-DAN.md](docs/HUONG-DAN.md).
</details>
