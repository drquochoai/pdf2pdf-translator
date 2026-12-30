//! PDF2PDF Translator (pdf2pdf): translate a PDF with a local AI CLI. The AI only translates
//! text; reading the PDF, batching, checks, cache, logs and rebuilding the
//! PDF all run here, in Rust.
//!
//! Flow: `tach` (text layer → items with exact boxes, saved by id) →
//! `dich` (batches of items → `claude -p` → translations saved by id) →
//! `dung` (rebuild the PDF from the saved translations; no AI).

#[macro_use]
mod live;
mod again;
mod bangtu;
mod check;
mod claude;
mod config;
mod hanmuc;
mod duan;
mod kho;
mod hoso;
mod local;
mod pool;
mod scan;
mod sys;
mod tep;
mod theloai;
mod ui;
mod word;

use anyhow::{anyhow, bail, Context, Result};
use clap::{Parser, Subcommand};
use odt_base::compose::{self, ComposeOptions};
use odt_base::glossary::{self, Glossary};
use odt_base::page::{self, Block, PageResult};
use odt_base::{pdftext, render, strip, terms};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use pool::{Lane, Pool, Step};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Bump when the system prompt or the item format changes: old answers stay
/// valid (they are keyed by id), this only goes into the log.
/// Retries of a batch (missing keys, odd answers, call errors) before its
/// passages wait for the next round.
const MAX_TRIES: u32 = 4;
/// Rounds over every passage still untranslated after the main pass.
const EXTRA_ROUNDS: usize = 2;
const PROMPT_VERSION: u32 = 2;

#[derive(Parser)]
#[command(name = "pdf2pdf", version = env!("CARGO_PKG_VERSION_MAJOR"), about = "Dịch PDF, Word (DOCX), PowerPoint (PPTX), EPUB, HTML, phụ đề (SRT, VTT), TXT, Markdown bằng AI CLI trên máy (Claude Code, Codex, Gemini CLI): AI chỉ dịch chữ, Rust làm mọi việc còn lại")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(clap::Args, Clone)]
struct Common {
    /// File gốc: PDF, DOCX, PPTX, EPUB, HTML, SRT, VTT, TXT hoặc MD.
    pdf: PathBuf,
    /// Trang (1-based), ví dụ "1-20,35". Bỏ trống = cả cuốn.
    #[arg(long)]
    trang: Option<String>,
    /// Thư mục làm việc (mỗi sách một thư mục con).
    #[arg(long, default_value = "work")]
    thu_muc: PathBuf,
    /// Ngôn ngữ đích.
    #[arg(long, default_value = "vi")]
    ngon_ngu: String,
    /// Dịch cả chữ trong hình (nhãn, chú thích nhỏ).
    #[arg(long)]
    chu_trong_hinh: bool,
    /// Thể loại sách: y-khoa (mặc định), van-hoc, luat, kinh-te… (danh sách: pdf2pdf the-loai).
    #[arg(long)]
    the_loai: Option<String>,
    /// Ghi chú riêng cho sách: xưng hô, tên nhân vật, cách viết mong muốn.
    #[arg(long, default_value = "")]
    ghi_chu: String,
}

impl Common {
    fn genre(&self) -> &str {
        self.the_loai.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(theloai::DEFAULT)
    }
    /// Page choices are for PDFs only: other files are always done whole.
    fn fit(&self) -> Common {
        let mut c = self.clone();
        if tep::Fmt::of(&c.pdf).is_some_and(|f| f != tep::Fmt::Pdf) {
            c.trang = None;
        }
        c
    }
    fn voice(&self) -> Result<theloai::Voice> {
        theloai::Voice::new(self.genre(), &self.ghi_chu)
    }
}

#[derive(Subcommand)]
enum DuAnCmd {
    /// Tạo dự án mới (id tự tạo).
    Tao {
        ten: String,
        /// Thư mục / file PDF nguồn (lặp lại được). File vẫn ở chỗ cũ.
        #[arg(long)]
        nguon: Vec<PathBuf>,
    },
    /// Thêm thư mục (cả thư mục con) hoặc file PDF vào dự án.
    Them { du_an: String, nguon: Vec<PathBuf> },
    /// Xem sách của một dự án và tiến độ từng cuốn.
    Xem { du_an: String },
    /// Dịch một hoặc nhiều dự án (một hàng đợi AI chung). Không tên = các dự án đã đánh dấu (tab Dự án), hoặc dự án mở gần nhất.
    Chay {
        du_an: Vec<String>,
        /// Mọi dự án.
        #[arg(long)]
        tat_ca: bool,
        /// Chỉ các sách này (khóa "nhóm/tên.pdf", tên file, hoặc đường dẫn). Lặp lại được.
        #[arg(long)]
        tep: Vec<String>,
        #[arg(long)]
        thu: bool,
        /// Không gọi AI: chỉ dựng PDF từ bản dịch đã lưu (sách chưa xong → .DO-DANG.pdf).
        #[arg(long)]
        chi_dung: bool,
    },
    /// Sau khi sửa bảng từ (glossary/…/bang-tu.tsv): thay chữ trong các sách đã dịch xong và dựng lại. Không gọi AI.
    CapNhat {
        du_an: Vec<String>,
        /// Mọi dự án.
        #[arg(long)]
        tat_ca: bool,
        /// Chỉ các sách này. Lặp lại được.
        #[arg(long)]
        tep: Vec<String>,
        /// Chỉ mở bảng từ bằng Notepad để sửa, chưa cập nhật sách.
        #[arg(long)]
        mo: bool,
    },
}

#[derive(Subcommand)]
enum KhoCmd {
    /// Chuyển các sách dịch dở ở thư mục làm việc kiểu cũ (work/<tên>-<mã>) vào kho.
    Chuyen {
        #[arg(default_value = "work")]
        thu_muc: PathBuf,
    },
    /// Dời một kho sang thư mục khác (trống hoặc chưa có). Cùng ổ đĩa: tức thì.
    DoiCho {
        /// Thư mục mới.
        den: PathBuf,
        /// Tên kho (mặc định: kho đang dùng cho sách mới).
        #[arg(long)]
        ten: Option<String>,
    },
    /// Thêm một kho (thư mục mới, hoặc kho mang từ máy khác / ổ khác).
    Them {
        ten: String,
        duong_dan: PathBuf,
        /// Dùng kho này cho sách mới.
        #[arg(long)]
        mac_dinh: bool,
    },
    /// Chọn kho cho sách mới.
    MacDinh { ten: String },
}

#[derive(Subcommand)]
enum Cmd {
    /// Lấy lại bản dịch AI đã gửi (trong tra-loi/) mà trước đây bị bỏ. Không gọi AI.
    LayLai {
        #[command(flatten)]
        c: Common,
    },
    /// Tách chữ, lưu theo id, báo số lô và token ước tính. Không gọi AI.
    Tach {
        #[command(flatten)]
        c: Common,
        #[arg(long, default_value_t = 8000)]
        lo: usize,
    },
    /// Dịch những id chưa có bản dịch, rồi dựng PDF. Chạy lại = dịch tiếp.
    Dich {
        #[command(flatten)]
        c: Common,
        /// AI dùng để dịch: claude, codex hoặc gemini (CLI đã cài và đăng nhập trên máy).
        #[arg(long, value_enum, default_value = "claude")]
        ai: claude::Ai,
        /// Model. Claude: haiku (mặc định), sonnet, opus. Codex/Gemini: bỏ trống = model mặc định của CLI.
        #[arg(long)]
        model: Option<String>,
        /// Số ký tự chữ gốc mỗi lần gọi (lớn = ít lần gọi, ít token khung).
        #[arg(long, default_value_t = 8000)]
        lo: usize,
        /// Số lần gọi chạy song song.
        #[arg(long, default_value_t = 2)]
        song_song: usize,
        /// Giây tối đa mỗi lần gọi.
        #[arg(long, default_value_t = 600)]
        gioi_han_giay: u64,
        /// File từ điển .tsv (lặp lại được). Mặc định: mọi .tsv trong ./glossary nếu có.
        #[arg(long)]
        tu_dien: Vec<PathBuf>,
        /// Đường dẫn chương trình AI (mặc định tự tìm; hoặc biến ODT_CLAUDE / ODT_CODEX / ODT_GEMINI).
        #[arg(long, alias = "claude")]
        chuong_trinh: Option<PathBuf>,
        /// Giữ biến API key (ANTHROPIC_/OPENAI_/GEMINI_API_KEY) cho tiến trình con: tính tiền API thay vì gói thuê bao.
        #[arg(long)]
        dung_api_key: bool,
        /// Thử không AI: bản dịch giả (chữ có dấu, dài hơn ~12%), lưu riêng trong thư mục work-thu. Để xem bố cục, không tốn token.
        #[arg(long)]
        thu: bool,
        /// Cho model suy nghĩ trước khi dịch (tốn thêm token ra, thường không cần).
        #[arg(long)]
        suy_nghi: bool,
        /// Bắt JSON đúng khuôn bằng --json-schema (chắc hơn, tốn thêm một lượt gọi tool).
        #[arg(long)]
        khuon_json: bool,
        /// Không gửi lại các đoạn không vừa khung để viết gọn.
        #[arg(long)]
        khong_rut_gon: bool,
        /// Chỉ dịch, không dựng PDF.
        #[arg(long)]
        khong_dung: bool,
        /// Bỏ qua trang scan (mặc định: gửi ảnh trang cho AI đọc chữ + vị trí + dịch, rồi dựng trang mới).
        #[arg(long)]
        khong_scan: bool,
        /// File cài đặt (cau-hinh.toml): dùng các AI, giới hạn máy, cỡ lô… trong đó thay cho --ai/--model/--song-song/--lo.
        #[arg(long)]
        cau_hinh: Option<PathBuf>,
    },
    /// Dịch mọi sách trong một thư mục theo file cài đặt của nó (cau-hinh.toml). DICH-SACH.bat gọi lệnh này.
    Sach {
        /// Thư mục sách (dự án).
        #[arg(default_value = "sach")]
        thu_muc_sach: PathBuf,
        /// File cài đặt khác (mặc định <thư mục sách>/cau-hinh.toml; chưa có thì tạo từ mẫu).
        #[arg(long)]
        cau_hinh: Option<PathBuf>,
        /// Chỉ các file này (thay cho `tep` trong file cài đặt). Lặp lại được.
        #[arg(long)]
        tep: Vec<String>,
        /// Thử không AI (bản dịch giả) để xem bố cục.
        #[arg(long)]
        thu: bool,
        /// Không gọi AI: chỉ dựng PDF từ bản dịch đã lưu (sách chưa xong → file .DO-DANG.pdf).
        #[arg(long)]
        chi_dung: bool,
    },
    /// Xem / tạo file cài đặt của một thư mục sách.
    CauHinh {
        #[arg(default_value = "sach")]
        thu_muc_sach: PathBuf,
        /// Chép từ: một file cau-hinh.toml, một thư mục sách khác, hoặc "truoc" (dự án dùng gần nhất). Bỏ trống = mẫu mặc định.
        #[arg(long)]
        tu: Option<PathBuf>,
        /// Ghi đè file đang có.
        #[arg(long)]
        ghi_de: bool,
    },
    /// Màn hình cài đặt (chuột / phím): dự án, tài khoản AI dùng chung, cài đặt, máy. Thoát: 0 = dịch ngay, 3 = thoát.
    /// Không ghi gì = mở dự án lần trước; một thư mục / file PDF = dự án chứa nó (chưa có thì tạo / thêm vào).
    GiaoDien {
        thu_muc_sach: Option<PathBuf>,
    },
    /// Kiểm tra file cài đặt, sức máy, và gọi thử từng AI đang bật một câu ngắn.
    KiemTra {
        #[arg(default_value = "sach")]
        thu_muc_sach: PathBuf,
        #[arg(long)]
        cau_hinh: Option<PathBuf>,
        /// Chỉ kiểm file + chương trình + khóa, không gọi AI.
        #[arg(long)]
        khong_goi: bool,
    },
    /// Hạn mức các tài khoản Claude / Codex: đã dùng bao nhiêu %, mấy giờ hồi lại. Không gọi AI.
    HanMuc,
    /// Thể loại sách (văn phong dịch). Không gõ gì = danh sách; gõ mã = xem lời dặn AI của thể loại đó. Không gọi AI.
    TheLoai {
        ma: Option<String>,
        /// Tạo thể loại riêng tên này, chép từ thể loại <mã> (mặc định tong-quat).
        #[arg(long)]
        tao: Option<String>,
        /// Ngôn ngữ đích khi xem lời dặn.
        #[arg(long, default_value = "vi")]
        ngon_ngu: String,
    },
    /// Dự án (bộ sách): tạo, thêm thư mục / file nguồn, xem tiến độ, chạy. Không gõ gì thêm = xem các dự án.
    DuAn {
        #[command(subcommand)]
        lenh: Option<DuAnCmd>,
    },
    /// Kho sách: nơi giữ tiến trình + bản dịch của mọi sách (theo mã băm file PDF). Không gõ gì thêm = xem các kho.
    Kho {
        #[command(subcommand)]
        lenh: Option<KhoCmd>,
    },
    /// Dựng lại PDF từ bản dịch đã lưu. Không gọi AI.
    Dung {
        #[command(flatten)]
        c: Common,
        #[arg(long)]
        tu_dien: Vec<PathBuf>,
        /// Song ngữ: thêm trang gốc trước mỗi trang dịch (phụ đề: câu gốc dưới câu dịch).
        #[arg(long)]
        song_ngu: bool,
        /// Có --trang: xuất cả cuốn (trang không chọn giữ bản gốc) thay vì chỉ các trang chọn.
        #[arg(long)]
        ca_cuon: bool,
    },
    /// Xuất ảnh PNG các trang của bản dịch (và bản gốc) để xem bằng mắt.
    Xem {
        #[command(flatten)]
        c: Common,
        #[arg(long, default_value_t = 1.5)]
        ti_le: f32,
    },
}

// ---------- saved state ----------

/// One page as read from the PDF: every parameter of every block, by id.
#[derive(Serialize, Deserialize, Clone)]
struct SrcPage {
    /// 1-based.
    page: usize,
    width: f32,
    height: f32,
    columns: usize,
    images: Vec<[f32; 4]>,
    blocks: Vec<pdftext::SrcBlock>,
}

/// Bump when what `extract` saves changes: an older `nguon.json` is read again.
const SOURCE_VERSION: u32 = 13;

#[derive(Serialize, Deserialize, Default)]
struct Source {
    #[serde(default)]
    v: u32,
    doc: String,
    file: String,
    total_pages: usize,
    pages: Vec<SrcPage>,
    /// 1-based pages without a text layer (scans): read by the AI from the
    /// picture with `dich --scan` (see `scan.rs`).
    no_text: Vec<usize>,
    /// Most of the body text is set in a sans-serif face.
    #[serde(default)]
    sans: bool,
    /// Glyphs seen in sans / serif faces (to decide `sans` over all pages).
    #[serde(default)]
    face_chars: [u64; 2],
    /// odt-agent: `Profile::key` of the book profile the pages were read with
    /// (another profile: the pages are read again).
    #[serde(default)]
    profile: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct Done {
    t: String,
    m: String,
    /// Already shortened once (never twice: it would cut into the meaning).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    g: bool,
    /// Hash of the source text it translates: an id whose text changed (a
    /// newer reader cut the page differently) is translated again instead of
    /// printing someone else's translation in its box.
    #[serde(default)]
    s: String,
}

fn src_hash(text: &str) -> String {
    blake3::hash(text.trim().as_bytes()).to_hex()[..10].to_string()
}

/// The saved translation of `key`, if it still belongs to `text` (and its
/// length fits it: an answer the AI filed under the wrong key is not printed,
/// it is translated again).
fn done_for<'a>(done: &'a BTreeMap<String, Done>, key: &str, text: &str) -> Option<&'a Done> {
    done.get(key).filter(|d| d.s == src_hash(text) && length_odd(text, &d.t).is_none())
}

/// Paths of one book's working folder.
struct Book {
    dir: PathBuf,
    /// Where this genre's translations are (`theloai::dir_in`).
    tdir: PathBuf,
    bytes: Arc<Vec<u8>>,
    doc: String,
    stem: String,
    fmt: tep::Fmt,
}

impl Book {
    /// Text, Markdown, subtitles: no pages, no boxes (`tep.rs`).
    fn light(&self) -> bool {
        self.fmt != tep::Fmt::Pdf
    }
    fn open(c: &Common) -> Result<Self> {
        let bytes = std::fs::read(&c.pdf).with_context(|| format!("đọc {}", c.pdf.display()))?;
        let Some(fmt) = tep::Fmt::of(&c.pdf).or_else(|| bytes.starts_with(b"%PDF").then_some(tep::Fmt::Pdf)) else {
            bail!("{} không phải loại file dịch được ({})", c.pdf.display(), tep::NAMES);
        };
        let doc = blake3::hash(&bytes).to_hex()[..16].to_string();
        let stem = c
            .pdf
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "sach".into());
        let dir = kho::store_for(&c.thu_muc).open(&doc, &c.pdf, bytes.len() as u64)?;
        let tdir = theloai::dir_in(&dir, &theloai::find(c.genre())?.id);
        claude::ensure_dir(&tdir)?;
        Ok(Self { dir, tdir, bytes: Arc::new(bytes), doc, stem, fmt })
    }
    /// A file about the book itself (source text, profile, log).
    fn p(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
    /// A file that depends on the genre (translations, answers, PDFs).
    fn t(&self, name: &str) -> PathBuf {
        self.tdir.join(name)
    }
}

fn slug(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let s = s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-");
    s.chars().take(40).collect()
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Append-only log, one JSON object a line (`nhat-ky.jsonl`).
struct Log(Mutex<std::fs::File>);

impl Log {
    fn open(path: &Path) -> Result<Self> {
        let f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self(Mutex::new(f)))
    }
    fn ev(&self, kind: &str, mut v: Value) {
        v["ts"] = json!(chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false));
        v["su_kien"] = json!(kind);
        if let Ok(mut f) = self.0.lock() {
            let _ = writeln!(f, "{v}");
        }
    }
}

fn parse_pages(spec: Option<&str>, total: usize) -> Result<Vec<usize>> {
    let Some(spec) = spec.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok((0..total).collect());
    };
    let mut out = Vec::new();
    for part in spec.split(',') {
        let part = part.trim();
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim().parse::<usize>()?, b.trim().parse::<usize>()?),
            None => {
                let n = part.parse::<usize>()?;
                (n, n)
            }
        };
        if a == 0 || b < a || b > total {
            bail!("trang không hợp lệ: {part} (sách có {total} trang)");
        }
        out.extend(a - 1..b);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// "1,3,5,10-20" from sorted 0-based pages.
fn pages_label(pages: &[usize]) -> String {
    let mut parts = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        let mut j = i;
        while j + 1 < pages.len() && pages[j + 1] == pages[j] + 1 {
            j += 1;
        }
        parts.push(if i == j { format!("{}", pages[i] + 1) } else { format!("{}-{}", pages[i] + 1, pages[j] + 1) });
        i = j + 1;
    }
    let s = parts.join(",");
    if s.len() <= 60 { s } else { format!("{}..{}({}-trang)", pages[0] + 1, pages[pages.len() - 1] + 1, pages.len()) }
}

/// Output PDF name. The whole book → `<stem>.<lang>.pdf`; a page selection gets
/// its own file so it never overwrites a finished full translation.
fn out_name(stem: &str, lang: &str, pages: &[usize], total: usize) -> String {
    if pages.is_empty() || pages.len() >= total {
        format!("{stem}.{lang}.pdf")
    } else {
        format!("{stem}.{lang}.trang-{}.pdf", pages_label(pages))
    }
}

// ---------- 1. extract ----------

/// AI check of the book profile: the pool and how many sample pages.
type ProfileAi<'a> = Option<(&'a Pool, usize, &'a Log)>;

/// The book profile (see `hoso.rs`): saved one, or built now; checked by the
/// AI when `ai` is given and it was not checked yet.
fn book_profile(book: &Book, total: usize, ai: ProfileAi) -> Result<odt_base::profile::Profile> {
    let (mut prof, built) = hoso::load_or_build(&book.bytes, &book.dir, &book.doc, total)?;
    if let (Some((pool, n, log)), None) = (ai, &prof.ai) {
        if !built {
            // The sample lines are not saved: measure again (about a second).
            let _ = std::fs::remove_file(book.p(hoso::FILE));
            prof = hoso::load_or_build(&book.bytes, &book.dir, &book.doc, total)?.0;
        }
        hoso::ai_check(&mut prof, book.bytes.clone(), &book.dir, pool, n, log);
        hoso::save(&prof, &book.dir)?;
        say!("{}", prof.describe());
    } else if built {
        say!("{}", prof.describe());
    }
    Ok(prof)
}

fn extract(book: &Book, c: &Common, pct: u32, ai: ProfileAi) -> Result<Source> {
    if book.light() {
        return extract_light(book, c);
    }
    let path = book.p("nguon.json");
    let total = render::page_count(&book.bytes)?;
    let prof = book_profile(book, total, ai)?;
    let key = prof.key();
    let saved: Option<Source> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if let Some(old) = saved.as_ref().filter(|s| s.doc == book.doc && s.v < SOURCE_VERSION) {
        // Kept until every page was read again (a page selection reads a few).
        let keep = book.p("nguon-cu.json");
        if !keep.exists() {
            write_atomic(&keep, &serde_json::to_vec(old)?)?;
        }
    }
    let mut src: Source = saved
        .filter(|s: &Source| s.doc == book.doc && s.v == SOURCE_VERSION && s.profile == key)
        .unwrap_or_else(|| Source {
            v: SOURCE_VERSION,
            doc: book.doc.clone(),
            file: c.pdf.display().to_string(),
            total_pages: total,
            profile: key.clone(),
            ..Default::default()
        });
    let have: HashSet<usize> = src
        .pages
        .iter()
        .map(|p| p.page)
        .chain(src.no_text.iter().copied())
        .collect();
    let want: Vec<usize> = parse_pages(c.trang.as_deref(), total)?
        .into_iter()
        .filter(|p| !have.contains(&(p + 1)))
        .collect();
    if !want.is_empty() {
        extract_pages(book, &want, total, pct, &mut src, &path, &prof)?;
        // Read and translated from its picture before (an older reader saw no
        // text here): that work stays, nothing is sent again.
        let read = scan::load(&book.t("nguon-scan.json"));
        let (keep, scans): (Vec<SrcPage>, Vec<SrcPage>) = std::mem::take(&mut src.pages).into_iter().partition(|p| !(want.contains(&(p.page - 1)) && read.contains_key(&p.page)));
        src.pages = keep;
        src.no_text.extend(scans.iter().map(|p| p.page));
    }
    src.pages.sort_by_key(|p| p.page);
    src.no_text.sort_unstable();
    src.sans = src.face_chars[0] > src.face_chars[1];
    write_atomic(&path, &serde_json::to_vec(&src)?)?;
    let keep = book.p("nguon-cu.json");
    if let Some(old) = std::fs::read(&keep).ok().and_then(|b| serde_json::from_slice::<Source>(&b).ok()) {
        let n = adopt_respaced(book, &old, &src)?;
        if n > 0 {
            say!("Dùng lại {n} bản dịch cũ (chữ gốc chỉ khác dấu cách).");
        }
        if src.pages.len() + src.no_text.len() >= total {
            let _ = std::fs::remove_file(&keep);
        }
    }
    let moved = adopt_moved(book, &src)?;
    if moved > 0 {
        say!("Dùng lại {moved} bản dịch cũ có chữ gốc y hệt (cùng trang, chỉ đổi số thứ tự khối).");
    }
    Ok(src)
}

