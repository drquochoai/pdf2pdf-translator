# PDF2PDF Translator — Hướng dẫn từng bước

Dịch sách PDF y khoa bằng **AI CLI trên máy bạn** — Claude Code (mặc định), Codex CLI hoặc Gemini CLI — dùng
gói thuê bao đã đăng nhập, không cần API key miễn phí. AI **chỉ dịch chữ** (và đọc chữ trên trang scan);
mọi việc khác chạy bằng Rust trên máy.

```
PDF gốc ──► [tach] Rust đọc lớp chữ: mỗi khối có id + khung + cỡ chữ + số dòng  ──► nguon.json
                │
                ▼
          [dich] gom nhiều trang thành lô ~8.000 ký tự, gửi dạng gọn:
                 "[58.3|612] healing. Less favorable…"
                 claude -p (1 lượt, không tool, không suy nghĩ)  ──► JSON {"58.3": "lành vết…"}
                │  Rust kiểm: đủ id? số liệu khớp? → gửi lại phần thiếu/sai
                │  Rust dàn thử: khối nào không vừa khung gốc → gửi "viết gọn ≤ N ký tự"
                ▼                                                   ──► ban-dich.json
          [dung] Rust gỡ chữ gốc khỏi PDF, quét chữ sót, đặt bản dịch đúng khung ──► <tên>.vi.pdf
```

---

## 1. Cài đặt (một lần)

| Bước | Lệnh | Kiểm tra |
|---|---|---|
| 1. Rust | https://rustup.rs → cài mặc định | `cargo --version` |
| 2. Claude Code | `npm i -g @anthropic-ai/claude-code` | `claude --version` |
| 3. Đăng nhập | chạy `claude` một lần, chọn đăng nhập bằng tài khoản Claude (Pro/Max) | gõ thử một câu, thoát |
| 2b. Codex (tuỳ chọn) | `npm i -g @openai/codex`, rồi `codex login` (tài khoản ChatGPT) | `codex --version` |
| 2c. Gemini (tuỳ chọn) | `npm i -g @google/gemini-cli`, chạy `gemini` một lần để đăng nhập Google | `gemini --version` |
| 4. Build | trong thư mục `pdf2pdf-translator`: `cargo build --release` | có file `target/release/pdf2pdf(.exe)` |

> **Quan trọng:** nếu máy có biến `ANTHROPIC_API_KEY` / `OPENAI_API_KEY` / `CODEX_API_KEY` / `GEMINI_API_KEY` /
> `GOOGLE_API_KEY`, pdf2pdf **tự bỏ chúng** khi gọi AI để chắc chắn dùng gói thuê bao. Muốn trả tiền theo API
> (hoặc Gemini chỉ đăng nhập bằng key) thì thêm `--dung-api-key`.

Windows: pdf2pdf tự tìm `claude.exe` thật nằm sau `claude.cmd` của npm; `codex.exe` trong PATH hoặc
`%LOCALAPPDATA%\Programs\OpenAI\Codex\bin`; `gemini.cmd` trong PATH. Nếu không tìm được:
`--chuong-trinh "C:\...\claude.exe"` hoặc biến `ODT_CLAUDE` / `ODT_CODEX` / `ODT_GEMINI`.

### Chọn AI

| | Lệnh | Model mặc định | Ghi chú |
|---|---|---|---|
| Claude | `--ai claude` (mặc định) | `haiku` | `--model sonnet` cho chất lượng cao hơn |
| Codex | `--ai codex` | model mặc định của Codex | `--model <tên>` để đổi. System prompt thay hướng dẫn riêng của Codex, tắt mọi tool (chế độ gọn, tự bỏ cài đặt mà bản Codex không biết): khung của Codex còn ~4k ký tự thay vì ~29k, và model không tự chạy script nhiều vòng trong một lần gọi |
| Gemini | `--ai gemini` | model mặc định của Gemini CLI | **chưa chạy thử thật** (máy phát triển chưa cài) — báo lỗi kèm `nhat-ky.jsonl` nếu hỏng |

Bản dịch của mỗi id ghi tên AI/model trong `ban-dich.json` (`"m": "haiku"`, `"codex-mac-dinh"`…). Đổi AI giữa
chừng được: id đã dịch thì giữ, id còn thiếu dịch bằng AI mới.

Dưới đây `pdf2pdf` = `target/release/pdf2pdf` (hoặc thêm thư mục đó vào PATH).

---

## 2. Dịch một cuốn sách — từng bước

### Bước 1 — Xem trước (không gọi AI, không tốn gì)

```
pdf2pdf tach "sach.pdf"
```

In ra: số trang có lớp chữ, trang scan (AI đọc qua ảnh, 1 lần gọi/trang), số đoạn, số ký tự, **số lần gọi và
token ước tính**.
Ví dụ cuốn 268 trang: 2.277 đoạn, 405k ký tự, 46 lần gọi.

### Bước 2 — Thử bố cục miễn phí

```
pdf2pdf dich "sach.pdf" --trang 20-25 --thu
pdf2pdf xem  "sach.pdf" --trang 20-25
```

`--thu` không gọi AI: bản dịch giả = chữ gốc đổi nguyên âm thành có dấu (á, ề, ộ, ư…) và dài hơn ~12 % như tiếng
Việt thật — chữ gốc sót lại nhìn là thấy ngay. Thêm `--thu-muc work-thu` để bản dịch giả không lẫn vào bản
thật. Trang scan bị bỏ qua khi thử (đọc ảnh cần AI thật). Mở `work/<sách>/xem/trang-XXXX-dich.png` cạnh
`…-goc.png`: chữ gốc phải biến mất, chữ mới nằm đúng chỗ. Nếu trang thử đã lỗi bố cục thì dịch thật cũng lỗi.

### Bước 3 — Dịch thật vài trang

```
pdf2pdf dich "sach.pdf" --trang 21-22
pdf2pdf xem  "sach.pdf" --trang 21-22
```

Đọc kết quả, xem `nhat-ky.jsonl` (mục 4). Muốn chất lượng cao hơn: `--model sonnet` (chậm hơn, tốn hạn mức hơn).

### Bước 4 — Cả cuốn

```
pdf2pdf dich "sach.pdf"
```

- Chạy lại **đúng lệnh này** bất cứ lúc nào: chỉ dịch các id chưa có. Hết hạn mức Claude → chương trình tự
  dừng êm, giữ phần đã dịch, báo chạy lại sau.
- Đoạn AI trả thiếu được gửi lại tối đa 4 lần (lô chia nhỏ dần), rồi gom dịch bù thêm 2 vòng. Còn thiếu thì
  **không dựng PDF** (để khỏi lẫn tiếng Anh) — chạy lại để dịch tiếp; muốn xem bản dở dang: `pdf2pdf dung …` hoặc
  `pdf2pdf sach <thư mục> --chi-dung` (file `.DO-DANG.pdf`).
