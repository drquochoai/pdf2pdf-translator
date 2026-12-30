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
3. System prompt (`theloai::Voice::system_prompt`) phải **giống hệt từng byte** giữa các lần gọi (để trúng prompt cache).
   Mọi thứ thay đổi theo lô (từ điển, ghi chú gửi lại, lệnh viết gọn) nằm trong tin nhắn người dùng.
   Đổi prompt → tăng `PROMPT_VERSION`. Prompt `y-khoa` có test băm: thêm thể loại không được làm đổi nó.
4. Id là khóa của mọi thứ: `"<trang 1-based>.<id khối>"` (trang scan: `"<trang>.s<n>"`). Thông số khối
   (khung, cỡ chữ, số dòng, kiểu) ở `nguon.json` / `nguon-scan.json`; AI chỉ thấy `[KEY|KIND|N] chữ`.
   Mỗi bản dịch lưu băm chữ gốc (`s`): id đổi chữ gốc thì dịch lại, không in nhầm bản dịch cũ.
   Đổi cách tách (`extract`, `pdftext`) → tăng `SOURCE_VERSION`.
5. Văn bản cho người dùng bằng tiếng Việt; tên hàm, comment kỹ thuật bằng tiếng Anh.
6. Sách và kết quả ở `work/` (không commit). Không ghi vào dữ liệu của ODT.
7. Gọi CLI như một ống dịch: 1 lượt, không tool, không lưu phiên, tắt suy nghĩ, chạy trong thư mục rỗng.
   Claude: `--tools ""`, `--setting-sources ""`, `--strict-mcp-config`, `CLAUDE_CODE_DISABLE_THINKING=1`…
   Codex: `exec --json --ephemeral --ignore-user-config --ignore-rules -s read-only`,
   `model_instructions_file`, `features.shell_tool=false`, `claude::CODEX_LEAN` + `model_catalog_json` (bỏ hết tool). Gemini: `-p … --output-format json`,
   `GEMINI_SYSTEM_MD`. Không để AI tự đọc file hay gọi tool (ảnh scan được đính kèm, không phải AI tự mở).

## Bố cục
- `crates/base` — chép từ `odtranslate-core` 1.8.0 (pdftext, strip, compose, layout, render, terms,
  glossary, page, outline, scanpage, jsonfix, textlayer). Sửa riêng của dự án này đánh dấu `odt-agent:`
  trong comment (`grep -rn "odt-agent:" crates/base`).
  `pdftext`: chữ cái lớn đầu đoạn (`join_drop_caps`), cột KEY POINTS bên lề (`side_column`), chữ chồng không gửi AI
  (`jumbled`), mục danh sách treo (`hang`, `bullet_color` → `compose::hung`). AI từ chối dịch → `main::refused`.
- `crates/agent/src/main.rs` — lệnh `tach`, `dich`, `dung`, `xem`, `sach`, `cau-hinh`, `kiem-tra`; chia lô;
  lượt viết gọn; quét chữ sót.
- `crates/agent/src/config.rs` — `cau-hinh.toml` (mẫu: `cau-hinh.mau.toml`, nhúng vào chương trình); mỗi thư mục
  sách một file. Tài khoản AI dùng chung cả máy: `tai-khoan.toml` (`Registry`) cạnh chương trình (`home_dir`);
  sách chọn bằng `[sach] tai_khoan`; `[[ai]]` cũ trong file sách tự chuyển sang khi `load`. Khóa API chỉ theo tên
  (biến môi trường / `khoa-api.env`).
