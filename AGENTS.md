# PDF2PDF Translator (pdf2pdf) — AGENTS.md

Dịch PDF y khoa bằng AI CLI chạy trên máy (Claude Code, Codex, Gemini CLI — `--ai`). **AI chỉ dịch chữ**
(và đọc chữ + vị trí trên trang scan).
Tách chữ, chia lô, kiểm tra, cache, nhật ký, dựng lại PDF: tất cả là Rust trên máy. Không giao diện web;
dòng lệnh là giao diện chính (khác với ODT). Tách biệt hoàn toàn với Open Document Translate (ODT).

## Ultra Lean
Làm đúng việc được giao, ít token nhất, không hy sinh độ đúng. Tìm symbol → sửa → kiểm → dừng. Chỉ đọc file
liên quan. Báo kết quả kiểm: PASS / FAIL / NOT RUN. Không bịa kết quả.

## Bất biến
1. Không ghi, in, log hay commit API key. Mặc định tiến trình con **bỏ** `ANTHROPIC_API_KEY`,
   `OPENAI_API_KEY`, `CODEX_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` (dùng gói thuê bao); chỉ giữ khi có
   `--dung-api-key`.
2. Giữ nguyên số liệu y khoa (số, đơn vị, liều, tên thuốc, trích dẫn). `check::number_diff` kiểm mọi câu
   trả lời; lượt viết gọn không được làm lệch số **tệ hơn** bản cũ.
3. System prompt (`system_prompt`) phải **giống hệt từng byte** giữa các lần gọi (để trúng prompt cache).
   Mọi thứ thay đổi theo lô (từ điển, ghi chú gửi lại, lệnh viết gọn) nằm trong tin nhắn người dùng.
   Đổi prompt → tăng `PROMPT_VERSION`.
4. Id là khóa của mọi thứ: `"<trang 1-based>.<id khối>"` (trang scan: `"<trang>.s<n>"`). Thông số khối
   (khung, cỡ chữ, số dòng, kiểu) ở `nguon.json` / `nguon-scan.json`; AI chỉ thấy `[KEY|KIND|N] chữ`.
   Mỗi bản dịch lưu băm chữ gốc (`s`): id đổi chữ gốc thì dịch lại, không in nhầm bản dịch cũ.
   Đổi cách tách (`extract`, `pdftext`) → tăng `SOURCE_VERSION`.
5. Văn bản cho người dùng bằng tiếng Việt; tên hàm, comment kỹ thuật bằng tiếng Anh.
6. Sách và kết quả ở `work/` (không commit). Không ghi vào dữ liệu của ODT.
7. Gọi CLI như một ống dịch: 1 lượt, không tool, không lưu phiên, tắt suy nghĩ, chạy trong thư mục rỗng.
   Claude: `--tools ""`, `--setting-sources ""`, `--strict-mcp-config`, `CLAUDE_CODE_DISABLE_THINKING=1`…
   Codex: `exec --json --ephemeral --ignore-user-config --ignore-rules -s read-only`,
   `model_instructions_file`, `features.shell_tool=false`. Gemini: `-p … --output-format json`,
   `GEMINI_SYSTEM_MD`. Không để AI tự đọc file hay gọi tool (ảnh scan được đính kèm, không phải AI tự mở).

## Bố cục
- `crates/base` — chép từ `odtranslate-core` 1.8.0 (pdftext, strip, compose, layout, render, terms,
  glossary, page, outline, scanpage, jsonfix, textlayer). Sửa riêng của dự án này đánh dấu `odt-agent:`
  trong comment (`grep -rn "odt-agent:" crates/base`).
- `crates/agent/src/main.rs` — lệnh `tach`, `dich`, `dung`, `xem`, `sach`, `cau-hinh`, `kiem-tra`; chia lô;
  lượt viết gọn; quét chữ sót.
- `crates/agent/src/config.rs` — `cau-hinh.toml` (mẫu: `cau-hinh.mau.toml`, nhúng vào chương trình); mỗi thư mục
  sách một file; khóa API chỉ theo tên (biến môi trường / `khoa-api.env`).
- `crates/agent/src/pool.rs` — nhiều AI ("làn") dịch song song từ một hàng đợi chung; giới hạn từng làn
  (song song, /phút, token/phút, /ngày, lô tối đa, dự phòng); quá tải → nghỉ ngắn, hết hạn mức → nghỉ/ngừng làn.
- `crates/agent/src/sys.rs` — đo CPU/RAM; `Gate` giữ mọi tiến trình AI trong `phan_tram` sức máy.
- `crates/agent/src/claude.rs` — `Agent`: gọi Claude / Codex / Gemini CLI, API kiểu OpenAI (qua `curl`, khóa đi
  qua stdin), chương trình bất kỳ (`lenh`); kèm ảnh; đọc token; phân loại lỗi (hết hạn mức / quá tải / thường).
- `crates/agent/src/scan.rs` — trang scan: ảnh → AI → khối có khung + bản dịch → `PageResult` dựng trang sạch.
- `crates/agent/src/check.rs` — kiểm số liệu.
- `docs/HUONG-DAN.md` — hướng dẫn từng bước, nhật ký, token, lộ trình; mục 9: file cài đặt, nhiều AI.
- `scripts/dich-sach.ps1` (DICH-SACH.bat) — tạo/chép file cài đặt, menu Enter/s/t, gọi `pdf2pdf sach`.
- `scripts/dang-github.ps1` (DANG-GITHUB.bat) — 1 click: tăng bản vá, commit `vX.Y.Z`, tag, push;
  `.github/workflows/release.yml` dựng zip Windows và đăng Release theo tag.

## Kiểm tra
- Mọi thay đổi: `cargo test` (nhanh, không gọi AI).
- File cài đặt / nhiều AI: `pdf2pdf kiem-tra <thư mục> --khong-goi`; `pdf2pdf sach <thư mục> --thu`.
- Bố cục (`compose`, `layout`, `strip`, `rebuild`, `sweep`, `candidates`): chạy
  `pdf2pdf dich <pdf> --trang <vài trang> --thu` rồi `pdf2pdf xem …` và **xem ảnh** `work/*/xem/*.png`.
  `ODT_DEBUG_PAGE=<n> pdf2pdf dung …` in khung gốc / khung dàn / cỡ chữ / số dòng từng khối.
- Không gọi AI thật trừ khi người dùng yêu cầu; khi gọi, dùng 1–3 trang và thư mục riêng (`--thu-muc work-codex`…).