- Trước khi gửi AI, chương trình **lấy lại** bản dịch AI đã gửi trước đây mà bị bỏ (nằm trong `tra-loi/`):
  chỉ tin một file trả lời khi ≥ 90 % câu trong đó vẫn khớp chữ gốc hiện tại (độ dài, số liệu). Chạy riêng:
  `pdf2pdf lay-lai x.pdf` (không gọi AI).
- Kéo thả **bản đã dịch** (`X.vi.pdf`, `X.vi.DO-DANG.pdf`, `X.vi.trang-…pdf`) vào DICH-SACH.bat: tìm sách gốc
  `X.pdf` (cùng thư mục, thư mục trên `da-dich`, hoặc `sach/`; không thấy thì hỏi), giữ mọi đoạn đã dịch, chỉ gửi
  AI các đoạn còn thiếu, rồi dựng lại PDF.
- `chi_xuat_trang_chon = true` (mặc định, trong `[sach]`): khi `trang` khác "", PDF kết quả chỉ gồm các trang đó;
  `false` = cả cuốn, trang không chọn giữ bản gốc. Lệnh `dung`: thêm `--ca-cuon` để xuất cả cuốn.
- Đang dịch thì máy không tự ngủ. Lỗi tạm thời (mạng rớt, quá giờ) → AI nghỉ 1–16 phút rồi thử lại, không bỏ cuộc.
- Dịch xong in **THỐNG KÊ LẦN CHẠY**: thời gian (giờ phút giây), trang, đoạn (mới / đã có / còn thiếu), ký tự,
  lần gọi AI, token vào/ra/cache, USD quy đổi, tốc độ, từng AI. Lệnh `sach` còn ghi `da-dich/thong-ke.json`.
- DICH-SACH.bat sau khi dịch có menu: mở thư mục kết quả · `r` chạy lại phần thiếu · `d` dựng bản dở dang ·
  `n` mở nhật ký · `s` về màn hình cài đặt (sách / dự án khác) · `x` xem thống kê · `h` hạn mức · `q` thoát.
- `--song-song 2` (mặc định): số lần gọi cùng lúc. Gói Pro nên để 1–2; Max có thể 3–4.
- `--lo 9000`: ký tự mỗi lần gọi. Lớn hơn = ít lần gọi (ít token khung) nhưng mỗi lần lâu hơn.

### Bước 5 — Dựng lại PDF không cần AI

```
pdf2pdf dung "sach.pdf"                 # sau khi sửa từ điển, sửa tay ban-dich.json…
pdf2pdf dung "sach.pdf" --song-ngu      # thêm trang gốc trước mỗi trang dịch
```

Kết quả: `work/<sách>/<tên>.vi.pdf`. Chỉ chọn vài trang (`--trang 1,3,5`) → file riêng
`work/<sách>/<tên>.vi.trang-1,3,5.pdf`; file cả quyển không bao giờ bị ghi đè. `dung` chỉ dựng các trang chọn;
thêm `--ca-cuon` để ra cả cuốn (trang không chọn giữ bản gốc). Lệnh `sach` theo `chi_xuat_trang_chon` trong file cài đặt.