- `crates/agent/src/ui.rs` — `giao-dien [thư mục|pdf]` (`main::project_for_ui`; không ghi = dự án mở lần trước):
  màn hình cài đặt của một dự án (ratatui, chuột + phím, 5 tab, thứ tự `TAB_ORDER`: 1 Tài khoản AI, 2 Dự án — danh sách + % (`duan::stats`), mở / tạo /
  xóa / đánh dấu chạy nối tiếp, nguồn (thêm = kéo thả / dán, không chép); `App::follow_runs` đếm lại khi đang dịch (5 giây), trang scan tính ở `Progress::units`, 100% chỉ khi mọi sách xong; F5 → `duan::plan_run` (`.chay.txt`, đọc
  một lần bởi `projects_to_run`); 3 Phiên,
  Phần cứng & Dịch, 4 Chọn sách — explorer: tìm, sắp xếp, giới hạn `toi_da_trang`/`toi_da_mb` (`main::over_limit`),
  5 Mở nhanh — hạn mức / cài đặt mở cửa sổ PowerShell riêng `-NoExit`), lưu
  ngay mỗi thay đổi (`toml_edit` giữ ghi chú), thêm tài khoản + mở cửa sổ đăng nhập, nhập khóa vào `khoa-api.env`.
  Sách = khóa `"<nhãn nguồn>/<đường dẫn con>"` (`App::paths` → file thật). Trạng thái từng PDF lấy từ tiến trình
  trong kho (`main::progress_of`, tìm theo băm); bản dịch: `da-dich` của dự án, rồi `da-dich` cạnh PDF; file trùng
  băm = `same_as`. Del sách / nguồn = bỏ khỏi dự án (file giữ nguyên); xóa dự án = vào Thùng rác.
- `crates/agent/src/duan.rs` — dự án: `<kho mặc định>/du-an/<da-xxxxxx>/` (`du-an.toml`, `cau-hinh.toml`,
  `da-dich/<nhóm>/`); nguồn = thư mục (cả thư mục con) / file ở đâu cũng được; `bo` = sách bỏ ra; `for_folder` biến
  thư mục sách kiểu cũ thành dự án (một lần). `pdf2pdf du-an [tao|them|xem|chay]`; `run_projects` chạy nhiều dự án
  một hàng đợi AI; sau lần chạy ghi `<home>/lan-chay-cuoi.json` (có `du_an` + `khoa` từng sách, cho menu của .bat).
- `crates/agent/src/hanmuc.rs` — hạn mức + giờ hồi: Claude (`/api/oauth/usage`, token OAuth đi qua stdin của curl),
  Codex (`codex app-server`, dự phòng `rate_limits` trong `sessions/*.jsonl`), đọc giờ hồi từ câu báo lỗi; `pdf2pdf han-muc`. `pool` dùng để
  chờ tới giờ hồi khi `cho_han_muc`.
- `crates/agent/src/kho.rs` — kho sách: tiến trình mỗi sách ở `<kho>/sach/<băm16>/` (theo nội dung, đổi tên / dời
  file vẫn nhận ra), `sach.json`, `.ma-bam.json` (`Hashes`), nhiều kho (`<home>/kho.toml`, `pdf2pdf kho`), dời kho,
  chuyển `work/<slug>-<hex6>` cũ (tự khi `Book::open`, hoặc `kho chuyen`). `thu_muc` = "work" → kho của máy; khác →
  thư mục đó là một kho riêng (test). Thiết kế dự án / đóng gói / dịch lại: `docs/THIET-KE-DU-AN.md`.
- `crates/agent/src/live.rs` — lần chạy đang diễn ra: `say!` (thay `eprintln!`; màn hình chạy → bảng nhật ký,
  console thường → xóa dòng tiến độ trước), dòng tiến độ ghi đè tại chỗ (`tick`), màn hình chạy ratatui trên stderr
  (`Ctx` = một sách đang làm: tiến độ, bỏ sách, token; luồng nào của sách nào: `enter` / `ctx`; P tạm dừng, S / Ctrl+C dừng êm, X bỏ sách, bấm sách ✓ / Enter mở đọc, C mở cài đặt), `Watcher` đọc lại cài đặt → `Pool::apply`, khóa
  `da-dich/.dang-chay.json`. `pool::run` chỉ xét `halt` / `paused` trước khi lấy việc: lượt đã gửi luôn được chờ về.