/// The passages of a text, Markdown or subtitle file, as "pages" of a fixed
/// number of passages: everything after this works as for a PDF.
fn extract_light(book: &Book, c: &Common) -> Result<Source> {
    let ps = tep::Doc::parse(&book.bytes, book.fmt)?.passages();
    let pages: Vec<SrcPage> = ps.chunks(tep::PER_PAGE).enumerate().map(|(i, g)| light_page(i + 1, g.iter().map(|p| (p.kind, p.text.as_str())))).collect();
    let src = Source { v: SOURCE_VERSION, doc: book.doc.clone(), file: c.pdf.display().to_string(), total_pages: pages.len(), pages, ..Default::default() };
    write_atomic(&book.p("nguon.json"), &serde_json::to_vec(&src)?)?;
    let n = adopt_text(book, &src, c)?;
    if n > 0 {
        say!("Dùng lại {n} bản dịch có chữ gốc y hệt (bản trước của file này, hoặc câu lặp lại).");
    }
    Ok(src)
}

fn light_page<'a>(page: usize, ps: impl Iterator<Item = (&'a str, &'a str)>) -> SrcPage {
    let blocks = ps
        .enumerate()
        .map(|(i, (kind, text))| pdftext::SrcBlock {
            id: i + 1,
            kind: kind.to_string(),
            text: text.to_string(),
            rect: [0.0; 4],
            size: 0.0,
            leading: 0.0,
            lines: 1,
            bold: false,
            italic: false,
            align: String::new(),
            col: 0,
            translate: true,
            cont: false,
            rot: 0,
            sans: None,
            hang: 0.0,
            bullet_color: 0,
        })
        .collect();
    SrcPage { page, width: 0.0, height: 0.0, columns: 1, images: Vec::new(), blocks }
}

/// Passages of a light file without a translation take the one of the same
/// text: elsewhere in the file, or in an earlier version of it (another
/// content = another work folder, but opened from the same path).
fn adopt_text(book: &Book, src: &Source, c: &Common) -> Result<usize> {
    let mut done = load_done(book);
    let all: HashSet<usize> = src.pages.iter().map(|p| p.page).collect();
    let todo: Vec<Item> = items_of(src, &all, true).into_iter().filter(|i| done_for(&done, &i.key, &i.text).is_none()).collect();
    if todo.is_empty() {
        return Ok(0);
    }
    let mut known: HashMap<String, Done> = done.values().map(|d| (d.s.clone(), d.clone())).collect();
    let me = std::fs::canonicalize(&c.pdf).unwrap_or_else(|_| c.pdf.clone()).to_string_lossy().trim_start_matches(r"\\?\").to_string();
    for d in kho::store_for(&c.thu_muc).books() {
        if d == book.dir || !kho::read_meta(&d).is_some_and(|m| m.duong_dan.contains(&me)) {
            continue;
        }
        let Ok(b) = std::fs::read(theloai::dir_in(&d, c.genre()).join("ban-dich.json")) else { continue };
        for x in serde_json::from_slice::<BTreeMap<String, Done>>(&b).unwrap_or_default().into_values() {
            // Not the made-up answers of a trial run.
            if x.m != "thu" {
                known.entry(x.s.clone()).or_insert(x);
            }
        }
    }
    let mut n = 0;
    for i in todo {
        if let Some(d) = known.get(&src_hash(&i.text)).filter(|d| length_odd(&i.text, &d.t).is_none()) {
            done.insert(i.key, d.clone());
            n += 1;
        }
    }
    if n > 0 {
        write_atomic(&book.t("ban-dich.json"), &serde_json::to_vec(&done)?)?;
    }
    Ok(n)
}

/// A newer reader that only puts spaces elsewhere (`old` → `src`): the saved
/// translations stay good and get the hash of the new text.
fn adopt_respaced(book: &Book, old: &Source, src: &Source) -> Result<usize> {
    let mut done = load_done(book);
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let mut was: HashMap<(usize, String), Done> = HashMap::new();
    for pg in &old.pages {
        for b in &pg.blocks {
            if let Some(d) = done_for(&done, &format!("{}.{}", pg.page, b.id), &b.text) {
                was.entry((pg.page, bare(&b.text))).or_insert_with(|| d.clone());
            }
        }
    }
    let mut add: Vec<(String, Done)> = Vec::new();
    for pg in &src.pages {
        for b in &pg.blocks {
            let key = format!("{}.{}", pg.page, b.id);
            if done_for(&done, &key, &b.text).is_none() {
                if let Some(d) = was.get(&(pg.page, bare(&b.text))) {
                    add.push((key, Done { s: src_hash(&b.text), ..d.clone() }));
                }
            }
        }
    }
    let n = add.len();
    if n > 0 {
        done.extend(add);
        write_atomic(&book.t("ban-dich.json"), &serde_json::to_vec(&done)?)?;
    }
    Ok(n)
}

/// odt-agent: a newer reader can number a page's blocks differently (a page
/// now read as two columns): a header, a caption, a label keep their text
/// but get another id. Their saved translation is carried to the new id when
/// the source text is the same (same hash) on the same page, so only text that
/// really changed goes to the AI again.
fn adopt_moved(book: &Book, src: &Source) -> Result<usize> {
    let mut done = load_done(book);
    if done.is_empty() {
        return Ok(0);
    }
    let mut by_page: HashMap<usize, HashMap<String, String>> = HashMap::new();
    for (k, d) in &done {
        let Some(page) = k.split_once('.').and_then(|(p, _)| p.parse::<usize>().ok()) else { continue };
        if !d.s.is_empty() {
            by_page.entry(page).or_default().entry(d.s.clone()).or_insert_with(|| k.clone());
        }
    }
    let mut add: Vec<(String, Done)> = Vec::new();
    for pg in &src.pages {
        let Some(old) = by_page.get(&pg.page) else { continue };
        for b in &pg.blocks {
            let key = format!("{}.{}", pg.page, b.id);
            if done_for(&done, &key, &b.text).is_some() {
                continue;
            }
            if let Some(d) = old.get(&src_hash(&b.text)).and_then(|k| done.get(k)) {
                add.push((key, d.clone()));
            }
        }
    }
    let n = add.len();
    if n > 0 {
        done.extend(add);
        write_atomic(&book.t("ban-dich.json"), &serde_json::to_vec(&done)?)?;
    }
    Ok(n)
}

/// The text layer of `want` (0-based) into `src`: several threads, each parses
/// the PDF once and takes pages from a shared counter; progress is saved
/// every few hundred pages (a stop keeps what was read).
fn extract_pages(
    book: &Book,
    want: &[usize],
    total: usize,
    pct: u32,
    src: &mut Source,
    path: &Path,
    prof: &odt_base::profile::Profile,
) -> Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    // Each thread holds its own text-layer reader (a copy of the file plus
    // caches); stay inside the machine share like the AI processes do.
    let file_mb = (book.bytes.len() as u64 >> 20).max(1);
    // The limit is on the whole machine: subtract what the background uses.
    let (cpu_free, ram_free) = sys::headroom(pct, sys::cpu_busy(300).unwrap_or(0.0));
    let by_ram = ram_free.map(|r| r / (file_mb * 4 + 64)).unwrap_or(2) as usize;
    let by_cpu = ((sys::cores() as f32 * cpu_free / 100.0) as usize).max(1);
    let threads = by_cpu.min(by_ram).min(want.len().div_ceil(16)).clamp(1, 16);
    say!("Đọc cấu trúc PDF ({file_mb} MB, một lần)…");
    let analyzer = strip::Analyzer::new(&book.bytes);
    say!("Tách chữ {} trang bằng {threads} luồng…", want.len());
    live::phase("Đã tách (trang)", total);
    let next = AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Option<pdftext::PageLayout>, Option<Vec<strip::Run>>)>();
    std::thread::scope(|sc| -> Result<()> {
        for _ in 0..threads {
            let (tx, next, bytes, an) = (tx.clone(), &next, &book.bytes, analyzer.as_ref());
            sc.spawn(move || {
                let stop = std::cell::Cell::new(false);
                let pick = || if stop.get() { None } else { want.get(next.fetch_add(1, Ordering::Relaxed)).copied() };
                let ok = pdftext::read_each(bytes, pick, |p, g| {
                    let l = g.and_then(|g| pdftext::layout_with(&g, Some(prof)));
                    let runs = if l.is_some() { an.and_then(|a| a.runs(p)) } else { None };
                    stop.set(tx.send((p, l, runs)).is_err());
                });
                if !ok {
                    // Unreadable PDF: every page counts as without text.
                    while let Some(&p) = want.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let _ = tx.send((p, None, None));
                    }
                }
            });
        }
        drop(tx);
        let mut since_save = 0;
        for (p, l, runs) in rx {
            match l {
                Some(mut l) => {
                    if let Some(rs) = &runs {
                        font_style(&mut l.blocks, rs, &mut src.face_chars);
                    }
                    src.pages.push(SrcPage {
                        page: p + 1,
                        width: l.width,
                        height: l.height,
                        columns: l.columns,
                        images: l.images,
                        blocks: l.blocks,
                    })
                }
                None => src.no_text.push(p + 1),
            }
            since_save += 1;
            if since_save >= 300 {
                since_save = 0;
                write_atomic(path, &serde_json::to_vec(&*src)?)?;
            }
            live::tick(src.pages.len() + src.no_text.len());
        }
        live::phase_end(src.pages.len() + src.no_text.len());
        Ok(())
    })
}

/// Whether a run's line is inside a block's box: start of the baseline inside
/// it horizontally, middle of the x-height inside it vertically.
fn run_in(r: &strip::Run, b: &[f32; 4]) -> bool {
    let ymid = r.y - r.size * 0.35;
    r.x >= b[0] - 1.0 && r.x <= b[2] && ymid >= b[1] - 1.0 && ymid <= b[3] + 1.0
}

/// Weight of each block from the content stream's fonts (the text-layer
/// reader gets no weight from Type1 fonts: headings came out regular), and
/// the glyph count per face for the document's family.
fn font_style(blocks: &mut [pdftext::SrcBlock], runs: &[strip::Run], face: &mut [u64; 2]) {
    for b in blocks.iter_mut() {
        let (mut bold, mut sans, mut all) = (0u32, 0u32, 0u32);
        for r in runs.iter().filter(|r| r.visible && r.chars > 0 && run_in(r, &b.rect)) {
            all += r.chars;
            bold += r.bold as u32 * r.chars;
            sans += r.sans as u32 * r.chars;
            face[if r.sans { 0 } else { 1 }] += r.chars as u64;
        }
        if all > 0 {
            b.bold |= bold * 10 >= all * 7;
            b.sans = Some(sans * 2 > all);
        }
    }
}

/// What goes to the AI: one passage, keyed "page.id".
#[derive(Clone)]
struct Item {
    key: String,
    kind: String,
    text: String,
    cont: bool,
}

/// Writing system of a letter, for letters outside Latin/Greek; 0 = none.
fn script_of(ch: char) -> u8 {
    match ch as u32 {
        0x0400..=0x052F => 1, // Cyrillic
        0x0590..=0x05FF => 2, // Hebrew
        0x0600..=0x06FF | 0x0750..=0x077F => 3, // Arabic
        0x0900..=0x097F => 4, // Devanagari
        0x0E00..=0x0E7F => 5, // Thai
        0x3040..=0x30FF => 6, // Kana
        0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF => 7, // Han
        0xAC00..=0xD7AF | 0x1100..=0x11FF => 8, // Hangul
        _ => 0,
    }
}

/// Scripts a target language is written in (besides Latin).
fn target_scripts(lang: &str) -> &'static [u8] {
    match lang.split(['-', '_']).next().unwrap_or("") {
        "ru" | "uk" | "bg" | "sr" | "mk" | "be" | "kk" | "mn" => &[1],
        "he" | "yi" => &[2],
        "ar" | "fa" | "ur" => &[3],
        "hi" | "mr" | "ne" => &[4],
        "th" => &[5],
        "ja" => &[6, 7],
        "zh" => &[7],
        "ko" => &[8, 7],
        _ => &[],
    }
}

/// odt-agent: an answer that is not a translation of its passage: letters of
/// a script neither the source nor the target language uses (a model slipping
/// into Chinese: "筋膜"), or far longer than the source (text pulled in from
/// other keys, a comment). Sent again once with a note.
fn odd_answer(src: &str, t: &str, lang: &str) -> Option<&'static str> {
    let allowed = target_scripts(lang);
    let have: HashSet<u8> = src.chars().map(script_of).collect();
    if t.chars().map(script_of).any(|s| s != 0 && !have.contains(&s) && !allowed.contains(&s)) {
        return Some("chu_la");
    }
    if refused(src, t) {
        return Some("tu_choi");
    }
    length_odd(src, t)
}

/// odt-agent: the AI says it cannot read the passage instead of translating
/// it. Sent again, sooner or later one makes up a text (a paragraph on LDL
/// cholesterol in an article on dementia): the original stays as printed.
fn refused(src: &str, t: &str) -> bool {
    let (src, t) = (src.to_lowercase(), t.to_lowercase());
    const ABOUT: [&str; 8] = ["ocr", "translat", "character recognition", "garbled", "scrambled", "illegible", "unreadable", "legible"];
    const SAYS: [&str; 14] = [
        "lỗi ocr", "lỗi nhận dạng", "ký tự bị xáo trộn", "ký tự bị lỗi", "không thể dịch", "không dịch được",
        "bản quét rõ hơn", "cannot be translated", "cannot translate", "can't translate", "unable to translate",
        "ocr error", "garbled", "text is unreadable",
    ];
    !ABOUT.iter().any(|w| src.contains(w)) && SAYS.iter().any(|w| t.contains(w))
}

/// odt-agent: pages where two or more saved translations do not fit their
/// passage: the answers of a batch were filed under the wrong keys there, and
/// passages of the right length may be wrong too. The whole page is
/// translated again.
fn suspect_pages(src: &Source, done: &BTreeMap<String, Done>) -> HashSet<usize> {
    let mut out = HashSet::new();
    for p in &src.pages {
        let odd = p
            .blocks
            .iter()
            .filter(|b| {
                done.get(&format!("{}.{}", p.page, b.id))
                    .is_some_and(|d| d.s == src_hash(&b.text) && length_odd(&b.text, &d.t).is_some())
            })
            .count();
        if odd >= 2 {
            out.insert(p.page);
        }
    }
    out
}

/// odt-agent: a translation far longer or shorter than its passage: the
/// answer of another key ("Trial" → a whole table cell, a paragraph →
/// "thank you."). Measured only between Latin-like texts (Han needs fewer
/// letters).
fn length_odd(src: &str, t: &str) -> Option<&'static str> {
    if src.chars().chain(t.chars()).any(|c| script_of(c) != 0) {
        return None;
    }
    let (n, m) = (src.trim().chars().count(), t.trim().chars().count());
    if m > 2 * n + 30 {
        Some("qua_dai")
    } else if n >= 40 && m * 3 < n {
        Some("qua_ngan")
    } else {
        None
    }
}

/// Body text that may run on across a page break.
fn flowing(kind: &str) -> bool {
    matches!(kind, "paragraph" | "list_item")
}

fn ends_sentence(t: &str) -> bool {
    t.trim_end().ends_with(['.', ':', '?', '!', ';', '”', '"', ')'])
}

fn items_of(src: &Source, pages: &HashSet<usize>, figure: bool) -> Vec<Item> {
    let mut out = Vec::new();
    // (page, text) of the last flowing passage seen, for sentences cut by a page break.
    let mut last: Option<(usize, String)> = None;
    for p in src.pages.iter().filter(|p| pages.contains(&p.page)) {
        let mut first = true;
        for b in &p.blocks {
            if !b.translate || (b.kind == "figure_text" && !figure) || b.text.trim().is_empty() {
                continue;
            }
            let mut cont = b.cont;
            if flowing(&b.kind) {
                if first {
                    // The sentence ends on this page: "… the stent was" / "deployed in …".
                    cont |= last.as_ref().is_some_and(|(pg, t)| {
                        *pg + 1 == p.page && !ends_sentence(t)
                    }) && b.text.trim_start().chars().next().is_some_and(char::is_lowercase);
                    first = false;
                }
                last = Some((p.page, b.text.clone()));
            }
            out.push(Item {
                key: format!("{}.{}", p.page, b.id),
                kind: b.kind.clone(),
                text: b.text.clone(),
                cont,
            });
        }
    }
    out
}