> Câu hỏi thực tế từng tính năng (menu sau khi dịch, thống kê, kéo thả PDF đã dịch để dịch nốt, thử vài trang…):
> [HUONG-DAN-NHANH.md → Câu hỏi thường gặp](../HUONG-DAN-NHANH.md#câu-hỏi-thường-gặp--bấm-vào-câu-hỏi-để-mở).

**Mục lục (bookmark) 3 cấp** được viết vào PDF mỗi lần dựng: **Chương** = cấp 1, **tiêu đề 1** = cấp 2,
**tiêu đề 2** = cấp 3 (không sâu hơn).
- Chương lấy từ mục lục của file gốc: cấp có nhiều tên đánh số nhất ("12 - …", "Chapter 12") là chương; phần
  (Section/Part) và trang đầu sách (Lời nói đầu…) đứng cùng cấp 1. Tên chương = tiêu đề lớn nhất **đã dịch** trên
  trang đó, kèm số chương ("12. Đái tháo đường"); nhãn "CHƯƠNG 12" và dòng tác giả bị bỏ qua; chưa dịch → giữ
  tên gốc.
- Cấp 2 và 3 = hai cỡ tiêu đề lớn nhất (nhỏ hơn tên chương) có mặt ở nhiều chương, lấy theo thứ tự đọc từ bản
  dịch; tiêu đề xuống 2 dòng được nối lại.
- File gốc không có mục lục → dựng từ cỡ chữ tiêu đề (3 cỡ lớn nhất).

### Tùy chọn khác

| Tùy chọn | Ý nghĩa |
|---|---|
| `--trang 1-20,35` | chỉ các trang này (1-based) |
| `--ai claude\|codex\|gemini` | AI dùng để dịch (mặc định claude) |
| `--model <tên>` | model; Claude mặc định `haiku`, Codex/Gemini mặc định của CLI |
| `--chuong-trinh <đường dẫn>` | chỉ chỗ claude.exe / codex / gemini nếu không tự tìm được |
| `--khong-scan` | bỏ qua trang scan (mặc định AI đọc ảnh rồi dựng trang mới) |
| `--tu-dien a.tsv` | từ điển thuật ngữ (lặp lại được). Mặc định: mọi `.tsv` trong `./glossary` |
| `--chu-trong-hinh` | dịch cả chữ trong hình (nhãn, tiêu đề cột bảng bị nhận là hình) |
| `--khong-rut-gon` | bỏ lượt viết gọn |
| `--suy-nghi` | cho model suy nghĩ trước khi dịch (tốn thêm ~2–3 lần token ra; thường không cần) |
| `--khuon-json` | bắt JSON đúng khuôn (Claude `--json-schema`, Codex `--output-schema`; chắc hơn, tốn thêm token) |
| `--khong-dung` | chỉ dịch, chưa dựng PDF |
| `--cau-hinh cau-hinh.toml` | dùng file cài đặt (nhiều AI, giới hạn máy, cỡ lô…) thay cho `--ai/--model/--song-song/--lo` — xem mục 9 |
| `--thu-muc work` | thư mục làm việc |

---

## 3a. Dự án (bộ sách)

Một **dự án** gom nhiều thư mục / file PDF ở bất cứ đâu trên máy (chỉ ghi đường dẫn, không chép file), có cài
đặt dịch riêng và thư mục bản dịch riêng: `kho/du-an/<mã da-xxxxxx>/` (`du-an.toml`, `cau-hinh.toml`,
`da-dich/<nhãn nguồn>/<thư mục con>/…`). Sách trong dự án có khóa `"<nhãn nguồn>/<đường dẫn con>"` (nhãn = tên
thư mục nguồn). Thư mục sách kiểu cũ (`sach/` có `cau-hinh.toml`) tự thành dự án lần đầu mở / chạy.

Màn hình cài đặt (DICH-SACH.bat), tab **2 Dự án**: danh sách dự án với % đã dịch; Enter = mở; `n` = dự án mới;
ô `[ ]` = đánh dấu để **F5 dịch dự án đang mở rồi các dự án đánh dấu, lần lượt, một hàng đợi AI chung** (chạy cả
đêm); bên phải: tên, nguồn (Del = bỏ khỏi dự án), `a` = thêm thư mục / file (hoặc kéo thả vào cửa sổ). Ngoài PDF còn dịch DOCX, PPTX, EPUB, HTML, SRT, VTT, TXT, MD — xem `SO-TAY-TRA-CUU.md` mục C2b.

| Lệnh | Việc |
|---|---|
| `pdf2pdf du-an` | các dự án, mỗi dự án bao nhiêu sách xong / dở / chưa |
| `pdf2pdf du-an tao "Mạch máu" --nguon D:\Sach\MachMau` | tạo dự án (mã tự tạo) |
| `pdf2pdf du-an them "Mạch máu" E:\Them\a.pdf` | thêm thư mục (cả thư mục con) / file |
| `pdf2pdf du-an xem "Mạch máu"` | từng sách và tiến độ |
| `pdf2pdf du-an chay ["Mạch máu" …] [--tat-ca] [--tep <khóa>]` | dịch; không tên = các dự án F5 vừa chọn / đã đánh dấu / mở gần nhất |
| `pdf2pdf du-an cap-nhat ["Mạch máu" …] [--tat-ca] [--tep <khóa>] [--mo]` | rút bảng từ, thay thuật ngữ đã sửa và dựng lại sách, không gọi AI; `--mo` = chỉ mở bảng từ (sổ tay mục C2c) |
| `pdf2pdf giao-dien [thư mục | pdf]` | màn hình cài đặt của dự án chứa nó (không ghi = dự án mở lần trước) |

Sau mỗi lần chạy: `da-dich/thong-ke.json` trong từng dự án và `lan-chay-cuoi.json` cạnh `DICH-SACH.bat`.

## 3. Kho sách: thư mục làm việc của từng sách `kho/sach/<mã>/`

Mỗi sách có **một** thư mục tiến trình, đặt theo mã băm nội dung file PDF (16 ký tự = `doc` trong `nguon.json`),
không theo tên: đổi tên file, dời sang thư mục khác, kéo vào dự án khác → vẫn nhận ra, dịch tiếp chỗ cũ.
`sach.json` ghi tên lần cuối và các đường dẫn đã gặp.

| Lệnh | Việc |
|---|---|
| `pdf2pdf kho` | xem các kho, mỗi kho bao nhiêu sách |
| `pdf2pdf kho chuyen` | chuyển hết sách kiểu cũ ở `work/<tên>-<mã>/` vào kho (không chuyển thì chương trình tự chuyển từng sách khi dịch tới) |
| `pdf2pdf kho doi-cho D:\Kho-sach` | dời kho sang thư mục khác (trống / chưa có). Cùng ổ: tức thì; khác ổ: chép, kiểm đủ rồi mới xóa bản cũ |
| `pdf2pdf kho them phu E:\Kho-2 [--mac-dinh]` | thêm một kho (ví dụ kho mang từ máy khác); sách đã có được tìm ở mọi kho |
| `pdf2pdf kho mac-dinh phu` | sách mới vào kho `phu` |

Danh sách kho: `kho.toml` cạnh chương trình (chưa có = một kho `kho/`). `--thu-muc` (hay `thu_muc_lam_viec`)
khác `work` = một kho riêng ở thư mục đó (dùng khi thử). Các file chung của máy (`.ai-trong/`,
`han-muc-ngay.json`, `du-an-truoc.txt`) vẫn ở `work/`.

Trong một thư mục sách:

| File | Nội dung |
|---|---|
| `nguon.json` | mọi khối của mọi trang: `id`, `kind`, `text`, `rect` (khung pt), `size`, `lines`, `bold`, `align`, `cont`… **Đây là nơi "id lưu thông số"** — AI không bao giờ thấy những thứ này. |
| `ban-dich.json` | `{"58.3": {"t": "bản dịch", "m": "haiku", "g": true}}` — `g` = đã viết gọn một lần. Sửa tay được, rồi `dung`. |
| `tra-loi/lo-XXXXX-N.json` | câu trả lời thô của từng lần gọi (N = lần thử); `scan-XXXX.json` cho trang scan |
| `nguon-scan.json` | trang scan do AI đọc: mỗi khối id `<trang>.s<n>`, `bbox` (phần nghìn trang), `kind`, `size`, `lines`, `bold`, `sans`, `text` gốc. Bản dịch nằm trong `ban-dich.json` cùng id. Xoá một trang ở đây = đọc lại trang đó. |
| `ho-so-sach.json` | **hồ sơ sách**: kiểu chữ (phông + màu + cỡ) nào là chữ thường, tiêu đề cấp mấy, chú thích; cách chia cột hay gặp. Lập trong ~1 giây từ ~240 trang mẫu + mục lục (bookmark), AI xem vài trang mẫu để sửa (`ai_xem_mau`). Dùng khi tách chữ cả cuốn. Xoá file = lập lại (các trang sẽ được tách lại, bản dịch cũ vẫn dùng nếu chữ gốc không đổi). |
| `ho-so-ai.json`, `ho-so-anh/` | câu trả lời thô và ảnh các trang mẫu AI đã xem |
| `anh-scan/` | ảnh PNG 150 dpi của trang scan đã gửi cho AI |
| `nhat-ky.jsonl` | nhật ký, mỗi dòng một sự kiện |
| `xem/` | ảnh PNG của lệnh `xem` |
| `work/.ai-trong/<tên AI>/` | thư mục rỗng mỗi AI chạy trong đó (không có CLAUDE.md/AGENTS.md, không cài đặt dự án); Codex/Gemini/lệnh lưu `system-<băm>.md` ở đây |
| `work/han-muc-ngay.json` | số lần gọi hôm nay của từng AI (cho `moi_ngay`) |
| `work/du-an-truoc.txt` | file cài đặt của dự án dùng gần nhất (để chép sang dự án mới) |

---

## 4. Đọc nhật ký `nhat-ky.jsonl`

| `su_kien` | Khi nào | Trường đáng xem |
|---|---|---|
| `bat_dau` | đầu lượt dịch | `model`, `doan`, `ky_tu`, `lo` (số lần gọi) |
| `lo` | mỗi lần gọi xong | `ai` (AI nào dịch), `nhan`/`doan`, `gui_lai`, `in`, `cache_doc`, `cache_ghi`, `out`, `nghi` (token suy nghĩ, phải = 0), `ms` |
| `lech_so` | bản dịch vẫn lệch số sau khi gửi lại | `key`, `lech` (thiếu/thừa). **Đọc lại đoạn này.** |
| `bat_thuong` | câu trả lời vẫn lạ sau khi gửi lại: chữ của ngôn ngữ khác (`chu_la`, vd. "筋膜"), dài/ngắn bất thường (`qua_dai`/`qua_ngan`) | `key`, `loi` |
| `dich_lai_trang` | trang có ≥ 2 bản dịch cũ nằm nhầm khóa → dịch lại cả trang | `trang` |
| `bo_qua` | id không dịch được sau 3 lần | `keys` — trang đó giữ chữ gốc |
| `loi` | lỗi một lần gọi (sẽ thử lại) | `loi` |
| `het_han_muc` | Claude báo hết hạn mức / chưa đăng nhập | chạy lại sau |
| `lo_rut_gon`, `rut_gon` | lượt viết gọn | `truoc` → `sau` ký tự, `gioi_han` |
| `xoa_them` | quét thêm dòng chữ gốc sót | `trang`, `dong` |
| `tran_chu` | khối vẫn không vừa khi dựng | `trang`, `khoi`, `co_chu`/`co_goc` |
| `khong_doc_duoc` | AI báo không đọc được đoạn này; giữ nguyên chữ gốc | `key` |
| `thong_ke`, `ai_tong_ket`, `dung_pdf`, `ket_thuc` | tổng kết | token tổng, từng AI: số lần gọi / lỗi / giây trung bình / lý do ngừng, số trang, file kết quả |

---

## 5. Kiểm tra tự động (Rust, không tốn token)

1. **Đủ id**: id thiếu trong câu trả lời → gửi lại riêng (tối đa 2 lần).
2. **Số liệu**: so mọi số của bản gốc và bản dịch (`0.5` = `0,5`, `1,000` = `1.000`). Lệch → gửi lại kèm nhắc;
   vẫn lệch → giữ và ghi `lech_so`. Ví dụ thật: bắt được AI bỏ trích dẫn `[2]`.
3. **Vừa khung** (ý "ép đúng số ký tự"): Rust dàn thử từng khối. Khối nào cần **nhiều dòng hơn bản gốc**, phải
   thu nhỏ dưới 95 % cỡ gốc, hoặc tràn → gửi "viết gọn ≤ N ký tự" (N tính từ số dòng/cỡ chữ). Luật an toàn:
   chỉ đoạn dài (≥ 40 ký tự hoặc ≥ 2 dòng), cắt tối đa 25 %, **mỗi đoạn một lần**, không bao giờ đầu/chân
   trang, không chấp nhận bản ngắn hơn mà lệch số tệ hơn.
4. **Chữ đè chữ** — hai nguyên nhân đã sửa:
   - *Chữ gốc sót*: lớp chữ (hayro) và content stream (lopdf) do hai bộ đọc khác nhau, `snap` có thể bỏ sót
     dòng. `sweep` xóa thêm mọi dòng gốc có giữa chiều cao chữ nằm trong khung của một khối đã dịch (`xoa_them`).
   - *Đẩy khối xuống*: khi bản dịch dài hơn, `compose::flow` đẩy các khối bên dưới xuống. Trước đây nó không
     "thấy" chữ gốc được giữ lại (số trong bảng, nhãn hình) → đè lên. Nay mọi khối gốc được giữ là **vật cản**;
     và `flow` tính cả giãn ngang như lúc dàn thật (tiêu đề 1 dòng không còn bị tính thành 2 dòng).
5. **Bảng**: ô cùng cỡ gốc được thống nhất cỡ chữ từ 2 ô trở lên; ô có thể giãn sang phải tới cột kế.
6. **Câu trả lời lạ** (`bat_thuong`): bản dịch có chữ của hệ chữ khác (Trung, Nhật, Hàn, Kirin, Thái…) mà bản
   gốc và ngôn ngữ đích không dùng, hoặc dài hơn `2 × gốc + 30` / ngắn hơn 1/3 gốc (gốc ≥ 40 ký tự) → gửi lại
   kèm nhắc. Bản dịch **đã lưu** sai độ dài (AI trả lời nhầm khóa: "Trial" → nguyên một ô bảng khác) không được
   in và sẽ được dịch lại; trang có từ 2 chỗ như vậy được dịch lại **cả trang** (`dich_lai_trang`).
7. **Câu nối qua trang**: đoạn đầu trang bắt đầu bằng chữ thường mà đoạn cuối trang trước chưa hết câu → gửi
   kèm dấu `KEY+` để AI dịch hai nửa câu cho khớp nhau (như câu nối sang cột kế).
8. **Tách bố cục** (`pdftext`, `SOURCE_VERSION` 11): khoảng cách giữa các cột chỉ được giữ ở những vùng dọc có
   bằng chứng hai cột (không dòng nào cắt ngang). Bảng / hình rộng hết trang nằm giữa hai đoạn văn 2 cột không
   còn làm cả trang thành 1 cột, và chữ của hai cột không bị nối nhầm. Hàng ô bảng nhận ra cả khi chỉ có 2 ô;
   ô xuống dòng (thụt treo) được nối lại; dòng chữ số trong đoạn văn không bị tách thành ô. Đổi cách tách thì
   bản dịch cũ vẫn dùng lại theo băm chữ gốc; chỉ đoạn có chữ gốc đổi mới gửi AI.

Gỡ lỗi một trang: `ODT_DEBUG_PAGE=58 pdf2pdf dung "sach.pdf" --trang 58` in từng khối:
khung gốc, vị trí dàn, cỡ chữ/cỡ gốc, số dòng/số dòng gốc, tràn hay không.

---

## 6. Token — vì sao rẻ

Đo thật trên Claude Haiku (gói thuê bao, sách Dialysis Access Cases):

| Cấu hình | 2 trang (5.233 ký tự): token ra | thời gian |
|---|---|---|
| mặc định của CLI (có suy nghĩ, `--json-schema`) | 9.393 (6.703 là suy nghĩ) | 35 s |
| **pdf2pdf** (tắt suy nghĩ, JSON dạng chữ) | **3.091** (0 suy nghĩ) | **14,5 s** |

Bảng 3 trang, 94 ô: 11.060 → 3.253 token ra, 32,6 s → 13,7 s.

Cách làm:
- **Gọi độc lập, không giữ phiên.** Giữ một phiên chạy liên tục nghe có vẻ tiết kiệm nhưng *tốn hơn*: mỗi lượt
  mới phải mang theo toàn bộ các lô trước.
- **Prompt cache.** System prompt dài (~4k token: luật dịch, văn phong, ví dụ) giống hệt mọi lần → lần đầu ghi
  cache, các lần sau trong 1 giờ chỉ *đọc* cache (`cache_doc` trong nhật ký), rẻ hơn nhiều. Phần khung CLI
  ~1,2k token cũng nằm trong cache đó.
- **Tắt suy nghĩ** (`CLAUDE_CODE_DISABLE_THINKING=1`, `--effort low`, `alwaysThinkingEnabled:false`):
  dịch không cần suy luận ẩn; giảm ~65 % token ra.
- **Định dạng gọn**: `[58.3|612] chữ` thay cho JSON có khung, cỡ chữ… Chỉ id + loại + số ký tự.
- **Lô lớn** (~8.000 ký tự ≈ 2–3 trang) → phần khung cố định chỉ vài phần trăm.
- **Không tool, không MCP, không CLAUDE.md, không ngày giờ** trong prompt (ngày đổi mỗi ngày sẽ phá cache).

Ước tính cả cuốn 268 trang: ~46 lần gọi, ~260k token ra; 2 song song ≈ 10–15 phút.

---

## 7. Lỗi thường gặp

| Hiện tượng | Cách xử lý |
|---|---|
| `không tìm thấy Claude Code / Codex / Gemini` | cài + đăng nhập (mục 1), hoặc `--chuong-trinh <đường dẫn>` |
| `hết hạn mức` | chờ hạn mức hồi (gói Pro/Max tính theo cửa sổ vài giờ), chạy lại đúng lệnh |
| nhiều `lech_so` | đọc các đoạn đó trong `ban-dich.json`, sửa tay, `dung`; hoặc thử `--model sonnet` |
| trang giữ nguyên tiếng Anh | `bo_qua` trong nhật ký; trang scan: xem dòng `scan` (khối = 0 → AI không đọc được ảnh) |
| vài ô/đoạn tiếng Anh sau khi cập nhật | bộ tách mới cắt trang khác đi, id đó đổi chữ gốc → chạy lại `dich` để dịch phần đổi |
| tiêu đề cột bảng chưa dịch | bộ tách nhận nó là chữ trong hình → `--chu-trong-hinh` |
| còn chữ đè | `ODT_DEBUG_PAGE=<n> … dung` + ảnh `xem`; gửi trang đó kèm `nhat-ky.jsonl` |

---

## 8. Giới hạn hiện tại và lộ trình

**Giai đoạn 1 (đã xong):** Claude Code, tách/chia lô/kiểm số/viết gọn/quét chữ sót/vật cản, dựng PDF, nhật ký.

**Đã xong thêm:** Codex CLI và Gemini CLI (`--ai`); trang scan đọc bằng AI qua ảnh rồi dựng trang mới sạch
(trang trắng + hình gốc cắt từ scan + chữ dịch); bố cục: phông Tinos (cùng bề rộng Times), nhận chữ đậm/không
chân từ tên phông, tách dòng ngắt cứng (danh sách tên), đường kẻ (chân trang, bảng) thành vật cản, tách ô bảng
dính nhau, ô bảng chỉ giãn trong hàng của nó, tiêu đề không căn đều hai bên.

**Giai đoạn 2 — Bảng (việc lớn nhất còn lại).** Hiện bảng được tách thành từng ô rời bởi `pdftext`; có lúc hai
ô dính nhau ("Internal Jugular VeinNo"), tiêu đề cột bị nhận là chữ trong hình, ô hẹp phải thu nhỏ.
Thiết kế:
1. Module `table.rs`: gom ô thành bảng theo lưới (hàng = cùng đường chân chữ ±1,5 pt; cột = cụm toạ độ x
   trái), tách ô dính bằng khoảng cách glyph, kéo cả tiêu đề cột vào bảng.
2. Bề rộng mỗi cột = từ mép trái cột tới mép trái cột kế − khoảng đệm (không phải bề rộng chữ gốc).
3. Gửi bảng cho AI theo hàng (`[t1.r3.c2|N] …`) để có ngữ cảnh; ngân sách ký tự mỗi ô = bề rộng cột ÷ bề rộng
   ký tự trung bình ở cỡ gốc.
4. Một cỡ chữ cho cả bảng = cỡ lớn nhất mà **mọi** ô vừa cột; ô nào kéo cả bảng nhỏ dưới 90 % → viết gọn ô đó.
5. Căn đường chân chữ theo hàng gốc (hiện các cột có thể lệch nhau 1–2 pt).

**Giai đoạn 3:** chạy thử thật Gemini CLI; nghiêng; OCR thuần Rust làm phương án không cần AI cho trang scan.


---

## 9. File cài đặt và chạy nhiều AI song song

> Tra nhanh (báo lỗi gì → làm gì, mọi cài đặt, máy tự xử lý ra sao): [SO-TAY-TRA-CUU.md](SO-TAY-TRA-CUU.md).

### 9.0 Màn hình cài đặt (`pdf2pdf giao-dien <thư mục>`)

DICH-SACH.bat mở màn hình này trước khi dịch: tab, ô đánh dấu, danh sách chọn, ô nhập chữ; bấm chuột hoặc phím
(↑↓ chọn dòng, ←→ đổi giá trị / tăng giảm số, Space/Enter, Tab đổi tab, F5 dịch, F6 kiểm tra, Esc thoát). Mỗi
thay đổi **lưu ngay**: tài khoản vào `tai-khoan.toml`, phần còn lại vào `cau-hinh.toml` của sách (giữ nguyên
các dòng ghi chú). Mã thoát: 0 = dịch ngay, 3 = thoát.

- **Tài khoản dùng chung**: `tai-khoan.toml` cạnh `pdf2pdf.exe` (bản tải về) hoặc ở thư mục mã nguồn (bản tự
  dựng); biến `PDF2PDF_HOME` đổi chỗ này. Thư mục sách nào cũng dùng bảng này. Không lên git.
- **Thêm tài khoản** Claude/Codex/Gemini: tài khoản mặc định của máy đã có thì tài khoản mới tự có thư mục đăng
  nhập riêng `dang-nhap\<tên>` và máy mở cửa sổ đăng nhập (`CLAUDE_CONFIG_DIR` / `CODEX_HOME` /
  `GEMINI_CLI_HOME` trỏ vào đó). Trạng thái "đã đăng nhập" đọc từ file đăng nhập, tự cập nhật.
- **Model**: Claude/Gemini có danh sách sẵn; Codex lấy danh sách từ `models_cache.json` của chính Codex; luôn gõ
  được tên khác.
- **Khóa API** (loại api): nhập trong màn hình, ghi vào `khoa-api.env` (không hiện ra, không vào file cài đặt).
- **Sách này dùng tài khoản nào**: `[sach] tai_khoan = []` = các tài khoản đang bật chung; ghi tên = chỉ các tài
  khoản đó (kể cả đang tắt chung).
- File sách cũ có `[[ai]]`: lần đọc đầu tiên, các khối được chuyển sang `tai-khoan.toml` (trùng thư mục đăng
  nhập / dịch vụ thì bỏ qua) và trong file sách thành dòng ghi chú.

### 9.0b Màn hình lúc đang dịch (`pdf2pdf sach`)

Khi dịch, cửa sổ chuyển sang màn hình chạy (không còn hàng trăm dòng tiến độ): sách đang dịch + thanh tiến độ
(`Trang scan 409/600 (68%) · 14:20 · còn ~6:41`), bảng tài khoản AI (trạng thái, đang chạy / tối đa, số lần gọi,
lỗi, **Còn** = % hạn mức gói còn lại, **Vào mới** = token đọc thật, **Cache** = token đọc lại từ cache — rẻ hơn
nhiều, **Ra**), danh sách sách và nhật ký. Phím:

| Phím | Việc |
|---|---|
| `P` / Space | Tạm dừng / chạy tiếp: không gửi lượt mới, lượt đang chạy vẫn **chờ về và được lưu**. Thanh trên báo khi không còn lượt nào đang chạy (an toàn để đóng). |
| `S` | Dừng êm: chờ mọi lượt đang chạy về (lưu hết) rồi kết thúc. Bấm lại để hủy. |
| `Ctrl+C` / `Q` | Lần 1 = dừng êm; lần 2 = thoát ngay (mất các lượt đang chạy, phần đã về vẫn còn). |
| Bấm chuột vào sách `✓` / `↑` `↓` rồi `Enter` | Mở bản dịch đã xong bằng trình đọc PDF; việc dịch vẫn chạy. |
| `↑` `↓` rồi `X` | Bỏ / lấy lại một sách trong danh sách. Sách đang dịch: chờ lượt đang chạy về rồi sang sách sau (lần sau dịch tiếp chỗ dở). |
| `C` | Mở màn hình cài đặt ở cửa sổ mới. |

Sửa cài đặt khi đang dịch (cửa sổ `C`, hoặc DICH-SACH.bat mở thêm): file được đọc lại sau vài giây.
- Áp dụng **ngay**: bật / tắt tài khoản (bật lại một tài khoản đã ngừng vì hết hạn mức thì nó làm tiếp), đọc trang
  scan, dự phòng, số song song; "Đọc trang scan", "Viết gọn" của sách.
- Áp dụng **từ sách sau**: tài khoản mới thêm, danh sách sách (bỏ dấu một sách ở tab 4 = bỏ sách đó), các cài
  đặt khác của sách.
- Một thư mục chỉ chạy một lần một lúc (`da-dich/.dang-chay.json`); bấm dịch ở cửa sổ thứ hai chỉ báo là đang chạy.
- Không phải cửa sổ console (chuyển ra file): không có màn hình, một dòng tiến độ mỗi phút. `PDF2PDF_MAN_HINH=0`
  = tắt màn hình, dùng một dòng tiến độ ghi đè tại chỗ.

**Dịch gối đầu.** Khi AI rảnh (sách đang dựng PDF, đang chờ vài lượt cuối) mà máy còn sức (CPU và ~2 GB RAM trong
`phan_tram`), sách sau được dịch luôn. Sách mở trước luôn được AI phục vụ trước. Số sách mở cùng lúc tối đa:
`[may] sach_cung_luc` (mặc định 3; 1 = từng cuốn một). Hai dự án chọn tài khoản AI khác nhau thì không gối nhau.
Một sách chưa xong vì lý do riêng (ví dụ có trang scan mà không AI nào đọc scan) không làm dừng các sách khác.

**Tự chạy lại.** Hết lượt mà còn sách chưa xong thì máy tự chạy lại phần thiếu, cách làm tùy loại lỗi
(`[dich] tu_chay_lai`, mặc định có). **Khi xong**: `[may] khi_xong` = `khong` / `ngu` / `ngu_dong` / `tat`, phím `Z`
đổi cho riêng lần chạy. Bảng chi tiết: [SO-TAY-TRA-CUU.md](SO-TAY-TRA-CUU.md) mục C1, C3, D2.

### 9.1 File `cau-hinh.toml` — mỗi dự án một file

Một **dự án** = một thư mục sách. File cài đặt nằm ngay trong đó: `sach/cau-hinh.toml`. Mẫu có giải thích
từng dòng: [`cau-hinh.mau.toml`](../cau-hinh.mau.toml). File gồm 3 phần (tài khoản AI ở `tai-khoan.toml`):

| Phần | Nội dung |
|---|---|
| `[sach]` | file nào (`tep`), trang nào (`trang`), ngôn ngữ, chữ trong hình, trang scan, viết gọn, song ngữ, từ điển |
| `[may]` | `phan_tram` — cả máy (gồm chương trình chạy nền) được dùng tối đa bao nhiêu % CPU/RAM (mặc định **90**); khoảng cách khởi động; `sach_cung_luc` — dịch gối đầu |
| `[dich]` | cỡ lô, tự chia lô nhỏ khi ít trang, giới hạn giây, suy nghĩ, khuôn JSON |
| `tai-khoan.toml`: `[[ai]]` | mỗi khối một tài khoản AI: loại, model, song song, giới hạn/phút/ngày, dự phòng… (dùng chung) |

Mọi mục đều có mặc định: file rỗng = Claude, cả máy tối đa 90 %. Gõ sai tên mục → báo lỗi kèm **số dòng** (không bỏ qua
lặng lẽ). Notepad lưu UTF-8 có BOM cũng đọc được.

Lệnh:

```
pdf2pdf cau-hinh sach                       # xem tóm tắt (chưa có thì tạo từ mẫu)
pdf2pdf cau-hinh sach-2 --tu truoc          # dự án mới, chép cài đặt của dự án dùng gần nhất
pdf2pdf cau-hinh sach-2 --tu sach           # chép từ thư mục sách khác (hoặc một file .toml)
pdf2pdf kiem-tra sach                       # kiểm file + máy + gọi thử từng AI một câu (tốn rất ít)
pdf2pdf kiem-tra sach --khong-goi           # chỉ kiểm file, chương trình, khóa — không gọi AI
pdf2pdf sach sach                           # dịch mọi sách theo file cài đặt (DICH-SACH.bat gọi lệnh này)
pdf2pdf sach sach --thu                     # thử bố cục, không AI
pdf2pdf sach sach --chi-dung                # không AI: dựng PDF từ bản dịch đã lưu
pdf2pdf dich x.pdf --trang 1-5 --cau-hinh sach/cau-hinh.toml
```

`kiem-tra` in **PASS/FAIL** cho từng AI: tìm thấy chương trình chưa, có khóa chưa, gọi thử một tiêu đề + một câu
có liều thuốc và trích dẫn — kiểm đủ id, đã dịch, **không lệch số** — kèm số giây và token. AI nào nhanh nhất
được nêu tên.

### 9.2 Nhiều AI cùng dịch một cuốn

```
              ┌─ claude × 6 ─┐
lô 1..N  ──►  ├─ codex  × 4 ─┤  ──► ban-dich.json (mỗi id ghi AI đã dịch: "m")
(hàng đợi     ├─ groq   × 1 ─┤
 chung)       └─ gemini-api (dự phòng) ─┘
```

- Mọi AI đang bật lấy lô từ **một hàng đợi chung**: AI nhanh tự làm nhiều hơn, không cần chia trang bằng tay.
- **Tài khoản còn nhiều hạn mức làm nhiều hơn**: 5 phút một lần, máy hỏi hạn mức Claude / Codex (không tốn token);
  số song song tự động (`song_song = 0`) co giãn 0,34–1,5 lần theo phần còn lại, và lượt mới ưu tiên tài khoản còn
  nhiều. Ghi số cụ thể ở `song_song` thì số đó giữ nguyên. Hai mục đăng nhập cùng một tài khoản = chung một hạn mức
  (máy báo lúc bắt đầu).
- Mỗi AI có giới hạn riêng: `song_song`, `moi_phut`, `token_moi_phut`, `moi_ngay` (nhớ qua các lần chạy trong
  `work/han-muc-ngay.json`), `lo_toi_da` (lô to hơn được cắt, phần còn lại trả về hàng đợi).
- **Quá tải / gọi nhanh quá** (HTTP 429, "rate limit", "overloaded"): AI đó nghỉ 20 s, 40 s, 80 s… (tối đa 5 phút),
  lô trả về hàng đợi cho AI khác. Lần thứ 7 liên tiếp → ngừng AI đó.
- **Hết hạn mức** (usage limit, quota): `[dich] cho_han_muc = true` (mặc định) → AI đó **chờ tới giờ hạn mức hồi**
  rồi dịch tiếp, không ngừng. Giờ hồi: Claude hỏi thẳng hạn mức tài khoản (5 giờ / tuần, cùng số liệu `/usage`);
  Codex hỏi qua `codex app-server` (không được thì đọc nhật ký phiên Codex); còn lại đọc câu báo lỗi ("try again in 2h", "resets 3am",
  mốc giờ unix…); không rõ → thử lại sau `nghi_giay` giây (nếu > 0) hoặc `kiem_lai_phut` (mặc định 30) phút.
  `moi_ngay` hết → chờ sang ngày mới. Chưa đăng nhập / sai khóa → ngừng AI đó (chờ cũng vô ích).
  `cho_han_muc = false` → kiểu cũ: `nghi_giay = 0` ngừng AI đó; `nghi_giay = 60` nghỉ 60, 120, 240 s, lần thứ 4 thì ngừng.
- `pdf2pdf han-muc` (phím `h` ở màn hình cài đặt / menu): in % đã dùng và giờ hồi của mọi tài khoản Claude / Codex.
- **Lỗi thường** 4 lần liên tiếp (mạng rớt, sai model, chương trình hỏng) → AI đó nghỉ 1, 2, 4, 8, 16 phút, lô sang
  AI khác; sau 5 lần nghỉ mà lỗi thêm 4 lần → ngừng AI đó.
- `du_phong = true`: AI chỉ làm khi mọi AI chính đều đang nghỉ/ngừng — hợp với API miễn phí ít hạn mức.
- Chỉ dừng khi **mọi** AI đều ngừng; phần đã dịch luôn được lưu, chạy lại là làm tiếp.
- Trang scan chỉ gửi cho AI có `doc_scan = true` (cần model đọc được ảnh). Lượt viết gọn cũng chia cho mọi AI.
- `song_song = 0` = tự động: trần an toàn theo loại (claude 6, codex 4, gemini 3, api 1, lenh 2), không quá
  số tiến trình máy cho phép. Muốn đẩy hơn thì ghi số cụ thể.
- Khởi động **dần**: mỗi `gian_cach_khoi_dong_ms` (1,5 s) mới mở thêm một lần gọi, và giữa hai lần mở bất kỳ luôn
  cách ≥ 0,4 s — dịch vụ không thấy một loạt yêu cầu ập tới cùng lúc.

Chất lượng: system prompt, từ điển (`glossary/`) và bước thống nhất thuật ngữ khi dựng PDF giống nhau cho mọi AI,
nên văn phong khá đều. Model yếu (API miễn phí nhỏ) dịch kém hơn → để `du_phong = true` hoặc `song_song = 1`.
Bị lệch số vẫn được bắt và gửi lại như cũ (lần gửi lại có thể rơi vào AI khác).

**Nhiều tài khoản** (2 gói Claude, 3 tài khoản ChatGPT…): màn hình cài đặt, tab Tài khoản AI, `+ Thêm` (mục 9.0).
Mỗi tài khoản là một khối `[[ai]]` trong `tai-khoan.toml`, `ten` khác nhau, `tai_khoan` = thư mục đăng nhập riêng
(đường dẫn tương đối tính từ thư mục chương trình). Các khối cùng lấy lô từ hàng đợi chung nên tự chia đều; tài
khoản nào hết hạn mức thì ngừng riêng tài khoản đó, các tài khoản khác chạy tiếp. Đăng nhập bằng tay (cmd):

```
mkdir D:\tk\claude2 && set CLAUDE_CONFIG_DIR=D:\tk\claude2 && claude      (rồi gõ /login, chọn tài khoản 2)
mkdir D:\tk\codex2  && set CODEX_HOME=D:\tk\codex2 && codex login
```

pdf2pdf đặt `CLAUDE_CONFIG_DIR` / `CODEX_HOME` / `GEMINI_CLI_HOME` cho tiến trình con của khối đó. Thư mục chưa
có → `kiem-tra` báo lỗi kèm lệnh đăng nhập.

### 9.2b Hồ sơ sách (`[sach] ai_xem_mau`, `so_trang_mau`)

Mỗi cuốn sách có cách trình bày riêng (cỡ chữ tiêu đề, màu, 1–2–3 cột). Trước khi tách chữ, pdf2pdf lập
`ho-so-sach.json` cho cả cuốn, theo 3 lớp:
1. **Thống kê** mọi kiểu chữ trên ~240 trang rải đều (nhanh, không tốn token): kiểu nhiều chữ nhất = chữ thường;
   kiểu to hơn, ngắn, đứng riêng một dòng, xuất hiện ở nhiều trang = tiêu đề; cách chia cột hay gặp.
2. **Mục lục (bookmark)** của PDF: kiểu chữ trùng tên mục lục = tiêu đề, cấp theo mục lục (thắng thống kê).
3. **AI xem mẫu** (mặc định bật): gửi `so_trang_mau` ảnh trang (mặc định 10) kèm danh sách kiểu chữ, AI sửa vai trò
   kiểu nào thống kê đoán sai. Chỉ 1 lần gọi cho cả cuốn; lỗi thì bỏ qua, không thử lại. Không ghi đè mục lục.

Khi tách, hồ sơ quyết định tiêu đề / đoạn văn và giúp nhận ra trang 2 cột mà riêng trang đó không đủ dấu hiệu.
Sách in từng chương riêng (mỗi chương một bộ phông) thì kiểu chữ = màu + cỡ. Sách scan: hồ sơ rỗng, không gọi AI.

```toml
[sach]
ai_xem_mau = true   # false = chỉ thống kê + mục lục
so_trang_mau = 10   # 1–20 trang
```

### 9.2c Thể loại sách và ghi chú (`[sach] the_loai`, `ghi_chu`)

Thể loại quyết định vai của AI, văn phong, những gì phải giữ nguyên và câu mẫu. Cách trả JSON, mã đoạn, độ dài và
kiểm số liệu giống nhau ở mọi thể loại.

```powershell
pdf2pdf the-loai                                 # danh sách
pdf2pdf the-loai van-hoc                         # xem đúng lời dặn gửi cho AI
pdf2pdf the-loai van-hoc --tao "Kiếm hiệp"       # chép ra thể loại riêng để sửa
pdf2pdf dich sach.pdf --the-loai van-hoc --ghi-chu "Tom – Lan: cậu – tớ" --trang 1-5
```

- Thể loại riêng: `the-loai/<mã>.toml` cạnh chương trình. Trùng mã có sẵn = thay cái có sẵn; mục bỏ trống lấy
  của `tong-quat`.
- Bản dịch mỗi thể loại nằm riêng: `y-khoa` ở thư mục sách như trước, loại khác ở `the-loai-<mã>/` trong đó.
- Sửa file thể loại hoặc `ghi_chu` chỉ áp dụng cho đoạn **chưa dịch**.
- Từ điển mặc định: `y-khoa` → `glossary/*.tsv`; loại khác → `glossary/<mã>/*.tsv` (chưa có thì không dùng từ điển).
- Các lô được dịch song song nên AI không nhớ xưng hô từ chương trước: với truyện, hãy ghi vào `ghi_chu`.

### 9.3 Giới hạn sức máy (`[may] phan_tram`)

AI chạy trên mạng; trên máy mỗi lần gọi là một tiến trình CLI (Claude Code / Gemini CLI là chương trình Node,
vài trăm MB; Codex ~150 MB; API qua `curl` ~20 MB). Trước **mỗi** lần mở thêm, pdf2pdf đo RAM đang dùng + phần
vừa mở chưa kịp hiện, và tải CPU (cộng thêm ~1 luồng cho mỗi AI vừa mở); **cả máy** chạm `phan_tram` thì đợi.
`phan_tram` tính cả chương trình đang chạy nền: nền đã 30 %, đặt 90 → dịch chỉ dùng thêm 60 %.
Số tiến trình tối đa = số luồng CPU × `phan_tram`; tải nền được đo lại trước mỗi lần mở.
Luôn cho ít nhất một lần gọi chạy (không bao giờ kẹt). Dòng đầu khi chạy in con số đo được, ví dụ:
`Máy: 24 luồng CPU (nền đang dùng 30%), RAM 59.6 GB, nền đang dùng 24.6 GB. Cả máy tối đa 90% → phần cho dịch: CPU 60%, RAM 29.0 GB; tối đa 14 tiến trình AI cùng lúc.`

### 9.4 API (miễn phí hoặc trả tiền) — `loai = "api"`

Dịch vụ nói chuẩn OpenAI `POST <dia_chi>/chat/completions`: Groq, OpenRouter (model `…:free`), Gemini API
(`…/v1beta/openai`), Mistral, Cerebras, Ollama trên máy (`http://localhost:11434/v1`, không cần khóa)…

- **Khóa không bao giờ ghi trong `cau-hinh.toml`.** Mục `khoa` là *tên* khóa; giá trị lấy từ biến môi trường cùng
  tên, hoặc file `khoa-api.env` ở thư mục chương trình (đã có trong `.gitignore`):
  ```
  GROQ_API_KEY=gsk_...
  GEMINI_API_KEY=AIza...
  ```
- Khóa chuyển cho `curl` qua stdin (không nằm trên dòng lệnh, không ghi ra file); lỗi trả về được che `***`.
- API miễn phí hay giới hạn token/phút và lần gọi/ngày: đặt `token_moi_phut`, `moi_ngay`, `lo_toi_da` theo trang
  giới hạn của dịch vụ. Không có prompt cache → mỗi lần gọi mang ~4k token system prompt.
- `json = true` gửi `response_format: json_object`; dịch vụ không hỗ trợ thì đổi `false` (câu trả lời vẫn được
  đọc mềm dẻo).

### 9.5 AI chạy trên máy: llama.cpp

Miễn phí, không cần mạng, không hạn mức (chậm hơn và kém hơn Claude; hợp làm dự phòng hoặc sách ít quan trọng).

1. Tab 5 Mở nhanh → *Cài / cập nhật công cụ AI* → `4` (cài bằng `winget install ggml.llamacpp`).
2. Tab 1 → `+ Thêm` → *llama.cpp trên máy*. Model mặc định `ggml-org/gemma-3-4b-it-GGUF` (≈ 4 GB RAM); máy mạnh
   chọn `gemma-3-12b` (≈ 9 GB) hoặc `27b` (≈ 18 GB). Gõ đường dẫn một file `.gguf` có sẵn cũng được.
3. Bấm F5. Máy chủ chưa chạy thì chương trình **tự mở** `llama-server` trong một cửa sổ riêng (dòng *Tự mở máy chủ*,
   mục `khoi_dong` trong `tai-khoan.toml`; `{model}`, `{cong}` = cổng của *Địa chỉ API*), lần đầu tự tải model,
   chờ tới khi trả lời rồi mới dịch. Dịch xong cứ để cửa sổ đó (lần sau khỏi nạp lại) hoặc đóng đi.

```toml
[[ai]]
ten = "llama-cpp"
loai = "api"
dia_chi = "http://127.0.0.1:8080/v1"
model = "ggml-org/gemma-3-4b-it-GGUF"
khoa = ""
song_song = 1
lo_toi_da = 4000
khoi_dong = ["llama-server", "-hf", "{model}", "--port", "{cong}", "--host", "127.0.0.1", "-c", "16384", "-np", "1", "--jinja"]
```

### 9.6 Chỉ dịch file nhỏ

`[sach] toi_da_trang` / `toi_da_mb` (tab 4 Chọn sách; 0 = không giới hạn): file nhiều trang / nặng hơn bị bỏ qua
khi chạy `sach` (kể cả đã đánh dấu trong `tep`). File chỉ định thẳng trên dòng lệnh / kéo vào DICH-SACH.bat thì
luôn được dịch.

### 9.5 Chương trình bất kỳ — `loai = "lenh"`

Cho mọi công cụ AI có chế độ dòng lệnh "đọc yêu cầu từ stdin, in kết quả": `lenh = ["chương trình", "tham số"…]`.
Ký hiệu thay thế: `{he_thong}` (file lời dặn hệ thống; không dùng thì lời dặn được ghép đầu stdin), `{model}`,
`{anh}` (ảnh trang scan). Kết quả phải chứa JSON `{"id": "bản dịch"}`. Công cụ chỉ có giao diện đồ họa (không có
chế độ dòng lệnh) thì không gắn được. Gắn xong luôn chạy `kiem-tra` để xem nó PASS chưa.