- `crates/agent/src/pool.rs` — nhiều AI ("làn") dịch song song từ một hàng đợi chung; giới hạn từng làn
  (song song, /phút, token/phút, /ngày, lô tối đa, dự phòng); `weigh` = chia việc theo hạn mức còn lại; nhiều sách
  chạy `run` cùng lúc, sách mở trước được trước, `hungry` → `main::run_projects` mở sách sau (`[may] sach_cung_luc`); quá tải → nghỉ ngắn, hết hạn mức → nghỉ/ngừng làn.
- `crates/agent/src/again.rs` — `Again::plan`: sau một vòng, sách nào tự chạy lại, chờ bao lâu, khi nào chịu thua (theo
  `pool::Health` + `Unfinished`); vòng lặp ở `main::run_projects` (`round_over`, `Pool::revive`). `after_run`: đếm ngược rồi
  `sys::power_down` (`AfterRun`, `[may] khi_xong`). **Thử luôn đặt `PDF2PDF_KHONG_TAT=1`** (không tắt máy thật);
  `PDF2PDF_DEM_NGUOC=<giây>` rút ngắn đếm ngược.
- `crates/agent/src/sys.rs` — đo CPU/RAM; `Gate` giữ mọi tiến trình AI trong `phan_tram` sức máy.
- `crates/agent/src/local.rs` — AI trên máy (llama.cpp): tài khoản `api` có `khoi_dong` → `Pool::build` tự mở
  `llama-server` (cửa sổ riêng, `-hf {model}` tự tải; `.gguf` có sẵn → `-m`) và chờ `GET /models` = 200.
- `crates/agent/src/claude.rs` — `Agent`: gọi Claude / Codex / Gemini CLI, API kiểu OpenAI (qua `curl`, khóa đi
  qua stdin), chương trình bất kỳ (`lenh`); kèm ảnh; đọc token; phân loại lỗi (hết hạn mức / quá tải / thường).
- `crates/agent/src/scan.rs` — trang scan: ảnh → AI → khối có khung + bản dịch → `PageResult` dựng trang sạch.
- `crates/agent/src/tep.rs` — file không phải PDF (SRT, VTT, TXT, MD; DOCX, PPTX, EPUB, HTML qua `word.rs`): cắt thành mảnh thô + đoạn (`Doc::parse`), ghép lại
  (`Doc::join`; không có bản dịch nào = y hệt file gốc từng byte, có test). Link / mã / thẻ → dấu `<1>` (`mask` / `unmask`,
  `broken`). `Book::light()`: `extract_light` tạo "trang" 50 đoạn nên hàng đợi, kho, tiến độ dùng chung với PDF; khóa
  `trang.n` theo thứ tự `passages()`, prompt ngắn `Voice::light_prompt`, `light_message`; câu trùng gửi một lần; `adopt_text`
  lấy lại bản dịch từ bản cũ của cùng đường dẫn; `bundle` gộp file nhỏ vào một lượt gọi (thư mục tạm `<kho>/goi/`).
  `light_message` đánh số `[1]`, AI trả lại dòng `[n] chữ` (không JSON: ít token ra; `claude::as_lines`, `by_key`).
  `GROUPS` = phím chọn theo loại file ở tab Chọn sách.
- `crates/agent/src/word.rs` — DOCX: zip + XML tự đọc / ghi (phần không dịch chép nguyên), mỗi `w:p` một đoạn;
  chữ khác kiểu / link = `<1>chữ</1>`, chú thích / công thức / tab = `<2>` (`Para::passage` → `build`).
  `Kind`: PPTX dùng chung `Para` (`a:p`, `slide`, `shrink` thu chữ khi dài hơn khung); EPUB, HTML ở `web.rs` (module con):
  nhóm chữ giữa hai thẻ khối = một đoạn, phần không dịch y hệt từng byte (có test).