fn batches(items: &[Item], max_chars: usize) -> Vec<Vec<Item>> {
    let mut out: Vec<Vec<Item>> = Vec::new();
    let mut cur: Vec<Item> = Vec::new();
    let mut n = 0;
    for it in items {
        let len = it.text.chars().count();
        if !cur.is_empty() && n + len > max_chars {
            out.push(std::mem::take(&mut cur));
            n = 0;
        }
        n += len;
        cur.push(it.clone());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn short_kind(k: &str) -> &str {
    match k {
        "paragraph" => "",
        "heading" => "h",
        "list_item" => "li",
        "caption" => "cap",
        "footnote" => "fn",
        "header_footer" => "hf",
        "figure_text" => "fig",
        "table_cell" => "td",
        other => other,
    }
}

/// The user message: changes every call (glossary hits, the passages).
fn user_message(items: &[Item], glossary_block: &str, note: &str) -> String {
    let mut s = String::new();
    if !glossary_block.is_empty() {
        s.push_str(glossary_block);
        s.push('\n');
    }
    if !note.is_empty() {
        s.push_str(note);
        s.push('\n');
    }
    s.push_str("ITEMS:\n");
    let mut page = "";
    for it in items {
        let p = it.key.split('.').next().unwrap_or("");
        if p != page {
            s.push_str(&format!("# page {p}\n"));
            page = p;
        }
        let k = short_kind(&it.kind);
        let plus = if it.cont { "+" } else { "" };
        let n = it.text.chars().count();
        let text = it.text.replace('\n', " ");
        if k.is_empty() {
            s.push_str(&format!("[{}{plus}|{n}] {text}\n", it.key));
        } else {
            s.push_str(&format!("[{}{plus}|{k}|{n}] {text}\n", it.key));
        }
    }
    s
}

/// The user message for light files: keys and text only.
fn light_message(items: &[Item], glossary_block: &str, note: &str) -> String {
    let mut s = String::new();
    for x in [glossary_block, note] {
        if !x.is_empty() {
            s.push_str(x);
            s.push('\n');
        }
    }
    if items.iter().any(|i| i.kind == "sub") {
        s.push_str("Subtitles: natural spoken lines, no longer than the source; translate sound tags like [laughter] too.\n");
    }
    // Numbers of this message, not the long keys: a few tokens less per
    // passage, in and out (`by_key` maps the answer back).
    for (i, it) in items.iter().enumerate() {
        s.push_str(&format!("[{}] {}\n", i + 1, it.text));
    }
    s
}

/// Answer to a `light_message`: message numbers → passage keys.
fn by_key(map: &serde_json::Map<String, Value>, items: &[Item]) -> serde_json::Map<String, Value> {
    items.iter().enumerate().filter_map(|(i, it)| Some((it.key.clone(), map.get(&(i + 1).to_string())?.clone()))).collect()
}

fn schema() -> Value {
    json!({"type": "object", "additionalProperties": {"type": "string"}})
}

/// The glossary files given, else every .tsv of the genre's own folder.
/// The user's glossary files, then the rows they edited in the term table.
fn load_glossary(paths: &[PathBuf], genre: &str, lang: &str) -> Result<Glossary> {
    let mut files: Vec<PathBuf> = paths.to_vec();
    if files.is_empty() {
        if let Ok(rd) = std::fs::read_dir(theloai::glossary_dir(genre)) {
            for e in rd.flatten() {
                if e.path().extension().is_some_and(|x| x == "tsv") && !bangtu::is_table(&e.path()) {
                    files.push(e.path());
                }
            }
        }
        files.sort();
    }
    let mut text = String::new();
    for f in &files {
        text.push_str(&std::fs::read_to_string(f).with_context(|| format!("đọc {}", f.display()))?);
        text.push('\n');
    }
    let mut g = Glossary::parse(&text);
    match bangtu::load(&bangtu::path_in(genre, lang)) {
        Ok(rows) => {
            g.merge(bangtu::as_glossary(&rows));
        }
        Err(e) => say!("Không đọc được bảng từ ({e:#}) — dịch không có nó."),
    }
    Ok(g)
}

/// What the term table did with a book (`bang-tu.json` next to its translations).
#[derive(Serialize, Deserialize, Default)]
struct TermState {
    /// Translations the terms were mined from.
    #[serde(default)]
    rut: String,
    /// Translations (with the user's wording) in the last full build.
    #[serde(default)]
    dung: String,
}

impl TermState {
    const FILE: &'static str = "bang-tu.json";
    fn load(book: &Book) -> Self {
        std::fs::read(book.t(Self::FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(&self, book: &Book) {
        let _ = write_atomic(&book.t(Self::FILE), &serde_json::to_vec(self).unwrap_or_default());
    }
}

fn done_hash(done: &BTreeMap<String, Done>) -> String {
    let mut h = blake3::Hasher::new();
    for (k, d) in done {
        for x in [k.as_str(), &d.s, &d.t] {
            h.update(x.as_bytes());
            h.update(b"\x1f");
        }
    }
    h.finalize().to_hex()[..16].to_string()
}

/// (key, source text) of every passage of a book, scanned pages too.
fn passages(book: &Book, src: &Source) -> Vec<(String, String)> {
    let text = src.pages.iter().flat_map(|p| p.blocks.iter().filter(|b| b.translate).map(move |b| (format!("{}.{}", p.page, b.id), b.text.clone())));
    let scans = scan::load(&book.t("nguon-scan.json"));
    text.chain(scans.into_values().flat_map(|p| p.blocks.into_iter().map(|b| (b.id, b.text)))).collect()
}

/// The saved translations with the wording of the user's term table, and how
/// many places changed. `ban-dich.json` itself keeps what the AI wrote.
fn load_worded(book: &Book, src: &Source, c: &Common) -> (BTreeMap<String, Done>, usize) {
    let mut done = load_done(book);
    let rows = bangtu::load(&bangtu::path_in(c.genre(), &c.ngon_ngu)).unwrap_or_else(|e| {
        say!("Không đọc được bảng từ ({e:#}) — dựng sách không có nó.");
        Vec::new()
    });
    let n = reword(&mut done, &passages(book, src), &bangtu::Rules::new(&rows));
    (done, n)
}

fn reword(done: &mut BTreeMap<String, Done>, passages: &[(String, String)], rules: &bangtu::Rules) -> usize {
    if rules.is_empty() {
        return 0;
    }
    let mut n = 0;
    for (key, text) in passages {
        let Some(t) = done_for(done, key, text).and_then(|d| rules.apply(text, &d.t)) else { continue };
        if length_odd(text, &t.0).is_none() {
            done.get_mut(key).unwrap().t = t.0;
            n += t.1;
        }
    }
    n
}

/// Mine the terms of a translated book into the table of its genre (no AI).
fn learn_terms(book: &Book, src: &Source, c: &Common, log: &Log) {
    let done = load_done(book);
    let mut st = TermState::load(book);
    let now = done_hash(&done);
    if done.is_empty() || st.rut == now {
        return;
    }
    let pairs: Vec<(String, String)> =
        passages(book, src).into_iter().filter_map(|(k, t)| done_for(&done, &k, &t).map(|d| d.t.clone()).map(|v| (t, v))).collect();
    let path = bangtu::path_in(c.genre(), &c.ngon_ngu);
    match bangtu::learn(&path, &c.ngon_ngu, bangtu::mine(&pairs)) {
        Ok((new, all)) => {
            st.rut = now;
            st.save(book);
            log.ev("bang_tu", json!({"moi": new, "tong": all, "file": path.display().to_string()}));
            if new > 0 {
                say!("Bảng từ: thêm {new} từ (tổng {all}) — {}", path.display());
            }
        }
        Err(e) => say!("Chưa ghi được bảng từ: {e:#}"),
    }
}

fn load_done(book: &Book) -> BTreeMap<String, Done> {
    std::fs::read(book.t("ban-dich.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

// ---------- 2. translate ----------

type Job = (usize, Vec<Item>, u32);

/// Batch size: with few batches the size shrinks so every parallel call of
/// every AI has work (never below 2500 characters).
fn batch_size(chars: usize, lo: usize, width: usize, auto: bool) -> usize {
    if auto && chars.div_ceil(lo.max(1)) < width {
        chars.div_ceil(width.max(1)).clamp(2500.min(lo), lo)
    } else {
        lo
    }
}

/// Runs `f` while its progress is shown (run screen, or one line redrawn
/// in place): `<what> done/total (pct) · đang chạy: claude 6 · codex 4 · 3:10 · còn ~12:00`.
fn with_progress<R>(what: &str, total: usize, done: &std::sync::atomic::AtomicUsize, _pool: &Pool, f: impl FnOnce() -> R) -> R {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    let book = live::ctx();
    // AI calls run for hours: keep Windows from sleeping meanwhile.
    let _awake = sys::KeepAwake::new();
    let stop = AtomicBool::new(false);
    live::phase(what, total);
    let r = std::thread::scope(|sc| {
        sc.spawn(|| {
            live::enter(book);
            while !stop.load(Relaxed) {
                live::tick(done.load(Relaxed).min(total));
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
        let r = f();
        stop.store(true, Relaxed);
        r
    });
    live::phase_end(done.load(Relaxed).min(total));
    r
}

/// An old answer still fits a passage: length in range, same numbers.
fn fits_passage(src: &str, t: &str) -> bool {
    let (n, m) = (src.trim().chars().count(), t.trim().chars().count());
    let len_ok = if n >= 20 { m * 5 >= n * 3 && m <= 2 * n + 10 } else { m <= 3 * n + 20 };
    // Kept as is ("A", a name, a reference) is a valid answer, as in the main pass.
    len_ok && !t.trim().is_empty() && check::number_diff(src, t).is_none()
}

/// odt-agent: translations the AI already sent but that were dropped (key
/// decorated as "391.4|h|22" before `clean_keys`, or a batch given up on)
/// are taken back from `tra-loi/` instead of paying for them again.
/// `nguon.json` is rewritten every run, so its date says nothing: a file is
/// trusted only if ≥ 90 % of its answers still fit the passages under their
/// ids today (after a new reader changed the ids, nearly none do). Newest
/// files first. Returns how many passages were filled.
fn recover_answers(book: &Book, src: &Source, figure: bool, done: &mut BTreeMap<String, Done>, lang: &str) -> usize {
    let Ok(rd) = std::fs::read_dir(book.t("tra-loi")) else { return 0 };
    let all: HashSet<usize> = src.pages.iter().map(|p| p.page).collect();
    let text: HashMap<String, String> = items_of(src, &all, figure).into_iter().map(|i| (i.key, i.text)).collect();
    if !text.keys().any(|k| done_for(done, k, &text[k]).is_none()) {
        return 0;
    }
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("lo-"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut n = 0;
    for (_, f) in files {
        let Some(m) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue };
        let Value::Object(m) = m else { continue };
        let m = claude::clean_keys(m);
        let answers: Vec<(&String, &str)> = m.iter().filter_map(|(k, v)| Some((k, v.as_str()?.trim()))).filter(|(_, v)| !v.is_empty()).collect();
        if answers.len() < 3 {
            continue;
        }
        let good = answers.iter().filter(|(k, v)| text.get(*k).is_some_and(|s| fits_passage(s, v))).count();
        if good * 10 < answers.len() * 9 {
            continue;
        }
        // lo-00060-0-claude-59.json → "claude"
        let name = f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let model = name.split('-').nth(3).unwrap_or("?").to_string();
        for (k, v) in answers {
            let Some(s) = text.get(k) else { continue };
            if done_for(done, k, s).is_some() || !fits_passage(s, v) || odd_answer(s, v, lang).is_some() {
                continue;
            }
            done.insert(k.clone(), Done { t: v.to_string(), m: format!("{model} (lấy lại)"), g: false, s: src_hash(s) });
            n += 1;
        }
    }
    n
}

fn translate(
    book: &Book,
    src: &Source,
    pages: &HashSet<usize>,
    c: &Common,
    cfg: &config::Config,
    pool: Option<&Pool>,
    gl: &Glossary,
    log: &Arc<Log>,
) -> Result<bool> {
    live::ctx().set_read();
    let mut done = load_done(book);
    let back = recover_answers(book, src, c.chu_trong_hinh, &mut done, &c.ngon_ngu);
    if back > 0 {
        write_atomic(&book.t("ban-dich.json"), &serde_json::to_vec(&done)?)?;
        say!("Lấy lại {back} bản dịch AI đã gửi trước đây (không tốn token).");
        log.ev("lay_lai", json!({"doan": back}));
    }
    let suspect = suspect_pages(src, &done);
    if !suspect.is_empty() {
        let mut v: Vec<&usize> = suspect.iter().collect();
        v.sort();
        say!("Dịch lại {} trang có bản dịch lệch chỗ (câu trả lời nằm nhầm khóa).", v.len());
        log.ev("dich_lai_trang", json!({"trang": v}));
    }
    let todo: Vec<Item> = items_of(src, pages, c.chu_trong_hinh)
        .into_iter()
        .filter(|i| {
            done_for(&done, &i.key, &i.text).is_none()
                || i.key.split('.').next().and_then(|p| p.parse().ok()).is_some_and(|p: usize| suspect.contains(&p))
        })
        .collect();
    // The same text in several places of a light file is sent once.
    let light = book.light();
    let twins = if light {
        tep::twins(items_of(src, pages, c.chu_trong_hinh).into_iter().map(|i| (i.key, src_hash(&i.text))))
    } else {
        HashMap::new()
    };
    let mut todo = todo;
    if light {
        let mut seen = HashSet::new();
        todo.retain(|i| seen.insert(src_hash(&i.text)));
    }
    let save = |d: &mut BTreeMap<String, Done>, it: &Item, x: Done| {
        for k in twins.get(&x.s).into_iter().flatten().filter(|k| **k != it.key) {
            d.insert(k.clone(), x.clone());
        }
        d.insert(it.key.clone(), x);
    };
    let message = |items: &[Item], g: &str, note: &str| if light { light_message(items, g, note) } else { user_message(items, g, note) };
    if todo.is_empty() {
        say!("Mọi đoạn đã có bản dịch.");
        return Ok(true);
    }
    let chars: usize = todo.iter().map(|i| i.text.chars().count()).sum();
    let width = pool.map(|p| p.width(false)).unwrap_or(1);
    let lo = batch_size(chars, cfg.dich.lo, width, cfg.dich.lo_tu_dong && !light);
    let bs = batches(&todo, lo);
    let total = todo.len();
    say!("Cần dịch {total} đoạn, {chars} ký tự, {} lô ~{lo} ký tự (tối đa {width} lần gọi cùng lúc).", bs.len());
    let names: Vec<String> = pool.map(|p| p.lanes().iter().map(|l| l.agent.label()).collect()).unwrap_or_default();
    log.ev("bat_dau", json!({"ai": names, "doan": total, "ky_tu": chars, "lo": bs.len(), "co_lo": lo,
        "song_song": width, "prompt_v": PROMPT_VERSION, "the_loai": c.genre(), "thu": pool.is_none()}));
    let done_path = book.t("ban-dich.json");
    let Some(pool) = pool else {
        // Layout test: fake translations, no AI.
        let mut d = done;
        for b in &bs {
            let mut map = claude::mock(&message(b, "", ""));
            if light {
                map = by_key(&map, b);
            }
            for it in b {
                if let Some(t) = map.get(&it.key).and_then(|v| v.as_str()) {
                    save(&mut d, it, Done { t: t.to_string(), m: "thu".into(), g: false, s: src_hash(&it.text) });
                }
            }
        }
        write_atomic(&done_path, &serde_json::to_vec(&d)?)?;
        return Ok(true);
    };
    let voice = c.voice()?;
    let system = if light { voice.light_prompt(&c.ngon_ngu) } else { voice.system_prompt(&c.ngon_ngu) };
    let schema = if light { Value::Null } else { schema() };
    let gidx = gl.index();
    let raw_dir = book.t("tra-loi");
    claude::ensure_dir(&raw_dir)?;
    let done = Mutex::new(done);
    let totals = Mutex::new([0u64; 5]);
    let got_all = std::sync::atomic::AtomicUsize::new(0);
    let seq = std::sync::atomic::AtomicUsize::new(0);
    let work = |lane: &Lane, (no, mut items, tries): Job| -> Step<Job> {
        use std::sync::atomic::Ordering::Relaxed;
        let orig = items.clone();
        // A lane with a smaller batch limit takes the first part only.
        let mut back: Vec<Job> = Vec::new();
        if lane.max_chars > 0 {
            let mut n = 0;
            if let Some(cut) = items.iter().enumerate().position(|(i, it)| {
                n += it.text.chars().count();
                i > 0 && n > lane.max_chars
            }) {
                back.push((no, items.split_off(cut), tries));
            }
        }
        let joined: String = items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>().join("\n");
        let gblock = glossary::prompt_block(gl, &gidx.find_in(&joined), 80);
        let note = if tries > 0 {
            "Some keys were missing, changed numbers, ran far too long or used another script last time: translate EVERY key \
below into the target language only, numbers exactly as in the source, about as long as the source."
        } else {
            ""
        };
        let user = message(&items, &gblock, note);
        let r = match lane.agent.translate(&system, &user, &schema) {
            Ok(mut r) => {
                if light {
                    r.map = by_key(&r.map, &items);
                }
                r
            }
            Err(e) => {
                log.ev("loi", json!({"ai": lane.name, "lo": no, "lan": tries, "loi": e.to_string()}));
                let again = (tries < MAX_TRIES).then(|| (no, orig.clone(), tries + 1));
                if again.is_none() && matches!(e, claude::CallError::Other(_)) {
                    log.ev("bo_qua", json!({"lo": no, "keys": orig.iter().map(|i| &i.key).collect::<Vec<_>>()}));
                }
                return Step::from_err(e, (no, orig, tries), again);
            }
        };
        lane.used_reply(&r);
        let k = seq.fetch_add(1, Relaxed);
        let _ = std::fs::write(raw_dir.join(format!("lo-{no:05}-{tries}-{}-{k}.json", lane.name)),
            serde_json::to_vec_pretty(&r.map).unwrap_or_default());
        let model = lane.agent.label();
        let mut retry: Vec<Item> = Vec::new();
        let mut bad_numbers = Vec::new();
        let mut odd = Vec::new();
        let mut unread = Vec::new();
        let mut got = 0;
        {
            let mut d = done.lock().unwrap();
            for it in &items {
                let t = r.map.get(&it.key).and_then(|v| v.as_str()).map(str::trim).unwrap_or("");
                if t.is_empty() {
                    retry.push(it.clone());
                    continue;
                }
                if refused(&it.text, t) {
                    unread.push(json!({"key": it.key, "tra_loi": t, "ai": lane.name}));
                    save(&mut d, it, Done { t: it.text.clone(), m: model.clone(), g: true, s: src_hash(&it.text) });
                    got += 1;
                    continue;
                }
                let lost = || if light { tep::broken(&it.kind, &it.text, t) } else { None };
                if let Some(why) = odd_answer(&it.text, t, &c.ngon_ngu).or_else(lost) {
                    if tries < 2 {
                        retry.push(it.clone());
                        continue;
                    }
                    odd.push(json!({"key": it.key, "loi": why, "ai": lane.name}));
                }
                if let Some(diff) = check::number_diff(&it.text, t) {
                    if tries == 0 {
                        retry.push(it.clone());
                        continue;
                    }
                    // Second answer still differs: keep it, report it.
                    bad_numbers.push(json!({"key": it.key, "lech": diff, "ai": lane.name}));
                }
                save(&mut d, it, Done { t: t.to_string(), m: model.clone(), g: false, s: src_hash(&it.text) });
                got += 1;
            }
            let _ = write_atomic(&done_path, &serde_json::to_vec(&*d).unwrap_or_default());
        }
        {
            let mut t = totals.lock().unwrap();
            t[0] += r.input_tokens; t[1] += r.cache_read; t[2] += r.cache_write;
            t[3] += r.output_tokens; t[4] += (r.cost_usd * 1e6) as u64;
        }
        log.ev("lo", json!({"ai": lane.name, "lo": no, "lan": tries, "doan": items.len(), "nhan": got,
            "gui_lai": retry.len(), "in": r.input_tokens, "cache_doc": r.cache_read,
            "cache_ghi": r.cache_write, "out": r.output_tokens, "nghi": r.thinking_tokens, "luot": r.turns, "usd": r.cost_usd, "ms": r.ms}));
        for b in &bad_numbers {
            log.ev("lech_so", b.clone());
        }
        for b in &odd {
            log.ev("bat_thuong", b.clone());
        }
        for b in &unread {
            log.ev("khong_doc_duoc", b.clone());
            say!("Đoạn {}: AI báo không đọc được, giữ nguyên bản gốc.", b["key"].as_str().unwrap_or(""));
        }
        if !retry.is_empty() {
            if tries < MAX_TRIES {
                // Smaller pieces on a retry: long answers are where keys go missing.
                if tries >= 1 && retry.len() > 1 {
                    let tail = retry.split_off(retry.len() / 2);
                    back.push((no, tail, tries + 1));
                }
                back.push((no, retry, tries + 1));
            } else {
                log.ev("bo_qua", json!({"lo": no, "keys": retry.iter().map(|i| &i.key).collect::<Vec<_>>()}));
            }
        }
        got_all.fetch_add(got, Relaxed);
        Step::Ok(back)
    };
    let jobs: Vec<Job> = bs.into_iter().enumerate().map(|(i, b)| (i, b, 0)).collect();
    let mut ran = with_progress("Đã dịch (đoạn)", total, &got_all, pool, || pool.run(jobs, false, &work));
    // Passages still without a translation (dropped after every try, or a
    // batch that kept failing) go round again instead of staying in English.
    let missing = |done: &Mutex<BTreeMap<String, Done>>| -> Vec<Item> {
        let d = done.lock().unwrap();
        todo.iter().filter(|i| done_for(&d, &i.key, &i.text).is_none()).cloned().collect()
    };
    let mut left = missing(&done);
    for round in 1..=EXTRA_ROUNDS {
        if left.is_empty() || !ran {
            break;
        }
        say!("\nCòn {} đoạn chưa có bản dịch — dịch lại (vòng {round}/{EXTRA_ROUNDS}).", left.len());
        log.ev("dich_bu", json!({"vong": round, "doan": left.len()}));
        let small = (lo / 2).max(2000);
        let jobs: Vec<Job> = batches(&left, small).into_iter().enumerate().map(|(i, b)| (100_000 * round + i, b, 0)).collect();
        ran = with_progress("Dịch bù (đoạn)", total, &got_all, pool, || pool.run(jobs, false, &work));
        let now = missing(&done);
        if now.len() >= left.len() {
            left = now;
            break;
        }
        left = now;
    }
    let complete = ran && left.is_empty();
    if !left.is_empty() {
        let mut pages: Vec<usize> = left.iter().filter_map(|i| i.key.split('.').next()?.parse().ok()).collect();
        pages.sort_unstable();
        pages.dedup();
        log.ev("chua_dich", json!({"doan": left.len(), "trang": pages}));
        say!("\nCòn {} đoạn ở {} trang chưa dịch được.", left.len(), pages.len());
    }
    let t = *totals.lock().unwrap();
    log.ev("thong_ke", json!({"in": t[0], "cache_doc": t[1], "cache_ghi": t[2], "out": t[3],
        "usd_quy_doi": t[4] as f64 / 1e6, "dung_giua_chung": !complete, "ai": pool.report()}));
    say!(
        "Token: vào {} + đọc cache {} + ghi cache {}, ra {} (quy đổi ≈ {:.3} USD; dùng gói thuê bao thì không trừ tiền).",
        t[0], t[1], t[2], t[3], t[4] as f64 / 1e6
    );
    if !complete && live::halt() {
        say!("Đã dừng theo lệnh: mọi lượt đã về đều được lưu; chạy lại để dịch tiếp phần còn thiếu.");
    } else if !complete {
        say!("Chưa dịch xong (AI hết hạn mức / lỗi). Phần đã dịch được giữ; chạy lại để dịch tiếp phần còn thiếu.");
    }
    Ok(complete)
}

// ---------- 2b. shorten what does not fit ----------

fn compose_opts(src: &Source, c: &Common, bilingual: bool) -> ComposeOptions {
    ComposeOptions {
        bilingual,
        translate_figure_text: c.chu_trong_hinh,
        family: if src.sans { odt_base::layout::Family::Sans } else { odt_base::layout::Family::Serif },
        ..Default::default()
    }
}

/// Blocks that do not sit in the original's space at the original size, with
/// the character budget that would: needs more lines than the original (it
/// pushes the blocks below down: text on text), shrinks below 95 % of the
/// original type size (tables: big and small cells), or overflows.
fn candidates(r: &PageResult, opts: &ComposeOptions) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for bp in compose::plan_page(r, opts) {
        let b = &r.blocks[bp.index];
        let cur = b.text.chars().count();
        let lines = bp.fitted.lines.len().max(1) as f32;
        let src_lines = b.lines.max(1) as f32;
        let small = bp.orig_size > 0.5 && bp.fitted.size < bp.orig_size * 0.95;
        let more_lines = lines > src_lines;
        // Short pieces (table cells, headings, labels) are left to the layout
        // (widen, shrink): cutting 'Không' to 'K' is worse than a smaller size.
        let long = cur >= 40 || b.lines >= 2;
        let kind_ok = matches!(b.kind.as_str(), "paragraph" | "list_item" | "caption" | "footnote" | "table_cell");
        if !(bp.fitted.overflow || small || more_lines) || !long || !kind_ok {
            continue;
        }
        let mut k = 1.0f32;
        if more_lines {
            k = k.min(src_lines / lines);
        }
        if small {
            // One line: width scales with the size; several: the area, its square.
            let ratio = bp.fitted.size / bp.orig_size;
            k = k.min(if src_lines <= 1.0 { ratio } else { ratio * ratio });
        }
        if bp.fitted.overflow {
            k = k.min(0.85);
        }
        // One pass cuts at most a quarter.
        let budget = ((cur as f32) * (k * 0.97).max(0.75)).floor() as usize;
        if budget + 2 < cur {
            out.push((bp.index, budget.max(1)));
        }
    }
    out
}

/// Typeset every translated page here; blocks that overflow or must shrink
/// below 85 % of the original type size go back to the AI once with an exact
/// character budget. Numbers are checked again; a longer answer is ignored.
#[allow(clippy::too_many_arguments)]
fn shorten(
    book: &Book,
    src: &Source,
    pages: &HashSet<usize>,
    c: &Common,
    pool: &Pool,
    lo: usize,
    log: &Arc<Log>,
) -> Result<bool> {
    let done = load_done(book);
    let opts = compose_opts(src, c, false);
    // (key, budget, current translation, source)
    // Typesetting every page to find what does not fit takes minutes on a big
    // book: all cores, one share of the pages each.
    say!("Dàn trang thử để tìm đoạn dài hơn khung…");
    let sel: Vec<_> = src.pages.iter().filter(|p| pages.contains(&p.page)).collect();
    let threads = sys::cores().clamp(1, 16);
    let todo: Vec<(String, usize, String, String)> = std::thread::scope(|sc| {
        let hs: Vec<_> = sel
            .chunks(sel.len().div_ceil(threads).max(1))
            .map(|part| {
                let (done, opts) = (&done, &opts);
                sc.spawn(move || {
                    let mut out = Vec::new();
                    for p in part {
                        let b = page_result(p, done, c.chu_trong_hinh);
                        for (i, budget) in candidates(&b.r, opts).into_iter().filter(|(i, _)| !done.get(&b.keys[*i]).is_some_and(|d| d.g)) {
                            out.push((b.keys[i].clone(), budget, b.r.blocks[i].text.clone(), b.src[i].clone()));
                        }
                    }
                    out
                })
            })
            .collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    say!();
    if todo.is_empty() {
        return Ok(true);
    }
    let total = todo.len();
    let width = pool.width(false);
    // The answer is as long as the question here (whole texts come back):
    // smaller batches than for translating, and enough of them for every slot.
    let all_chars: usize = todo.iter().map(|t| t.2.chars().count() + t.3.chars().count()).sum();
    let lo = (lo / 3).clamp(2000, 8000).min(all_chars.div_ceil(width * 2).max(2000));
    say!(
        "Viết gọn {total} đoạn dài hơn khung (AI viết lại ngắn hơn, giữ nguyên số liệu) — {} lô ~{lo} ký tự, tối đa {width} lần gọi cùng lúc.",
        all_chars.div_ceil(lo)
    );
    let target = page::language_name(&c.ngon_ngu).to_string();
    let mut groups: Vec<Vec<(String, usize, String, String)>> = Vec::new();
    let mut n = 0;
    for t in todo {
        let len = t.2.chars().count() + t.3.chars().count();
        if groups.is_empty() || n + len > lo {
            groups.push(Vec::new());
            n = 0;
        }
        n += len;
        groups.last_mut().unwrap().push(t);
    }
    let voice = c.voice()?;
    let system = voice.system_prompt(&c.ngon_ngu);
    let rule = voice.shorten_rule(&target);
    let schema = schema();
    let done = Mutex::new(done);
    let done_path = book.t("ban-dich.json");
    let seen = std::sync::atomic::AtomicUsize::new(0);
    let shorter = std::sync::atomic::AtomicUsize::new(0);
    type ShortJob = (usize, Vec<(String, usize, String, String)>);
    let work = |lane: &Lane, (no, g): ShortJob| -> Step<ShortJob> {
        use std::sync::atomic::Ordering::Relaxed;
        let mut user = format!(
            "SHORTEN. These {target} texts do not fit their boxes. Each line: `[KEY|max M] current text <<< source`. \
Rewrite each current text in at most M characters (count them), {rule}. Return ONLY a \
JSON object KEY → new text.\nITEMS:\n"
        );
        for (k, m, cur, s) in &g {
            user.push_str(&format!("[{k}|max {m}] {} <<< {}\n", cur.replace('\n', " "), s.replace('\n', " ")));
        }
        match lane.agent.translate(&system, &user, &schema) {
            Ok(r) => {
                lane.used_reply(&r);
                let mut d = done.lock().unwrap();
                let mut ok = 0;
                for (k, m, cur, s) in &g {
                    let Some(t) = r.map.get(k).and_then(|v| v.as_str()).map(str::trim) else { continue };
                    let len = t.chars().count();
                    // Numbers: no worse than the translation it replaces.
                    let worse = check::number_diff(s, t).is_some()
                        && check::number_diff(s, t) != check::number_diff(s, cur);
                    if t.is_empty() || len >= cur.chars().count() || worse || refused(s, t) {
                        // Asked once: the next run does not pay for it again.
                        if let Some(e) = d.get_mut(k) {
                            e.g = true;
                        }
                        continue;
                    }
                    log.ev("rut_gon", json!({"key": k, "truoc": cur.chars().count(), "sau": len, "gioi_han": m}));
                    if let Some(e) = d.get_mut(k) {
                        e.t = t.to_string();
                        e.g = true;
                    }
                    ok += 1;
                }
                let _ = write_atomic(&done_path, &serde_json::to_vec(&*d).unwrap_or_default());
                log.ev("lo_rut_gon", json!({"ai": lane.name, "lo": no, "doan": g.len(), "nhan": ok, "in": r.input_tokens,
                    "cache_doc": r.cache_read, "cache_ghi": r.cache_write, "out": r.output_tokens, "ms": r.ms}));
                seen.fetch_add(g.len(), Relaxed);
                shorter.fetch_add(ok, Relaxed);
                Step::Ok(vec![])
            }
            Err(e) => {
                log.ev("loi", json!({"ai": lane.name, "rut_gon": no, "loi": e.to_string()}));
                if matches!(e, claude::CallError::Other(_)) {
                    // Dropped: the current translation stays.
                    seen.fetch_add(g.len(), Relaxed);
                }
                Step::from_err(e, (no, g), None)
            }
        }
    };
    let ok = with_progress("Viết gọn (đoạn)", total, &seen, pool, || pool.run(groups.into_iter().enumerate().collect(), false, &work));
    say!("Đã viết gọn {} / {total} đoạn (đoạn còn lại giữ bản dịch cũ, chữ nhỏ lại cho vừa khung).",
        shorter.load(std::sync::atomic::Ordering::Relaxed));
    Ok(ok)
}

// ---------- 3. rebuild ----------

fn same_text(a: &str, b: &str) -> bool {
    let n = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    n(a) == n(b)
}

/// Dark neutral ink on a light ground is black print, only anti-aliased.
fn ink(fg: [u8; 3], bg: [u8; 3]) -> [u8; 3] {
    let lum = |c: [u8; 3]| (c[0] as u32 * 299 + c[1] as u32 * 587 + c[2] as u32 * 114) / 1000;
    let spread = fg.iter().max().unwrap() - fg.iter().min().unwrap();
    if spread < 24 && lum(fg) < 110 && lum(bg) > 200 {
        [0, 0, 0]
    } else {
        fg
    }
}

/// Room a one-line block may take, from the page around it. A line that ends
/// at the right edge of the text (a name under a preface, a date) is right
/// aligned and may grow to the left; a centred line grows on both sides; any
/// other may grow to the right up to the next thing on its right (`room_x1`).
/// Without this a translation a few letters longer wrapped into two lines in
/// its one-line box and pushed or ran over what is under it.
fn widen(p: &SrcPage, b: &pdftext::SrcBlock) -> ([f32; 4], String, f32) {
    let r = b.rect;
    let others: Vec<[f32; 4]> = p
        .blocks
        .iter()
        .filter(|o| o.id != b.id && !o.text.trim().is_empty())
        .map(|o| o.rect)
        .chain(p.images.iter().copied())
        .collect();
    // odt-agent: a block inside a column grows inside that column: on a
    // two-column page a full line of the right column looked "right aligned"
    // against the page and was widened over the left column.
    let body: Vec<&pdftext::SrcBlock> = p
        .blocks
        .iter()
        .filter(|o| o.kind != "header_footer" && (b.col == usize::MAX || o.col == b.col))
        .collect();
    let left = body.iter().map(|o| o.rect[0]).fold(f32::MAX, f32::min).min(r[0]);
    let right = body.iter().map(|o| o.rect[2]).fold(0.0f32, f32::max).max(r[2]).min(p.width - 18.0);
    let beside = |o: &[f32; 4]| o[1] < r[3] - 0.5 && o[3] > r[1] + 0.5;
    // Free space on each side at the block's height.
    let free_l = others
        .iter()
        .filter(|o| beside(o) && o[2] <= r[0] + 0.5)
        .map(|o| o[2] + 6.0)
        .fold(left, f32::max)
        .min(r[0]);
    let cell = b.kind == "table_cell";
    // odt-agent: what lies above the block is never in the way; a one-line
    // block only meets what is beside it or within a line under it. Table
    // cells above ("Notch-1" over the heading "Veins") squeezed a heading to
    // a third of its size.
    let line = (r[3] - r[1]).max(b.size);
    let in_way = |o: &[f32; 4]| {
        o[3] > r[1] + 0.5 && (b.lines > 1 || o[1] < r[3] + 1.3 * line)
    };
    let free_r = others
        .iter()
        .filter(|o| o[0] >= r[2] - 0.5 && in_way(o) && (!cell || beside(o)))
        .map(|o| o[0] - 6.0)
        .fold(right, f32::min)
        .max(r[2]);
    if b.lines > 1 || b.rot != 0 {
        return (r, b.align.clone(), free_r);
    }
    // odt-agent: a cell under others that begin at the same place is left
    // aligned, even when it happens to end at the edge of the table.
    if cell && p.blocks.iter().any(|o| o.id != b.id && o.kind == "table_cell" && (o.rect[0] - r[0]).abs() < 1.5 && (o.rect[2] - r[2]).abs() > 3.0) {
        return (r, b.align.clone(), free_r);
    }
    // odt-agent: a list item, or a line flush left with others, is left aligned
    // even when it happens to end at the right edge or to lie in the middle.
    let flush = body.iter().filter(|o| o.id != b.id && (o.rect[0] - r[0]).abs() < 1.0).count();
    if flush >= 2 || b.text.trim_start().starts_with(pdftext::is_bullet) {
        return (r, b.align.clone(), free_r);
    }
    let width = (right - left).max(1.0);
    if (right - r[2]).abs() < 3.0 && r[0] - left > 0.25 * width {
        return ([free_l, r[1], r[2], r[3]], "right".into(), r[2]);
    }
    let mid = (left + right) / 2.0;
    if ((r[0] + r[2]) / 2.0 - mid).abs() < 3.0 && r[0] - left > 15.0 {
        let free_r_now = others
            .iter()
            .filter(|o| beside(o) && o[0] >= r[2] - 0.5)
            .map(|o| o[0] - 6.0)
            .fold(right, f32::min)
            .max(r[2]);
        let grow = (r[0] - free_l).min(free_r_now - r[2]).max(0.0);
        return ([r[0] - grow, r[1], r[2] + grow, r[3]], "center".into(), r[2] + grow);
    }
    (r, b.align.clone(), free_r)
}

/// A page ready to typeset, with the key and source box (points) of each block.
struct Built {
    r: PageResult,
    keys: Vec<String>,
    rects: Vec<[f32; 4]>,
    src: Vec<String>,
}

fn page_result(p: &SrcPage, done: &BTreeMap<String, Done>, figure: bool) -> Built {
    let (w, h) = (p.width.max(1.0), p.height.max(1.0));
    let mut blocks = Vec::new();
    let (mut keys, mut rects, mut srcs) = (Vec::new(), Vec::new(), Vec::new());
    let mut model = String::new();
    for b in &p.blocks {
        if !b.translate || (b.kind == "figure_text" && !figure) {
            continue;
        }
        let key = format!("{}.{}", p.page, b.id);
        let Some(d) = done_for(done, &key, &b.text) else { continue };
        if same_text(&d.t, &b.text) {
            continue;
        }
        model = d.m.clone();
        let (r, align, room_x1) = widen(p, b);
        // A wrapped heading is justified only because its first line is full;
        // a translation of another length would show wide gaps.
        let align = if b.kind == "heading" && align == "justify" { "left".to_string() } else { align };
        keys.push(key);
        rects.push(b.rect);
        srcs.push(b.text.clone());
        blocks.push(Block {
            bbox: [
                (r[1] / h * 1000.0).clamp(0.0, 1000.0),
                (r[0] / w * 1000.0).clamp(0.0, 1000.0),
                (r[3] / h * 1000.0).clamp(0.0, 1000.0),
                (r[2] / w * 1000.0).clamp(0.0, 1000.0),
            ],
            kind: b.kind.clone(),
            // A bullet the AI left out: the original one is erased with its line.
            text: match b.text.trim_start().chars().next() {
                Some(k) if b.hang > 0.0 && !d.t.trim_start().starts_with(pdftext::is_bullet) => format!("{k} {}", d.t),
                _ => d.t.clone(),
            },
            bold: b.bold,
            align,
            lines: b.lines.max(1),
            bg: [255, 255, 255],
            fg: [0, 0, 0],
            src_chars: b.text.chars().count() as u32,
            terms: Vec::new(),
            src_size: b.size,
            skip: false,
            room_x1: room_x1 / w * 1000.0,
            rot: b.rot,
            sans: b.sans,
            hang: b.hang,
            bullet_fg: (b.hang > 0.0).then(|| [(b.bullet_color >> 16) as u8, (b.bullet_color >> 8) as u8, b.bullet_color as u8]),
        });
    }
    let r = PageResult {
        width_pt: p.width,
        height_pt: p.height,
        blocks,
        model,
        shortened: 0,
        coverage: 1.0,
        from_text: true,
        obstacles: p
            .images
            .iter()
            .filter(|r| {
                let a = (r[2] - r[0]) * (r[3] - r[1]);
                a > 0.002 * p.width * p.height && a < 0.6 * p.width * p.height
            })
            .copied()
            // Original text that stays on the page (numbers, figure labels,
            // untranslated passages): a growing block never flows onto it.
            .chain(
                p.blocks
                    .iter()
                    .filter(|b| !b.text.trim().is_empty() && !keys.contains(&format!("{}.{}", p.page, b.id)))
                    .map(|b| b.rect),
            )
            .collect(),
    };
    Built { r, keys, rects, src: srcs }
}

/// Original lines still on the page after `snap` that sit inside the box of a
/// translated block: they would print under the translation (text on text).
/// The text layer and the content stream are read by two parsers, so `snap`
/// can miss a line; this catches it by position (baseline inside the box).
fn sweep(runs: &[strip::Run], rects: &[[f32; 4]], erased: &HashSet<usize>) -> HashSet<usize> {
    let mut out = HashSet::new();
    for (i, r) in runs.iter().enumerate() {
        if !r.visible || erased.contains(&i) || r.chars == 0 {
            continue;
        }
        // Middle of the line's x-height must be inside the box: a line right
        // below or above (tight leading) is not taken.
        if rects.iter().any(|b| run_in(r, b)) {
            out.insert(i);
        }
    }
    out
}

/// Ink pixels inside each box (shrunk 1.5 pt so the table rules on its edge
/// are not counted), per page: rendered at 100 dpi.
fn ink_in_boxes(bytes: Arc<Vec<u8>>, rects: &HashMap<usize, Vec<[f32; 4]>>) -> Result<HashMap<usize, Vec<u32>>> {
    let mut idx: Vec<usize> = rects.keys().copied().collect();
    idx.sort_unstable();
    let mut out = HashMap::new();
    render::render_pages_par(bytes, &idx, 100.0, 1800, |rp| {
        if let Ok(rp) = rp {
            let img = &rp.image;
            let (pw, ph) = img.dimensions();
            let sx = pw as f32 / rp.width_pt.max(1.0);
            let sy = ph as f32 / rp.height_pt.max(1.0);
            let counts = rects[&rp.index]
                .iter()
                .map(|r| {
                    let x0 = ((r[0] + 1.5) * sx).max(0.0) as u32;
                    let y0 = ((r[1] + 1.5) * sy).max(0.0) as u32;
                    let x1 = (((r[2] - 1.5) * sx) as u32).min(pw);
                    let y1 = (((r[3] - 1.5) * sy) as u32).min(ph);
                    if x1 <= x0 + 1 || y1 <= y0 + 1 {
                        return 0;
                    }
                    let lum = |x: u32, y: u32| {
                        let p = img.get_pixel(x, y).0;
                        ((p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000) as i32
                    };
                    // The ground: median of the box's edge (white page, a
                    // shaded cell, a dark cover); ink is what stands out of it.
                    let mut edge: Vec<i32> = (x0..x1)
                        .flat_map(|x| [lum(x, y0), lum(x, y1 - 1)])
                        .chain((y0..y1).flat_map(|y| [lum(x0, y), lum(x1 - 1, y)]))
                        .collect();
                    edge.sort_unstable();
                    let ground = edge[edge.len() / 2];
                    let mut n = 0;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            if (lum(x, y) - ground).abs() > 90 {
                                n += 1;
                            }
                        }
                    }
                    n
                })
                .collect();
            out.insert(rp.index, counts);
        }
        true
    })?;
    Ok(out)
}

/// Thin straight lines drawn on the page (rules), in points. A rule is a run
/// of dark pixels with light pixels on both sides, long enough not to be a
/// letter; runs inside text boxes (underlines) or pictures do not count.
fn find_rules(img: &image::RgbImage, wpt: f32, hpt: f32, boxes: &[[f32; 4]], pics: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let (pw, ph) = img.dimensions();
    if pw < 16 || ph < 16 {
        return Vec::new();
    }
    let s = pw as f32 / wpt.max(1.0);
    let dark = |x: u32, y: u32| {
        let p = img.get_pixel(x, y).0;
        (p[0] as u32 * 299 + p[1] as u32 * 587 + p[2] as u32 * 114) / 1000 < 160
    };
    let inside = |x: f32, y: f32, list: &[[f32; 4]], m: f32| {
        list.iter().any(|o| x >= o[0] - m && x <= o[2] + m && y >= o[1] - m && y <= o[3] + m)
    };
    let gap = 3u32;
    let mut segs: Vec<[f32; 4]> = Vec::new();
    // Horizontal: rows; vertical: columns (same scan, axes swapped).
    for horiz in [true, false] {
        let (n_lines, n_along) = if horiz { (ph, pw) } else { (pw, ph) };
        let min_len = (if horiz { 30.0 } else { 18.0 } * s) as u32;
        let px = |line: u32, t: u32| if horiz { dark(t, line) } else { dark(line, t) };
        let mut runs: Vec<(u32, u32, u32)> = Vec::new(); // (line, start, end)
        for line in gap..n_lines - gap {
            let mut t = 0;
            while t < n_along {
                if !px(line, t) {
                    t += 1;
                    continue;
                }
                let st = t;
                while t < n_along && px(line, t) {
                    t += 1;
                }
                if t - st < min_len {
                    continue;
                }
                // Thin: light a few pixels on both sides along most of the run.
                let step = ((t - st) / 24).max(1);
                let (mut n, mut light) = (0, 0);
                let mut k = st;
                while k < t {
                    n += 1;
                    if !px(line - gap, k) && !px(line + gap, k) {
                        light += 1;
                    }
                    k += step;
                }
                if light * 10 >= n * 8 {
                    runs.push((line, st, t));
                }
            }
        }
        // Merge the rows of one rule (a 1 pt line is 2-3 pixel rows).
        let mut merged: Vec<(u32, u32, u32, u32)> = Vec::new(); // line0, line1, start, end
        for (line, st, en) in runs {
            if let Some(m) = merged.iter_mut().find(|m| line <= m.1 + 1 && st < m.3 && en > m.2) {
                m.1 = line;
                m.2 = m.2.min(st);
                m.3 = m.3.max(en);
            } else {
                merged.push((line, line, st, en));
            }
        }
        for (l0, l1, st, en) in merged {
            let (a0, a1) = (l0 as f32 / s, (l1 + 1) as f32 / s);
            let (b0, b1) = (st as f32 / s, en as f32 / s);
            let r = if horiz { [b0, a0, b1, a1] } else { [a0, b0, a1, b1] };
            let (cx, cy) = ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
            if inside(cx, cy, boxes, 1.0) || inside(cx, cy, pics, 0.0) || r[3] > hpt {
                continue;
            }
            segs.push(r);
        }
    }
    segs
}

/// Scanned pages: picture → AI → blocks with place and translation, saved by
/// id (`nguon-scan.json`, `ban-dich.json`). A page already read is not sent
/// again. Pages go to every AI with `doc_scan` at the same time. `false` =
/// every such AI is out.
fn read_scans(book: &Book, scans: &[usize], pool: &Pool, c: &Common, log: &Log) -> Result<bool> {
    let system = c.voice()?.scan_prompt(&c.ngon_ngu, &scan::KINDS.join(", "));
    let path = book.t("nguon-scan.json");
    let ss = scan::load(&path);
    let done = load_done(book);
    let todo: Vec<usize> = scans
        .iter()
        .copied()
        .filter(|p| match ss.get(p) {
            None => true,
            Some(sp) => sp.blocks.iter().any(|b| done_for(&done, &b.id, &b.text).is_none()),
        })
        .collect();
    if todo.is_empty() {
        return Ok(true);
    }
    say!("Đọc {} trang scan (ảnh → chữ, vị trí, bản dịch)…", todo.len());
    let pngs = scan::render_pngs(book.bytes.clone(), &todo, &book.p("anh-scan"))?;
    let raw_dir = book.t("tra-loi");
    claude::ensure_dir(&raw_dir)?;
    let state = Mutex::new((ss, done));
    let n = std::sync::atomic::AtomicUsize::new(0);
    let total = todo.len();
    let work = |lane: &Lane, (p, tries): (usize, u32)| -> Step<(usize, u32)> {
        let (png, w, h) = &pngs[&p];
        match scan::read_page(&lane.agent, &system, p, png, *w, *h) {
            Ok((sp, tr, r)) => {
                lane.used_reply(&r);
                let _ = std::fs::write(raw_dir.join(format!("scan-{p:04}.json")), serde_json::to_vec_pretty(&r.map).unwrap_or_default());
                let n_tr = tr.len();
                let mut st = state.lock().unwrap();
                for (id, t) in tr {
                    let text = sp.blocks.iter().find(|b| b.id == id).map(|b| b.text.as_str()).unwrap_or("");
                    st.1.insert(id, Done { t, m: lane.agent.label(), g: false, s: src_hash(text) });
                }
                log.ev("scan", json!({"ai": lane.name, "trang": p, "khoi": sp.blocks.len(), "dich": n_tr, "in": r.input_tokens,
                    "cache_doc": r.cache_read, "out": r.output_tokens, "ms": r.ms}));
                st.0.insert(p, sp);
                let _ = serde_json::to_vec_pretty(&st.0).map(|b| write_atomic(&path, &b));
                let _ = serde_json::to_vec(&st.1).map(|b| write_atomic(&book.t("ban-dich.json"), &b));
                n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Step::Ok(vec![])
            }
            Err(e) => {
                log.ev("loi", json!({"ai": lane.name, "scan": p, "loi": e.to_string()}));
                Step::from_err(e, (p, tries), (tries < 1).then_some((p, tries + 1)))
            }
        }
    };
    let ok = with_progress("Trang scan", total, &n, pool, || pool.run(todo.iter().map(|&p| (p, 0)).collect(), true, &work));
    // A page refused twice left the queue, but is still to be read.
    let miss = todo.iter().filter(|p| !state.lock().unwrap().0.contains_key(p)).count();
    if ok && miss > 0 {
        say!("Còn {miss} trang scan AI chưa đọc được.");
    }
    Ok(ok && miss == 0)
}

/// Scanned pages of the run no AI has read yet.
fn scans_left(book: &Book, src: &Source, pages: &HashSet<usize>) -> usize {
    let mut want = src.no_text.iter().filter(|p| pages.contains(p)).peekable();
    if want.peek().is_none() {
        return 0;
    }
    let ss = scan::load(&book.t("nguon-scan.json"));
    want.filter(|p| !ss.contains_key(p)).count()
}

fn rebuild(book: &Book, src: &Source, pages: &[usize], c: &Common, gl: &Glossary, bilingual: bool, only_selected: bool, log: &Log) -> Result<PathBuf> {
    if book.light() {
        return rebuild_light(book, src, c, bilingual, log);
    }
    let (done, worded) = load_worded(book, src, c);
    let want: HashSet<usize> = pages.iter().map(|p| p + 1).collect();
    let gidx = gl.index();
    let mut results: HashMap<usize, PageResult> = HashMap::new();
    let mut rects: HashMap<usize, Vec<[f32; 4]>> = HashMap::new();
    for p in src.pages.iter().filter(|p| want.contains(&p.page)) {
        let b = page_result(p, &done, c.chu_trong_hinh);
        if !b.r.blocks.is_empty() {
            rects.insert(p.page - 1, b.rects);
            results.insert(p.page - 1, b.r);
        }
    }
    // Scanned pages read by the AI: rebuilt clean (white page + pictures).
    let ss = scan::load(&book.t("nguon-scan.json"));
    let mut scan_idx: HashSet<usize> = HashSet::new();
    for (&p, sp) in ss.iter().filter(|(p, _)| want.contains(p)) {
        let r = scan::page_result(sp, &|b| done_for(&done, &b.id, &b.text).map(|d| (d.t.clone(), d.m.clone())));
        if !r.blocks.is_empty() {
            scan_idx.insert(p - 1);
            results.insert(p - 1, r);
        }
    }
    if results.is_empty() {
        bail!("chưa có trang nào được dịch trong các trang đã chọn");
    }
    let idx: Vec<usize> = {
        let mut v: Vec<usize> = results.keys().copied().collect();
        v.sort_unstable();
        v
    };
    say!("Dựng {} trang đã dịch…", idx.len());
    // Colours of each box from the rendered page (text and background).
    // 150 dpi: at 72 dpi the strokes of 8-10 pt type are thinner than a pixel
    // and black text was sampled grey (pale translation).
    let text_idx: Vec<usize> = idx.iter().copied().filter(|p| !scan_idx.contains(p)).collect();
    render::render_pages_par(book.bytes.clone(), &text_idx, 150.0, 2400, |rp| {
        if let Ok(rp) = rp {
            if let Some(r) = results.get_mut(&rp.index) {
                let (pw, ph) = rp.image.dimensions();
                for b in &mut r.blocks {
                    let [y0, x0, y1, x1] = b.bbox;
                    let px = |v: f32, dim: u32| ((v / 1000.0) * dim as f32).round() as u32;
                    let (bg, fg) = render::sample_colors(
                        &rp.image,
                        px(x0, pw).saturating_sub(2),
                        px(y0, ph).saturating_sub(2),
                        px(x1, pw) + 2,
                        px(y1, ph) + 2,
                    );
                    b.bg = bg;
                    b.fg = ink(fg, bg);
                }
                // Ruled lines (footnote separator, table borders) are vector
                // paths, not pictures: without them a growing paragraph runs
                // onto the line.
                let boxes: Vec<[f32; 4]> = r
                    .blocks
                    .iter()
                    .map(|b| {
                        let [y0, x0, y1, x1] = b.bbox;
                        [x0 / 1000.0 * rp.width_pt, y0 / 1000.0 * rp.height_pt, x1 / 1000.0 * rp.width_pt, y1 / 1000.0 * rp.height_pt]
                    })
                    .collect();
                let rules = find_rules(&rp.image, rp.width_pt, rp.height_pt, &boxes, &r.obstacles);
                if std::env::var("ODT_DEBUG_PAGE").ok().and_then(|v| v.parse::<usize>().ok()) == Some(rp.index + 1) {
                    say!("rules {:?}", rules);
                }
                r.obstacles.extend(rules);
            }
        }
        true
    })?;
    // Scans: boxes moved onto the ink they stand on, the book's pictures cut
    // out of the page.
    let mut clean: HashMap<usize, Vec<odt_base::scanpage::Picture>> = HashMap::new();
    let scan_list: Vec<usize> = scan_idx.iter().copied().collect();
    render::render_pages_par(book.bytes.clone(), &scan_list, 200.0, 3000, |rp| {
        if let Ok(rp) = rp {
            if let Some(r) = results.get_mut(&rp.index) {
                odt_base::scanpage::refine_boxes(&rp.image, r);
                let scale = rp.image.width() as f32 / rp.width_pt.max(1.0);
                if let Some(pics) = odt_base::scanpage::pictures(&rp.image, scale, r, c.chu_trong_hinh) {
                    log.ev("trang_scan", json!({"trang": rp.index + 1, "khoi": r.blocks.len(), "hinh": pics.len()}));
                    clean.insert(rp.index, pics);
                }
            }
        }
        true
    })?;
    // Real lines of the original are the reference; the boxes only assign them.
    // The structure of a big PDF takes long to parse: once, for both uses.
    let analyzer = strip::Analyzer::new(&book.bytes);
    let runs = analyzer.as_ref().map(|a| a.runs_many(&text_idx, sys::cores().min(16))).unwrap_or_default();
    let mut erase: HashMap<usize, HashSet<usize>> = HashMap::new();
    let mut no_cover: HashMap<usize, HashSet<usize>> = HashMap::new();
    let mut glossary_fixes = 0;
    let mut swept = 0;
    for (&p, r) in results.iter_mut() {
        if let Some(rs) = runs.get(&p) {
            let mut a = strip::snap(r, rs, c.chu_trong_hinh);
            let extra = sweep(rs, rects.get(&p).map(|v| v.as_slice()).unwrap_or(&[]), &a.erase);
            if !extra.is_empty() {
                swept += extra.len();
                log.ev("xoa_them", json!({"trang": p + 1, "dong": extra.len(), "snap_phu": a.coverage}));
                a.erase.extend(extra);
            }
            erase.insert(p, a.erase);
            no_cover.insert(p, a.has_visible);
        }
        glossary_fixes += terms::enforce(r, gl, &gidx).0;
    }
    let harmonized = terms::harmonize(results.values_mut(), &gidx);
    // Layout report: which boxes still do not fit (overlap risk).
    let mut opts = compose_opts(src, c, bilingual);
    // Table of contents (bookmarks): chapter → heading 1 → heading 2.
    opts.outline = odt_base::outline::book_toc(&odt_base::outline::read(&book.bytes), &results);
    let mut overflow = Vec::new();
    let debug_page: Option<usize> = std::env::var("ODT_DEBUG_PAGE").ok().and_then(|v| v.parse().ok());
    for &p in &idx {
        for bp in compose::plan_page(&results[&p], &opts) {
            if debug_page == Some(p + 1) {
                let b = &results[&p].blocks[bp.index];
                let h = results[&p].height_pt;
                say!("#{:<3} {:<10} box y {:6.1}-{:6.1} | plan y {:6.1} h {:6.1} size {:5.2}/{:5.2} lines {}/{} ovf {} | {}",
                    bp.index, b.kind, b.bbox[0] / 1000.0 * h, b.bbox[2] / 1000.0 * h, bp.y, bp.h, bp.fitted.size, bp.orig_size,
                    bp.fitted.lines.len(), b.lines, bp.fitted.overflow, b.text.chars().take(30).collect::<String>());
            }
            if bp.fitted.overflow {
                overflow.push(json!({"trang": p + 1, "khoi": bp.index, "co_chu": bp.fitted.size, "co_goc": bp.orig_size}));
            }
        }
    }
    for o in &overflow {
        log.ev("tran_chu", o.clone());
    }
    let cleaned = analyzer.and_then(|a| a.strip(&erase));
    // Proof by pixels: the stripped page is rendered and every translated box
    // whose old text is still there (a font drawn as paths, a form the
    // stripper did not reach, two parsers disagreeing) gets a cover after
    // all. Without this the translation prints over the original.
    let mut covered = 0;
    if let Some(cl) = &cleaned {
        let check: HashMap<usize, Vec<[f32; 4]>> = rects
            .iter()
            .filter(|(p, _)| no_cover.get(p).is_some_and(|s| !s.is_empty()))
            .map(|(p, r)| (*p, r.clone()))
            .collect();
        if !check.is_empty() {
            let before = ink_in_boxes(book.bytes.clone(), &check)?;
            let after = ink_in_boxes(Arc::new(cl.clone()), &check)?;
            for (p, a) in &after {
                let b = &before[p];
                let nc = no_cover.get_mut(p).unwrap();
                let mut left = Vec::new();
                for (i, (&ka, &kb)) in a.iter().zip(b).enumerate() {
                    if nc.contains(&i) && ka > 12 && ka * 2 > kb {
                        nc.remove(&i);
                        left.push(json!({"khoi": i, "muc_goc": kb, "muc_con": ka}));
                    }
                }
                if !left.is_empty() {
                    covered += left.len();
                    log.ev("phu_nen", json!({"trang": p + 1, "khoi": left}));
                }
            }
        }
    }
    // A page selection: only those pages (cfg `chi_xuat_trang_chon`), or the
    // whole book with the others as they are.
    let selected = !pages.is_empty() && pages.len() < src.total_pages;
    let all: Vec<usize> = if selected && only_selected {
        let mut v = pages.to_vec();
        v.sort_unstable();
        v.dedup();
        v
    } else {
        (0..src.total_pages).collect()
    };
    let (pdf, _) = compose::compose_with(
        &book.bytes,
        cleaned.as_deref(),
        &no_cover,
        &clean,
        &all,
        &results,
        &opts,
    )?;
    // Never overwrite the full book with a page selection.
    let out = book.t(&out_name(&book.stem, &c.ngon_ngu, pages, src.total_pages));
    write_atomic(&out, &pdf)?;
    log.ev("dung_pdf", json!({"trang_dich": idx.len(), "tong_trang": src.total_pages, "tran_chu": overflow.len(),
        "muc_luc": opts.outline.len(), "sua_tu_dien": glossary_fixes, "bang_tu": worded, "xoa_them": swept, "phu_nen": covered, "thong_nhat": harmonized, "file": out.display().to_string()}));
    say!("Xong: {} ({} khối có thể tràn chữ, xem nhat-ky.jsonl dòng \"tran_chu\").", out.display(), overflow.len());
    if !selected {
        built_with(book, &done, worded);
    }
    Ok(out)
}

/// Remember what a full build was made of (`cap-nhat` skips it while that holds).
fn built_with(book: &Book, done: &BTreeMap<String, Done>, worded: usize) {
    TermState { dung: done_hash(done), ..TermState::load(book) }.save(book);
    if worded > 0 {
        say!("Bảng từ: đã thay {worded} chỗ theo cách dịch của bạn.");
    }
}

/// A light file with its translations put in; passages without one stay in
/// the source language.
fn rebuild_light(book: &Book, src: &Source, c: &Common, bilingual: bool, log: &Log) -> Result<PathBuf> {
    let (done, worded) = load_worded(book, src, c);
    let key = |i: usize| format!("{}.{}", i / tep::PER_PAGE + 1, i % tep::PER_PAGE + 1);
    let mut doc = tep::Doc::parse(&book.bytes, book.fmt)?;
    doc.lang = c.ngon_ngu.clone();
    let out_bytes = doc.write(&book.bytes, &|i, t| done_for(&done, &key(i), t).map(|d| d.t.clone()), bilingual)?;
    let ext = c.pdf.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    let out = book.t(&format!("{}.{}.{ext}", book.stem, c.ngon_ngu));
    write_atomic(&out, &out_bytes)?;
    log.ev("dung_file", json!({"doan": src.pages.iter().map(|p| p.blocks.len()).sum::<usize>(), "file": out.display().to_string()}));
    say!("Xong: {}", out.display());
    built_with(book, &done, worded);
    Ok(out)
}

// ---------- one book, a folder of books, the self-test ----------

/// Small light files of a project share AI calls: what `first` and the files
/// after it still miss is translated together (up to one batch), then handed
/// to each file, which finds everything done when its turn comes.
fn bundle(first: &Common, rest: &[PathBuf], cfg: &config::Config, pool: Option<&Pool>) -> Result<()> {
    struct One {
        book: Book,
        todo: Vec<Item>,
        _alone: InUse,
    }
    // A Word file is mostly styles and pictures; its text is counted below.
    let limit = |p: &Path| if matches!(tep::Fmt::of(p), Some(tep::Fmt::Docx | tep::Fmt::Pptx | tep::Fmt::Epub | tep::Fmt::Html)) { 400_000 } else { cfg.dich.lo as u64 };
    let small = |p: &Path| std::fs::metadata(p).is_ok_and(|m| m.len() <= limit(p));
    if !small(&first.pdf) {
        return Ok(());
    }
    let (mut all, mut chars): (Vec<One>, usize) = (Vec::new(), 0);
    for p in std::iter::once(&first.pdf).chain(rest.iter().filter(|p| small(p)).take(40)) {
        let c = Common { pdf: p.clone(), ..first.clone() };
        // A file that cannot be read tells so in its own turn.
        let Ok(book) = Book::open(&c) else { continue };
        let Some(alone) = InUse::take(&book.dir) else { continue };
        let Ok(src) = extract(&book, &c, cfg.may.phan_tram, None) else { continue };
        let set: HashSet<usize> = src.pages.iter().map(|p| p.page).collect();
        let done = load_done(&book);
        let todo: Vec<Item> = items_of(&src, &set, true).into_iter().filter(|i| done_for(&done, &i.key, &i.text).is_none()).collect();
        let n: usize = todo.iter().map(|i| i.text.chars().count()).sum();
        if n > 0 && chars + n <= cfg.dich.lo {
            chars += n;
            all.push(One { book, todo, _alone: alone });
        }
    }
    if all.len() < 2 {
        return Ok(());
    }
    say!("Gộp {} file nhỏ vào chung lượt gọi AI ({chars} ký tự).", all.len());
    let pages: Vec<SrcPage> = all.iter().enumerate().map(|(i, o)| light_page(i + 1, o.todo.iter().map(|t| (t.kind.as_str(), t.text.as_str())))).collect();
    let mut h = blake3::Hasher::new();
    h.update(format!("{}|{}", first.genre(), first.ngon_ngu).as_bytes());
    for o in &all {
        h.update(o.book.doc.as_bytes());
        for t in &o.todo {
            h.update(t.key.as_bytes());
        }
    }
    let doc = h.finalize().to_hex()[..16].to_string();
    // Outside the book folders: gone again once the answers are handed out.
    let dir = kho::store_for(&first.thu_muc).root.join("goi").join(&doc);
    claude::ensure_dir(&dir)?;
    let both = Book { tdir: dir.clone(), dir: dir.clone(), bytes: Arc::default(), doc: doc.clone(), stem: "goi".into(), fmt: tep::Fmt::Text };
    let log = Arc::new(Log::open(&all[0].book.p("nhat-ky.jsonl"))?);
    log.ev("gop_file", json!({"file": all.iter().map(|o| &o.book.stem).collect::<Vec<_>>(), "ky_tu": chars}));
    let src = Source { v: SOURCE_VERSION, doc, total_pages: pages.len(), pages, ..Default::default() };
    let set: HashSet<usize> = (1..=all.len()).collect();
    let gl = load_glossary(&cfg.sach.tu_dien, first.genre(), &first.ngon_ngu)?;
    let r = translate(&both, &src, &set, first, cfg, pool, &gl, &log);
    let got = load_done(&both);
    for (i, o) in all.iter().enumerate() {
        let mut done = load_done(&o.book);
        for (j, t) in o.todo.iter().enumerate() {
            if let Some(d) = done_for(&got, &format!("{}.{}", i + 1, j + 1), &t.text) {
                done.insert(t.key.clone(), d.clone());
            }
        }
        write_atomic(&o.book.t("ban-dich.json"), &serde_json::to_vec(&done)?)?;
    }
    let _ = std::fs::remove_dir_all(&dir);
    r.map(|_| ())
}

fn build_pool(cfg: &config::Config, work: &Path) -> Result<Pool> {
    claude::ensure_dir(work)?;
    let (pool, warn) = Pool::build(cfg, work)?;
    say!("{}", pool.gate.describe());
    say!("{}", pool.describe().trim_end());
    for w in &warn {
        say!("  {w}");
    }
    Ok(pool)
}

/// Work folders of the books open now: a copy of a book (same content, same
/// folder) waits for the first one, then finds everything done.
struct InUse(PathBuf);

static IN_USE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

impl InUse {
    /// The folder, if nobody has it now.
    fn take(dir: &Path) -> Option<InUse> {
        let mut v = IN_USE.lock().unwrap_or_else(|e| e.into_inner());
        if v.iter().any(|d| d == dir) {
            return None;
        }
        v.push(dir.to_path_buf());
        Some(InUse(dir.to_path_buf()))
    }
    fn wait(dir: &Path) -> Result<InUse> {
        loop {
            if let Some(u) = InUse::take(dir) {
                return Ok(u);
            }
            if live::halt() {
                bail!("dừng theo lệnh khi đang chờ bản giống hệt làm xong");
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
}

impl Drop for InUse {
    fn drop(&mut self) {
        IN_USE.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| *d != self.0);
    }
}

/// Translate (what is missing), shorten, read scans, rebuild. `true` = done.
fn run_book(c: &Common, cfg: &config::Config, pool: Option<&Pool>, no_build: bool) -> Result<(bool, Option<PathBuf>, BookStats)> {
    let t0 = std::time::Instant::now();
    let ai0 = live::ctx().totals();
    let c = &c.fit();
    let book = Book::open(c)?;
    let _alone = InUse::wait(&book.dir)?;
    let log = Arc::new(Log::open(&book.p("nhat-ky.jsonl"))?);
    let ai = pool.filter(|_| cfg.sach.ai_xem_mau).map(|p| (p, cfg.sach.so_trang_mau, &*log));
    let src = extract(&book, c, cfg.may.phan_tram, ai)?;
    let pages = parse_pages(c.trang.as_deref(), src.total_pages)?;
    let set: HashSet<usize> = pages.iter().map(|p| p + 1).collect();
    let gl = load_glossary(&cfg.sach.tu_dien, c.genre(), &c.ngon_ngu)?;
    let items = items_of(&src, &set, c.chu_trong_hinh);
    let count_done = || {
        let d = load_done(&book);
        items.iter().filter(|i| done_for(&d, &i.key, &i.text).is_some()).count()
    };
    let before = count_done();
    let scans0 = if cfg.sach.doc_trang_scan { scans_left(&book, &src, &set) } else { 0 };
    let n_scans = src.no_text.iter().filter(|p| set.contains(p)).count();
    let name = c.pdf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if before < items.len() || scans0 > 0 {
        // Known from the start, so the settings screen counts right whenever
        // and however this run ends.
        let st = BookStats {
            ten: name.clone(),
            doan: items.len(),
            doan_con_thieu: items.len() - before,
            trang_scan: n_scans,
            trang_scan_con_thieu: scans0,
            ..Default::default()
        };
        write_progress(&book, c, &st, cfg.sach.doc_trang_scan, None);
    }
    let mut complete = translate(&book, &src, &set, c, cfg, pool, &gl, &log)?;
    // Book switches changed in the settings screen during the run count now.
    let now = live::latest_cfg().map(|n| n.sach).unwrap_or_else(|| cfg.sach.clone());
    if let (true, true, Some(p)) = (complete, now.viet_gon && !book.light(), pool) {
        complete = shorten(&book, &src, &set, c, p, cfg.dich.lo, &log)?;
    }
    let scans: Vec<usize> = src.no_text.iter().copied().filter(|p| set.contains(p)).collect();
    let scan_on = live::latest_cfg().map(|n| n.sach.doc_trang_scan).unwrap_or(cfg.sach.doc_trang_scan);
    if complete && !scans.is_empty() && scan_on {
        match pool {
            Some(p) => complete = read_scans(&book, &scans, p, c, &log)?,
            None => say!("Chế độ thử: bỏ qua {} trang scan (đọc ảnh cần AI thật).", scans.len()),
        }
    }
    // A half-translated book is not printed: untranslated passages would show
    // in English among Vietnamese ones. Run again to finish (cached work is
    // kept), or `dung` to build anyway.
    let out = if no_build {
        None
    } else if !complete && pool.is_some() {
        say!("Chưa dựng bản dịch vì chưa dịch xong. Chạy lại để dịch tiếp; muốn xem bản dở dang: pdf2pdf dung …");
        None
    } else {
        Some(rebuild(&book, &src, &pages, c, &gl, cfg.sach.song_ngu, cfg.sach.chi_xuat_trang_chon, &log)?)
    };
    if let (Some(_), true) = (pool, complete) {
        learn_terms(&book, &src, c, &log);
    }
    if let Some(p) = pool {
        log.ev("ai_tong_ket", json!({"ai": p.report()}));
    }
    log.ev("ket_thuc", json!({"du": complete}));
    let after = count_done();
    let d = load_done(&book);
    let mut miss_pages: Vec<&str> = items
        .iter()
        .filter(|i| done_for(&d, &i.key, &i.text).is_none())
        .filter_map(|i| i.key.split('.').next())
        .collect();
    miss_pages.dedup();
    miss_pages.sort_unstable();
    miss_pages.dedup();
    let scans1 = if scan_on { scans_left(&book, &src, &set) } else { 0 };
    let st = BookStats {
        ten: name,
        trang_scan_con_thieu: scans1,
        trang_scan_moi: scans0.saturating_sub(scans1),
        trang_thai: if complete { "xong" } else { "chua_xong" }.into(),
        giay: t0.elapsed().as_secs(),
        trang: if book.light() { 0 } else { set.len() },
        trang_scan: scans.len(),
        doan: items.len(),
        ky_tu: items.iter().map(|i| i.text.chars().count()).sum(),
        doan_da_co: before,
        doan_dich_moi: after.saturating_sub(before),
        doan_con_thieu: items.len() - after,
        trang_con_thieu: miss_pages.len(),
        ai: live::ctx().totals().minus(&ai0),
        mb: out.as_ref().and_then(|o| std::fs::metadata(o).ok()).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0),
        pdf: out.as_ref().map(|o| o.display().to_string()),
        loi: None,
        nhat_ky: Some(book.p("nhat-ky.jsonl").display().to_string()),
        ..Default::default()
    };
    log.ev("thong_ke_sach", serde_json::to_value(&st).unwrap_or_default());
    write_progress(&book, c, &st, scan_on, out.as_deref());
    Ok((complete, out, st))
}

/// `sach --chi-dung`: build from saved translations only (no AI, nothing
/// faked); passages without one stay in the source language.
fn build_book(c: &Common, cfg: &config::Config) -> Result<(PathBuf, BookStats)> {
    let t0 = std::time::Instant::now();
    let c = &c.fit();
    let book = Book::open(c)?;
    let log = Log::open(&book.p("nhat-ky.jsonl"))?;
    let src = extract(&book, c, cfg.may.phan_tram, None)?;
    let pages = parse_pages(c.trang.as_deref(), src.total_pages)?;
    let set: HashSet<usize> = pages.iter().map(|p| p + 1).collect();
    let gl = load_glossary(&cfg.sach.tu_dien, c.genre(), &c.ngon_ngu)?;
    let out = rebuild(&book, &src, &pages, c, &gl, cfg.sach.song_ngu, cfg.sach.chi_xuat_trang_chon, &log)?;
    let items = items_of(&src, &set, c.chu_trong_hinh);
    let d = load_done(&book);
    let mut miss: Vec<&str> = items.iter().filter(|i| done_for(&d, &i.key, &i.text).is_none()).filter_map(|i| i.key.split('.').next()).collect();
    let n_miss = miss.len();
    miss.sort_unstable();
    miss.dedup();
    let scans = if cfg.sach.doc_trang_scan { scans_left(&book, &src, &set) } else { 0 };
    let st = BookStats {
        ten: c.pdf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        trang_scan_con_thieu: scans,
        trang_thai: if n_miss == 0 && scans == 0 { "xong" } else { "chua_xong" }.into(),
        giay: t0.elapsed().as_secs(),
        trang: if book.light() { 0 } else { set.len() },
        trang_scan: src.no_text.iter().filter(|p| set.contains(p)).count(),
        doan: items.len(),
        ky_tu: items.iter().map(|i| i.text.chars().count()).sum(),
        doan_da_co: items.len() - n_miss,
        doan_con_thieu: n_miss,
        trang_con_thieu: miss.len(),
        mb: std::fs::metadata(&out).map(|m| m.len() as f64 / 1e6).unwrap_or(0.0),
        nhat_ky: Some(book.p("nhat-ky.jsonl").display().to_string()),
        ..Default::default()
    };
    write_progress(&book, c, &st, cfg.sach.doc_trang_scan, Some(&out));
    Ok((out, st))
}

// ---------- progress, for the settings screen ----------

/// How far a book is, kept small next to its work (`tien-do.json`) so the
/// settings screen can show it without reading the big files.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Progress {
    /// The source PDF (name; size to tell two books of one name apart).
    pub ten: String,
    pub kich_thuoc: u64,
    pub doan: usize,
    pub da_dich: usize,
    /// Scanned pages to read (0 when they are left out), and read.
    #[serde(default)]
    pub trang_scan: usize,
    #[serde(default)]
    pub scan_xong: usize,
    pub xong: bool,
    /// Pages of the run ("" = whole book).
    #[serde(default)]
    pub trang: String,
    pub pdf: Option<String>,
    /// Counted from the saved files, not by a run (old work, or only part read).
    #[serde(default)]
    pub uoc_tinh: bool,
}

impl Progress {
    /// (done, all): passages, a scanned page counted as `SCAN_UNITS` of them.
    pub fn units(&self) -> (usize, usize) {
        const SCAN_UNITS: usize = 8;
        (self.da_dich + self.scan_xong * SCAN_UNITS, self.doan + self.trang_scan * SCAN_UNITS)
    }
}

pub const PROGRESS_FILE: &str = "tien-do.json";

fn write_progress(book: &Book, c: &Common, st: &BookStats, scan_on: bool, out: Option<&Path>) {
    let old = std::fs::read(book.t(PROGRESS_FILE)).ok().and_then(|b| serde_json::from_slice::<Progress>(&b).ok());
    let p = Progress {
        ten: st.ten.clone(),
        kich_thuoc: book.bytes.len() as u64,
        doan: st.doan,
        da_dich: st.doan - st.doan_con_thieu,
        trang_scan: if scan_on { st.trang_scan } else { 0 },
        scan_xong: if scan_on { st.trang_scan - st.trang_scan_con_thieu } else { 0 },
        xong: st.trang_thai == "xong",
        trang: c.trang.clone().unwrap_or_default(),
        pdf: out.map(|o| o.display().to_string()).or_else(|| old.and_then(|o| o.pdf)),
        uoc_tinh: false,
    };
    let _ = write_atomic(&book.t(PROGRESS_FILE), &serde_json::to_vec_pretty(&p).unwrap_or_default());
}

/// The work folder of `pdf` under `work` (`<slug>-<6 of its hash>`), if any.
/// `hash` gives the file's hash when the name alone does not tell.
/// Work folder of a PDF under the `thu_muc` setting `work`: in the book store
/// by its hash, else in the old layout (`work/<slug>-<hex6>`).
pub fn work_dir_of(work: &Path, pdf: &Path, hash: &dyn Fn(&Path) -> Option<String>) -> Option<PathBuf> {
    kho::store_for(work).locate(pdf, hash)
}

/// Old layout: found by name, by the file's hash when needed.
pub fn legacy_work_dir(work: &Path, pdf: &Path, hash: &dyn Fn(&Path) -> Option<String>) -> Option<PathBuf> {
    let stem = pdf.file_stem()?.to_string_lossy().to_string();
    let pre = format!("{}-", slug(&stem));
    let cands: Vec<PathBuf> = std::fs::read_dir(work)
        .ok()?
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            n.len() == pre.len() + 6 && n.starts_with(&pre) && n[pre.len()..].chars().all(|c| c.is_ascii_hexdigit())
        })
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    if cands.is_empty() {
        return None;
    }
    let size = std::fs::metadata(pdf).map(|m| m.len()).unwrap_or(0);
    if let [one] = cands.as_slice() {
        let known = std::fs::read(one.join(PROGRESS_FILE)).ok().and_then(|b| serde_json::from_slice::<Progress>(&b).ok());
        if known.is_some_and(|k| k.kich_thuoc == size) {
            return Some(one.clone());
        }
    }
    let h = hash(pdf)?;
    let want = format!("{pre}{}", &h[..6]);
    cands.into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == want))
}

/// Pages of a PDF (`None` = not readable).
pub fn pdf_pages(pdf: &Path) -> Option<usize> {
    if tep::Fmt::of(pdf) != Some(tep::Fmt::Pdf) {
        return None;
    }
    render::page_count(&std::fs::read(pdf).ok()?).ok()
}

/// Why `pdf` is over the book's size limits (`toi_da_trang`, `toi_da_mb`),
/// `None` = within them. `pages` = its page count when known.
pub fn over_limit(s: &config::Sach, bytes: u64, pages: Option<usize>) -> Option<String> {
    let mb = bytes as f64 / 1_048_576.0;
    if s.toi_da_mb > 0 && mb > s.toi_da_mb as f64 {
        return Some(format!("{mb:.1} MB > {} MB", s.toi_da_mb));
    }
    match pages {
        Some(n) if s.toi_da_trang > 0 && n > s.toi_da_trang => Some(format!("{n} trang > {}", s.toi_da_trang)),
        _ => None,
    }
}

/// blake3 of a file, first 16 hex (what `Book::open` names the work after).
pub fn file_hash(pdf: &Path) -> Option<String> {
    let bytes = std::fs::read(pdf).ok()?;
    Some(blake3::hash(&bytes).to_hex()[..16].to_string())
}

/// How far the book of work folder `dir` is: `tien-do.json` when it is newer
/// than the translations, else counted from `nguon.json` + `ban-dich.json`
/// (and saved). `None` = nothing read from this book yet.
pub fn progress_of(dir: &Path, pdf: &Path, sach: &config::Sach) -> Option<Progress> {
    let base = dir;
    let dir = &theloai::dir_in(base, &sach.the_loai);
    if !dir.is_dir() {
        return None;
    }
    let mtime = |n: &str| std::fs::metadata(dir.join(n)).and_then(|m| m.modified()).ok();
    let saved = std::fs::read(dir.join(PROGRESS_FILE)).ok().and_then(|b| serde_json::from_slice::<Progress>(&b).ok());
    if saved.is_some() && mtime(PROGRESS_FILE) >= mtime("ban-dich.json").max(mtime("nguon-scan.json")) {
        return saved;
    }
    let src: Source = serde_json::from_slice(&std::fs::read(base.join("nguon.json")).ok()?).ok()?;
    // The pages of the last run ("" = all), as the run counts them.
    let trang = saved.as_ref().map(|s| s.trang.clone()).unwrap_or_default();
    let want: Option<HashSet<usize>> =
        (!trang.is_empty()).then(|| parse_pages(Some(&trang), src.total_pages).ok()).flatten().map(|v| v.into_iter().map(|p| p + 1).collect());
    let wanted = |p: usize| want.as_ref().is_none_or(|w| w.contains(&p));
    let set: HashSet<usize> = src.pages.iter().map(|p| p.page).filter(|p| wanted(*p)).collect();
    let items = items_of(&src, &set, sach.chu_trong_hinh);
    let scans: Vec<usize> = if sach.doc_trang_scan { src.no_text.iter().copied().filter(|p| wanted(*p)).collect() } else { Vec::new() };
    let ss = if scans.is_empty() { Default::default() } else { scan::load(&dir.join("nguon-scan.json")) };
    let scan_xong = scans.iter().filter(|p| ss.contains_key(p)).count();
    let done: BTreeMap<String, Done> = std::fs::read(dir.join("ban-dich.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let n_done = items.iter().filter(|i| done_for(&done, &i.key, &i.text).is_some()).count();
    // Only part of the book read so far: scale to the whole.
    let read = src.pages.len() + src.no_text.len();
    let part = want.is_none() && read > 0 && read < src.total_pages;
    let total = if part { items.len() * src.total_pages / read } else { items.len() };
    let p = Progress {
        ten: pdf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        kich_thuoc: std::fs::metadata(pdf).map(|m| m.len()).unwrap_or(0),
        doan: total.max(n_done),
        da_dich: n_done,
        trang_scan: scans.len(),
        scan_xong,
        xong: saved.as_ref().is_some_and(|s| s.xong) && n_done >= items.len() && scan_xong == scans.len(),
        trang,
        // A run of this version told the counts: only the number has grown since.
        uoc_tinh: part || saved.as_ref().is_none_or(|s| s.uoc_tinh),
        pdf: saved.and_then(|s| s.pdf),
    };
    let _ = write_atomic(&dir.join(PROGRESS_FILE), &serde_json::to_vec_pretty(&p).unwrap_or_default());
    Some(p)
}

/// What one book's run did, for the summary at the end and `thong-ke.json`.
#[derive(Serialize, Default, Clone)]
struct BookStats {
    ten: String,
    /// "xong" | "chua_xong" | "loi"
    trang_thai: String,
    giay: u64,
    trang: usize,
    trang_scan: usize,
    /// Scanned pages still to read; read by this run.
    trang_scan_con_thieu: usize,
    trang_scan_moi: usize,
    doan: usize,
    ky_tu: usize,
    doan_da_co: usize,
    doan_dich_moi: usize,
    doan_con_thieu: usize,
    trang_con_thieu: usize,
    #[serde(serialize_with = "ser_totals")]
    ai: pool::Totals,
    mb: f64,
    pdf: Option<String>,
    loi: Option<String>,
    nhat_ky: Option<String>,
    /// The project (id) and the book's key in it, to run it again.
    du_an: String,
    khoa: String,
}

impl BookStats {
    /// Figures of one more round of the same book.
    fn add_round(&mut self, b: &BookStats) {
        self.giay += b.giay;
        self.doan_dich_moi += b.doan_dich_moi;
        self.trang_scan_moi += b.trang_scan_moi;
        self.ai.add(&b.ai);
    }
}

fn ser_totals<S: serde::Serializer>(t: &pool::Totals, s: S) -> std::result::Result<S::Ok, S::Error> {
    json!({"goi": t.calls, "ok": t.ok, "loi": t.fails, "token_vao": t.fresh_in, "cache_doc": t.cache_read,
        "cache_ghi": t.cache_write, "token_ra": t.out, "usd_quy_doi": t.usd})
    .serialize(s)
}

/// 9725 → "2 giờ 42 phút 05 giây".
fn hms_vi(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h} giờ {m:02} phút {s:02} giây")
    } else if m > 0 {
        format!("{m} phút {s:02} giây")
    } else {
        format!("{s} giây")
    }
}

/// 1234567 → "1.234.567".
fn num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

/// 31_234_567 → "31,2 triệu"; small numbers as they are.
fn big(n: u64) -> String {
    match n {
        0..=99_999 => num(n),
        100_000..=999_999_999 => format!("{:.1} triệu", n as f64 / 1e6).replace('.', ","),
        _ => format!("{:.2} tỷ", n as f64 / 1e9).replace('.', ","),
    }
}

/// The summary at the end of a run: per book, then totals and per AI.
fn print_summary(books: &[BookStats], secs: u64, started: &chrono::DateTime<chrono::Local>, pool: Option<&Pool>) {
    let line = "═".repeat(64);
    let thin = "─".repeat(64);
    let n_ok = books.iter().filter(|b| b.trang_thai == "xong").count();
    let n_left = books.iter().filter(|b| b.trang_thai == "chua_xong").count();
    let n_err = books.iter().filter(|b| b.trang_thai == "loi").count();
    say!("\n{line}");
    say!("  THỐNG KÊ LẦN CHẠY");
    say!("{line}");
    say!("  Thời gian    {}  (bắt đầu {}, kết thúc {})", hms_vi(secs), started.format("%H:%M %d/%m"), chrono::Local::now().format("%H:%M %d/%m"));
    say!("  Sách         {} xong · {} chưa xong · {} lỗi  (tổng {})", n_ok, n_left, n_err, books.len());
    let mut all = pool::Totals::default();
    let (mut pages, mut segs, mut new, mut miss, mut chars) = (0, 0, 0, 0, 0);
    for (i, b) in books.iter().enumerate() {
        all.add(&b.ai);
        pages += b.trang;
        segs += b.doan;
        new += b.doan_dich_moi;
        miss += b.doan_con_thieu;
        chars += b.ky_tu;
        let tag = match b.trang_thai.as_str() {
            "xong" => "XONG",
            "chua_xong" => "CHƯA XONG",
            _ => "LỖI",
        };
        say!("{thin}");
        say!("  [{}] {}", i + 1, b.ten);
        say!("      Kết quả    {tag} · {}", hms_vi(b.giay));
        if let Some(e) = &b.loi {
            say!("      Lỗi        {e}");
            continue;
        }
        let scan = if b.trang_scan > 0 { format!(" (trong đó {} trang scan)", b.trang_scan) } else { String::new() };
        if b.trang > 0 {
            say!("      Trang      {}{scan}", num(b.trang as u64));
        }
        say!(
            "      Đoạn       {} · dịch mới {} · đã có từ trước {} · còn thiếu {}",
            num(b.doan as u64), num(b.doan_dich_moi as u64), num(b.doan_da_co as u64), num(b.doan_con_thieu as u64)
        );
        if b.doan_con_thieu > 0 {
            say!("      Thiếu ở    {} trang — chạy lại để dịch tiếp", num(b.trang_con_thieu as u64));
        }
        say!("      Ký tự gốc  {}", big(b.ky_tu as u64));
        if b.ai.calls > 0 {
            let mins = (b.giay as f64 / 60.0).max(1.0 / 60.0);
            say!(
                "      AI         {} lần gọi ({} lỗi) · token vào {} · ra {} · ≈ {:.2} USD",
                num(b.ai.calls), num(b.ai.fails), big(b.ai.tokens_in()), big(b.ai.out), b.ai.usd
            );
            say!("      Tốc độ     {:.0} đoạn/phút", b.doan_dich_moi as f64 / mins);
        }
        if let Some(p) = &b.pdf {
            say!("      Bản dịch   {p} ({:.1} MB)", b.mb);
        }
    }
    say!("{thin}");
    say!("  TỔNG");
    say!("      Trang {} · đoạn {} · dịch mới {} · còn thiếu {} · ký tự {}", num(pages as u64), num(segs as u64), num(new as u64), num(miss as u64), big(chars as u64));
    if all.calls > 0 {
        say!("      Lần gọi AI   {} (được {}, lỗi {})", num(all.calls), num(all.ok), num(all.fails));
        say!(
            "      Token vào    {}  (mới {} · đọc cache {} · ghi cache {})",
            big(all.tokens_in()), big(all.fresh_in), big(all.cache_read), big(all.cache_write)
        );
        say!("      Token ra     {}", big(all.out));
        say!("      Quy đổi      ≈ {:.2} USD (dùng gói thuê bao thì không trừ tiền)", all.usd);
        if secs > 0 {
            say!("      Trung bình   {:.0} đoạn/phút · {} token/phút", new as f64 * 60.0 / secs as f64, big((all.tokens_in() + all.out) * 60 / secs));
        }
    }
    if let Some(p) = pool {
        say!("  Từng AI");
        p.print_report();
    }
    say!("{line}");
}

/// Books of a project to run: `only` (keys, file names or paths, from the
/// command line) or the ticked ones (`tep`), within the size limits.
fn project_books(p: &duan::Project, cfg: &config::Config, only: &[String], quiet: bool) -> Vec<duan::Book> {
    let mut books = p.books();
    let canon = |x: &Path| std::fs::canonicalize(x).ok();
    let matches = |b: &duan::Book, w: &str| b.key == w || file_name(&b.path) == w || (Path::new(w).is_absolute() && canon(Path::new(w)) == canon(&b.path));
    let want: Vec<&String> = if only.is_empty() { cfg.sach.tep.iter().collect() } else { only.iter().collect() };
    if !want.is_empty() {
        for w in &want {
            if !quiet && !books.iter().any(|b| matches(b, w)) {
                say!("Không thấy \"{w}\" trong dự án {} — bỏ qua.", p.meta.ten);
            }
        }
        books.retain(|b| want.iter().any(|w| matches(b, w)));
    }
    // The same file twice in the project (two folders): once.
    let mut seen = HashSet::new();
    books.retain(|b| std::fs::metadata(&b.path).map(|m| seen.insert((file_name(&b.path), m.len()))).unwrap_or(true));
    // Size limits (a file named on the command line is always done).
    if only.is_empty() && (cfg.sach.toi_da_trang > 0 || cfg.sach.toi_da_mb > 0) {
        books.retain(|b| {
            let bytes = std::fs::metadata(&b.path).map(|m| m.len()).unwrap_or(0);
            let pages = if cfg.sach.toi_da_trang > 0 { pdf_pages(&b.path) } else { None };
            match over_limit(&cfg.sach, bytes, pages) {
                Some(why) => {
                    if !quiet {
                        say!("Bỏ qua {} ({why} — giới hạn trong tab Chọn sách).", b.key);
                    }
                    false
                }
                None => true,
            }
        });
    }
    books
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// The projects `du-an chay` runs: named ones, else the ticked ones, else
/// the one open last; `tep` given as a path and no name: the project of that file.
fn projects_to_run(names: &[String], all: bool, only: &[String]) -> Result<Vec<duan::Project>> {
    if all {
        return Ok(duan::Project::list());
    }
    if !names.is_empty() {
        return names.iter().map(|n| duan::Project::find(n).ok_or_else(|| anyhow!("không có dự án \"{n}\" (xem: pdf2pdf du-an)"))).collect();
    }
    // F5 in the settings screen: the open project and the ticked ones.
    let plan = duan::take_plan();
    if !plan.is_empty() {
        return Ok(plan);
    }
    if let Some(f) = only.iter().find(|w| Path::new(w.as_str()).is_file()) {
        if let Some((p, _)) = duan::Project::holding(Path::new(f)) {
            return Ok(vec![p]);
        }
    }
    let ticked: Vec<duan::Project> = duan::Project::list().into_iter().filter(|p| p.meta.chon).collect();
    if !ticked.is_empty() {
        return Ok(ticked);
    }
    duan::last_open().map(|p| vec![p]).ok_or_else(|| anyhow!("chưa chọn dự án nào (tab Dự án trong DICH-SACH.bat, hoặc: pdf2pdf du-an chay <tên>)"))
}

/// The project the settings screen opens: the one holding `what` (a
/// project folder, a book folder, a PDF), else the last one opened.
fn project_for_ui(what: Option<&Path>) -> Result<duan::Project> {
    let old = Path::new("sach");
    match what {
        Some(p) if p.is_file() => {
            if let Some((pr, _)) = duan::Project::holding(p) {
                return Ok(pr);
            }
            let mut pr = match duan::last_open().or_else(|| duan::Project::list().into_iter().next()) {
                Some(pr) => pr,
                None => duan::Project::create("Dự án đầu tiên", None)?,
            };
            pr.add_source(p)?;
            Ok(pr)
        }
        Some(p) if duan::is_project(p) || p.join(config::FILE_NAME).is_file() || !p.exists() => {
            claude::ensure_dir(p)?;
            duan::Project::for_folder(p)
        }
        Some(p) => {
            let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
            let found = duan::Project::list()
                .into_iter()
                .find(|pr| pr.meta.nguon.iter().any(|s| std::fs::canonicalize(&s.duong_dan).ok().as_deref() == Some(c.as_path())));
            if let Some(pr) = found {
                return Ok(pr);
            }
            let name = c.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Dự án".into());
            let from = duan::last_open().map(|p| p.dir);
            let mut pr = duan::Project::create(&name, from.as_deref())?;
            pr.add_source(&c)?;
            Ok(pr)
        }
        None => {
            if let Some(p) = duan::last_open() {
                return Ok(p);
            }
            if old.join(config::FILE_NAME).is_file() || std::fs::read_dir(old).is_ok_and(|mut d| d.next().is_some()) {
                return duan::Project::for_folder(old);
            }
            match duan::Project::list().into_iter().next() {
                Some(p) => Ok(p),
                None => duan::Project::create("Dự án đầu tiên", None),
            }
        }
    }
}

/// `sach <folder>`: an old book folder runs as its project (made once).
fn run_folder(folder: &Path, cfg_path: Option<&Path>, only: &[String], thu: bool, chi_dung: bool) -> Result<()> {
    claude::ensure_dir(folder)?;
    let p = duan::Project::for_folder(folder)?;
    if !duan::is_project(folder) {
        say!("Thư mục {} chạy như dự án \"{}\" (bản dịch: {}).", folder.display(), p.meta.ten, p.out_root().display());
    }
    run_projects(&[p], cfg_path, only, thu, chi_dung)
}

const LAST_RUN_FILE: &str = "lan-chay-cuoi.json";

/// One project of a run.
struct Part {
    p: duan::Project,
    path: PathBuf,
    cfg: config::Config,
    list: Vec<duan::Book>,
}

/// A book being worked on in its own thread.
struct Going {
    pi: usize,
    name: String,
    ctx: Arc<live::Ctx>,
    out_dir: PathBuf,
    t0: std::time::Instant,
    th: std::thread::JoinHandle<Result<(bool, Option<PathBuf>, BookStats)>>,
}

fn common_of(cfg: &config::Config, pdf: &Path, work: &Path) -> Common {
    Common {
        pdf: pdf.to_path_buf(),
        trang: (!cfg.sach.trang.trim().is_empty()).then(|| cfg.sach.trang.clone()),
        thu_muc: work.to_path_buf(),
        ngon_ngu: cfg.sach.ngon_ngu.clone(),
        chu_trong_hinh: cfg.sach.chu_trong_hinh,
        the_loai: Some(cfg.sach.the_loai.clone()),
        ghi_chu: cfg.sach.ghi_chu.clone(),
    }
}

/// `du-an cap-nhat`: put the edited term table into the finished books and
/// build only those it changes. No AI. Books translated before there was a
/// table are mined first.
fn update_projects(projects: &[duan::Project], only: &[String], open: bool) -> Result<()> {
    let hashes = kho::Hashes::load(Path::new(kho::DEFAULT_WORK));
    let mut list = Vec::new();
    let mut tables: Vec<PathBuf> = Vec::new();
    let mut unread = 0;
    for p in projects {
        let cfg = config::load(&p.cfg_path())?;
        let work = cfg.sach.thu_muc_lam_viec.clone();
        for b in project_books(p, &cfg, only, false) {
            let prog = work_dir_of(&work, &b.path, &|q| hashes.get(q)).and_then(|d| progress_of(&d, &b.path, &cfg.sach));
            if !prog.is_some_and(|g| g.xong) {
                continue;
            }
            let c = common_of(&cfg, &b.path, &work).fit();
            let learn = || -> Result<()> {
                let book = Book::open(&c)?;
                let src = extract(&book, &c, cfg.may.phan_tram, None)?;
                learn_terms(&book, &src, &c, &Log::open(&book.p("nhat-ky.jsonl"))?);
                Ok(())
            };
            if let Err(e) = learn() {
                say!("Bỏ qua {}: {e:#}", b.key);
                unread += 1;
                continue;
            }
            let t = bangtu::path_in(c.genre(), &c.ngon_ngu);
            if !tables.contains(&t) {
                // A table that cannot be read must not pass for one without edits.
                bangtu::load(&t)?;
                tables.push(t);
            }
            list.push((p.out_dir(&b), b.key.clone(), c, cfg.clone()));
        }
    }
    hashes.save();
    if list.is_empty() {
        bail!("chưa có sách nào dịch xong để cập nhật");
    }
    if open {
        for t in &tables {
            let t = std::path::absolute(t)?;
            ui::open_path(&t, true)?;
            say!("Đã mở bảng từ: {}", t.display());
        }
        return Ok(());
    }
    let (mut built, mut same, mut failed) = (0, 0, unread);
    for (out_dir, name, c, cfg) in &list {
        let one = || -> Result<bool> {
            let book = Book::open(c)?;
            let src = extract(&book, c, cfg.may.phan_tram, None)?;
            let (done, n) = load_worded(&book, &src, c);
            let was = TermState::load(&book).dung;
            if if was.is_empty() { n == 0 } else { was == done_hash(&done) } {
                return Ok(false);
            }
            say!("\n>>> {name}");
            let (out, _) = build_book(c, cfg)?;
            claude::ensure_dir(out_dir)?;
            let dst = out_dir.join(file_name(&out));
            if let Err(e) = std::fs::copy(&out, &dst) {
                // Built, but not where the user reads it: try again next time.
                TermState { dung: "chua-chep".into(), ..TermState::load(&book) }.save(&book);
                return Err(e).with_context(|| format!("chép vào {} (đang mở file đó?)", dst.display()));
            }
            Ok(true)
        };
        match one() {
            Ok(true) => built += 1,
            Ok(false) => same += 1,
            Err(e) => {
                failed += 1;
                say!("Lỗi với {name}: {e:#}");
            }
        }
    }
    say!("\nCập nhật theo bảng từ (không gọi AI): {built} sách dựng lại, {same} sách không đổi, {failed} lỗi.");
    for t in &tables {
        say!("Bảng từ: {}", std::path::absolute(t).unwrap_or_else(|_| t.clone()).display());
    }
    if failed > 0 {
        bail!("có sách chưa cập nhật được");
    }
    Ok(())
}

/// Run projects in order with one AI queue (`Pool`). The next book starts
/// when none is open, or as soon as an AI has nothing to do (this book is
/// being built, or waits for its last calls) and the machine has room:
/// `[may] sach_cung_luc` books at most. While it runs, the settings files are followed and the run screen takes keys
/// (pause, stop gently, leave a book, open the settings): `live`.
fn run_projects(projects: &[duan::Project], cfg_path: Option<&Path>, only: &[String], thu: bool, chi_dung: bool) -> Result<()> {
    let live_run = !thu && !chi_dung;
    let mut parts: Vec<Part> = Vec::new();
    for p in projects {
        let path = cfg_path.filter(|_| projects.len() == 1).map(Path::to_path_buf).unwrap_or_else(|| p.cfg_path());
        if !path.exists() {
            config::create(&p.dir, None, Path::new(kho::DEFAULT_WORK))?;
        }
        let cfg = config::load(&path)?;
        let list = project_books(p, &cfg, only, false);
        if list.is_empty() {
            say!("Dự án \"{}\" chưa có sách nào cần dịch — bỏ qua.", p.meta.ten);
            continue;
        }
        claude::ensure_dir(&p.out_root())?;
        if live_run {
            if let Some(pid) = live::running_elsewhere(&p.out_root()) {
                say!(
                    "Dự án \"{}\" đang được dịch ở một cửa sổ khác (tiến trình {pid}) — bỏ qua. Thay đổi trong màn hình cài đặt tự áp dụng vào lần chạy đó.",
                    p.meta.ten
                );
                continue;
            }
        }
        config::remember(Path::new(kho::DEFAULT_WORK), &path);
        parts.push(Part { p: p.clone(), path, cfg, list });
    }
    if parts.is_empty() {
        bail!("không có sách nào cần dịch");
    }
    let multi = parts.len() > 1;
    let label = |p: &duan::Project, b: &duan::Book| if multi { format!("{} › {}", p.meta.ten, b.key) } else { b.key.clone() };
    let all_names = |parts: &[Part]| parts.iter().flat_map(|x| x.list.iter().map(|b| label(&x.p, b))).collect::<Vec<_>>();
    let work = parts[0].cfg.sach.thu_muc_lam_viec.clone();
    let pool: Option<Arc<Pool>> = if live_run { Some(Arc::new(build_pool(&parts[0].cfg, &work)?)) } else { None };
    if let Some(p) = &pool {
        live::set_pool(p.clone());
    }
    live::set_books(&all_names(&parts));
    let screen = if live_run { live::Screen::start(&parts[0].p.dir) } else { None };
    let awake = sys::KeepAwake::new();
    // What the PC does at the end: the settings of the first (open) project,
    // followed while the run goes on; key Z changes it too.
    let after_of = |c: &config::Config| sys::AfterRun::from_key(&c.may.khi_xong).unwrap_or(sys::AfterRun::Nothing);
    let first_cfg = parts[0].path.clone();
    let stamp = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let (mut after_was, mut after_seen) = (after_of(&parts[0].cfg), stamp(&first_cfg));
    live::set_after(if live_run { after_was } else { sys::AfterRun::Nothing });
    let mut again = again::Again::default();
    // Passages, scanned pages and books done in this round; earlier rounds' figures.
    let mut gained = 0usize;
    let mut before: HashMap<String, BookStats> = HashMap::new();
    let mut gave_up = String::new();
    let mut round_over = false;
    let started = chrono::Local::now();
    let t_run = std::time::Instant::now();
    let secs_ago = |t: Option<std::time::Instant>, s: f32| t.is_some_and(|t| t.elapsed().as_secs_f32() >= s);
    // (project, book), in the order they end; put back in start order below.
    let mut results: Vec<(usize, BookStats)> = Vec::new();
    let (mut ok, mut left, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    let mut met: Vec<String> = Vec::new();
    let mut going: Vec<Going> = Vec::new();
    let mut watch: HashMap<usize, live::Watcher> = HashMap::new();
    let (mut stop, mut first, mut cur) = (false, true, usize::MAX);
    let mut hungry: Option<std::time::Instant> = None;
    let mut looked: Option<std::time::Instant> = None;
    loop {
        if live_run && secs_ago(Some(t_run), 1.0) && stamp(&first_cfg) != after_seen {
            // Half written by the settings screen: tried again next time.
            if let Ok(c) = config::load(&first_cfg) {
                after_seen = stamp(&first_cfg);
                if after_of(&c) != after_was {
                    after_was = after_of(&c);
                    live::set_after(after_was);
                    say!("Cài đặt mới: khi chạy xong — {}.", after_was.label());
                }
            }
        }
        // Every book had its turn (or no AI is left): again, by kind of trouble.
        if std::mem::take(&mut round_over) {
            let auto = config::load(&first_cfg).map(|c| c.dich.tu_chay_lai).unwrap_or(parts[0].cfg.dich.tu_chay_lai);
            let (Some(p), true) = (pool.as_ref().filter(|_| !live::draining()), auto) else { break };
            let todo: Vec<again::Unfinished> = results
                .iter()
                .filter(|(_, s)| s.trang_thai != "xong" && !live::skipped(&s.ten))
                .filter_map(|(pi, s)| {
                    // Unticked meanwhile: not in the list any more, left alone.
                    let b = parts[*pi].list.iter().find(|b| label(&parts[*pi].p, b) == s.ten)?;
                    Some(again::Unfinished {
                        name: s.ten.clone(),
                        error: s.loi.clone(),
                        file_gone: !b.path.exists(),
                        only_scans: s.doan_con_thieu == 0 && s.trang_scan_con_thieu > 0,
                    })
                })
                .collect();
            let waiting = parts
                .iter()
                .flat_map(|x| x.list.iter().map(|b| label(&x.p, b)))
                .filter(|n| !met.contains(n) && !live::skipped(n))
                .count();
            if todo.is_empty() && waiting == 0 {
                break;
            }
            let plan = match again.plan(&todo, waiting, std::mem::take(&mut gained), &p.health()) {
                Ok(plan) => plan,
                Err(why) => {
                    say!("Không tự chạy lại nữa: {why}.");
                    gave_up = why;
                    break;
                }
            };
            live::wait_again(&plan.books);
            let n = plan.books.len() + waiting;
            say!("Còn {n} sách chưa xong ({}) — tự chạy lại sau {}.", plan.why, live::hms(plan.wait.as_secs()));
            let t = std::time::Instant::now();
            while t.elapsed() < plan.wait && !live::draining() {
                live::set_note(Some(format!("CHỜ {} rồi tự chạy lại {n} sách — {}", live::hms((plan.wait - t.elapsed()).as_secs()), plan.why)));
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            live::set_note(None);
            if live::draining() {
                break;
            }
            p.revive();
            for name in &plan.books {
                met.retain(|n| n != name);
                left.retain(|n| n != name);
                failed.retain(|n| n != name);
                if let Some(k) = results.iter().position(|(_, s)| &s.ten == name) {
                    let (_, s) = results.remove(k);
                    before.entry(name.clone()).or_default().add_round(&s);
                }
            }
            (stop, cur, looked) = (false, usize::MAX, None);
        }
        // Books that ended.
        while let Some(k) = going.iter().position(|g| g.th.is_finished()) {
            let g = going.remove(k);
            let name = g.name;
            let r = g.th.join().unwrap_or_else(|_| Err(anyhow!("lỗi bất ngờ trong chương trình khi làm sách này")));
            match r {
                Ok((mut complete, out, mut st)) => {
                    st.ten = name.clone();
                    gained += st.doan_dich_moi + st.trang_scan_moi + complete as usize;
                    if let Some(o) = out {
                        let mut file = file_name(&o);
                        if chi_dung && st.trang_thai != "xong" {
                            file = tep::unfinished_name(&file);
                        }
                        let dst = g.out_dir.join(file);
                        let copied = std::fs::copy(&o, &dst);
                        live::set_pdf(&name, if copied.is_ok() { &dst } else { &o });
                        if let Err(e) = &copied {
                            say!("Không chép được bản dịch của {name} vào {} ({e}) — đang mở file đó? Bản gốc: {}", dst.display(), o.display());
                        }
                        // Not where the user reads it: not finished (tried again).
                        if copied.is_err() {
                            complete = false;
                            st.trang_thai = "chua_xong".into();
                            st.loi = Some(format!("không chép được bản dịch vào {} (đang mở file đó?)", dst.display()));
                        }
                        st.pdf = Some(if copied.is_ok() { dst } else { o }.display().to_string());
                    }
                    if complete {
                        ok.push(name.clone());
                        live::end_book(&name, live::BookState::Done, "");
                    } else {
                        left.push(name.clone());
                        if g.ctx.leaving() {
                            st.loi = Some("bỏ giữa chừng theo lệnh (chạy lại để dịch tiếp)".into());
                            say!("Đã bỏ {name} — sang sách sau.");
                            live::end_book(&name, live::BookState::Skip, "bỏ giữa chừng");
                        } else if chi_dung {
                            live::end_book(&name, live::BookState::Left, "");
                        } else if live::draining() {
                            live::end_book(&name, live::BookState::Left, "dừng êm");
                            stop = true;
                        } else if pool.as_ref().is_some_and(|p| !p.all_out()) {
                            // Something of this book only (scans no AI reads, passages
                            // refused every time): the other books go on.
                            live::end_book(&name, live::BookState::Left, "chưa xong");
                            say!("{name} chưa xong (xem nhật ký) — làm tiếp sách sau.");
                        } else {
                            live::end_book(&name, live::BookState::Left, "hết hạn mức");
                            say!("Mọi AI đều đã hết hạn mức — dừng. Phần đã dịch được giữ.");
                            stop = true;
                        }
                    }
                    results.push((g.pi, st));
                }
                Err(e) => {
                    say!("Lỗi với {name}: {e:#}");
                    let st = BookStats {
                        ten: name.clone(),
                        trang_thai: "loi".into(),
                        giay: g.t0.elapsed().as_secs(),
                        loi: Some(format!("{e:#}")),
                        ..Default::default()
                    };
                    results.push((g.pi, st));
                    failed.push(name.clone());
                    live::end_book(&name, live::BookState::Error, "");
                }
            }
            looked = None;
        }
        watch.retain(|pi, _| *pi == cur || going.iter().any(|g| g.pi == *pi));
        stop |= live::draining() && going.is_empty();
        if going.is_empty() && stop {
            round_over = true;
            continue;
        }
        // Another book besides the open ones?
        if !going.is_empty() {
            let most = live::newest_cfg(&parts[cur].path).unwrap_or_else(|| parts[cur].cfg.clone()).may.sach_cung_luc.max(1);
            let idle = !stop && !live::draining() && going.len() < most && going.iter().all(|g| g.ctx.is_read()) && pool.as_ref().is_some_and(|p| p.hungry());
            if !idle {
                hungry = None;
            } else if hungry.is_none() {
                hungry = Some(std::time::Instant::now());
            }
            // Idle for a moment (not just between two steps), nothing found lately, room.
            let go = secs_ago(hungry, 1.5) && (looked.is_none() || secs_ago(looked, 15.0)) && pool.as_ref().is_some_and(|p| p.gate.room());
            if !go {
                std::thread::sleep(std::time::Duration::from_millis(200));
                continue;
            }
        }
        looked = Some(std::time::Instant::now());
        // The next book, from the first project still at work. Settings and
        // book lists as they are now (changed in the settings screen while the
        // others ran: unticked books are left out, new ones join).
        let from = going.iter().map(|g| g.pi).min().unwrap_or(if cur == usize::MAX { 0 } else { cur });
        let mut next = None;
        for pi in from..parts.len() {
            if live_run && !first {
                if let Ok(c) = config::load(&parts[pi].path) {
                    parts[pi].cfg = c;
                }
                let l = project_books(&parts[pi].p, &parts[pi].cfg, only, true);
                parts[pi].list = l;
                live::set_books(&all_names(&parts));
            }
            let part = &parts[pi];
            if let Some(b) = part.list.iter().find(|b| !met.contains(&label(&part.p, b)) && !live::skipped(&label(&part.p, b))) {
                next = Some((pi, b.clone()));
                break;
            }
        }
        let Some((pi, book)) = next else {
            round_over = going.is_empty();
            continue;
        };
        // A project with other AIs waits: the lanes follow one choice at a time.
        let same_ai = |a: usize, b: usize| serde_json::to_string(&parts[a].cfg.ai).ok() == serde_json::to_string(&parts[b].cfg.ai).ok();
        if going.iter().any(|g| g.pi != pi && !same_ai(g.pi, pi)) {
            continue;
        }
        if let Some(p) = pool.as_ref().filter(|_| !first) {
            for m in p.apply(&parts[pi].cfg) {
                say!("Cài đặt: {m}");
            }
            for m in p.join(&parts[pi].cfg, &work) {
                say!("{m}");
            }
        }
        first = false;
        let part = &parts[pi];
        if pi != cur {
            cur = pi;
            if multi {
                say!("\n=== Dự án: {} ({} sách) ===", part.p.meta.ten, part.list.len());
            }
        }
        if live_run {
            watch.entry(pi).or_insert_with(|| live::Watcher::start(part.path.clone(), &part.p.out_root()));
        }
        let name = label(&part.p, &book);
        met.push(name.clone());
        let i = part.list.iter().position(|b| b == &book).unwrap_or(0);
        let along = if going.is_empty() { "" } else { "  (dịch gối đầu: AI đang rảnh)" };
        say!("\n>>> [{}/{}] {name}{along}", i + 1, part.list.len());
        let cfg = part.cfg.clone();
        let out_dir = part.p.out_dir(&book);
        let c = common_of(&cfg, &book.path, &work);
        // Small text / subtitle files still to come: they can share its calls.
        let light = |b: &duan::Book| tep::Fmt::of(&b.path).is_some_and(|f| f != tep::Fmt::Pdf);
        let friends: Vec<PathBuf> = if light(&book) && !chi_dung {
            let to_come = |b: &&duan::Book| light(b) && !met.contains(&label(&part.p, b)) && !live::skipped(&label(&part.p, b));
            part.list.iter().filter(to_come).map(|b| b.path.clone()).collect()
        } else {
            Vec::new()
        };
        let ctx = live::begin_book(&name, &part.path);
        let (ctx2, pool2, dir2) = (ctx.clone(), pool.clone(), out_dir.clone());
        let th = std::thread::spawn(move || {
            live::enter(ctx2);
            claude::ensure_dir(&dir2)?;
            if chi_dung {
                build_book(&c, &cfg).map(|(out, st)| (st.trang_thai == "xong", Some(out), st))
            } else {
                if !friends.is_empty() {
                    bundle(&c, &friends, &cfg, pool2.as_deref())?;
                }
                run_book(&c, &cfg, pool2.as_deref(), false)
            }
        });
        going.push(Going { pi, name, ctx, out_dir, t0: std::time::Instant::now(), th });
        hungry = None;
    }
    // The AIs answered, some passages or scanned pages never came right: a
    // readable file with those left as they were.
    if !gave_up.is_empty() && pool.as_ref().is_some_and(|p| !p.all_out()) {
        for (pi, st) in results.iter_mut().filter(|(_, s)| s.trang_thai == "chua_xong" && s.loi.is_none() && !live::skipped(&s.ten)) {
            let part = &parts[*pi];
            let Some(b) = part.list.iter().find(|b| label(&part.p, b) == st.ten) else { continue };
            say!("Dựng bản dở dang của {} (phần thiếu giữ bản gốc)…", st.ten);
            let made = build_book(&common_of(&part.cfg, &b.path, &work), &part.cfg).and_then(|(o, _)| {
                let dst = part.p.out_dir(b).join(tep::unfinished_name(&file_name(&o)));
                std::fs::copy(&o, &dst)?;
                Ok(dst)
            });
            match made {
                Ok(dst) => {
                    live::set_pdf(&st.ten, &dst);
                    st.pdf = Some(dst.display().to_string());
                }
                Err(e) => say!("Chưa dựng được: {e:#}"),
            }
        }
    }
    for (_, st) in &mut results {
        if let Some(b) = before.get(&st.ten) {
            let mut all = b.clone();
            all.add_round(st);
            (st.giay, st.doan_dich_moi, st.trang_scan_moi, st.ai) = (all.giay, all.doan_dich_moi, all.trang_scan_moi, all.ai);
            st.doan_da_co = st.doan_da_co.saturating_sub(b.doan_dich_moi);
        }
        if st.trang_thai == "chua_xong" && st.loi.is_none() && st.doan_con_thieu == 0 && st.trang_scan_con_thieu > 0 {
            st.loi = Some(format!("còn {} trang scan chưa đọc được", st.trang_scan_con_thieu));
        }
    }
    drop(watch);
    results.sort_by_key(|(_, s)| met.iter().position(|n| *n == s.ten));
    // Books not reached (the run stopped early, or left out) count as not done.
    for (pi, part) in parts.iter().enumerate() {
        for b in &part.list {
            let name = label(&part.p, b);
            if !results.iter().any(|(_, s)| s.ten == name) {
                let why = if live::skipped(&name) {
                    "bỏ qua trong lần chạy này (theo lệnh)"
                } else if stop || !gave_up.is_empty() {
                    "chưa tới lượt (lần chạy dừng sớm)"
                } else {
                    "chưa tới lượt"
                };
                results.push((pi, BookStats { ten: name.clone(), trang_thai: "chua_xong".into(), loi: Some(why.into()), ..Default::default() }));
                left.push(name);
            }
        }
    }
    let keys: HashMap<String, (String, String)> =
        parts.iter().flat_map(|part| part.list.iter().map(move |b| (label(&part.p, b), (part.p.id.clone(), b.key.clone())))).collect();
    for (_, st) in &mut results {
        if let Some((id, key)) = keys.get(&st.ten) {
            st.du_an = id.clone();
            st.khoa = key.clone();
        }
    }
    let per_project: Vec<(PathBuf, Vec<BookStats>)> = (0..parts.len())
        .map(|pi| (parts[pi].p.out_root(), results.iter().filter(|r| r.0 == pi).map(|r| r.1.clone()).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let stats: Vec<BookStats> = results.into_iter().map(|r| r.1).collect();
    drop(screen);
    let pool = pool.as_deref();
    let secs = t_run.elapsed().as_secs();
    print_summary(&stats, secs, &started, pool);
    // For the settings screen / DICH-SACH.bat after the run (and a record of it).
    let total = pool.map(|p| p.totals()).unwrap_or_default();
    for (dir, st) in &per_project {
        let report = json!({"bat_dau": started.to_rfc3339(), "ket_thuc": chrono::Local::now().to_rfc3339(), "giay": secs,
            "sach": st, "ai": pool.map(|p| p.report()), "tong_usd": total.usd});
        let _ = std::fs::write(dir.join("thong-ke.json"), serde_json::to_vec_pretty(&report).unwrap_or_default());
    }
    // Next to the program (DICH-SACH.bat reads it for the menu after the run).
    let projects: Vec<serde_json::Value> = parts.iter().map(|x| json!({"id": x.p.id, "ten": x.p.meta.ten, "da_dich": x.p.out_root()})).collect();
    let _ = std::fs::write(
        config::home_dir().join(LAST_RUN_FILE),
        serde_json::to_vec_pretty(&json!({"bat_dau": started.to_rfc3339(), "ket_thuc": chrono::Local::now().to_rfc3339(), "giay": secs,
            "du_an": projects, "sach": stats, "tong_usd": total.usd}))
        .unwrap_or_default(),
    );
    say!("\n=== KẾT QUẢ ===");
    for n in &ok {
        say!("  XONG       {n}");
    }
    for n in &left {
        say!("  CHƯA XONG  {n} (chạy lại để dịch tiếp)");
    }
    for n in &failed {
        say!("  LỖI        {n}");
    }
    for part in &parts {
        say!("Bản dịch của \"{}\": {}", part.p.meta.ten, part.p.out_root().display());
    }
    if !gave_up.is_empty() {
        say!("Dừng vì: {gave_up}.");
    }
    // Stopped by the user: they are at the PC.
    if live_run && !live::draining() {
        again::after_run(live::after(), awake);
    }
    if !left.is_empty() || !failed.is_empty() {
        bail!("chưa xong hết");
    }
    Ok(())
}

/// `du-an`: make, fill, show, run projects.
fn du_an_cmd(lenh: Option<DuAnCmd>) -> Result<()> {
    let get = |w: &str| duan::Project::find(w).ok_or_else(|| anyhow!("không có dự án \"{w}\" (xem: pdf2pdf du-an)"));
    match lenh {
        Some(DuAnCmd::Chay { du_an, tat_ca, tep, thu, chi_dung }) => {
            let ps = projects_to_run(&du_an, tat_ca, &tep)?;
            return run_projects(&ps, None, &tep, thu, chi_dung);
        }
        Some(DuAnCmd::CapNhat { du_an, tat_ca, tep, mo }) => return update_projects(&projects_to_run(&du_an, tat_ca, &tep)?, &tep, mo),
        Some(DuAnCmd::Tao { ten, nguon }) => {
            let mut p = duan::Project::create(&ten, None)?;
            for n in &nguon {
                println!("{}", p.add_source(n)?);
            }
            println!("Đã tạo dự án \"{}\" ({}): {}", p.meta.ten, p.id, p.dir.display());
        }
        Some(DuAnCmd::Them { du_an, nguon }) => {
            let mut p = get(&du_an)?;
            for n in &nguon {
                println!("{}", p.add_source(n)?);
            }
        }
        Some(DuAnCmd::Xem { du_an }) => {
            let p = get(&du_an)?;
            let hashes = kho::Hashes::load(Path::new(kho::DEFAULT_WORK));
            let cfg = config::load(&p.cfg_path()).unwrap_or_default();
            println!("Dự án \"{}\" ({}) — {}", p.meta.ten, p.id, p.dir.display());
            for s in &p.meta.nguon {
                println!("  nguồn: {}", s.duong_dan.display());
            }
            for b in p.books() {
                let prog = work_dir_of(Path::new(kho::DEFAULT_WORK), &b.path, &|q| hashes.get(q)).and_then(|d| progress_of(&d, &b.path, &cfg.sach));
                let st = match prog {
                    Some(g) if g.xong => "xong".to_string(),
                    Some(g) if g.units().0 > 0 => format!("{}%", (g.units().0 * 100 / g.units().1.max(1)).min(99)),
                    _ => "chưa dịch".into(),
                };
                println!("  {:<10} {}", st, b.key);
            }
            hashes.save();
            return Ok(());
        }
        None => {}
    }
    let hashes = kho::Hashes::load(Path::new(kho::DEFAULT_WORK));
    let list = duan::Project::list();
    println!("Các dự án ({}):", duan::root().display());
    if list.is_empty() {
        println!("  (chưa có) — tạo: pdf2pdf du-an tao \"Mạch máu\" --nguon D:\\Sach\\Mach-mau");
    }
    for p in &list {
        let s = duan::stats(p, &hashes);
        let mark = if p.meta.chon { "[x]" } else { "[ ]" };
        println!("  {mark} {} ({}) — {} sách: xong {}, dở {}, chưa {} · {} trang · {}%", p.meta.ten, p.id, s.books, s.done, s.part, s.new, s.pages, s.pct());
    }
    hashes.save();
    Ok(())
}

/// `kho`: list, move, add the book stores; take over old `work/`.
fn kho_cmd(lenh: Option<KhoCmd>) -> Result<()> {
    match lenh {
        None => {}
        Some(KhoCmd::Chuyen { thu_muc }) => {
            let store = kho::store_for(&thu_muc);
            let (moved, left) = kho::migrate(&thu_muc, &store)?;
            println!("Đã chuyển {} sách vào {}.", moved.len(), store.root.join("sach").display());
            for l in &left {
                println!("  giữ lại: {l}");
            }
        }
        Some(KhoCmd::DoiCho { den, ten }) => {
            let to = kho::move_store(ten.as_deref(), &den)?;
            println!("Đã dời kho sang {}.", to.display());
        }
        Some(KhoCmd::Them { ten, duong_dan, mac_dinh }) => {
            kho::add_store(&ten, &duong_dan, mac_dinh)?;
            println!("Đã thêm kho \"{ten}\".");
        }
        Some(KhoCmd::MacDinh { ten }) => {
            kho::set_default(&ten)?;
            println!("Sách mới sẽ vào kho \"{ten}\".");
        }
    }
    let l = kho::List::load();
    println!("\nCác kho sách ({}):", kho::list_path().display());
    for e in &l.kho {
        let root = kho::List::path_of(e);
        let n = std::fs::read_dir(root.join("sach")).map(|r| r.flatten().filter(|e| e.path().is_dir()).count()).unwrap_or(0);
        let mark = if e.ten == l.mac_dinh { " (sách mới vào đây)" } else { "" };
        println!("  {} — {} — {n} sách{mark}", e.ten, root.display());
    }
    let old = Path::new(kho::DEFAULT_WORK);
    let left = std::fs::read_dir(old).map(|r| r.flatten().filter(|e| e.path().join("nguon.json").is_file()).count()).unwrap_or(0);
    if left > 0 {
        println!("\nCòn {left} sách ở {} (kiểu cũ): tự chuyển khi dịch tới, hoặc chuyển hết: pdf2pdf kho chuyen", old.display());
    }
    Ok(())
}


/// `kiem-tra`: the file, the machine, each AI (found? key?) and, unless told
/// not to, one short real translation per AI, all at once.
fn self_test(path: &Path, no_call: bool) -> Result<()> {
    println!("1) File cài đặt: {}", path.display());
    let cfg = match config::load(path) {
        Ok(c) => {
            println!("   PASS — đọc được, không lỗi chính tả.");
            c
        }
        Err(e) => {
            println!("   FAIL — {e:#}");
            bail!("sửa file cài đặt rồi kiểm tra lại");
        }
    };
    println!("{}", config::summary(&cfg));
    println!("\n2) {}", sys::Gate::new(cfg.may.phan_tram).describe());
    println!("\n3) Các AI đang bật:");
    let work = cfg.sach.thu_muc_lam_viec.clone();
    let mut agents = Vec::new();
    for a in cfg.ai.iter().filter(|a| a.bat) {
        let cwd = work.join(".ai-trong").join(a.ten.replace(|c: char| !c.is_ascii_alphanumeric(), "-"));
        claude::ensure_dir(&cwd)?;
        match pool::make_agent(a, &cfg, std::fs::canonicalize(&cwd)?) {
            Ok(ag) => {
                let key = if a.loai == "api" && !a.khoa.is_empty() { format!(", khóa {}: có", a.khoa) } else { String::new() };
                println!("   PASS {:<12} {} ({}{key})", a.ten, ag.label(), ag.exe.display());
                agents.push((a.ten.clone(), ag));
            }
            Err(e) => println!("   FAIL {:<12} {e:#}", a.ten),
        }
    }
    let n_on = cfg.ai.iter().filter(|a| a.bat).count();
    if no_call {
        println!("\n(Không gọi AI: bỏ --khong-goi để gọi thử từng AI một câu.)");
        return Ok(());
    }
    println!("\n4) Gọi thử mỗi AI một câu ngắn (cùng lúc)…");
    let items = vec![
        Item { key: "1.1".into(), kind: "heading".into(), text: "Management of Hyperkalemia".into(), cont: false },
        Item {
            key: "1.2".into(),
            kind: "paragraph".into(),
            text: "Give 10 mL of 10% calcium gluconate IV over 2–3 minutes; repeat after 5 min if ECG changes persist [12].".into(),
            cont: false,
        },
    ];
    let system = theloai::Voice::new(&cfg.sach.the_loai, &cfg.sach.ghi_chu)?.system_prompt(&cfg.sach.ngon_ngu);
    let user = user_message(&items, "", "");
    let results: Vec<(String, Result<claude::Reply, claude::CallError>)> = std::thread::scope(|sc| {
        let hs: Vec<_> = agents
            .iter()
            .map(|(name, ag)| {
                let (system, user) = (&system, &user);
                sc.spawn(move || (name.clone(), ag.translate(system, user, &schema())))
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut pass = 0;
    let mut best: Option<(String, u128)> = None;
    for (name, r) in results {
        match r {
            Ok(r) => {
                let mut bad = Vec::new();
                for it in &items {
                    match r.map.get(&it.key).and_then(|v| v.as_str()) {
                        None => bad.push(format!("thiếu {}", it.key)),
                        Some(t) if same_text(t, &it.text) => bad.push(format!("{} chưa dịch", it.key)),
                        Some(t) => {
                            if let Some(d) = check::number_diff(&it.text, t) {
                                bad.push(format!("{} lệch số {d}", it.key));
                            }
                        }
                    }
                }
                let secs = r.ms as f64 / 1000.0;
                if bad.is_empty() {
                    pass += 1;
                    if best.as_ref().is_none_or(|b| r.ms < b.1) {
                        best = Some((name.clone(), r.ms));
                    }
                    let t = r.map.get("1.2").and_then(|v| v.as_str()).unwrap_or("");
                    println!("   PASS {name:<12} {secs:.1} s · token vào {} (cache {}) ra {}", r.input_tokens, r.cache_read, r.output_tokens);
                    println!("        → {t}");
                } else {
                    println!("   FAIL {name:<12} {secs:.1} s · {}", bad.join("; "));
                }
            }
            Err(e) => println!("   FAIL {name:<12} {e}"),
        }
    }
    println!("\nKẾT QUẢ: {pass}/{n_on} AI đang bật chạy được.");
    if let Some((b, _)) = best {
        println!("Nhanh nhất: {b}. AI nào FAIL thì sửa theo lời báo, hoặc tắt nó (bat = false).");
    }
    if pass == 0 {
        bail!("không AI nào chạy được");
    }
    Ok(())
}

fn genre_cmd(id: Option<&str>, new: Option<&str>, lang: &str) -> Result<()> {
    if let Some(name) = new {
        let (id, path) = theloai::create(name, id.unwrap_or("tong-quat"))?;
        println!("Đã tạo thể loại \"{id}\": {}\nSửa file đó bằng Notepad, rồi chọn thể loại này trong tab 3.", path.display());
    } else if let Some(id) = id {
        println!("{}", theloai::Voice::new(id, "")?.system_prompt(lang));
    } else {
        println!("Thể loại sách (đặt ở tab 3, hoặc the_loai trong cau-hinh.toml, hoặc --the-loai):");
        for (id, name, about) in theloai::list() {
            println!("  {id:<14} {name} — {about}");
        }
        println!("Của riêng bạn: {}\nTạo mới: pdf2pdf the-loai van-hoc --tao \"Kiếm hiệp\"", theloai::user_dir().display());
    }
    Ok(())
}

// ---------- main ----------

/// One entry in `nhat-ky-loi.txt` next to DICH-SACH.bat (what stopped the
/// program), so an error is still there when its window is gone.
fn log_error(msg: &str) {
    use std::io::Write;
    let path = config::home_dir().join("nhat-ky-loi.txt");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > 200_000) {
        let _ = std::fs::rename(&path, path.with_extension("txt.cu"));
    }
    let new = !path.exists();
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) else { return };
    let what = std::env::args().nth(1).unwrap_or_default();
    let _ = write!(f, "{}[{}] pdf2pdf {} (bản {})\r\n  {}\r\n", if new { "\u{feff}" } else { "" }, chrono::Local::now().format("%Y-%m-%d %H:%M:%S"), what,
        env!("CARGO_PKG_VERSION_MAJOR"), hide_keys(msg).trim().replace('\n', "\r\n  "));
}

/// API keys never reach a log, not even inside a server's error message.
fn hide_keys(s: &str) -> String {
    s.split_inclusive(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .map(|w| {
            let key = w.trim_end_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'));
            if key.len() >= 20 && ["sk-", "AIza", "gsk_", "xai-", "hf_"].iter().any(|p| key.starts_with(p)) {
                w.replace(key, "***")
            } else {
                w.to_string()
            }
        })
        .collect()
}

fn main() -> std::process::ExitCode {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        log_error(&format!("Chương trình hỏng giữa chừng: {p}"));
        usual(p);
    }));
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            log_error(&format!("{e:?}"));
            eprintln!("Error: {e:?}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::LayLai { c } => {
            let c = c.fit();
            let book = Book::open(&c)?;
            let src = extract(&book, &c, 80, None)?;
            let mut done = load_done(&book);
            let n = recover_answers(&book, &src, c.chu_trong_hinh, &mut done, &c.ngon_ngu);
            if n > 0 {
                write_atomic(&book.t("ban-dich.json"), &serde_json::to_vec(&done)?)?;
            }
            println!("Lấy lại {n} bản dịch từ {}.", book.t("tra-loi").display());
        }
        Cmd::Tach { c, lo } => {
            let c = c.fit();
            let book = Book::open(&c)?;
            let src = extract(&book, &c, 80, None)?;
            let pages: Vec<usize> = parse_pages(c.trang.as_deref(), src.total_pages)?;
            let set: HashSet<usize> = pages.iter().map(|p| p + 1).collect();
            let items = items_of(&src, &set, c.chu_trong_hinh);
            let done = load_done(&book);
            let mut todo: Vec<Item> = items.iter().filter(|i| done_for(&done, &i.key, &i.text).is_none()).cloned().collect();
            if book.light() {
                let mut seen = HashSet::new();
                todo.retain(|i| seen.insert(src_hash(&i.text)));
            }
            let chars: usize = todo.iter().map(|i| i.text.chars().count()).sum();
            let calls = batches(&todo, lo).len();
            let scans: Vec<usize> = src.no_text.iter().copied().filter(|p| set.contains(p)).collect();
            if book.light() {
                println!("File: {}, thư mục: {}", c.pdf.display(), book.dir.display());
            } else {
                println!("Sách: {} ({} trang), thư mục: {}", c.pdf.display(), src.total_pages, book.dir.display());
                println!("Trang có lớp chữ: {}, trang scan (AI đọc qua ảnh, 1 lần gọi/trang): {}", set.len() - scans.len(), scans.len());
            }
            println!("Đoạn cần dịch: {} / {} ({} ký tự)", todo.len(), items.len(), chars);
            println!(
                "Ước tính: {calls} lần gọi, ≈{} token vào (phần lớn đọc từ cache) + ≈{} token ra (đo thật: ~0,65 token ra / ký tự gốc)",
                chars / 3 + calls * 700,
                chars * 13 / 20
            );
            if !scans.is_empty() {
                println!("Trang scan: {scans:?}");
            }
        }
        Cmd::Dich { mut c, ai, model, lo, song_song, gioi_han_giay, tu_dien, chuong_trinh, dung_api_key, thu, suy_nghi, khuon_json, khong_rut_gon, khong_dung, khong_scan, cau_hinh } => {
            let mut cfg = match &cau_hinh {
                Some(p) => config::load(p)?,
                None => {
                    let mut cfg = config::Config::default();
                    cfg.dich.lo = lo;
                    cfg.dich.lo_tu_dong = false;
                    cfg.dich.gioi_han_giay = gioi_han_giay;
                    cfg.dich.suy_nghi = suy_nghi;
                    cfg.dich.khuon_json = khuon_json;
                    cfg.dich.dung_api_key = dung_api_key;
                    cfg.ai.push(config::AiCfg {
                        ten: ai.name().into(),
                        loai: ai.name().into(),
                        model: model.clone(),
                        song_song,
                        chuong_trinh: chuong_trinh.map(|p| p.display().to_string()).unwrap_or_default(),
                        ..Default::default()
                    });
                    cfg
                }
            };
            if !tu_dien.is_empty() {
                cfg.sach.tu_dien = tu_dien;
            }
            // On the command line or in the settings file; the command line wins.
            if c.the_loai.is_none() {
                c.the_loai = Some(cfg.sach.the_loai.clone());
            }
            if c.ghi_chu.trim().is_empty() {
                c.ghi_chu = cfg.sach.ghi_chu.clone();
            }
            cfg.sach.viet_gon &= !khong_rut_gon;
            cfg.sach.doc_trang_scan &= !khong_scan;
            let pool = if thu { None } else { Some(Arc::new(build_pool(&cfg, &c.thu_muc)?)) };
            if let Some(p) = &pool {
                live::set_pool(p.clone());
            }
            let started = chrono::Local::now();
            let (complete, _, st) = run_book(&c, &cfg, pool.as_deref(), khong_dung)?;
            print_summary(std::slice::from_ref(&st), st.giay, &started, pool.as_deref());
            if !complete {
                return Err(anyhow!("chưa dịch xong (mọi AI đều hết hạn mức) — chạy lại lệnh để dịch tiếp"));
            }
        }
        Cmd::Sach { thu_muc_sach, cau_hinh, tep, thu, chi_dung } => run_folder(&thu_muc_sach, cau_hinh.as_deref(), &tep, thu, chi_dung)?,
        Cmd::CauHinh { thu_muc_sach, tu, ghi_de } => {
            let path = thu_muc_sach.join(config::FILE_NAME);
            let work = Path::new("work");
            if path.exists() && tu.is_some() && !ghi_de {
                println!("Thư mục đã có file cài đặt; thêm --ghi-de để chép đè.");
            }
            if !path.exists() || ghi_de {
                let p = config::create(&thu_muc_sach, tu.as_deref(), work)?;
                println!("Đã tạo file cài đặt: {}", p.display());
            }
            let cfg = config::load(&path)?;
            config::remember(work, &path);
            println!("File cài đặt: {}", path.display());
            println!("{}", config::summary(&cfg));
        }
        Cmd::GiaoDien { thu_muc_sach } => {
            if let ui::Outcome::Quit = ui::run(project_for_ui(thu_muc_sach.as_deref())?)? {
                std::process::exit(3);
            }
        }
        Cmd::Kho { lenh } => kho_cmd(lenh)?,
        Cmd::DuAn { lenh } => du_an_cmd(lenh)?,
        Cmd::HanMuc => {
            let (reg, _) = config::Registry::load(&config::registry_path())?;
            hanmuc::print_report(&reg.ai);
        }
        Cmd::TheLoai { ma, tao, ngon_ngu } => genre_cmd(ma.as_deref(), tao.as_deref(), &ngon_ngu)?,
        Cmd::KiemTra { thu_muc_sach, cau_hinh, khong_goi } => {
            let path = cau_hinh.unwrap_or_else(|| thu_muc_sach.join(config::FILE_NAME));
            self_test(&path, khong_goi)?;
        }
        Cmd::Dung { c, tu_dien, song_ngu, ca_cuon } => {
            let c = c.fit();
            let book = Book::open(&c)?;
            let log = Log::open(&book.p("nhat-ky.jsonl"))?;
            let src = extract(&book, &c, 80, None)?;
            let pages = parse_pages(c.trang.as_deref(), src.total_pages)?;
            let gl = load_glossary(&tu_dien, c.genre(), &c.ngon_ngu)?;
            rebuild(&book, &src, &pages, &c, &gl, song_ngu, !ca_cuon, &log)?;
        }
        Cmd::Xem { c, ti_le } => {
            let book = Book::open(&c)?;
            if book.light() {
                bail!("lệnh xem chỉ xuất ảnh trang PDF; file này mở thẳng bản dịch để xem");
            }
            // The selection's own file if there is one, else the whole book.
            let full = book.t(&format!("{}.{}.pdf", book.stem, c.ngon_ngu));
            let total = render::page_count(&book.bytes)?;
            let part = book.t(&out_name(&book.stem, &c.ngon_ngu, &parse_pages(c.trang.as_deref(), total)?, total));
            let out = if part.exists() { part } else { full };
            let vi = std::fs::read(&out).with_context(|| format!("chưa có {} — chạy `dung` trước", out.display()))?;
            let total = render::page_count(&vi)?;
            let dir = book.t("xem");
            claude::ensure_dir(&dir)?;
            for p in parse_pages(c.trang.as_deref(), total)? {
                std::fs::write(dir.join(format!("trang-{:04}-dich.png", p + 1)), render::render_png(&vi, p, ti_le)?)?;
                std::fs::write(dir.join(format!("trang-{:04}-goc.png", p + 1)), render::render_png(&book.bytes, p, ti_le)?)?;
            }
            println!("Ảnh trong {}", dir.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn edited_terms_reach_the_translation_only_where_the_source_has_them() {
        let d = |src: &str, t: &str| Done { t: t.into(), m: "x".into(), g: false, s: src_hash(src) };
        let texts = [("1.1", "Delirium was frequent."), ("1.2", "Confusion was frequent."), ("1.3", "Delirium again")];
        let mut done: BTreeMap<String, Done> = BTreeMap::new();
        done.insert("1.1".into(), d(texts[0].1, "Mê sảng thường gặp."));
        done.insert("1.2".into(), d(texts[1].1, "Mê sảng thường gặp."));
        // Belongs to an older text: not this passage's translation.
        done.insert("1.3".into(), d("something else", "Mê sảng"));
        let passages: Vec<(String, String)> = texts.iter().map(|(k, t)| (k.to_string(), t.to_string())).collect();
        let rows = vec![bangtu::Row { vi: "sảng".into(), sources: vec!["delirium".into()], ai: vec!["mê sảng".into()], ..Default::default() }];
        let before = done_hash(&done);
        assert_eq!(reword(&mut done, &passages, &bangtu::Rules::new(&rows)), 1);
        assert_eq!([done["1.1"].t.as_str(), &done["1.2"].t, &done["1.3"].t], ["Sảng thường gặp.", "Mê sảng thường gặp.", "Mê sảng"]);
        assert_ne!(before, done_hash(&done));
    }

    #[test]
    fn keys_stay_out_of_the_error_log() {
        let s = hide_keys("401: Incorrect API key provided: sk-proj-abcDEF_1234567890xyz. Mô hình sk-1 lỗi");
        assert_eq!(s, "401: Incorrect API key provided: ***. Mô hình sk-1 lỗi");
    }

    #[test]
    fn old_answers_must_fit_the_passage_today() {
        let src = "The dose was 5 mg/kg given over 30 minutes in 120 patients.";
        assert!(fits_passage(src, "Liều 5 mg/kg truyền trong 30 phút ở 120 người bệnh."));
        // Another passage's answer (numbers differ) or far too short: no.
        assert!(!fits_passage(src, "Liều 10 mg/kg truyền trong 60 phút ở 80 người bệnh."));
        assert!(!fits_passage(src, "Liều 5 mg/kg."));
        // Kept as is is fine for a label.
        assert!(fits_passage("A", "A"));
    }

    use super::*;

    #[test]
    fn page_selection_never_overwrites_full_book() {
        assert_eq!(out_name("sach", "vi", &(0..300).collect::<Vec<_>>(), 300), "sach.vi.pdf");
        assert_eq!(out_name("sach", "vi", &[0, 2, 4], 300), "sach.vi.trang-1,3,5.pdf");
        assert_eq!(out_name("sach", "vi", &[0, 9, 10, 11], 300), "sach.vi.trang-1,10-12.pdf");
        let many: Vec<usize> = (0..200).step_by(2).collect();
        assert_eq!(out_name("sach", "vi", &many, 300), "sach.vi.trang-1..199(100-trang).pdf");
    }

    fn it(key: &str, text: &str) -> Item {
        Item { key: key.into(), kind: "paragraph".into(), text: text.into(), cont: false }
    }

    #[test]
    fn batches_never_exceed_the_limit_unless_one_item_does() {
        let items = vec![it("1.1", &"a".repeat(60)), it("1.2", &"b".repeat(60)), it("2.1", &"c".repeat(200))];
        let b = batches(&items, 100);
        assert_eq!(b.iter().map(|x| x.len()).collect::<Vec<_>>(), vec![1, 1, 1]);
        assert_eq!(batches(&items, 1000).len(), 1);
    }

    #[test]
    fn mock_answers_every_key_of_the_message() {
        let mut c = it("3.2", "Second");
        c.cont = true;
        c.kind = "heading".into();
        let msg = user_message(&[it("3.1", "First"), c], "", "");
        let m = claude::mock(&msg);
        assert_eq!(m.len(), 2);
        assert!(m.contains_key("3.2"));
    }

    #[test]
    fn batches_shrink_so_every_parallel_call_has_work() {
        assert_eq!(batch_size(100_000, 9000, 4, true), 9000);
        assert_eq!(batch_size(20_000, 9000, 8, true), 2500);
        assert_eq!(batch_size(30_000, 9000, 6, true), 5000);
        assert_eq!(batch_size(20_000, 9000, 8, false), 9000);
    }

    fn src_page(page: usize, blocks: &[(&str, &str)]) -> SrcPage {
        let blocks = blocks
            .iter()
            .enumerate()
            .map(|(i, (kind, text))| {
                serde_json::from_value(json!({"id": i + 1, "kind": kind, "text": text,
                    "rect": [0.0, 0.0, 1.0, 1.0], "size": 10.0, "leading": 0.0, "lines": 1, "bold": false,
                    "italic": false, "align": "left", "col": 0, "translate": true, "cont": false, "rot": 0}))
                .unwrap()
            })
            .collect();
        SrcPage { page, width: 600.0, height: 800.0, columns: 2, images: vec![], blocks }
    }

    #[test]
    fn sentence_cut_by_a_page_break_is_marked() {
        let src = Source {
            pages: vec![
                src_page(1, &[("paragraph", "Done."), ("paragraph", "The stent was"), ("footnote", "1 Note")]),
                src_page(2, &[("header_footer", "CHAPTER 3"), ("paragraph", "deployed in the artery."), ("paragraph", "next one")]),
                src_page(4, &[("paragraph", "skipped page")]),
            ],
            ..Default::default()
        };
        let all: HashSet<usize> = [1, 2, 4].into();
        let items = items_of(&src, &all, false);
        let cont: Vec<&str> = items.iter().filter(|i| i.cont).map(|i| i.key.as_str()).collect();
        assert_eq!(cont, vec!["2.2"]);
        let msg = user_message(&items, "", "");
        assert!(msg.contains("[2.2+|23] deployed"));
        // Without the page before, nothing to continue.
        let only2: HashSet<usize> = [2].into();
        assert!(items_of(&src, &only2, false).iter().all(|i| !i.cont));
    }

    /// The real answers to a jumbled passage, before one AI made up a text.
    #[test]
    fn an_ai_that_cannot_read_is_not_a_translation() {
        for t in [
            "Nội dung văn bản bị lỗi OCR nặng, không thể khôi phục đầy đủ; tham khảo bản gốc.",
            "Nội dung này bị lỗi nhận dạng ký tự (OCR) nghiêm trọng nên không thể khôi phục chính xác.",
            "Đoạn văn này có các ký tự bị xáo trộn nên không thể dịch chính xác.",
        ] {
            assert!(refused("NUPUDuucdmRnslNSoraoeeOEltnLPanliAaDDeoboaat", t), "{t}");
        }
        assert!(!refused("The nerve cannot recover.", "Dây thần kinh không thể khôi phục."));
        assert!(!refused("These OCR errors cannot be translated.", "Các lỗi OCR này không thể dịch."));
    }

    #[test]
    fn list_items_stay_left_aligned() {
        let b = |id: usize, x0: f32, x1: f32, t: &str| -> pdftext::SrcBlock {
            serde_json::from_value(json!({"id": id, "kind": "list_item", "text": t, "rect": [x0, 100.0 + 16.0 * id as f32, x1, 109.0 + 16.0 * id as f32],
                "size": 8.5, "leading": 0.0, "lines": 1, "bold": false, "italic": false, "align": "left", "col": 0,
                "translate": true, "cont": false, "rot": 0})).unwrap()
        };
        let p = SrcPage { page: 1, width: 585.0, height: 783.0, columns: 1, images: Vec::new(), blocks: vec![
            b(1, 53.0, 93.0, "TABLE 2-2"), b(2, 178.0, 532.0, "◆ ends at the right edge"),
            b(3, 178.0, 407.0, "◆ lies in the middle"), b(4, 178.0, 300.0, "Core features"), b(5, 178.0, 407.0, "Middle too")] };
        for k in 1..5 {
            assert_eq!(widen(&p, &p.blocks[k]).1, "left", "{}", p.blocks[k].text);
        }
    }

    #[test]
    fn foreign_script_or_runaway_answer_is_sent_again() {
        assert_eq!(odd_answer("fascia lata", "cân đùi (筋膜)", "vi"), Some("chu_la"));
        assert_eq!(odd_answer("fascia lata", "cân đùi", "vi"), None);
        assert_eq!(odd_answer("fascia lata", "阔筋膜", "zh"), None);
        assert_eq!(odd_answer("Table 2", "Bảng 2. Bệnh nhân được theo dõi trong nhiều năm sau phẫu thuật mạch máu", "vi"),
            Some("qua_dai"));
        assert_eq!(odd_answer("Протокол", "Протокол", "vi"), None);
        assert_eq!(odd_answer("Trial", "Cyclosporine cải thiện kết cục, ngăn tái cấu trúc thất trái", "vi"), Some("qua_dai"));
        assert_eq!(odd_answer("A complete reference list can be found online at www.expertconsult.com", "thank you.", "vi"),
            Some("qua_ngan"));
        // A saved answer of another key is not printed (translated again).
        let mut done = BTreeMap::new();
        done.insert("1.1".to_string(), Done { t: "Cyclosporine cải thiện kết cục, ngăn tái cấu trúc thất trái".into(),
            m: String::new(), g: false, s: src_hash("Trial") });
        assert!(done_for(&done, "1.1", "Trial").is_none());
        done.get_mut("1.1").unwrap().t = "Thử nghiệm".into();
        assert!(done_for(&done, "1.1", "Trial").is_some());
    }

    #[test]
    fn system_prompt_is_stable_between_calls() {
        let p = || theloai::Voice::new("van-hoc", "Tom: cậu").unwrap().system_prompt("vi");
        assert_eq!(p(), p());
    }

    fn light_case(tag: &str) -> (PathBuf, impl Fn(&str) -> Common) {
        let d = std::env::temp_dir().join(format!("pdf2pdf-tep-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let e = d.clone();
        let c = move |f: &str| Common {
            pdf: e.join(f),
            trang: Some("7-9".into()),
            thu_muc: e.join("kho"),
            ngon_ngu: "vi".into(),
            chu_trong_hinh: false,
            the_loai: None,
            ghi_chu: String::new(),
        };
        (d, c)
    }

    #[test]
    fn edited_light_file_sends_only_what_changed() {
        let (d, c) = light_case("sua");
        std::fs::write(d.join("a.txt"), "One line\n\nTwo lines\n\nOne line\n").unwrap();
        let cfg = config::Config::default();
        let (ok, out, st) = run_book(&c("a.txt"), &cfg, None, false).unwrap();
        assert!(ok && st.doan == 3 && st.doan_con_thieu == 0);
        let out = out.unwrap();
        assert!(out.ends_with("a.vi.txt"));
        assert_eq!(std::fs::read_to_string(&out).unwrap().matches("\n\n").count(), 2);
        // Real answers (not the trial's) are carried to the edited file.
        let book = Book::open(&c("a.txt")).unwrap();
        let mut done = load_done(&book);
        done.values_mut().for_each(|x| x.m = "claude".into());
        write_atomic(&book.t("ban-dich.json"), &serde_json::to_vec(&done).unwrap()).unwrap();
        std::fs::write(d.join("a.txt"), "New start\n\nOne line\n\nTwo lines\n").unwrap();
        let c = c("a.txt").fit();
        let book = Book::open(&c).unwrap();
        let src = extract(&book, &c, 80, None).unwrap();
        let done = load_done(&book);
        let left: Vec<String> = items_of(&src, &[1].into(), false).into_iter().filter(|i| done_for(&done, &i.key, &i.text).is_none()).map(|i| i.text).collect();
        assert_eq!(left, ["New start"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn small_files_share_a_call() {
        let (d, c) = light_case("gop");
        std::fs::write(d.join("a.txt"), "First file\n").unwrap();
        std::fs::write(d.join("b.srt"), "1\n00:00:01,000 --> 00:00:02,000\nSecond file\n").unwrap();
        std::fs::write(d.join("big.md"), "Long text here. ".repeat(4000)).unwrap();
        let cfg = config::Config::default();
        bundle(&c("a.txt"), &[d.join("b.srt"), d.join("big.md")], &cfg, None).unwrap();
        let n = |f: &str| load_done(&Book::open(&c(f)).unwrap()).len();
        assert_eq!((n("a.txt"), n("b.srt"), n("big.md")), (1, 1, 0));
        assert!(std::fs::read_dir(d.join("kho/goi")).unwrap().next().is_none());
        // Its own turn finds everything done.
        let (ok, _, st) = run_book(&c("b.srt"), &cfg, None, false).unwrap();
        assert!(ok && st.doan_da_co == 1 && st.doan_dich_moi == 0);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn light_messages_are_short() {
        let it = |k: &str, kind: &str| Item { key: k.into(), kind: kind.into(), text: "Hi".into(), cont: false };
        let two = [it("1.1", "text"), it("3.7", "text")];
        assert_eq!(light_message(&two, "", ""), "[1] Hi\n[2] Hi\n");
        let m = by_key(json!({"2": "b"}).as_object().unwrap(), &two);
        assert_eq!(Value::Object(m), json!({"3.7": "b"}));
        assert!(light_message(&[it("1.1", "sub")], "", "").starts_with("Subtitles:"));
        let v = theloai::Voice::new("y-khoa", "").unwrap();
        let (a, b) = (v.light_prompt("vi").len(), v.system_prompt("vi").len());
        assert!(a * 10 < b * 7, "{a} / {b}");
    }
}