- `crates/agent/src/bangtu.rs` — bảng từ `glossary[/<thể loại>]/bang-tu.tsv`, rút tại máy (`mine`, không AI) khi sách xong
  (`main::learn_terms`); sửa cột 1 → `Rules` thay chữ lúc dựng (`load_worded`), `ban-dich.json` giữ nguyên chữ của AI.
  `pdf2pdf du-an cap-nhat` = rút + dựng lại sách có thay đổi (`bang-tu.json` của sách nhớ lần dựng trước). `learn` không bao giờ sửa cột 1.
- `crates/agent/src/theloai.rs` — thể loại sách (`[sach] the_loai`, `ghi_chu`): `Voice` = prompt dịch / scan / viết gọn.
  Có sẵn: `y-khoa` (trong mã) + `crates/agent/the-loai/*.toml` (nhúng); của người dùng: `<home>/the-loai/*.toml`.
  Thể loại khác `y-khoa` giữ bản dịch riêng ở `<thư mục sách>/the-loai-<mã>/` (`Book::t`). `pdf2pdf the-loai`.
- `crates/agent/src/check.rs` — kiểm số liệu; cùng giá trị viết cách khác (`WORDS`, `unspaced`) không tính là lệch.
- `docs/HUONG-DAN.md` — hướng dẫn từng bước, nhật ký, token, lộ trình; mục 9: file cài đặt, nhiều AI.
- `docs/SO-TAY-TRA-CUU.md` — sổ tay tra cứu cho người dùng: báo gì → làm gì, mọi cài đặt + mặc định, cách máy tự xử lý.
  Đổi mặc định, giới hạn, thời gian nghỉ, số lần thử lại, phím hay câu báo → sửa file này cùng lúc.
- `scripts/dich-sach.ps1` (DICH-SACH.bat) — vòng: `pdf2pdf giao-dien` (0 = dịch, 3 = thoát) → `pdf2pdf du-an chay`
  → menu (r chạy lại, d dựng dở dang, s về màn hình cài đặt, q thoát).
  Trước đó gọi `scripts/cai-dat.ps1`: máy chưa có AI nào → hỏi cài (Claude + Git / Node + Codex / Gemini / llama.cpp).
  `.cargo/config.toml`: `crt-static` (máy mới không cần Visual C++ Redistributable).
  Lỗi của script / chương trình → `nhat-ky-loi.txt` cạnh `.bat` (cửa sổ không tự tắt). `PDF2PDF_THU=1` = chỉ thử script khởi động được
  (CI chạy trên gói zip đã giải nén: gói không có `crates/`).
- `scripts/dang-github.ps1` (DANG-GITHUB.bat) — 1 click: phiên bản mới = số nguyên lớn nhất đã có + 1 (1, 2, 3…;
  không dùng 0.0.x), commit "Phiên bản N", tag `vN`, push; `--version` in số chính;
  `.github/workflows/release.yml` dựng zip Windows và đăng Release theo tag.

## Kiểm tra
- Mọi thay đổi: `cargo test` (nhanh, không gọi AI).
- File cài đặt / nhiều AI: `pdf2pdf kiem-tra <thư mục> --khong-goi`; `pdf2pdf sach <thư mục> --thu`.
  Màn hình cài đặt: test `ui::tests` vẽ bằng `TestBackend`; đặt `PDF2PDF_HOME` = thư mục tạm để không đụng
  `tai-khoan.toml` thật.
- Bố cục (`compose`, `layout`, `strip`, `rebuild`, `sweep`, `candidates`): chạy
  `pdf2pdf dich <pdf> --trang <vài trang> --thu` rồi `pdf2pdf xem …` và **xem ảnh** `work/*/xem/*.png`.
  `ODT_DEBUG_PAGE=<n> pdf2pdf dung …` in khung gốc / khung dàn / cỡ chữ / số dòng từng khối.
- Không gọi AI thật trừ khi người dùng yêu cầu; khi gọi, dùng 1–3 trang và thư mục riêng (`--thu-muc work-codex`…).
