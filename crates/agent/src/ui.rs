//! Settings screen of DICH-SACH.bat (`pdf2pdf giao-dien <folder>`): tabs,
//! lists, check boxes, pickers and text boxes, by mouse or keyboard. Every
//! change is saved at once: accounts to the shared `tai-khoan.toml`, the rest
//! to the book's `cau-hinh.toml` (its comments kept, through toml_edit).

use crate::claude;
use crate::kho::{self, Hashes};
use crate::tep;
use crate::config::{self, AiCfg, Config, Registry};
use anyhow::{anyhow, bail, Context, Result};
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton,
    MouseEvent,
    MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub enum Outcome {
    Run,
    Quit,
}

/// Tabs by internal index; `TAB_ORDER` = the order on screen (keys 1–5).
const TABS: [&str; 5] = ["Tài khoản AI", "Phiên, Phần cứng & Dịch", "Chọn sách", "Mở nhanh", "Dự án"];
const PROJ: usize = 4;
const TAB_ORDER: [usize; 5] = [0, PROJ, 1, 2, 3];
const LABEL_W: usize = 28;
const RUNNING_NOTE: &str = "Dự án này ĐANG DỊCH ở cửa sổ khác: mọi thay đổi ở đây áp dụng ngay vào lần chạy đó (tài khoản mới, danh sách sách: từ sách sau). Xong thì Esc.";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Fid {
    Trang,
    ChiXuat,
    NgonNgu,
    TheLoai,
    GhiChu,
    ChuTrongHinh,
    DocScan,
    VietGon,
    AiXemMau,
    SoTrangMau,
    SongNgu,
    PhanTram,
    GianCach,
    SachCungLuc,
    KhiXong,
    Lo,
    LoTuDong,
    GioiHan,
    SuyNghi,
    KhuonJson,
    DungApiKey,
    ChoHanMuc,
    KiemLai,
    TuChayLai,
    TuDien,
    ThuMuc,
    ATen,
    ABat,
    AModel,
    ASongSong,
    AMoiPhut,
    ATokenPhut,
    AMoiNgay,
    ALoToiDa,
    ADuPhong,
    ADocScan,
    ANghi,
    ATaiKhoan,
    AChuongTrinh,
    ADiaChi,
    AKhoa,
    AKeyValue,
    AJson,
    ALenh,
    AKhoiDong,
    /// Tab "Chọn sách": search text and order (screen only, not saved), size limits.
    Loc,
    SapXep,
    ToiDaTrang,
    ToiDaMb,
    /// Tab "Dự án": a new project's name, this project's name, a source to add.
    DuAnMoi,
    TenDuAn,
    ThemNguon,
}

const BOOK_FIELDS: [Fid; 11] =
    [Fid::TheLoai, Fid::GhiChu, Fid::Trang, Fid::ChiXuat, Fid::NgonNgu, Fid::ChuTrongHinh, Fid::DocScan, Fid::VietGon, Fid::AiXemMau, Fid::SoTrangMau, Fid::SongNgu];
const FILTER_FIELDS: [Fid; 2] = [Fid::Loc, Fid::SapXep];
const PROJ_FIELDS: [Fid; 2] = [Fid::DuAnMoi, Fid::TenDuAn];
const LIMIT_FIELDS: [Fid; 2] = [Fid::ToiDaTrang, Fid::ToiDaMb];
/// Lists where only the given values are possible (no "type another").
fn fixed_list(f: Fid) -> bool {
    matches!(f, Fid::KhiXong | Fid::SapXep)
}

const MACHINE_FIELDS: [Fid; 4] = [Fid::KhiXong, Fid::PhanTram, Fid::GianCach, Fid::SachCungLuc];
const RUN_FIELDS: [Fid; 11] = [
    Fid::Lo,
    Fid::LoTuDong,
    Fid::ChoHanMuc,
    Fid::KiemLai,
    Fid::TuChayLai,
    Fid::GioiHan,
    Fid::SuyNghi,
    Fid::KhuonJson,
    Fid::DungApiKey,
    Fid::TuDien,
    Fid::ThuMuc,
];

#[derive(Clone, Copy)]
enum Kind {
    Bool,
    Num { min: i64, max: i64, step: i64, zero: &'static str },
    Text,
    Secret,
    Pick,
}

fn meta(f: Fid) -> (&'static str, Kind, &'static str) {
    use Fid::*;
    use Kind::*;
    let num = |min, max, step, zero| Num { min, max, step, zero };
    match f {
        Trang => ("Trang cần dịch", Text, "Trống = cả cuốn. Ví dụ: 1-20,35,40-42 (áp dụng cho mọi file)."),
        ChiXuat => ("PDF chỉ gồm trang chọn", Bool, "Khi chỉ dịch vài trang: Có = PDF kết quả chỉ gồm các trang đó; Không = cả cuốn, trang khác giữ bản gốc."),
        NgonNgu => ("Ngôn ngữ đích", Pick, "vi = tiếng Việt. Chọn trong danh sách hoặc gõ mã khác."),
        TheLoai => ("Thể loại sách", Pick, "Quyết định văn phong, xưng hô, thuật ngữ: y khoa, truyện, luật, kinh tế… hoặc tự tạo. Mỗi thể loại giữ bản dịch riêng: đổi thể loại = dịch lại từ đầu, đổi về thì bản cũ vẫn còn."),
        GhiChu => ("Ghi chú cho AI", Text, "Dặn riêng cho dự án này: xưng hô, tên nhân vật, từ muốn dùng. Ví dụ: Tom – Lan xưng cậu – tớ; giữ nguyên tên người. Chỉ áp dụng cho đoạn chưa dịch."),
        ChuTrongHinh => ("Dịch chữ trong hình", Bool, "Dịch cả nhãn, chú thích nhỏ nằm trong hình vẽ."),
        DocScan => ("Đọc trang scan", Bool, "Trang scan (không có lớp chữ): gửi ảnh trang cho AI đọc và dịch."),
        VietGon => ("Viết gọn đoạn dài", Bool, "Đoạn dịch dài hơn khung gốc: gửi lại AI một lần để viết gọn (đẹp hơn, tốn thêm chút)."),
        AiXemMau => ("AI xem trang mẫu", Bool, "Trước khi dịch, AI xem vài trang mẫu để kiểm hồ sơ sách (kiểu tiêu đề, số cột). Chỉ 1 lần mỗi cuốn."),
        SoTrangMau => ("Số trang mẫu", num(1, 20, 1, ""), "Số trang AI xem khi kiểm hồ sơ sách."),
        SongNgu => ("Song ngữ", Bool, "PDF: thêm trang gốc trước mỗi trang dịch. Phụ đề: giữ câu gốc dưới câu dịch. Word: đoạn dịch dưới đoạn gốc. TXT, MD: không áp dụng."),
        PhanTram => ("Dùng tối đa % máy", num(10, 95, 5, ""), "Tính cả máy, gồm chương trình chạy nền: nền 30%, đặt 90 → dịch dùng thêm tối đa 60%. Muốn vừa dịch vừa làm việc khác: 60–70."),
        GianCach => ("Giãn cách khởi động (ms)", num(0, 60000, 500, "không giãn"), "Khoảng cách giữa hai lần mở thêm AI lúc mới chạy (tránh dồn yêu cầu)."),
        SachCungLuc => ("Dịch gối đầu (số sách)", num(1, 8, 1, "1"), "AI rảnh (đang dựng PDF, chờ lượt cuối) thì dịch luôn sách sau, nếu máy còn sức. 1 = từng cuốn một."),
        KhiXong => ("Khi dịch xong", Pick, "Ngủ / tắt máy sau khi mọi sách xong (hoặc không làm tiếp được nữa). BẮT BUỘC đóng chương trình khác: hãy lưu việc đang làm. Đếm ngược 60 giây, phím bất kỳ = hủy. Lúc đang dịch: phím Z."),
        TuChayLai => ("Tự chạy lại tới khi xong", Bool, "Có = sách chưa xong (mất mạng, AI quá tải, trả lời hỏng) tự chạy lại phần còn thiếu. Chỉ dừng khi cần bạn xử lý, hoặc thử mãi không thêm được gì."),
        Lo => ("Cỡ lô (ký tự)", num(500, 100000, 1000, ""), "Số ký tự chữ gốc mỗi lần gọi AI (mặc định 8000 ≈ 2–3 trang). Lớn = ít lần gọi, tiết kiệm."),
        LoTuDong => ("Tự chia lô nhỏ", Bool, "Sách ít trang: tự chia lô nhỏ hơn để mọi AI cùng có việc (nhanh hơn)."),
        GioiHan => ("Mỗi lần gọi tối đa (giây)", num(30, 7200, 60, ""), "Một lần gọi quá số giây này thì bỏ và gửi lại."),
        SuyNghi => ("Cho AI suy nghĩ", Bool, "Chậm hơn, tốn hơn nhiều, thường KHÔNG cần."),
        KhuonJson => ("Bắt JSON đúng khuôn", Bool, "Chắc hơn với model yếu, tốn thêm chút."),
        ChoHanMuc => ("Chờ hạn mức hồi (treo máy)", Bool, "Có = AI hết hạn mức (gói 5 giờ / tuần) thì CHỜ tới giờ hồi rồi tự dịch tiếp — để máy chạy qua đêm. Claude hỏi thẳng giờ hồi (như /usage), Codex đọc nhật ký của nó. Không = nghỉ tới hết lần chạy."),
        KiemLai => ("Không rõ giờ hồi: thử lại sau (phút)", num(1, 1440, 5, ""), "AI không cho biết giờ hồi (Gemini, API…): cứ bấy nhiêu phút thử lại một lần."),
        DungApiKey => ("Dùng API key của máy", Bool, "Có = Claude/Codex/Gemini CLI tính tiền theo API key thay vì gói thuê bao. Dùng gói thuê bao: để Không."),
        TuDien => ("Từ điển (.tsv)", Text, "Đường dẫn file .tsv, cách nhau dấu phẩy. Trống = mọi file .tsv trong thư mục glossary (thể loại khác y khoa: glossary\\<mã thể loại>)."),
        ThuMuc => ("Thư mục làm việc", Text, "Nơi lưu bản dịch từng đoạn, nhật ký. Thường để nguyên: work."),
        ATen => ("Tên", Text, "Tên tùy ý, không trùng. Hiện trong nhật ký và thống kê."),
        ABat => ("Bật (bảng chung)", Bool, "Bật = mọi sách dùng tài khoản này (trừ sách đã chọn riêng ở tab 3)."),
        AModel => ("Model", Pick, "Chọn trong danh sách hoặc gõ tên khác. Codex: danh sách lấy từ chính Codex trên máy."),
        ASongSong => ("Số lần gọi cùng lúc", num(0, 32, 1, "tự động"), "0 = tự động theo sức máy (trần an toàn: claude 6, codex 4, gemini 3, api 1)."),
        AMoiPhut => ("Tối đa lần gọi / phút", num(0, 10000, 5, "không giới hạn"), "Giới hạn số lần gọi mỗi phút của tài khoản này."),
        ATokenPhut => ("Tối đa token / phút", num(0, 100_000_000, 1000, "không giới hạn"), "API miễn phí hay giới hạn cái này."),
        AMoiNgay => ("Tối đa lần gọi / ngày", num(0, 1_000_000, 50, "không giới hạn"), "Máy nhớ số lần đã gọi qua các lần chạy."),
        ALoToiDa => ("Lô lớn nhất (ký tự)", num(0, 100000, 1000, "theo cỡ lô chung"), "Lô to hơn được cắt nhỏ cho riêng AI này."),
        ADuPhong => ("Dự phòng", Bool, "Chỉ làm khi mọi AI chính đã hết hạn mức / lỗi."),
        ADocScan => ("Đọc ảnh trang scan", Bool, "AI này có đọc ảnh trang scan không (cần model nhìn được ảnh)."),
        ANghi => ("Nghỉ khi hết hạn mức (s)", num(0, 86400, 30, "theo cài đặt chung"), "Bật 'Chờ hạn mức hồi' (tab 3): AI không cho biết giờ hồi thì cứ bấy nhiêu giây thử lại (0 = theo tab 3). Tắt: nghỉ bấy nhiêu giây rồi thử lại, tối đa 3 lần (0 = nghỉ tới hết lần chạy)."),
        ATaiKhoan => ("Thư mục đăng nhập", Text, "Trống = tài khoản mặc định của máy. Tài khoản thứ 2, 3…: thư mục riêng. Bấm Đăng nhập (l)."),
        AChuongTrinh => ("Đường dẫn chương trình", Text, "Trống = tự tìm (claude / codex / gemini)."),
        ADiaChi => ("Địa chỉ API", Text, "Phần trước /chat/completions, ví dụ https://api.groq.com/openai/v1"),
        AKhoa => ("Tên khóa", Text, "TÊN biến chứa khóa (ví dụ GROQ_API_KEY), không phải khóa. Trống = không cần khóa (Ollama)."),
        AKeyValue => ("Khóa API", Secret, "Enter để nhập / dán khóa. Lưu vào khoa-api.env cạnh chương trình (không lên git, không hiện ra màn hình)."),
        AJson => ("Yêu cầu trả JSON", Bool, "Đa số dịch vụ hỗ trợ; lỗi thì tắt."),
        ALenh => ("Lệnh", Text, "Chương trình và tham số, cách nhau dấu cách. {model} {he_thong} {anh} được thay thế."),
        AKhoiDong => ("Tự mở máy chủ (AI trên máy)", Text, "Lệnh mở máy chủ khi nó chưa chạy (llama.cpp: llama-server -hf {model} --port {cong} …). Lần đầu tự tải model. Trống = không tự mở."),
        Loc => ("Tìm theo tên", Text, "Gõ vài chữ của tên file (không phân biệt hoa thường). Danh sách lọc ngay khi gõ. Phím tắt: /"),
        SapXep => ("Sắp xếp", Pick, "Thứ tự danh sách. Bấm tiêu đề cột để sắp xếp nhanh (bấm lần nữa = đảo chiều)."),
        ToiDaTrang => ("Tối đa số trang", num(0, 100_000, 50, "không giới hạn"), "File nhiều trang hơn thì bỏ qua (kể cả đã đánh dấu). 0 = không giới hạn."),
        ToiDaMb => ("Tối đa dung lượng (MB)", num(0, 100_000, 10, "không giới hạn"), "File nặng hơn thì bỏ qua (kể cả đã đánh dấu). 0 = không giới hạn."),
        DuAnMoi => ("+ Dự án mới", Text, "Gõ tên dự án mới (ví dụ: Phẫu thuật mạch máu) rồi Enter. Cài đặt dịch chép từ dự án đang mở. Phím tắt: n"),
        TenDuAn => ("Tên dự án", Text, "Đổi tên hiển thị (id của dự án giữ nguyên)."),
        ThemNguon => ("+ Thêm thư mục / file", Text, "Dán đường dẫn thư mục (lấy PDF, Word, SRT, VTT, cả thư mục con) hoặc một file (thêm được cả TXT, MD) rồi Enter — hoặc kéo thả vào cửa sổ. File vẫn ở chỗ cũ."),
    }
}

enum Val {
    B(bool),
    N(i64),
    T(String),
}

impl Val {
    fn b(&self) -> bool {
        matches!(self, Val::B(true))
    }
    fn n(&self) -> i64 {
        if let Val::N(n) = self {
            *n
        } else {
            0
        }
    }
    fn t(&self) -> String {
        match self {
            Val::T(s) => s.clone(),
            Val::N(n) => n.to_string(),
            Val::B(b) => b.to_string(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RowId {
    Acc(usize),
    BookAcc(usize),
    Pdf(usize),
    /// Tab "Mở nhanh": a folder / file to open, a book of the folder.
    Open(usize),
    Book(usize),
    /// Tab "Dự án": a project, a source of the open project.
    Proj(usize),
    Src(usize),
    F(Fid),
}

/// What a book row of "Mở nhanh" opens.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    Out,
    Src,
    Log,
    Work,
}

/// How far a PDF of the folder is translated (read in the background).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PdfState {
    Checking,
    New,
    /// Percent of passages translated; `true` = estimated (old work).
    Part(u32, bool),
    Done,
}

#[derive(Clone, Debug)]
pub(crate) struct PdfInfo {
    pub(crate) state: PdfState,
    /// `Progress::units` (`None` = not read yet).
    pub(crate) units: Option<(usize, usize)>,
    bytes: u64,
    modified: Option<std::time::SystemTime>,
    pages: Option<usize>,
    /// The translated PDF to open (whole, part or unfinished), if any.
    out: Option<PathBuf>,
    work: Option<PathBuf>,
    /// The same file as another book of this project (key), if so.
    same_as: Option<String>,
    /// Translated, but the PDF sits in another project / an old folder.
    elsewhere: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum How {
    Folder,
    Text,
    Usage,
    Install,
    /// Put the edited term table into the finished books (own window).
    Terms,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Btn {
    Run,
    Test,
    Quit,
    Add,
    Login,
    Delete,
    AllOn,
    AllOff,
    Usage,
    PickShown,
    PickNone,
    /// Tick / untick every file of one type (key of `tep::GROUPS`).
    PickType(char),
    NewProj,
    DelProj,
    AddSrc,
}

/// Columns of the file list of tab "Chọn sách" (click a header = sort).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Col {
    Ten,
    Trang,
    Mb,
    Ngay,
    TrangThai,
}

impl Col {
    fn key(self) -> &'static str {
        match self {
            Col::Ten => "ten",
            Col::Trang => "trang",
            Col::Mb => "mb",
            Col::Ngay => "ngay",
            Col::TrangThai => "trang-thai",
        }
    }
}

const SORTS: [(&str, &str); 10] = [
    ("ten", "Tên A → Z"),
    ("ten-", "Tên Z → A"),
    ("trang", "Ít trang trước"),
    ("trang-", "Nhiều trang trước"),
    ("mb", "Nhẹ (MB) trước"),
    ("mb-", "Nặng (MB) trước"),
    ("ngay-", "Mới sửa trước"),
    ("ngay", "Cũ trước"),
    ("trang-thai", "Chưa dịch trước"),
    ("trang-thai-", "Đã dịch trước"),
];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Tab(usize),
    Row(RowId),
    Check(RowId),
    Dec(RowId),
    Inc(RowId),
    Btn(Btn),
    Item(usize),
    Act(usize, Act),
    Sort(Col),
}

enum Popup {
    Pick { f: Fid, items: Vec<(String, String)>, sel: usize },
    Add { sel: usize },
    Delete { i: usize, sel: usize },
    Login { i: usize, sel: usize },
    RemovePdf { name: String, sel: usize },
    DelProj { i: usize, sel: usize },
    RemoveSrc { i: usize, sel: usize },
}

struct Editor {
    f: Fid,
    buf: Vec<char>,
    cur: usize,
}

enum Job {
    Test,
    #[allow(dead_code)]
    Foreground(std::process::Command),
}

struct App {
    /// The project shown (its folder: settings, translations).
    project: crate::duan::Project,
    folder: PathBuf,
    /// Book key → its PDF (anywhere on the machine).
    paths: HashMap<String, PathBuf>,
    /// How many books each source of the project gives.
    src_n: Vec<usize>,
    projects: Vec<crate::duan::Project>,
    pstats: HashMap<String, crate::duan::Stats>,
    pstats_rx: Option<mpsc::Receiver<(String, crate::duan::Stats)>>,
    book_path: PathBuf,
    doc: toml_edit::Document,
    book: Config,
    reg_path: PathBuf,
    reg: Registry,
    pdfs: Vec<String>,
    tab: usize,
    pos: [usize; TABS.len()],
    sel: usize,
    status: Vec<Option<bool>>,
    refreshed: Instant,
    popup: Option<Popup>,
    editor: Option<Editor>,
    msg: (String, bool),
    hits: Vec<(Rect, Hit)>,
    job: Option<Job>,
    done: Option<Outcome>,
    info: HashMap<String, PdfInfo>,
    info_rx: Option<mpsc::Receiver<(String, PdfInfo)>>,
    /// When books and projects were last counted.
    counted: Instant,
    filter: String,
    sort: String,
}

pub fn run(project: crate::duan::Project) -> Result<Outcome> {
    let mut app = App::open_project(project)?;
    app.first_run_check();
    crate::sys::own_console();
    let mut term = ratatui::try_init().context("không mở được màn hình cài đặt")?;
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let r = app.main_loop(&mut term);
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    r
}

fn kind_label(k: &str) -> &'static str {
    match k {
        "claude" => "Claude",
        "codex" => "Codex",
        "gemini" => "Gemini",
        "api" => "API",
        _ => "Lệnh",
    }
}

fn is_cli(k: &str) -> bool {
    matches!(k, "claude" | "codex" | "gemini")
}

/// New accounts to pick from.
fn presets() -> Vec<(&'static str, AiCfg)> {
    let cli = |k: &str, model: Option<&str>| AiCfg { ten: k.into(), loai: k.into(), model: model.map(Into::into), ..Default::default() };
    let api = |ten: &str, url: &str, model: &str, key: &str| AiCfg {
        ten: ten.into(),
        loai: "api".into(),
        dia_chi: url.into(),
        model: Some(model.into()),
        khoa: key.into(),
        song_song: 1,
        moi_phut: 20,
        doc_scan: Some(false),
        nghi_giay: Some(60),
        ..Default::default()
    };
    vec![
        ("Claude Code (gói Pro/Max)", cli("claude", Some("haiku"))),
        ("Codex CLI (tài khoản ChatGPT)", cli("codex", None)),
        ("Gemini CLI (tài khoản Google)", cli("gemini", None)),
        (
            "API Groq (miễn phí)",
            AiCfg { token_moi_phut: 6000, moi_ngay: 900, lo_toi_da: 4000, ..api("groq", "https://api.groq.com/openai/v1", "llama-3.3-70b-versatile", "GROQ_API_KEY") },
        ),
        (
            "API Gemini (miễn phí, đọc được ảnh scan)",
            AiCfg {
                moi_phut: 8,
                moi_ngay: 200,
                du_phong: true,
                doc_scan: Some(true),
                ..api("gemini-api", "https://generativelanguage.googleapis.com/v1beta/openai", "gemini-2.5-flash", "GEMINI_API_KEY")
            },
        ),
        ("API OpenRouter", api("openrouter", "https://openrouter.ai/api/v1", "meta-llama/llama-3.3-70b-instruct:free", "OPENROUTER_API_KEY")),
        ("API Mistral", api("mistral", "https://api.mistral.ai/v1", "mistral-large-latest", "MISTRAL_API_KEY")),
        ("API Cerebras", api("cerebras", "https://api.cerebras.ai/v1", "llama-3.3-70b", "CEREBRAS_API_KEY")),
        (
            "llama.cpp trên máy (miễn phí, không cần mạng — tự tải model)",
            AiCfg {
                khoi_dong: ["llama-server", "-hf", "{model}", "--port", "{cong}", "--host", "127.0.0.1", "-c", "16384", "-np", "1", "--jinja"]
                    .map(String::from)
                    .to_vec(),
                lo_toi_da: 4000,
                moi_phut: 0,
                nghi_giay: Some(0),
                ..api("llama-cpp", "http://127.0.0.1:8080/v1", config::LLAMA_MODELS[0], "")
            },
        ),
        ("Ollama trên máy (không cần khóa)", AiCfg { du_phong: true, nghi_giay: Some(0), ..api("ollama", "http://localhost:11434/v1", "qwen2.5:14b", "") }),
        (
            "Chương trình bất kỳ (lệnh)",
            AiCfg {
                ten: "lenh".into(),
                loai: "lenh".into(),
                lenh: vec!["ollama".into(), "run".into(), "{model}".into()],
                model: Some("qwen2.5:14b".into()),
                song_song: 1,
                du_phong: true,
                doc_scan: Some(false),
                ..Default::default()
            },
        ),
    ]
}

fn str_array<I: IntoIterator<Item = S>, S: Into<String>>(items: I) -> toml_edit::Value {
    toml_edit::Value::Array(items.into_iter().map(|s| s.into()).collect::<toml_edit::Array>())
}

fn width(s: &str) -> usize {
    Span::raw(s).width()
}

/// Split `s` so the first part fits `w` columns, at a space when one is near.
fn split_width(s: &str, w: usize) -> (String, String) {
    let (mut used, mut cut, mut space) = (0, s.len(), None);
    for (i, c) in s.char_indices() {
        let cw = width(c.encode_utf8(&mut [0; 4]));
        if used + cw > w {
            cut = i;
            break;
        }
        used += cw;
        if c == ' ' {
            space = Some(i + 1);
        }
    }
    if cut < s.len() {
        if let Some(sp) = space.filter(|&sp| sp * 2 > cut) {
            cut = sp;
        }
    }
    (s[..cut].to_string(), s[cut..].to_string())
}

/// `s` cut to `w` columns, with … when cut.
pub(crate) fn clip(s: &str, w: usize) -> String {
    if width(s) <= w {
        return s.to_string();
    }
    let (a, _) = split_width(s, w.saturating_sub(1));
    format!("{}…", a.trim_end())
}

/// Paths in text dropped on the window (the terminal types them in, quoted
/// when they hold spaces; several files are separated by spaces).
fn dropped_paths(text: &str) -> Vec<PathBuf> {
    let t = text.trim().trim_start_matches("& ");
    let whole = t.trim_matches(|c| c == '"' || c == '\'');
    if !whole.is_empty() && Path::new(whole).exists() {
        return vec![PathBuf::from(whole)];
    }
    let (mut out, mut cur, mut quoted) = (Vec::new(), String::new(), false);
    for c in t.chars() {
        match c {
            '"' | '\'' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => {
                if !cur.is_empty() {
                    out.push(PathBuf::from(std::mem::take(&mut cur)));
                }
            }
            c if c.is_control() => {}
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(PathBuf::from(cur));
    }
    out
}


fn pad(s: &str, w: usize) -> String {
    let n = width(s);
    if n >= w {
        format!("{s} ")
    } else {
        format!("{s}{}", " ".repeat(w - n))
    }
}

impl App {
    /// The settings screen of an old book folder (its project, made once).
    #[cfg(test)]
    fn open(folder: &Path) -> Result<App> {
        App::open_project(crate::duan::Project::for_folder(folder)?)
    }

    fn open_project(project: crate::duan::Project) -> Result<App> {
        let folder = project.dir.clone();
        let book_path = folder.join(config::FILE_NAME);
        if !book_path.exists() {
            config::create(&folder, None, Path::new("work"))?;
        }
        let before = std::fs::read_to_string(&book_path).with_context(|| format!("đọc {}", book_path.display()))?;
        let had_old = config::parse(&before).map(|c| !c.ai.is_empty()).unwrap_or(false);
        // Moves the book's own [[ai]] blocks (old files) into the shared registry.
        let _ = config::load(&book_path);
        let text = std::fs::read_to_string(&book_path)?;
        let book = config::parse(&text).with_context(|| format!("trong {}", book_path.display()))?;
        let doc: toml_edit::Document =
            text.trim_start_matches('\u{feff}').parse().with_context(|| format!("đọc {}", book_path.display()))?;
        let reg_path = config::registry_path();
        let (reg, existed) = Registry::load(&reg_path)?;
        if !existed {
            reg.save(&reg_path)?;
        }
        crate::duan::remember_open(&project);
        let msg = if had_old {
            (format!("Đã chuyển các tài khoản AI cũ của sách này sang bảng dùng chung ({}).", reg_path.display()), false)
        } else if crate::live::running_elsewhere(&folder.join("da-dich")).is_some() {
            (RUNNING_NOTE.to_string(), false)
        } else {
            (format!("Dự án \"{}\" — mọi thay đổi được lưu ngay. Bấm chuột hoặc dùng phím mũi tên.", project.meta.ten), false)
        };
        let mut app = App {
            project,
            folder,
            paths: HashMap::new(),
            src_n: Vec::new(),
            projects: Vec::new(),
            pstats: HashMap::new(),
            pstats_rx: None,
            book_path,
            doc,
            book,
            reg_path,
            reg,
            pdfs: Vec::new(),
            tab: TAB_ORDER[0],
            pos: [0; TABS.len()],
            sel: 0,
            status: Vec::new(),
            refreshed: Instant::now(),
            popup: None,
            editor: None,
            msg,
            hits: Vec::new(),
            job: None,
            done: None,
            info: HashMap::new(),
            info_rx: None,
            counted: Instant::now(),
            filter: String::new(),
            sort: "ten".into(),
        };
        app.load_books();
        app.refresh_status();
        app.scan_pdfs(false);
        app.scan_projects(false);
        Ok(app)
    }

    /// The books of the open project (keys and where their PDFs are).
    fn load_books(&mut self) {
        let books = self.project.books();
        self.pdfs = books.iter().map(|b| b.key.clone()).collect();
        self.src_n = self
            .project
            .meta
            .nguon
            .iter()
            .map(|s| books.iter().filter(|b| b.path == s.duong_dan || b.path.starts_with(&s.duong_dan)).count())
            .collect();
        self.paths = books.into_iter().map(|b| (b.key, b.path)).collect();
        self.info.retain(|k, _| self.paths.contains_key(k));
    }

    fn pdf_path(&self, key: &str) -> PathBuf {
        self.paths.get(key).cloned().unwrap_or_else(|| self.folder.join(key))
    }

    /// Every project and how far it is, in the background (`sync` = now).
    fn scan_projects(&mut self, sync: bool) {
        self.projects = crate::duan::Project::list();
        if let Some(i) = self.projects.iter().position(|p| p.id == self.project.id) {
            self.project = self.projects[i].clone();
        }
        let list = self.projects.clone();
        let (tx, rx) = mpsc::channel();
        let job = move || {
            let hashes = Hashes::load(Path::new(crate::kho::DEFAULT_WORK));
            for p in list {
                let st = crate::duan::stats(&p, &hashes);
                if tx.send((p.id.clone(), st)).is_err() {
                    return;
                }
            }
            hashes.save();
        };
        if sync {
            job();
        } else {
            std::thread::spawn(job);
        }
        self.pstats_rx = Some(rx);
        self.take_info();
    }

    /// Show another project (tabs 3–5 follow it).
    fn switch_project(&mut self, p: crate::duan::Project) -> Result<String> {
        if p.id == self.project.id {
            self.set_tab(2);
            return Ok(format!("Đang mở dự án \"{}\".", p.meta.ten));
        }
        let mut n = App::open_project(p)?;
        n.tab = self.tab;
        n.pos[PROJ] = self.pos[PROJ];
        n.pstats = std::mem::take(&mut self.pstats);
        let name = n.project.meta.ten.clone();
        *self = n;
        Ok(format!("Đã mở dự án \"{name}\" — tab 3–5 giờ là của dự án này."))
    }

    /// Tick / untick a project for the next run (with the open one).
    fn tick_project(&mut self, i: usize) -> Result<String> {
        let p = self.projects.get_mut(i).ok_or_else(|| anyhow!("không có dự án này"))?;
        p.meta.chon = !p.meta.chon;
        p.save()?;
        let (on, name) = (p.meta.chon, p.meta.ten.clone());
        if p.id == self.project.id {
            self.project.meta.chon = on;
        }
        let n = self.projects.iter().filter(|p| p.meta.chon).count();
        Ok(if on { format!("Đã đánh dấu \"{name}\" — F5 dịch {n} dự án đánh dấu (cùng dự án đang mở), lần lượt, một hàng đợi AI chung.") } else { format!("Đã bỏ dấu \"{name}\".") })
    }

    /// The projects F5 runs: the open one first, then the ticked ones.
    fn run_list(&self) -> Vec<crate::duan::Project> {
        let mut v = vec![self.project.clone()];
        v.extend(self.projects.iter().filter(|p| p.meta.chon && p.id != self.project.id).cloned());
        v
    }

    /// A new PC: the AI program missing, or no account logged in yet.
    fn first_run_check(&mut self) {
        let on: Vec<usize> = (0..self.reg.ai.len()).filter(|&i| self.reg.ai[i].bat && is_cli(&self.reg.ai[i].loai)).collect();
        let Some(&first) = on.first() else { return };
        if !on.iter().all(|&i| self.status.get(i) == Some(&Some(false))) {
            return;
        }
        let a = &self.reg.ai[first];
        let given = (!a.chuong_trinh.trim().is_empty()).then(|| PathBuf::from(a.chuong_trinh.trim()));
        let installed = claude::Ai::from_name(&a.loai).is_some_and(|ai| claude::find_exe(ai, given.as_deref()).is_ok());
        if installed {
            self.msg = (format!("\"{}\" chưa đăng nhập — đăng nhập một lần là dùng được mãi.", a.ten), true);
            self.popup = Some(Popup::Login { i: first, sel: 0 });
        } else {
            self.msg = (format!("Máy chưa cài {} — tab 5 Mở nhanh → \"Cài / cập nhật công cụ AI\".", kind_label(&a.loai)), true);
        }
    }

    /// Where translations are kept (relative = from where the program runs, as `sach` does).
    fn work_dir(&self) -> PathBuf {
        let w = &self.book.sach.thu_muc_lam_viec;
        if w.is_relative() {
            std::env::current_dir().map(|d| d.join(w)).unwrap_or_else(|_| w.clone())
        } else {
            w.clone()
        }
    }

    /// Read how far each PDF is, in the background (`sync` = now, for tests).
    fn scan_pdfs(&mut self, sync: bool) {
        for n in &self.pdfs {
            let m = std::fs::metadata(self.pdf_path(n)).ok();
            self.info.entry(n.clone()).or_insert(PdfInfo {
                state: PdfState::Checking,
                units: None,
                bytes: m.as_ref().map(|m| m.len()).unwrap_or(0),
                modified: m.and_then(|m| m.modified().ok()),
                pages: None,
                out: None,
                work: None,
                same_as: None,
                elsewhere: false,
            });
        }
        let books: Vec<(String, PathBuf, PathBuf)> = self
            .project
            .books()
            .into_iter()
            .map(|b| {
                let out = self.project.out_dir(&b);
                (b.key, b.path, out)
            })
            .collect();
        let (work, sach) = (self.work_dir(), self.book.sach.clone());
        let (tx, rx) = mpsc::channel();
        let job = move || {
            let hashes = Hashes::load(&work);
            let mut first: HashMap<String, String> = HashMap::new();
            for (key, pdf, out) in books {
                let mut i = pdf_info(&pdf, &out, &work, &sach, &|p| hashes.get(p));
                i.pages = hashes.pages(&pdf);
                if let Some(h) = hashes.get(&pdf) {
                    match first.get(&h) {
                        Some(k) => i.same_as = Some(k.clone()),
                        None => {
                            first.insert(h, key.clone());
                        }
                    }
                }
                if tx.send((key, i)).is_err() {
                    return;
                }
            }
            hashes.save();
        };
        if sync {
            job();
        } else {
            std::thread::spawn(job);
        }
        self.info_rx = Some(rx);
        self.take_info();
    }

    fn take_info(&mut self) {
        use mpsc::TryRecvError::Disconnected;
        while let Some(r) = self.info_rx.as_ref().map(|rx| rx.try_recv()) {
            match r {
                Ok((n, i)) => {
                    // Taken out of the project meanwhile.
                    if self.paths.contains_key(&n) {
                        self.info.insert(n, i);
                    }
                }
                Err(e) => {
                    if e == Disconnected {
                        self.info_rx = None;
                    }
                    break;
                }
            }
        }
        while let Some(r) = self.pstats_rx.as_ref().map(|rx| rx.try_recv()) {
            match r {
                Ok((id, st)) => {
                    self.pstats.insert(id, st);
                }
                Err(e) => {
                    if e == Disconnected {
                        self.pstats_rx = None;
                    }
                    break;
                }
            }
        }
    }

    /// Books and projects counted again while the screen is open: often while
    /// a run goes on (another window), now and then otherwise (files copied
    /// in, changed, deleted). Never while something is being typed or asked.
    fn follow_runs(&mut self) {
        if self.info_rx.is_some() || self.pstats_rx.is_some() {
            // The count itself may take a while on a big book: time from its end.
            self.counted = Instant::now();
            return;
        }
        let running = self.pstats.values().any(|s| s.running) || crate::live::running_elsewhere(&self.project.out_root()).is_some();
        if self.popup.is_some() || self.editor.is_some() || self.counted.elapsed() < Duration::from_secs(if running { 5 } else { 30 }) {
            return;
        }
        self.recount(false);
    }

    /// The focus stays on the same book / project though the lists may change.
    fn recount(&mut self, sync: bool) {
        let book = self.focused_pdf().and_then(|i| self.pdfs.get(i).cloned());
        let proj = match self.focused() {
            Some(RowId::Proj(i)) => self.projects.get(i).map(|p| p.id.clone()),
            _ => None,
        };
        self.scan_projects(sync);
        self.load_books();
        self.scan_pdfs(sync);
        let at = self.rows().iter().position(|r| match r {
            RowId::Pdf(i) | RowId::Book(i) => book.is_some() && self.pdfs.get(*i) == book.as_ref(),
            RowId::Proj(i) => proj.is_some() && self.projects.get(*i).map(|p| &p.id) == proj.as_ref(),
            _ => false,
        });
        if let Some(i) = at {
            self.pos[self.tab] = i;
        }
        self.pos[self.tab] = self.pos[self.tab].min(self.rows().len().saturating_sub(1));
    }

    fn state(&self, name: &str) -> PdfState {
        self.info.get(name).map(|i| i.state.clone()).unwrap_or(PdfState::Checking)
    }

    /// Folders and files the "Mở nhanh" tab opens.
    fn open_items(&self) -> Vec<(&'static str, How, PathBuf)> {
        let home = config::home_dir();
        let out = self.project.out_root();
        vec![
            ("Sách đã dịch của dự án này (da-dich)", How::Folder, out.clone()),
            ("Thư mục dự án này", How::Folder, self.folder.clone()),
            ("Kho sách (tiến trình mọi sách, mọi dự án)", How::Folder, kho::List::load().default_root()),
            ("Thư mục chương trình", How::Folder, home.clone()),
            ("Thư mục làm việc (bản dịch từng đoạn, nhật ký)", How::Folder, self.work_dir()),
            ("Bảng từ máy tự rút — sửa cột 1 rồi lưu (bang-tu.tsv)", How::Text, self.terms_path()),
            ("Cập nhật sách theo bảng từ đã sửa (không gọi AI)", How::Terms, self.terms_path()),
            ("Từ điển thuật ngữ (glossary)", How::Folder, home.join("glossary")),
            ("Thể loại sách riêng của bạn (the-loai)", How::Folder, crate::theloai::user_dir()),
            ("File cài đặt dự án này (cau-hinh.toml)", How::Text, self.book_path.clone()),
            ("Bảng tài khoản AI (tai-khoan.toml)", How::Text, self.reg_path.clone()),
            ("Khóa API (khoa-api.env)", How::Text, home.join(config::KEYS_FILE)),
            ("Thống kê lần chạy vừa rồi", How::Text, out.join("thong-ke.json")),
            ("Sổ tay tra cứu (báo lỗi, cài đặt, phím)", How::Text, home.join("docs").join("SO-TAY-TRA-CUU.md")),
            ("Hướng dẫn nhanh", How::Text, home.join("HUONG-DAN-NHANH.md")),
            ("Hướng dẫn đầy đủ", How::Text, home.join("docs").join("HUONG-DAN.md")),
            ("Xem hạn mức Claude / Codex (còn bao nhiêu, mấy giờ hồi)", How::Usage, PathBuf::new()),
            ("Cài / cập nhật công cụ AI (Claude, Codex, Gemini)", How::Install, home.join("scripts").join("cai-dat.ps1")),
        ]
    }

    /// Term table of this project's genre and language.
    fn terms_path(&self) -> PathBuf {
        config::home_dir().join(crate::bangtu::path_in(&self.book.sach.the_loai, &self.book.sach.ngon_ngu))
    }

    fn open_item(&mut self, i: usize) -> Result<String> {
        let Some((label, how, path)) = self.open_items().into_iter().nth(i) else { bail!("không có mục này") };
        match how {
            How::Folder => {
                claude::ensure_dir(&path)?;
                open_path(&path, false)?;
                Ok(format!("Đã mở {label}: {}", path.display()))
            }
            How::Text => {
                if !path.exists() {
                    if path.file_name().is_some_and(|n| n == config::KEYS_FILE) {
                        std::fs::write(&path, "# Khóa API, mỗi dòng TÊN=khóa (ví dụ GROQ_API_KEY=gsk_...). Không gửi file này cho ai.\n")?;
                    } else if crate::bangtu::is_table(&path) {
                        bail!("chưa có bảng từ: dịch xong một sách là có; sách đã dịch từ trước: chọn dòng \"Cập nhật sách theo bảng từ\" ngay dưới");
                    } else {
                        bail!("chưa có {}", path.display());
                    }
                }
                open_path(&path, true)?;
                Ok(format!("Đã mở {label} bằng Notepad."))
            }
            How::Usage => {
                let exe = std::env::current_exe()?;
                if self.new_window("& $env:P2P_CHAY han-muc", &exe, "han-muc")? {
                    Ok("Đã mở cửa sổ mới xem hạn mức (đóng cửa sổ đó khi xem xong).".into())
                } else {
                    Ok(String::new())
                }
            }
            How::Terms => {
                let exe = std::env::current_exe()?;
                let id = self.project.id.clone();
                if self.new_window(&format!("& $env:P2P_CHAY du-an cap-nhat {id}"), &exe, "du-an")? {
                    Ok("Đang cập nhật sách ở cửa sổ mới (không gọi AI).".into())
                } else {
                    Ok(String::new())
                }
            }
            How::Install => {
                if !path.is_file() {
                    bail!("không thấy {}", path.display());
                }
                self.new_window("& $env:P2P_CHAY -Hoi", &path, "-Hoi")?;
                Ok("Đã mở cửa sổ cài đặt công cụ. Cài xong AI mới: thoát (Esc) rồi mở lại DICH-SACH.bat.".into())
            }
        }
    }

    /// `ps` (PowerShell, `$env:P2P_CHAY` = `prog`) in a console window of its
    /// own that stays open, so this screen is not left. Elsewhere: run here
    /// (`arg` after `prog`), returns false.
    fn new_window(&mut self, ps: &str, prog: &Path, arg: &str) -> Result<bool> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = arg;
            let script = prog.extension().is_some_and(|x| x.eq_ignore_ascii_case("ps1"));
            let mut cmd = std::process::Command::new("powershell");
            cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-NoExit", "-Command"])
                .arg(format!("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; {ps}"))
                .env("P2P_CHAY", prog)
                .current_dir(if script { config::home_dir() } else { std::env::current_dir().unwrap_or_default() });
            cmd.creation_flags(0x0000_0010); // CREATE_NEW_CONSOLE
            cmd.spawn().context("mở cửa sổ mới")?;
            Ok(true)
        }
        #[cfg(not(windows))]
        {
            let _ = ps;
            let mut cmd = std::process::Command::new(prog);
            cmd.arg(arg);
            self.job = Some(Job::Foreground(cmd));
            Ok(false)
        }
    }

    fn book_act(&mut self, i: usize, act: Act) -> Result<String> {
        let name = self.pdfs.get(i).cloned().ok_or_else(|| anyhow!("không có sách này"))?;
        let info = self.info.get(&name).cloned();
        let work = info.as_ref().and_then(|x| x.work.clone());
        match act {
            Act::Out => match info.as_ref().and_then(|x| x.out.clone()) {
                Some(p) => {
                    open_path(&p, false)?;
                    Ok(format!("Đã mở {}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()))
                }
                None => match self.state(&name) {
                    PdfState::Part(p, _) => bail!("\"{name}\" mới dịch {p}% — bấm F5 để dịch tiếp (sau khi chạy, menu d = dựng bản dở dang)"),
                    _ => bail!("\"{name}\" chưa có bản dịch — bấm F5 để dịch"),
                },
            },
            Act::Src => {
                open_path(&self.pdf_path(&name), false)?;
                Ok(format!("Đã mở bản gốc {name}"))
            }
            Act::Log => {
                let log = work.map(|w| w.join("nhat-ky.jsonl")).filter(|p| p.is_file()).ok_or_else(|| anyhow!("\"{name}\" chưa có nhật ký (chưa dịch lần nào)"))?;
                open_path(&log, true)?;
                Ok("Đã mở nhật ký bằng Notepad.".into())
            }
            Act::Work => {
                let w = work.ok_or_else(|| anyhow!("\"{name}\" chưa có thư mục làm việc (chưa dịch lần nào)"))?;
                open_path(&w, false)?;
                Ok(format!("Đã mở {}", w.display()))
            }
        }
    }

    /// Take a book out of the project (the file stays where it is; its
    /// translations stay in the kho).
    fn remove_pdf(&mut self, name: &str) -> Result<String> {
        self.project.remove_book(name)?;
        if self.book.sach.tep.iter().any(|n| n == name) {
            let list: Vec<String> = self.book.sach.tep.iter().filter(|n| *n != name).cloned().collect();
            self.put("sach", "tep", str_array(list))?;
        }
        self.load_books();
        self.info.remove(name);
        self.scan_projects(false);
        let n = self.rows().len();
        self.pos[self.tab] = self.pos[self.tab].min(n.saturating_sub(1));
        Ok(format!("Đã bỏ \"{name}\" khỏi dự án (file vẫn ở chỗ cũ, bản dịch đã lưu vẫn giữ: thêm lại là dịch tiếp)."))
    }

    /// The project's sources (folders / files) as shown in tab 2.
    fn remove_src(&mut self, i: usize) -> Result<String> {
        let name = self.project.meta.nguon.get(i).map(|s| s.duong_dan.display().to_string()).ok_or_else(|| anyhow!("không có nguồn này"))?;
        self.project.remove_source(i)?;
        self.load_books();
        self.scan_pdfs(false);
        self.scan_projects(false);
        let n = self.rows().len();
        self.pos[self.tab] = self.pos[self.tab].min(n.saturating_sub(1));
        Ok(format!("Đã bỏ {name} khỏi dự án (file vẫn ở chỗ cũ)."))
    }

    /// A project to the Recycle Bin (its translated PDFs with it; the
    /// books' progress stays in the kho).
    fn delete_project(&mut self, i: usize) -> Result<String> {
        let p = self.projects.get(i).cloned().ok_or_else(|| anyhow!("không có dự án này"))?;
        if crate::live::running_elsewhere(&p.out_root()).is_some() {
            bail!("dự án \"{}\" đang dịch ở cửa sổ khác — dừng lần dịch đó trước", p.meta.ten);
        }
        // The open project gives way to its neighbour in the list.
        let next = (p.id == self.project.id).then(|| self.projects.get(i + 1).or_else(|| i.checked_sub(1).and_then(|k| self.projects.get(k))).cloned());
        if let Some(None) = next {
            bail!("đây là dự án duy nhất — tạo dự án mới (n) trước rồi mới xóa");
        }
        if let Some(Some(n)) = next {
            self.switch_project(n)?;
        }
        to_recycle_bin(&p.dir)?;
        self.scan_projects(false);
        let n = self.rows().len();
        self.pos[self.tab] = self.pos[self.tab].min(n.saturating_sub(1));
        Ok(format!("Đã bỏ dự án \"{}\" vào Thùng rác (file PDF gốc và tiến trình trong kho vẫn giữ).", p.meta.ten))
    }

    fn rename_project(&mut self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            bail!("tên dự án không được trống");
        }
        self.project.meta.ten = name.to_string();
        self.project.save()?;
        self.scan_projects(false);
        Ok(format!("Đã đổi tên dự án thành \"{name}\" ✓"))
    }

    fn new_project(&mut self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            bail!("gõ tên dự án trước");
        }
        let p = crate::duan::Project::create(name, Some(&self.folder))?;
        let id = p.id.clone();
        self.switch_project(p)?;
        self.scan_projects(false);
        self.tab = PROJ;
        if let Some(i) = self.rows().iter().position(|r| matches!(r, RowId::Proj(k) if self.projects.get(*k).is_some_and(|p| p.id == id))) {
            self.pos[PROJ] = i;
        }
        Ok(format!("Đã tạo dự án \"{name}\" ({id}) và mở nó — kéo thả thư mục / file vào cửa sổ để thêm sách."))
    }

    fn focused_pdf(&self) -> Option<usize> {
        match self.focused() {
            Some(RowId::Pdf(i) | RowId::Book(i)) => Some(i),
            _ => None,
        }
    }

    fn main_loop(&mut self, term: &mut DefaultTerminal) -> Result<Outcome> {
        loop {
            term.draw(|f| self.draw(f))?;
            if let Some(o) = self.done.take() {
                return Ok(o);
            }
            if event::poll(Duration::from_millis(400))? {
                let ev = event::read()?;
                self.on_event(ev)?;
            }
            if self.refreshed.elapsed() > Duration::from_secs(3) {
                self.refresh_status();
            }
            self.take_info();
            self.follow_runs();
            if let Some(job) = self.job.take() {
                self.suspend(term, job)?;
            }
        }
    }

    fn on_event(&mut self, ev: Event) -> Result<()> {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let plain = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
                match k.code {
                    KeyCode::Char(c) if plain && self.editor.is_none() && self.popup.is_none() => self.burst(c)?,
                    _ => self.on_key(k),
                }
            }
            Event::Mouse(m) => self.on_mouse(m),
            Event::Paste(s) => {
                if let Some(ed) = &mut self.editor {
                    for c in s.chars().filter(|c| !c.is_control()) {
                        ed.buf.insert(ed.cur, c);
                        ed.cur += 1;
                    }
                } else if self.popup.is_none() {
                    self.on_drop(&s);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// A file dropped on the console arrives as a burst of typed characters
    /// (it must never be read as shortcuts: a "q" in a path would quit).
    /// Characters already waiting right behind the first one are a drop;
    /// a lone key press is a shortcut.
    fn burst(&mut self, first: char) -> Result<()> {
        let mut text = String::from(first);
        let mut after = None;
        while event::poll(Duration::from_millis(15))? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Release => {}
                Event::Key(KeyEvent { code: KeyCode::Char(c), .. }) => text.push(c),
                Event::Key(KeyEvent { code: KeyCode::Enter, .. }) => break,
                ev => {
                    after = Some(ev);
                    break;
                }
            }
        }
        if text.chars().count() >= 4 {
            self.on_drop(&text);
        } else {
            for c in text.chars() {
                self.on_key(KeyEvent::from(KeyCode::Char(c)));
            }
        }
        match after {
            Some(ev) => self.on_event(ev),
            None => Ok(()),
        }
    }

    /// Files or folders dropped on the window: their PDFs are copied into the
    /// book folder (a folder: the PDFs directly inside it).
    fn on_drop(&mut self, text: &str) {
        let (mut found, mut bad) = (Vec::new(), Vec::new());
        for p in dropped_paths(text) {
            if p.is_dir() {
                let mut inner: Vec<PathBuf> = std::fs::read_dir(&p).map(|d| d.flatten().map(|e| e.path()).filter(|x| tep::auto_picked(x)).collect()).unwrap_or_default();
                inner.sort();
                found.extend(inner);
            } else if tep::supported(&p) {
                found.push(p);
            } else {
                bad.push(p.display().to_string());
            }
        }
        if found.is_empty() && !dropped_paths(text).iter().any(|p| p.is_dir()) {
            self.msg = match bad.first() {
                Some(b) if Path::new(b).exists() => (format!("Không có file dịch được ({}) ở: {b}", tep::NAMES), true),
                Some(b) => (format!("Không nhận ra file hay thư mục: {}", clip(b, 60)), true),
                None => ("Không có file nào dịch được trong phần vừa thả vào.".into(), true),
            };
            return;
        }
        // Whole folders are added as they are (with sub-folders); loose
        // files one by one. Nothing is copied.
        let mut dirs: Vec<PathBuf> = dropped_paths(text).into_iter().filter(|p| p.is_dir()).collect();
        dirs.dedup();
        let files: Vec<PathBuf> = found.into_iter().filter(|f| !dirs.iter().any(|d| f.starts_with(d))).collect();
        let (mut done, mut errs, mut adopted) = (Vec::new(), Vec::new(), 0);
        for src in dirs.iter().chain(files.iter()) {
            match self.project.add_source(src) {
                Ok(m) => done.push(m),
                Err(e) => errs.push(format!("{e:#}")),
            }
        }
        for f in &files {
            adopted += self.adopt(f);
        }
        let before: std::collections::HashSet<String> = self.pdfs.iter().cloned().collect();
        self.load_books();
        let added: Vec<String> = self.pdfs.iter().filter(|k| !before.contains(*k)).cloned().collect();
        self.scan_pdfs(false);
        self.scan_projects(false);
        // Only some files are ticked: tick the new ones too, so they get translated.
        if !self.book.sach.tep.is_empty() && !added.is_empty() {
            let mut list = self.book.sach.tep.clone();
            list.extend(added.iter().filter(|n| !list.contains(n)).cloned().collect::<Vec<_>>());
            if let Err(e) = self.put("sach", "tep", str_array(list)) {
                errs.push(format!("{e:#}"));
            }
        }
        self.set_tab(2);
        let mut m = if done.len() == 1 { done[0].clone() } else { format!("Đã thêm {} sách vào dự án \"{}\" (file vẫn ở chỗ cũ) ✓", added.len(), self.project.meta.ten) };
        if adopted > 0 {
            m += &format!(" · nhận lại {adopted} phần đã dịch ở thư mục cũ");
        }
        if !added.is_empty() {
            m += " · sách đã dịch ở dự án khác được dùng lại, không dịch lại";
        }
        if !errs.is_empty() {
            m += &format!(" — lỗi: {}", errs.join("; "));
        }
        self.msg = (m, !errs.is_empty());
    }

    /// What was done for `src` where it came from: its work folder (a `work` beside it or one
    /// level up, from a run started there) when this program has none.
    /// Returns how many were brought over.
    fn adopt(&self, src: &Path) -> usize {
        let Some(dir) = src.parent() else { return 0 };
        let stem = src.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut n = 0;
        let _ = stem;
        let work = self.work_dir();
        let same = |a: &Path, b: &Path| std::fs::canonicalize(a).ok().zip(std::fs::canonicalize(b).ok()).is_some_and(|(a, b)| a == b);
        let hashes = Hashes::load(&work);
        let hash = |p: &Path| hashes.get(p);
        if crate::work_dir_of(&work, src, &hash).is_none() {
            for w in [dir.join("work"), dir.parent().map(|p| p.join("work")).unwrap_or_default()] {
                if !w.is_dir() || same(&w, &work) {
                    continue;
                }
                if let Some(old) = crate::work_dir_of(&w, src, &hash) {
                    if let Some(doc) = hash(src) {
                        let to = kho::store_for(&work).dir_of(&doc);
                        if !to.exists() && kho::copy_checked(&old, &to).is_ok() {
                            n += 1;
                            break;
                        }
                    }
                }
            }
        }
        hashes.save();
        n
    }

    /// Leave the screen for a job in the same console, then come back.
    fn suspend(&mut self, term: &mut DefaultTerminal, job: Job) -> Result<()> {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        ratatui::restore();
        let r = match job {
            Job::Test => {
                println!();
                std::env::current_exe()
                    .map_err(anyhow::Error::from)
                    .and_then(|exe| Ok(std::process::Command::new(exe).arg("kiem-tra").arg(&self.folder).status()?))
            }
            Job::Foreground(mut cmd) => cmd.status().map_err(anyhow::Error::from),
        };
        if let Err(e) = &r {
            println!("Lỗi: {e:#}");
        }
        println!("\nBấm Enter để quay lại màn hình cài đặt...");
        let mut s = String::new();
        let _ = std::io::stdin().read_line(&mut s);
        *term = ratatui::try_init()?;
        let _ = execute!(std::io::stdout(), EnableMouseCapture);
        term.clear()?;
        self.refresh_status();
        self.scan_pdfs(false);
        Ok(())
    }

    fn refresh_status(&mut self) {
        self.status = self.reg.ai.iter().map(config::logged_in).collect();
        self.refreshed = Instant::now();
    }

    fn acc(&self) -> Option<&AiCfg> {
        self.reg.ai.get(self.sel)
    }

    fn acc_fields(&self) -> Vec<Fid> {
        use Fid::*;
        let Some(a) = self.acc() else { return Vec::new() };
        let mut v = vec![ATen, ABat, AModel];
        match a.loai.as_str() {
            "api" => v.extend([ADiaChi, AKhoa, AKeyValue, AJson, AKhoiDong]),
            "lenh" => v.push(ALenh),
            _ => {}
        }
        v.extend([ASongSong, ADuPhong, ADocScan, AMoiPhut, ATokenPhut, AMoiNgay, ALoToiDa, ANghi]);
        if is_cli(&a.loai) {
            v.extend([ATaiKhoan, AChuongTrinh]);
        }
        v
    }

    fn rows(&self) -> Vec<RowId> {
        match self.tab {
            0 => {
                let mut v: Vec<RowId> = (0..self.reg.ai.len()).map(RowId::Acc).collect();
                v.extend(self.acc_fields().into_iter().map(RowId::F));
                v
            }
            1 => {
                let mut v: Vec<RowId> = (0..self.reg.ai.len()).map(RowId::BookAcc).collect();
                v.extend(BOOK_FIELDS.iter().chain(MACHINE_FIELDS.iter()).chain(RUN_FIELDS.iter()).copied().map(RowId::F));
                v
            }
            2 => {
                let mut v: Vec<RowId> = FILTER_FIELDS.iter().chain(LIMIT_FIELDS.iter()).copied().map(RowId::F).collect();
                v.extend(self.shown().into_iter().map(RowId::Pdf));
                v
            }
            3 => {
                let mut v: Vec<RowId> = (0..self.open_items().len()).map(RowId::Open).collect();
                v.extend((0..self.pdfs.len()).map(RowId::Book));
                v
            }
            _ => {
                let mut v: Vec<RowId> = (0..self.projects.len()).map(RowId::Proj).collect();
                v.extend(PROJ_FIELDS.iter().copied().map(RowId::F));
                v.extend((0..self.project.meta.nguon.len()).map(RowId::Src));
                v.push(RowId::F(Fid::ThemNguon));
                v
            }
        }
    }

    /// The search text (as typed, while its box is open).
    fn filter_text(&self) -> String {
        match &self.editor {
            Some(ed) if ed.f == Fid::Loc => ed.buf.iter().collect(),
            _ => self.filter.clone(),
        }
    }

    /// PDFs of tab "Chọn sách": those matching the search, in the chosen order.
    fn shown(&self) -> Vec<usize> {
        let q = self.filter_text().trim().to_lowercase();
        let words: Vec<&str> = q.split_whitespace().collect();
        let mut v: Vec<usize> = (0..self.pdfs.len()).filter(|&i| {
            let n = self.pdfs[i].to_lowercase();
            words.iter().all(|w| n.contains(w))
        }).collect();
        let (key, desc) = match self.sort.strip_suffix('-') {
            Some(k) => (k, true),
            None => (self.sort.as_str(), false),
        };
        let info = |i: usize| self.info.get(&self.pdfs[i]);
        let rank = |i: usize| match self.state(&self.pdfs[i]) {
            PdfState::New => 0,
            PdfState::Checking => 1,
            PdfState::Part(p, _) => 2 + p as u64,
            PdfState::Done => 200,
        };
        v.sort_by(|&a, &b| {
            let o = match key {
                "trang" => info(a).and_then(|x| x.pages).cmp(&info(b).and_then(|x| x.pages)),
                "mb" => info(a).map(|x| x.bytes).cmp(&info(b).map(|x| x.bytes)),
                "ngay" => info(a).and_then(|x| x.modified).cmp(&info(b).and_then(|x| x.modified)),
                "trang-thai" => rank(a).cmp(&rank(b)),
                _ => std::cmp::Ordering::Equal,
            };
            let o = o.then_with(|| self.pdfs[a].to_lowercase().cmp(&self.pdfs[b].to_lowercase()));
            if desc { o.reverse() } else { o }
        });
        v
    }

    /// Why a PDF is left out by the size limits, if it is.
    fn over(&self, name: &str) -> Option<String> {
        let i = self.info.get(name)?;
        crate::over_limit(&self.book.sach, i.bytes, i.pages)
    }

    /// The PDFs a run would translate now (ticked, or all; within the limits).
    fn to_translate(&self) -> Vec<&String> {
        self.pdfs.iter().filter(|n| (self.book.sach.tep.is_empty() || self.book.sach.tep.contains(n)) && self.over(n).is_none()).collect()
    }

    fn sort_by_col(&mut self, c: Col) {
        let k = c.key();
        self.sort = if self.sort == k {
            format!("{k}-")
        } else if self.sort == format!("{k}-") {
            k.to_string()
        } else if c == Col::Ngay {
            format!("{k}-")
        } else {
            k.to_string()
        };
        let label = SORTS.iter().find(|x| x.0 == self.sort).map(|x| x.1).unwrap_or("");
        self.msg = (format!("Sắp xếp: {label}"), false);
    }

    /// Tick every PDF shown (within the limits) / clear the ticks.
    fn pick_shown(&mut self, on: bool) {
        let list: Vec<String> = if on {
            let mut l = self.book.sach.tep.clone();
            for i in self.shown() {
                let n = self.pdfs[i].clone();
                if self.over(&n).is_none() && !l.contains(&n) {
                    l.push(n);
                }
            }
            l
        } else {
            Vec::new()
        };
        let n = list.len();
        let r = self.put("sach", "tep", str_array(list));
        self.report(r.map(|_| {
            if on {
                format!("Đã đánh dấu {n} file ✓")
            } else {
                "Đã bỏ hết dấu → dịch mọi file trong thư mục (trong giới hạn trang / MB).".to_string()
            }
        }));
    }

    /// The files of one type that are shown and within the limits, and how many of them are ticked.
    fn of_type(&self, g: char) -> (Vec<String>, usize) {
        let l: Vec<String> = self.shown().into_iter().map(|i| self.pdfs[i].clone()).filter(|n| tep::group(Path::new(n)) == Some(g) && self.over(n).is_none()).collect();
        let on = l.iter().filter(|n| self.book.sach.tep.contains(n)).count();
        (l, on)
    }

    /// Tick every shown file of one type; when all of them are ticked already, untick them.
    fn pick_type(&mut self, g: char) {
        let label = tep::GROUPS.iter().find(|x| x.0 == g).map(|x| x.1).unwrap_or("");
        let (files, on) = self.of_type(g);
        if files.is_empty() {
            self.msg = (format!("Không có file {label} nào đang hiện (trong giới hạn trang / MB)."), true);
            return;
        }
        let mut list = self.book.sach.tep.clone();
        let off = on == files.len();
        if off {
            list.retain(|n| !files.contains(n));
        } else {
            for n in &files {
                if !list.contains(n) {
                    list.push(n.clone());
                }
            }
        }
        let left = list.len();
        let r = self.put("sach", "tep", str_array(list));
        self.report(r.map(|_| match (off, left) {
            (false, _) => format!("Đã đánh dấu mọi file {label} ({}) ✓ — tổng {left} file. Bấm {g} lần nữa = bỏ dấu.", files.len()),
            (true, 0) => format!("Đã bỏ dấu {label}. Không còn dấu nào → dịch MỌI file; muốn chọn riêng thì đánh dấu loại cần dịch."),
            (true, _) => format!("Đã bỏ dấu {} file {label} — còn {left} file.", files.len()),
        }));
    }

    fn focused(&self) -> Option<RowId> {
        let rows = self.rows();
        rows.get(self.pos[self.tab].min(rows.len().saturating_sub(1))).copied()
    }

    fn focus_row(&mut self, r: RowId) {
        if let RowId::Acc(i) = r {
            self.sel = i;
        }
        if let Some(i) = self.rows().iter().position(|x| *x == r) {
            self.pos[self.tab] = i;
        }
    }

    fn move_by(&mut self, d: i64) {
        let n = self.rows().len() as i64;
        if n == 0 {
            return;
        }
        let cur = self.pos[self.tab].min(n as usize - 1) as i64;
        // Leaving the detail upwards lands on the account being shown.
        let rows = self.rows();
        let accs = self.reg.ai.len() as i64;
        let next = if self.tab == 0 && d == -1 && cur == accs { self.sel as i64 } else { (cur + d).clamp(0, n - 1) };
        self.pos[self.tab] = next as usize;
        if let Some(RowId::Acc(i)) = rows.get(next as usize) {
            self.sel = *i;
        }
    }

    fn set_tab(&mut self, t: usize) {
        self.tab = t.min(TABS.len() - 1);
        self.editor = None;
    }

    // ---------- values ----------

    fn get(&self, f: Fid) -> Val {
        use Fid::*;
        use Val::*;
        let (s, m, d) = (&self.book.sach, &self.book.may, &self.book.dich);
        let a = self.acc().cloned().unwrap_or_default();
        match f {
            Trang => T(s.trang.clone()),
            ChiXuat => B(s.chi_xuat_trang_chon),
            NgonNgu => T(s.ngon_ngu.clone()),
            TheLoai => T(s.the_loai.clone()),
            GhiChu => T(s.ghi_chu.trim().replace('\n', "; ")),
            ChuTrongHinh => B(s.chu_trong_hinh),
            DocScan => B(s.doc_trang_scan),
            VietGon => B(s.viet_gon),
            AiXemMau => B(s.ai_xem_mau),
            SoTrangMau => N(s.so_trang_mau as i64),
            SongNgu => B(s.song_ngu),
            PhanTram => N(m.phan_tram as i64),
            GianCach => N(m.gian_cach_khoi_dong_ms as i64),
            SachCungLuc => N(m.sach_cung_luc as i64),
            KhiXong => T(m.khi_xong.clone()),
            TuChayLai => B(d.tu_chay_lai),
            Lo => N(d.lo as i64),
            LoTuDong => B(d.lo_tu_dong),
            GioiHan => N(d.gioi_han_giay as i64),
            SuyNghi => B(d.suy_nghi),
            KhuonJson => B(d.khuon_json),
            DungApiKey => B(d.dung_api_key),
            ChoHanMuc => B(d.cho_han_muc),
            KiemLai => N(d.kiem_lai_phut as i64),
            TuDien => T(s.tu_dien.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")),
            ThuMuc => T(s.thu_muc_lam_viec.display().to_string()),
            ATen => T(a.ten.clone()),
            ABat => B(a.bat),
            AModel => T(a.model.clone().unwrap_or_default()),
            ASongSong => N(a.song_song as i64),
            AMoiPhut => N(a.moi_phut as i64),
            ATokenPhut => N(a.token_moi_phut as i64),
            AMoiNgay => N(a.moi_ngay as i64),
            ALoToiDa => N(a.lo_toi_da as i64),
            ADuPhong => B(a.du_phong),
            ADocScan => B(a.reads_scans()),
            ANghi => N(a.rest_secs() as i64),
            ATaiKhoan => T(a.tai_khoan.clone()),
            AChuongTrinh => T(a.chuong_trinh.clone()),
            ADiaChi => T(a.dia_chi.clone()),
            AKhoa => T(a.khoa.clone()),
            AKeyValue => T(String::new()),
            AJson => B(a.json),
            ALenh => T(a.lenh.join(" ")),
            AKhoiDong => T(a.khoi_dong.join(" ")),
            Loc => T(self.filter.clone()),
            SapXep => T(self.sort.clone()),
            ToiDaTrang => N(s.toi_da_trang as i64),
            ToiDaMb => N(s.toi_da_mb as i64),
            DuAnMoi | ThemNguon => T(String::new()),
            TenDuAn => T(self.project.meta.ten.clone()),
        }
    }

    fn picks(&self, f: Fid) -> Vec<(String, String)> {
        match f {
            Fid::NgonNgu => [
                ("vi", "Tiếng Việt"),
                ("en", "English"),
                ("fr", "Français"),
                ("de", "Deutsch"),
                ("es", "Español"),
                ("zh", "中文"),
                ("ja", "日本語"),
                ("ko", "한국어"),
                ("ru", "Русский"),
            ]
            .iter()
            .map(|(c, n)| (c.to_string(), format!("{c}  {n}")))
            .collect(),
            Fid::TheLoai => crate::theloai::list().into_iter().map(|(id, name, about)| (id, format!("{name} — {about}"))).collect(),
            Fid::KhiXong => crate::sys::AfterRun::ALL.iter().map(|a| (a.key().to_string(), a.label().to_string())).collect(),
            Fid::SapXep => SORTS.iter().map(|(k, l)| (k.to_string(), l.to_string())).collect(),
            Fid::AModel => self
                .acc()
                .map(config::model_choices)
                .unwrap_or_default()
                .into_iter()
                .map(|m| {
                    let label = if m.is_empty() { "(mặc định của chương trình)".to_string() } else { m.clone() };
                    (m, label)
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Set a value and save it; the message line says how it went.
    fn set(&mut self, f: Fid, v: Val) {
        let r = self.apply(f, v).map(|_| match f {
            Fid::Loc => format!("Đang hiện {} / {} file", self.shown().len(), self.pdfs.len()),
            Fid::SapXep => "Đã sắp xếp ✓".to_string(),
            _ => "Đã lưu ✓".to_string(),
        });
        self.report(r);
    }

    fn report(&mut self, r: Result<String>) {
        self.msg = match r {
            Ok(m) => (m, false),
            Err(e) => (format!("{e:#}"), true),
        };
    }

    fn apply(&mut self, f: Fid, v: Val) -> Result<()> {
        use Fid::*;
        let (b, n, t) = (v.b(), v.n(), v.t());
        let t = t.trim().trim_matches('"').to_string();
        match f {
            Trang => self.put("sach", "trang", t.replace(' ', "").into()),
            ChiXuat => self.put("sach", "chi_xuat_trang_chon", b.into()),
            NgonNgu => {
                if t.is_empty() {
                    bail!("ngôn ngữ không được trống");
                }
                self.put("sach", "ngon_ngu", t.into())
            }
            TheLoai => self.set_genre(&t),
            GhiChu => self.put("sach", "ghi_chu", t.into()),
            ChuTrongHinh => self.put("sach", "chu_trong_hinh", b.into()),
            DocScan => self.put("sach", "doc_trang_scan", b.into()),
            VietGon => self.put("sach", "viet_gon", b.into()),
            AiXemMau => self.put("sach", "ai_xem_mau", b.into()),
            SoTrangMau => self.put("sach", "so_trang_mau", n.into()),
            SongNgu => self.put("sach", "song_ngu", b.into()),
            PhanTram => self.put("may", "phan_tram", n.into()),
            GianCach => self.put("may", "gian_cach_khoi_dong_ms", n.into()),
            SachCungLuc => self.put("may", "sach_cung_luc", n.into()),
            KhiXong => self.put("may", "khi_xong", t.into()),
            TuChayLai => self.put("dich", "tu_chay_lai", b.into()),
            Lo => self.put("dich", "lo", n.into()),
            LoTuDong => self.put("dich", "lo_tu_dong", b.into()),
            GioiHan => self.put("dich", "gioi_han_giay", n.into()),
            SuyNghi => self.put("dich", "suy_nghi", b.into()),
            KhuonJson => self.put("dich", "khuon_json", b.into()),
            DungApiKey => self.put("dich", "dung_api_key", b.into()),
            ChoHanMuc => self.put("dich", "cho_han_muc", b.into()),
            KiemLai => self.put("dich", "kiem_lai_phut", n.into()),
            TuDien => {
                let list: Vec<String> = t.split([',', ';']).map(|s| s.trim().trim_matches('"').to_string()).filter(|s| !s.is_empty()).collect();
                self.put("sach", "tu_dien", str_array(list))
            }
            ThuMuc => self.put("sach", "thu_muc_lam_viec", if t.is_empty() { "work".to_string() } else { t }.into()),
            AKeyValue => self.save_key(&v.t()),
            Loc => {
                self.filter = t;
                self.pos[self.tab] = 0;
                Ok(())
            }
            SapXep => {
                self.sort = t;
                Ok(())
            }
            ToiDaTrang => self.put("sach", "toi_da_trang", n.into()),
            ToiDaMb => self.put("sach", "toi_da_mb", n.into()),
            _ => self.apply_acc(f, b, n, t),
        }
    }

    /// A genre by id or name; a new name makes the user's own genre, copied
    /// from the one in use, and opens it to be edited.
    fn set_genre(&mut self, t: &str) -> Result<()> {
        let id = if t.is_empty() { crate::theloai::DEFAULT.to_string() } else { crate::theloai::id_of(t) };
        let known = crate::theloai::list().into_iter().find(|g| g.0 == id || g.1.to_lowercase() == t.to_lowercase());
        let id = match known {
            Some(g) => g.0,
            None => {
                let (id, file) = crate::theloai::create(t, &self.book.sach.the_loai)?;
                if !cfg!(test) {
                    let _ = open_path(&file, true);
                }
                id
            }
        };
        self.put("sach", "the_loai", id.into())?;
        // Every genre has its own translations: the states change with it.
        self.info.clear();
        self.scan_pdfs(false);
        Ok(())
    }

    /// One key of the book file, keeping its comments.
    fn put(&mut self, sec: &str, key: &str, mut v: toml_edit::Value) -> Result<()> {
        let root = self.doc.as_table_mut();
        if !root.contains_key(sec) {
            root.insert(sec, toml_edit::table());
        }
        let t = root[sec].as_table_mut().ok_or_else(|| anyhow!("[{sec}] trong file cài đặt không phải một mục"))?;
        if let Some(old) = t.get(key).and_then(|i| i.as_value()) {
            *v.decor_mut() = old.decor().clone();
        }
        let backup = t.get(key).cloned();
        t[key] = toml_edit::Item::Value(v);
        let text = self.doc.to_string();
        match config::parse(&text) {
            Ok(book) => {
                config::write_atomic(&self.book_path, text.as_bytes())?;
                self.book = book;
                Ok(())
            }
            Err(e) => {
                let t = self.doc.as_table_mut()[sec].as_table_mut().unwrap();
                match backup {
                    Some(old) => t[key] = old,
                    None => {
                        t.remove(key);
                    }
                }
                Err(e)
            }
        }
    }

    fn apply_acc(&mut self, f: Fid, b: bool, n: i64, t: String) -> Result<()> {
        use Fid::*;
        let Some(old) = self.acc().cloned() else { bail!("chưa có tài khoản nào — bấm + Thêm") };
        let mut a = old.clone();
        let n = n.max(0) as u64;
        match f {
            ATen => {
                if t.is_empty() {
                    bail!("tên không được trống");
                }
                if t != old.ten && self.reg.ai.iter().any(|x| x.ten == t) {
                    bail!("đã có tài khoản tên \"{t}\"");
                }
                a.ten = t;
            }
            ABat => a.bat = b,
            AModel => a.model = (!t.is_empty()).then_some(t),
            ASongSong => a.song_song = n as usize,
            AMoiPhut => a.moi_phut = n as u32,
            ATokenPhut => a.token_moi_phut = n,
            AMoiNgay => a.moi_ngay = n,
            ALoToiDa => a.lo_toi_da = n as usize,
            ADuPhong => a.du_phong = b,
            ADocScan => a.doc_scan = Some(b),
            ANghi => a.nghi_giay = Some(n),
            ATaiKhoan => a.tai_khoan = t,
            AChuongTrinh => a.chuong_trinh = t,
            ADiaChi => a.dia_chi = t.trim_end_matches('/').to_string(),
            AKhoa => a.khoa = t.to_uppercase(),
            AJson => a.json = b,
            ALenh => a.lenh = t.split_whitespace().map(String::from).collect(),
            AKhoiDong => a.khoi_dong = t.split_whitespace().map(String::from).collect(),
            _ => {}
        }
        let i = self.sel;
        self.reg.ai[i] = a.clone();
        if let Err(e) = self.reg.save(&self.reg_path) {
            self.reg.ai[i] = old;
            return Err(e);
        }
        if a.ten != old.ten {
            let mut list = self.book.sach.tai_khoan.clone();
            if let Some(p) = list.iter().position(|x| *x == old.ten) {
                list[p] = a.ten.clone();
                self.put("sach", "tai_khoan", str_array(list))?;
            }
        }
        self.refresh_status();
        Ok(())
    }

    /// Writes `NAME=value` into khoa-api.env (never shown, never in a config file).
    fn save_key(&mut self, val: &str) -> Result<()> {
        let name = self.acc().map(|a| a.khoa.trim().to_string()).unwrap_or_default();
        if name.is_empty() {
            bail!("đặt Tên khóa trước (ví dụ GROQ_API_KEY)");
        }
        let val = val.trim();
        if val.is_empty() {
            bail!("khóa trống — không lưu");
        }
        let path = config::home_dir().join(config::KEYS_FILE);
        let old = std::fs::read_to_string(&path).unwrap_or_default();
        let mut out = String::new();
        let mut done = false;
        for line in old.lines() {
            let same = !line.trim_start().starts_with('#') && line.split_once('=').is_some_and(|(k, _)| k.trim() == name);
            if same {
                if !done {
                    out.push_str(&format!("{name}={val}\n"));
                    done = true;
                }
            } else {
                out.push_str(line);
                out.push('\n');
            }
        }
        if !done {
            out.push_str(&format!("{name}={val}\n"));
        }
        config::write_atomic(&path, out.as_bytes())?;
        self.refresh_status();
        Ok(())
    }

    fn toggle_acc(&mut self, i: usize) {
        self.sel = i;
        let on = self.reg.ai.get(i).is_some_and(|a| a.bat);
        self.set(Fid::ABat, Val::B(!on));
    }

    fn toggle_list(&mut self, key: &str, name: String) {
        let mut list = if key == "tep" { self.book.sach.tep.clone() } else { self.book.sach.tai_khoan.clone() };
        match list.iter().position(|n| *n == name) {
            Some(p) => {
                list.remove(p);
            }
            None => list.push(name),
        }
        let r = self.put("sach", key, str_array(list));
        self.report(r.map(|_| "Đã lưu ✓".to_string()));
    }

    fn set_all(&mut self, on: bool) {
        let old = self.reg.ai.clone();
        for a in &mut self.reg.ai {
            a.bat = on;
        }
        let r = self.reg.save(&self.reg_path);
        if r.is_err() {
            self.reg.ai = old;
        }
        self.report(r.map(|_| if on { "Đã bật mọi tài khoản ✓" } else { "Đã tắt mọi tài khoản — nhớ bật lại ít nhất một" }.to_string()));
    }

    // ---------- actions ----------

    fn activate(&mut self, r: RowId) {
        match r {
            RowId::Acc(i) => {
                self.sel = i;
                let n = self.reg.ai.len();
                if !self.acc_fields().is_empty() {
                    self.pos[0] = n;
                }
            }
            RowId::BookAcc(i) => {
                if let Some(a) = self.reg.ai.get(i) {
                    self.toggle_list("tai_khoan", a.ten.clone());
                }
            }
            RowId::Pdf(i) => {
                if let Some(p) = self.pdfs.get(i) {
                    self.toggle_list("tep", p.clone());
                }
            }
            RowId::Open(i) => {
                let r = self.open_item(i);
                self.report(r);
            }
            RowId::Book(i) => {
                let r = self.book_act(i, Act::Out);
                self.report(r);
            }
            RowId::Proj(i) => {
                let r = match self.projects.get(i).cloned() {
                    Some(p) => self.switch_project(p),
                    None => Err(anyhow!("không có dự án này")),
                };
                self.report(r);
            }
            RowId::Src(i) => {
                let r = match self.project.meta.nguon.get(i) {
                    Some(s) => open_path(&s.duong_dan, false).map(|_| format!("Đã mở {}", s.duong_dan.display())),
                    None => Err(anyhow!("không có nguồn này")),
                };
                self.report(r);
            }
            RowId::F(f) => match meta(f).1 {
                Kind::Bool => {
                    let b = self.get(f).b();
                    self.set(f, Val::B(!b));
                }
                Kind::Pick => {
                    let items = self.picks(f);
                    let cur = self.get(f).t();
                    let sel = items.iter().position(|(v, _)| *v == cur).unwrap_or(0);
                    self.popup = Some(Popup::Pick { f, items, sel });
                }
                Kind::Text | Kind::Num { .. } | Kind::Secret => self.open_editor(f, None),
            },
        }
    }

    fn open_editor(&mut self, f: Fid, text: Option<String>) {
        let buf: Vec<char> = match meta(f).1 {
            Kind::Secret => Vec::new(),
            _ => text.unwrap_or_else(|| self.get(f).t()).chars().collect(),
        };
        let cur = buf.len();
        self.editor = Some(Editor { f, buf, cur });
        self.msg = ("Gõ giá trị · Enter = lưu · Esc = thôi".into(), false);
    }

    fn commit(&mut self) {
        let Some(ed) = self.editor.take() else { return };
        let s: String = ed.buf.iter().collect();
        match meta(ed.f).1 {
            Kind::Num { min, max, .. } => {
                let digits: String = s.chars().filter(|c| !c.is_whitespace() && *c != '.' && *c != ',').collect();
                match digits.parse::<i64>() {
                    Ok(n) if (min..=max).contains(&n) => self.set(ed.f, Val::N(n)),
                    Ok(_) => self.msg = (format!("phải từ {min} đến {max}"), true),
                    Err(_) => self.msg = (format!("\"{s}\" không phải số"), true),
                }
            }
            _ if ed.f == Fid::DuAnMoi => {
                let r = self.new_project(&s);
                self.report(r);
            }
            _ if ed.f == Fid::TenDuAn => {
                let r = self.rename_project(&s);
                self.report(r);
            }
            _ if ed.f == Fid::ThemNguon => {
                let t = s.trim();
                if !t.is_empty() {
                    self.on_drop(t);
                    self.set_tab(PROJ);
                }
            }
            Kind::Secret => {
                let r = self.save_key(&s);
                let name = self.acc().map(|a| a.khoa.clone()).unwrap_or_default();
                self.report(r.map(|_| format!("Đã lưu khóa {name} vào {} ✓", config::KEYS_FILE)));
            }
            _ => self.set(ed.f, Val::T(s)),
        }
    }

    fn adjust(&mut self, r: RowId, d: i64) {
        match r {
            RowId::Acc(_) => {
                if d > 0 {
                    self.activate(r);
                }
            }
            RowId::BookAcc(_) | RowId::Pdf(_) => self.activate(r),
            RowId::Open(_) | RowId::Book(_) | RowId::Proj(_) | RowId::Src(_) => {}
            RowId::F(f) => match meta(f).1 {
                Kind::Bool => self.activate(r),
                Kind::Num { min, max, step, .. } => {
                    let n = self.get(f).n();
                    self.set(f, Val::N((n + d * step).clamp(min, max)));
                }
                Kind::Pick => {
                    let items = self.picks(f);
                    if items.is_empty() {
                        return;
                    }
                    let cur = self.get(f).t();
                    let i = items.iter().position(|(v, _)| *v == cur).map(|i| i as i64).unwrap_or(-1);
                    let next = (i + d).rem_euclid(items.len() as i64) as usize;
                    self.set(f, Val::T(items[next].0.clone()));
                }
                _ => {}
            },
        }
    }

    fn button(&mut self, b: Btn) {
        match b {
            // This folder is being translated in another window: no second run.
            Btn::Run if crate::live::running_elsewhere(&self.folder.join("da-dich")).is_some() => self.msg = (RUNNING_NOTE.to_string(), false),
            Btn::Run => match config::load(&self.book_path) {
                Ok(_) => match crate::duan::plan_run(&self.run_list()) {
                    Ok(()) => self.done = Some(Outcome::Run),
                    Err(e) => self.msg = (format!("Chưa dịch được: {e:#}"), true),
                },
                Err(e) => self.msg = (format!("Chưa dịch được: {e:#}"), true),
            },
            Btn::NewProj => {
                self.set_tab(PROJ);
                if let Some(i) = self.rows().iter().position(|r| *r == RowId::F(Fid::DuAnMoi)) {
                    self.pos[PROJ] = i;
                }
                self.open_editor(Fid::DuAnMoi, None);
            }
            Btn::AddSrc => {
                self.set_tab(PROJ);
                if let Some(i) = self.rows().iter().position(|r| *r == RowId::F(Fid::ThemNguon)) {
                    self.pos[PROJ] = i;
                }
                self.open_editor(Fid::ThemNguon, None);
            }
            Btn::DelProj => match self.focused() {
                Some(RowId::Proj(i)) => self.popup = Some(Popup::DelProj { i, sel: 1 }),
                Some(RowId::Src(i)) => self.popup = Some(Popup::RemoveSrc { i, sel: 1 }),
                _ => self.msg = ("Chọn một dự án (hoặc một thư mục nguồn) trước rồi bấm Xóa.".into(), true),
            },
            Btn::Test => self.job = Some(Job::Test),
            Btn::Quit => self.done = Some(Outcome::Quit),
            Btn::Add => self.popup = Some(Popup::Add { sel: 0 }),
            Btn::Login => {
                let r = self.login(self.sel);
                self.report(r);
            }
            Btn::Delete => {
                if self.acc().is_some() {
                    self.popup = Some(Popup::Delete { i: self.sel, sel: 1 });
                }
            }
            Btn::AllOn => self.set_all(true),
            Btn::AllOff => self.set_all(false),
            Btn::PickShown => self.pick_shown(true),
            Btn::PickNone => self.pick_shown(false),
            Btn::PickType(g) => self.pick_type(g),
            Btn::Usage => {
                if let Some(i) = self.open_items().iter().position(|x| x.1 == How::Usage) {
                    let r = self.open_item(i);
                    self.report(r);
                }
            }
        }
    }

    fn add(&mut self, k: usize) -> Result<String> {
        let (_, mut a) = presets().into_iter().nth(k).ok_or_else(|| anyhow!("không có lựa chọn này"))?;
        let base = a.ten.clone();
        a.ten = self.reg.free_name(&base);
        if is_cli(&a.loai) && self.reg.ai.iter().any(|b| b.loai == a.loai && b.tai_khoan.trim().is_empty()) {
            // The default login is taken: this one gets its own folder.
            a.tai_khoan = format!("{}\\{}", config::LOGIN_DIR, a.ten);
            claude::ensure_dir(&config::resolve_dir(&a.tai_khoan))?;
        }
        if a.loai == "api" && !a.khoa.is_empty() && config::api_key(&a.khoa).is_none() {
            a.bat = false;
        }
        let name = a.ten.clone();
        let cli = is_cli(&a.loai);
        let needs_key = !a.bat;
        self.reg.ai.push(a);
        if let Err(e) = self.reg.save(&self.reg_path) {
            self.reg.ai.pop();
            return Err(e);
        }
        self.refresh_status();
        self.sel = self.reg.ai.len() - 1;
        self.tab = 0;
        self.pos[0] = self.sel;
        if cli {
            self.popup = Some(Popup::Login { i: self.sel, sel: 0 });
            Ok(format!("Đã thêm \"{name}\"."))
        } else if needs_key {
            Ok(format!("Đã thêm \"{name}\" (đang tắt): nhập khóa ở dòng Khóa API rồi bật lên."))
        } else {
            Ok(format!("Đã thêm \"{name}\" ✓"))
        }
    }

    fn delete(&mut self, i: usize) -> Result<String> {
        let old = self.reg.ai.clone();
        let a = self.reg.ai.remove(i);
        if let Err(e) = self.reg.save(&self.reg_path) {
            self.reg.ai = old;
            return Err(e);
        }
        let list: Vec<String> = self.book.sach.tai_khoan.iter().filter(|n| **n != a.ten).cloned().collect();
        if list.len() != self.book.sach.tai_khoan.len() {
            self.put("sach", "tai_khoan", str_array(list))?;
        }
        self.sel = self.sel.min(self.reg.ai.len().saturating_sub(1));
        self.pos[0] = self.sel;
        self.refresh_status();
        let kept = if a.tai_khoan.trim().is_empty() { String::new() } else { format!(" (thư mục đăng nhập {} vẫn giữ trên máy)", a.tai_khoan) };
        Ok(format!("Đã xóa \"{}\"{kept}.", a.ten))
    }

    /// Opens the CLI's own login in a new window, pointed at the account folder.
    fn login(&mut self, i: usize) -> Result<String> {
        let a = self.reg.ai.get(i).cloned().ok_or_else(|| anyhow!("chưa chọn tài khoản"))?;
        if !is_cli(&a.loai) {
            bail!("tài khoản loại {} không cần đăng nhập — nhập khóa ở dòng Khóa API", kind_label(&a.loai));
        }
        let ai = claude::Ai::from_name(&a.loai).ok_or_else(|| anyhow!("loại {}", a.loai))?;
        let given = (!a.chuong_trinh.trim().is_empty()).then(|| PathBuf::from(a.chuong_trinh.trim()));
        let exe = claude::find_exe(ai, given.as_deref()).with_context(|| format!("chưa cài {}", kind_label(&a.loai)))?;
        let mut cmd = std::process::Command::new(&exe);
        if a.loai == "codex" {
            cmd.arg("login");
        }
        if let Some(var) = config::account_var(&a.loai).filter(|_| !a.tai_khoan.trim().is_empty()) {
            let dir = config::resolve_dir(&a.tai_khoan);
            claude::ensure_dir(&dir)?;
            cmd.env(var, &dir);
        }
        // Log in to the subscription, not an API key of the machine.
        for k in ["ANTHROPIC_API_KEY", "OPENAI_API_KEY", "CODEX_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY"] {
            cmd.env_remove(k);
        }
        let how = match a.loai.as_str() {
            "claude" => "làm theo hướng dẫn (hoặc gõ /login), đăng nhập xong gõ /exit",
            "codex" => "đăng nhập trong trình duyệt vừa mở",
            _ => "chọn cách đăng nhập Google, xong gõ /quit",
        };
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
            cmd.creation_flags(CREATE_NEW_CONSOLE);
            cmd.spawn().with_context(|| format!("mở {}", exe.display()))?;
            Ok(format!("Đã mở cửa sổ đăng nhập \"{}\": {how}. Trạng thái tự cập nhật.", a.ten))
        }
        #[cfg(not(windows))]
        {
            self.job = Some(Job::Foreground(cmd));
            Ok(format!("Đăng nhập \"{}\": {how}.", a.ten))
        }
    }

    // ---------- input ----------

    fn on_key(&mut self, k: KeyEvent) {
        if self.editor.is_some() {
            return self.editor_key(k);
        }
        if self.popup.is_some() {
            return self.popup_key(k);
        }
        let row = self.focused();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') => self.done = Some(Outcome::Quit),
            KeyCode::F(5) | KeyCode::Char('d') => self.button(Btn::Run),
            KeyCode::F(6) | KeyCode::Char('k') => self.button(Btn::Test),
            KeyCode::F(n @ 1..=4) => self.set_tab(TAB_ORDER[n as usize - 1]),
            KeyCode::Char(c @ '1'..='5') => self.set_tab(TAB_ORDER[c as usize - '1' as usize]),
            KeyCode::Tab | KeyCode::BackTab => {
                let at = TAB_ORDER.iter().position(|t| *t == self.tab).unwrap_or(0);
                let n = TAB_ORDER.len();
                let next = if k.code == KeyCode::Tab { (at + 1) % n } else { (at + n - 1) % n };
                self.set_tab(TAB_ORDER[next]);
            }
            KeyCode::Up => self.move_by(-1),
            KeyCode::Down => self.move_by(1),
            KeyCode::PageUp => self.move_by(-10),
            KeyCode::PageDown => self.move_by(10),
            KeyCode::Home => self.move_by(-9999),
            KeyCode::End => self.move_by(9999),
            KeyCode::Left => {
                if let Some(r) = row {
                    self.adjust(r, -1)
                }
            }
            KeyCode::Right => {
                if let Some(r) = row {
                    self.adjust(r, 1)
                }
            }
            KeyCode::Char(' ') => match row {
                Some(RowId::Acc(i)) => self.toggle_acc(i),
                Some(RowId::Proj(i)) => {
                    let r = self.tick_project(i);
                    self.report(r);
                }
                Some(r) => self.activate(r),
                None => {}
            },
            KeyCode::Enter => {
                if let Some(r) = row {
                    self.activate(r)
                }
            }
            KeyCode::Char('a' | '+') | KeyCode::Insert if self.tab == PROJ => self.button(Btn::AddSrc),
            KeyCode::Char('n') if self.tab == PROJ => self.button(Btn::NewProj),
            KeyCode::Delete | KeyCode::Char('x') if self.tab == PROJ => self.button(Btn::DelProj),
            KeyCode::Char('a' | '+') | KeyCode::Insert => self.button(Btn::Add),
            KeyCode::Char('l') if self.tab == 0 => self.button(Btn::Login),
            KeyCode::Char('h') => self.button(Btn::Usage),
            KeyCode::Delete | KeyCode::Char('x') if self.focused_pdf().is_some() => {
                if let Some(name) = self.focused_pdf().and_then(|i| self.pdfs.get(i).cloned()) {
                    self.popup = Some(Popup::RemovePdf { name, sel: 1 });
                }
            }
            KeyCode::Char(c @ ('o' | 'g' | 'n' | 'w')) if self.focused_pdf().is_some() => {
                let act = match c {
                    'o' => Act::Out,
                    'g' => Act::Src,
                    'n' => Act::Log,
                    _ => Act::Work,
                };
                let r = self.book_act(self.focused_pdf().unwrap(), act);
                self.report(r);
            }
            KeyCode::Char('/' | 'f') if self.tab == 2 => {
                self.pos[2] = 0;
                self.open_editor(Fid::Loc, None);
            }
            KeyCode::Char('c') if self.tab == 2 => self.button(Btn::PickShown),
            KeyCode::Char('u') if self.tab == 2 => self.button(Btn::PickNone),
            KeyCode::Char(c) if self.tab == 2 && tep::GROUPS.iter().any(|g| g.0 == c) => self.button(Btn::PickType(c)),
            KeyCode::Delete | KeyCode::Char('x') if self.tab == 0 => self.button(Btn::Delete),
            KeyCode::Char('b') if self.tab == 0 => self.button(Btn::AllOn),
            KeyCode::Char('t') if self.tab == 0 => self.button(Btn::AllOff),
            _ => {}
        }
    }

    fn editor_key(&mut self, k: KeyEvent) {
        let Some(ed) = &mut self.editor else { return };
        match k.code {
            KeyCode::Enter => self.commit(),
            KeyCode::Esc => {
                self.editor = None;
                self.msg = ("Đã thôi, không đổi.".into(), false);
            }
            KeyCode::Backspace if ed.cur > 0 => {
                ed.cur -= 1;
                ed.buf.remove(ed.cur);
            }
            KeyCode::Delete if ed.cur < ed.buf.len() => {
                ed.buf.remove(ed.cur);
            }
            KeyCode::Left => ed.cur = ed.cur.saturating_sub(1),
            KeyCode::Right => ed.cur = (ed.cur + 1).min(ed.buf.len()),
            KeyCode::Home => ed.cur = 0,
            KeyCode::End => ed.cur = ed.buf.len(),
            KeyCode::Char(c) if !c.is_control() => {
                ed.buf.insert(ed.cur, c);
                ed.cur += 1;
            }
            _ => {}
        }
    }

    fn popup_len(&self) -> usize {
        match &self.popup {
            Some(Popup::Pick { f, items, .. }) => items.len() + usize::from(!fixed_list(*f)),
            Some(Popup::Add { .. }) => presets().len(),
            Some(Popup::Delete { .. } | Popup::Login { .. } | Popup::RemovePdf { .. } | Popup::DelProj { .. } | Popup::RemoveSrc { .. }) => 2,
            None => 0,
        }
    }

    fn popup_sel(&mut self) -> Option<&mut usize> {
        match &mut self.popup {
            Some(
                Popup::Pick { sel, .. }
                | Popup::Add { sel }
                | Popup::Delete { sel, .. }
                | Popup::Login { sel, .. }
                | Popup::RemovePdf { sel, .. }
                | Popup::DelProj { sel, .. }
                | Popup::RemoveSrc { sel, .. },
            ) => Some(sel),
            None => None,
        }
    }

    fn popup_move(&mut self, d: i64) {
        let n = self.popup_len() as i64;
        if let Some(sel) = self.popup_sel() {
            *sel = (*sel as i64 + d).rem_euclid(n.max(1)) as usize;
        }
    }

    fn popup_key(&mut self, k: KeyEvent) {
        let yes_no = matches!(self.popup, Some(Popup::Delete { .. } | Popup::Login { .. } | Popup::RemovePdf { .. } | Popup::DelProj { .. } | Popup::RemoveSrc { .. }));
        match k.code {
            KeyCode::Esc => self.popup = None,
            KeyCode::Up => self.popup_move(-1),
            KeyCode::Down | KeyCode::Tab => self.popup_move(1),
            KeyCode::Left | KeyCode::Right if yes_no => self.popup_move(1),
            KeyCode::Char('y' | 'c') if yes_no => self.popup_choose(0),
            KeyCode::Char('n') if yes_no => self.popup_choose(1),
            KeyCode::Enter | KeyCode::Char(' ') => {
                let s = self.popup_sel().map(|s| *s).unwrap_or(0);
                self.popup_choose(s);
            }
            _ => {}
        }
    }

    fn popup_choose(&mut self, i: usize) {
        let Some(p) = self.popup.take() else { return };
        match p {
            Popup::Pick { f, items, .. } => {
                if let Some((v, _)) = items.get(i) {
                    self.set(f, Val::T(v.clone()));
                } else if !fixed_list(f) {
                    self.open_editor(f, (f == Fid::TheLoai).then(String::new));
                }
            }
            Popup::Add { .. } => {
                let r = self.add(i);
                self.report(r);
            }
            Popup::Delete { i: acc, .. } => {
                if i == 0 {
                    let r = self.delete(acc);
                    self.report(r);
                }
            }
            Popup::Login { i: acc, .. } => {
                if i == 0 {
                    let r = self.login(acc);
                    self.report(r);
                } else {
                    self.msg = ("Đăng nhập sau: chọn tài khoản rồi bấm Đăng nhập (l).".into(), false);
                }
            }
            Popup::RemovePdf { name, .. } => {
                if i == 0 {
                    let r = self.remove_pdf(&name);
                    self.report(r);
                }
            }
            Popup::DelProj { i: k, .. } => {
                if i == 0 {
                    let r = self.delete_project(k);
                    self.report(r);
                }
            }
            Popup::RemoveSrc { i: k, .. } => {
                if i == 0 {
                    let r = self.remove_src(k);
                    self.report(r);
                }
            }
        }
    }

    fn on_mouse(&mut self, m: MouseEvent) {
        let p = Position::new(m.column, m.row);
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let hit = self.hits.iter().rev().find(|(r, _)| r.contains(p)).map(|x| x.1);
                if self.popup.is_some() {
                    match hit {
                        Some(Hit::Item(i)) => self.popup_choose(i),
                        _ => self.popup = None,
                    }
                    return;
                }
                if let Some(ed) = &self.editor {
                    if hit == Some(Hit::Row(RowId::F(ed.f))) {
                        return;
                    }
                    self.commit();
                }
                let Some(h) = hit else { return };
                match h {
                    Hit::Tab(i) => self.set_tab(i),
                    Hit::Sort(c) => self.sort_by_col(c),
                    Hit::Item(i) => self.popup_choose(i),
                    Hit::Btn(b) => self.button(b),
                    Hit::Act(i, act) => {
                        // Whichever of the two this tab lists.
                        self.focus_row(RowId::Pdf(i));
                        self.focus_row(RowId::Book(i));
                        let r = self.book_act(i, act);
                        self.report(r);
                    }
                    Hit::Row(r) => {
                        self.focus_row(r);
                        if !matches!(r, RowId::Acc(_)) {
                            self.activate(r);
                        }
                    }
                    Hit::Check(r) => {
                        self.focus_row(r);
                        match r {
                            RowId::Acc(i) => self.toggle_acc(i),
                            RowId::Proj(i) => {
                                let r = self.tick_project(i);
                                self.report(r);
                            }
                            _ => {}
                        }
                    }
                    Hit::Dec(r) => {
                        self.focus_row(r);
                        self.adjust(r, -1);
                    }
                    Hit::Inc(r) => {
                        self.focus_row(r);
                        self.adjust(r, 1);
                    }
                }
            }
            MouseEventKind::ScrollDown => {
                if self.popup.is_some() {
                    self.popup_move(1)
                } else if self.editor.is_none() {
                    self.move_by(1)
                }
            }
            MouseEventKind::ScrollUp => {
                if self.popup.is_some() {
                    self.popup_move(-1)
                } else if self.editor.is_none() {
                    self.move_by(-1)
                }
            }
            _ => {}
        }
    }

    // ---------- drawing ----------

    fn draw(&mut self, f: &mut Frame) {
        let mut hits = Vec::new();
        let area = f.area();
        let [top, body, foot] = Layout::vertical([Constraint::Length(1), Constraint::Min(6), Constraint::Length(4)]).areas(area);
        self.draw_tabs(f, top, &mut hits);
        match self.tab {
            0 => self.draw_accounts(f, body, &mut hits),
            1 => self.draw_session(f, body, &mut hits),
            2 => self.draw_pick(f, body, &mut hits),
            3 => self.draw_open(f, body, &mut hits),
            _ => self.draw_projects(f, body, &mut hits),
        }
        self.draw_footer(f, foot, &mut hits);
        if self.popup.is_some() {
            self.draw_popup(f, area, &mut hits);
        }
        self.hits = hits;
    }

    fn draw_tabs(&self, f: &mut Frame, area: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let mut x = area.x;
        let title = " PDF2PDF · CÀI ĐẶT ";
        f.render_widget(
            Paragraph::new(title).style(Style::new().fg(Color::Black).bg(Color::Cyan).add_modifier(Modifier::BOLD)),
            Rect { x, width: width(title) as u16, ..area },
        );
        x += width(title) as u16 + 1;
        for (n, i) in TAB_ORDER.into_iter().enumerate() {
            let label = format!(" {} {} ", n + 1, TABS[i]);
            let w = width(&label) as u16;
            if x + w > area.x + area.width {
                break;
            }
            let style = if i == self.tab {
                Style::new().fg(Color::Black).bg(Color::Yellow).add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(Color::White).bg(Color::DarkGray)
            };
            let r = Rect { x, width: w, ..area };
            f.render_widget(Paragraph::new(label).style(style), r);
            hits.push((r, Hit::Tab(i)));
            x += w + 1;
        }
        let hint = " Tab / 1–5 = đổi tab ";
        if x + width(hint) as u16 <= area.x + area.width {
            f.render_widget(Paragraph::new(hint).style(Style::new().fg(Color::DarkGray)), Rect { x, width: area.x + area.width - x, ..area });
        }
    }

    fn boxed(&self, f: &mut Frame, area: Rect, title: String) -> Rect {
        let b = Block::bordered().title(Span::styled(title, Style::new().add_modifier(Modifier::BOLD))).border_style(Style::new().fg(Color::Cyan));
        let inner = b.inner(area);
        f.render_widget(b, area);
        inner
    }

    fn draw_accounts(&self, f: &mut Frame, body: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let [left, right] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(body);
        let inner = self.boxed(f, left, " Tài khoản AI — dùng chung cho mọi sách ".into());
        let note = if self.book.sach.tai_khoan.is_empty() {
            String::new()
        } else {
            format!("Sách này đang chọn riêng: {} (tab 3 Phiên, Phần cứng & Dịch)", self.book.sach.tai_khoan.join(", "))
        };
        let btns = [
            (Btn::Add, "+ Thêm (a)"),
            (Btn::Login, "Đăng nhập (l)"),
            (Btn::Delete, "Xóa (Del)"),
            (Btn::AllOn, "Bật hết (b)"),
            (Btn::AllOff, "Tắt hết (t)"),
            (Btn::Usage, "Hạn mức (h)"),
        ];
        let btn_h = buttons_height(&btns, inner.width);
        let [list, btn_area, note_area] = Layout::vertical([
            Constraint::Min(2),
            Constraint::Length(btn_h + 1),
            Constraint::Length(if note.is_empty() { 0 } else { 2 }),
        ])
        .areas(inner);
        let rows: Vec<RowId> = (0..self.reg.ai.len()).map(RowId::Acc).collect();
        if rows.is_empty() {
            f.render_widget(Paragraph::new("Chưa có tài khoản nào — bấm + Thêm (a).").style(Style::new().fg(Color::Yellow)), list);
        }
        self.draw_rows(f, list, &rows, hits);
        draw_buttons(f, Rect { y: btn_area.y + 1, height: btn_h, ..btn_area }, &btns, hits);
        if !note.is_empty() {
            f.render_widget(Paragraph::new(note).style(Style::new().fg(Color::Yellow)).wrap(Wrap { trim: true }), note_area);
        }
        let title = match self.acc() {
            Some(a) => format!(" Chi tiết: {} ({}) ", a.ten, kind_label(&a.loai)),
            None => " Chi tiết ".into(),
        };
        let inner = self.boxed(f, right, title);
        let rows: Vec<RowId> = self.acc_fields().into_iter().map(RowId::F).collect();
        self.draw_rows(f, inner, &rows, hits);
    }

    /// Tab 3: the accounts of this book, its settings, the PC, how to translate.
    fn draw_session(&self, f: &mut Frame, body: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let [left, right] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(body);
        let n = self.reg.ai.len() as u16;
        let [acc_area, book_area] =
            Layout::vertical([Constraint::Length((n + 4).min(left.height.saturating_sub(BOOK_FIELDS.len() as u16 + 2)).max(5)), Constraint::Min(4)]).areas(left);
        let inner = self.boxed(f, acc_area, " Tài khoản dùng cho dự án này ".into());
        let on: Vec<&str> = self.reg.ai.iter().filter(|a| a.bat).map(|a| a.ten.as_str()).collect();
        let note = if self.book.sach.tai_khoan.is_empty() {
            format!("Chưa chọn riêng → dùng các tài khoản đang bật chung: {}", if on.is_empty() { "(không có!)".to_string() } else { on.join(", ") })
        } else {
            "Chỉ dùng các tài khoản đã đánh dấu (kể cả đang tắt chung).".to_string()
        };
        let [note_area, list] = Layout::vertical([Constraint::Length(2), Constraint::Min(1)]).areas(inner);
        f.render_widget(Paragraph::new(note).style(Style::new().fg(Color::Gray)).wrap(Wrap { trim: true }), note_area);
        let rows: Vec<RowId> = (0..self.reg.ai.len()).map(RowId::BookAcc).collect();
        self.draw_rows(f, list, &rows, hits);

        let inner = self.boxed(f, book_area, format!(" Cài đặt dự án — {} ", self.project.meta.ten));
        let rows: Vec<RowId> = BOOK_FIELDS.iter().copied().map(RowId::F).collect();
        self.draw_rows(f, inner, &rows, hits);

        let [top, bottom] = Layout::vertical([Constraint::Length(MACHINE_FIELDS.len() as u16 + 2), Constraint::Min(4)]).areas(right);
        let inner = self.boxed(f, top, " Phần cứng (sức máy) ".into());
        let rows: Vec<RowId> = MACHINE_FIELDS.iter().copied().map(RowId::F).collect();
        self.draw_rows(f, inner, &rows, hits);
        let inner = self.boxed(f, bottom, " Cách dịch ".into());
        let rows: Vec<RowId> = RUN_FIELDS.iter().copied().map(RowId::F).collect();
        self.draw_rows(f, inner, &rows, hits);
    }

    /// Tab 4: the PDFs of the folder as a small file explorer — search, sort,
    /// size limits, tick the ones to translate.
    fn draw_pick(&self, f: &mut Frame, body: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let [top, list_area] = Layout::vertical([Constraint::Length(4), Constraint::Min(5)]).areas(body);
        let [fl, lim] = Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(top);
        let inner = self.boxed(f, fl, " Tìm & sắp xếp ".into());
        let rows: Vec<RowId> = FILTER_FIELDS.iter().copied().map(RowId::F).collect();
        self.draw_rows(f, inner, &rows, hits);
        let inner = self.boxed(f, lim, " Chỉ dịch file nhỏ (0 = không giới hạn) ".into());
        let rows: Vec<RowId> = LIMIT_FIELDS.iter().copied().map(RowId::F).collect();
        self.draw_rows(f, inner, &rows, hits);

        let shown = self.shown();
        let todo = self.to_translate();
        let mb: f64 = todo.iter().filter_map(|n| self.info.get(*n)).map(|i| i.bytes as f64 / 1_048_576.0).sum();
        let title = format!(
            " Sách của dự án \"{}\" — {} file{} · sẽ dịch {} file ({mb:.0} MB) ",
            self.project.meta.ten,
            self.pdfs.len(),
            if shown.len() < self.pdfs.len() { format!(", đang hiện {}", shown.len()) } else { String::new() },
            todo.len()
        );
        let inner = self.boxed(f, list_area, title);
        // One button per file type of the project: "PDF 3/12 (p)" = ticked / shown.
        let types: Vec<(Btn, String)> = tep::GROUPS.iter().filter_map(|&(g, label)| {
            let (l, on) = self.of_type(g);
            (!l.is_empty()).then(|| (Btn::PickType(g), format!("{label} {on}/{} ({g})", l.len())))
        }).collect();
        let mut btns = vec![(Btn::PickShown, "Đánh dấu hết (c)"), (Btn::PickNone, "Bỏ hết dấu (u)")];
        btns.extend(types.iter().map(|(b, l)| (*b, l.as_str())));
        let note_h = 2;
        let [note_area, head, list, btn_area] =
            Layout::vertical([Constraint::Length(note_h), Constraint::Length(1), Constraint::Min(1), Constraint::Length(1)]).areas(inner);
        let note = Line::from(vec![
            Span::styled("Không đánh dấu = dịch mọi file. ", Style::new().fg(Color::Gray)),
            Span::styled("Xanh dương", Style::new().fg(Color::LightBlue)),
            Span::styled(" = chưa dịch, ", Style::new().fg(Color::Gray)),
            Span::styled("vàng", Style::new().fg(Color::Yellow)),
            Span::styled(" = đang dở, ", Style::new().fg(Color::Gray)),
            Span::styled("xanh lá", Style::new().fg(Color::Green)),
            Span::styled(" = đã dịch, ", Style::new().fg(Color::Gray)),
            Span::styled("xám", Style::new().fg(Color::DarkGray)),
            Span::styled(" = vượt giới hạn. Kéo thả file / thư mục vào đây để thêm (không chép) · / = tìm · Del = bỏ khỏi dự án · bấm chữ \"✓ đã dịch\" (phím o) = mở đọc.", Style::new().fg(Color::Gray)),
        ]);
        f.render_widget(Paragraph::new(note).wrap(Wrap { trim: true }), note_area);
        self.draw_header(f, head, hits);
        let rows: Vec<RowId> = shown.into_iter().map(RowId::Pdf).collect();
        if rows.is_empty() {
            let t = if self.pdfs.is_empty() { "(dự án chưa có sách — kéo thả file / thư mục vào cửa sổ này, hoặc tab 2 Dự án → + Thêm)" } else { "(không file nào khớp — sửa ô Tìm theo tên)" };
            f.render_widget(Paragraph::new(t).style(Style::new().fg(Color::Yellow)), list);
        }
        self.draw_rows(f, list, &rows, hits);
        draw_buttons(f, btn_area, &btns, hits);
    }

    /// Column widths of the file list: name, pages, MB, date (0 = hidden), state.
    fn columns(w: u16) -> (usize, usize, usize, usize, usize) {
        let w = w as usize;
        let (p, m, st) = (7, 9, 14);
        let d = if w >= 70 { 12 } else { 0 };
        (w.saturating_sub(4 + p + m + d + st).max(8), p, m, d, st)
    }

    fn draw_header(&self, f: &mut Frame, area: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let (nw, pw, mw, dw, sw) = Self::columns(area.width);
        let (key, desc) = match self.sort.strip_suffix('-') {
            Some(k) => (k, true),
            None => (self.sort.as_str(), false),
        };
        let mut x = area.x + 4;
        let mut spans = vec![Span::raw("    ")];
        for (c, label, w, right) in
            [(Col::Ten, "Tên file", nw, false), (Col::Trang, "Trang", pw, true), (Col::Mb, "MB", mw, true), (Col::Ngay, "Ngày sửa", dw, true), (Col::TrangThai, "Trạng thái", sw, true)]
        {
            if w == 0 {
                continue;
            }
            let arrow = if c.key() == key { if desc { " ▼" } else { " ▲" } } else { "" };
            let t = format!("{label}{arrow}");
            let cell = if right { format!("{}{t} ", " ".repeat(w.saturating_sub(width(&t) + 1))) } else { pad(&t, w) };
            let st = Style::new().fg(Color::Black).bg(if c.key() == key { Color::Yellow } else { Color::Gray }).add_modifier(Modifier::BOLD);
            hits.push((Rect { x, y: area.y, width: w as u16, height: 1 }, Hit::Sort(c)));
            spans.push(Span::styled(cell, st));
            x += w as u16;
        }
        f.render_widget(Paragraph::new(Line::from(spans)), area);
    }

    /// One PDF of the list: tick, name (colored by state), pages, MB, date, state.
    fn pdf_line(&self, i: usize, w: u16, focused: bool) -> Line<'static> {
        let name = &self.pdfs[i];
        let (_, color) = self.badge(name, focused);
        let over = self.over(name);
        let color = if over.is_some() { if focused { Color::Gray } else { Color::DarkGray } } else { color };
        let st = Style::new().fg(color).add_modifier(if focused { Modifier::BOLD } else { Modifier::empty() });
        let dim = Style::new().fg(if focused { Color::Gray } else { Color::DarkGray });
        let (spans, _, _) = self.row_spans(RowId::Pdf(i), 0, focused);
        let check = spans.into_iter().next().unwrap_or_default();
        let (nw, pw, mw, dw, sw) = Self::columns(w);
        let info = self.info.get(name);
        let right = |s: String, w: usize| format!("{}{s} ", " ".repeat(w.saturating_sub(width(&s) + 1)));
        let pages = info.and_then(|x| x.pages).map(|n| n.to_string()).unwrap_or_else(|| "…".into());
        let mb = info.map(|x| format!("{:.1}", x.bytes as f64 / 1_048_576.0)).unwrap_or_default();
        let date = info
            .and_then(|x| x.modified)
            .map(|t| chrono::DateTime::<chrono::Local>::from(t).format("%d/%m/%Y").to_string())
            .unwrap_or_default();
        let (state, sc) = match (&over, self.state(name)) {
            (Some(_), _) => ("vượt giới hạn".to_string(), color),
            _ if info.is_some_and(|x| x.same_as.is_some()) => ("= file trùng".to_string(), if focused { Color::Gray } else { Color::DarkGray }),
            (_, PdfState::Done) if info.is_some_and(|x| x.elsewhere) => ("✓ dịch nơi khác".to_string(), color),
            (_, PdfState::Done) => ("✓ đã dịch".to_string(), color),
            (_, PdfState::Part(p, est)) => (format!("dở {}{p}%", if est { "≈" } else { "" }), color),
            (_, PdfState::New) => ("chưa dịch".to_string(), color),
            (_, PdfState::Checking) => ("đang xem…".to_string(), Color::Gray),
        };
        let shown = clip(name, nw.saturating_sub(1));
        let mut v = vec![check, Span::styled(pad(&shown, nw), st), Span::styled(right(pages, pw), dim), Span::styled(right(mb, mw), dim)];
        if dw > 0 {
            v.push(Span::styled(right(date, dw), dim));
        }
        // Translated: the state is a link that opens the book (`draw_rows`).
        let link = if info.is_some_and(|x| x.out.is_some()) { Modifier::UNDERLINED } else { Modifier::empty() };
        let state = right(state, sw);
        let text = state.trim_start();
        v.push(Span::raw(state[..state.len() - text.len()].to_string()));
        v.push(Span::styled(text.trim_end().to_string(), Style::new().fg(sc).add_modifier(link)));
        v.push(Span::raw(" "));
        Line::from(v)
    }

    /// Tab 2: every project (how far, ticked for the next run) and the
    /// open one's name and sources.
    fn draw_projects(&self, f: &mut Frame, body: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let [left, right] = Layout::horizontal([Constraint::Percentage(52), Constraint::Percentage(48)]).areas(body);
        let inner = self.boxed(f, left, format!(" Dự án — {} ", self.projects.len()));
        let btns = [(Btn::NewProj, "+ Dự án mới (n)"), (Btn::DelProj, "Xóa (Del)")];
        let btn_h = buttons_height(&btns, inner.width);
        let [note_area, list, new_area, btn_area] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(2), Constraint::Length(1), Constraint::Length(btn_h + 1)]).areas(inner);
        let ticked = self.projects.iter().filter(|p| p.meta.chon && p.id != self.project.id).count();
        let note = if ticked > 0 {
            format!("F5 dịch dự án đang mở rồi {ticked} dự án đánh dấu, lần lượt (một hàng đợi AI chung — để chạy cả đêm).")
        } else {
            "▶ = dự án đang mở. Đánh dấu [✓] nhiều dự án để F5 dịch nối tiếp nhau (ví dụ chạy cả đêm).".to_string()
        };
        f.render_widget(Paragraph::new(note).style(Style::new().fg(Color::Gray)).wrap(Wrap { trim: true }), note_area);
        let rows: Vec<RowId> = (0..self.projects.len()).map(RowId::Proj).collect();
        self.draw_rows(f, list, &rows, hits);
        self.draw_rows(f, new_area, &[RowId::F(Fid::DuAnMoi)], hits);
        draw_buttons(f, Rect { y: btn_area.y + 1, height: btn_h, ..btn_area }, &btns, hits);

        let inner = self.boxed(f, right, format!(" Đang mở: {} ({}) ", clip(&self.project.meta.ten, 30), self.project.id));
        let st = self.pstats.get(&self.project.id);
        let summary = match st {
            Some(s) => {
                let mut t = format!(
                    "{} sách · {} xong · {} dở · {} chưa dịch · {} trang · {}% đã dịch",
                    s.books, s.done, s.part, s.new, s.pages, s.pct()
                );
                if s.same > 0 {
                    t += &format!(" · {} file trùng (dịch một lần)", s.same);
                }
                t
            }
            None => "Đang đếm…".to_string(),
        };
        let btns = [(Btn::AddSrc, "+ Thêm thư mục / file (a)")];
        let [sum_area, rows_area, btn_area, tip] =
            Layout::vertical([Constraint::Length(2), Constraint::Min(3), Constraint::Length(1), Constraint::Length(3)]).areas(inner);
        f.render_widget(Paragraph::new(summary).style(Style::new().fg(Color::LightGreen)).wrap(Wrap { trim: true }), sum_area);
        let mut rows: Vec<RowId> = PROJ_FIELDS.iter().filter(|f| **f != Fid::DuAnMoi).copied().map(RowId::F).collect();
        rows.extend((0..self.project.meta.nguon.len()).map(RowId::Src));
        rows.push(RowId::F(Fid::ThemNguon));
        self.draw_rows(f, rows_area, &rows, hits);
        draw_buttons(f, btn_area, &btns, hits);
        f.render_widget(
            Paragraph::new("Sách ở đâu cũng được: dự án chỉ ghi đường dẫn, không chép file. Bản dịch ra ở thư mục dự án (da-dich/<thư mục con>). Sách đã dịch ở dự án khác (kể cả đổi tên, dời chỗ) được nhận ra, không dịch lại.")
                .style(Style::new().fg(Color::DarkGray))
                .wrap(Wrap { trim: true }),
            tip,
        );
    }

    fn draw_open(&self, f: &mut Frame, body: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let [left, right] = Layout::horizontal([Constraint::Percentage(44), Constraint::Percentage(56)]).areas(body);
        let inner = self.boxed(f, left, " Mở nhanh — bấm để mở ".into());
        let rows: Vec<RowId> = (0..self.open_items().len()).map(RowId::Open).collect();
        self.draw_rows(f, inner, &rows, hits);
        let inner = self.boxed(f, right, " Sách của dự án — bấm tên để mở bản dịch ".into());
        let rows: Vec<RowId> = (0..self.pdfs.len()).map(RowId::Book).collect();
        if rows.is_empty() {
            f.render_widget(Paragraph::new("(dự án chưa có sách — kéo thả file / thư mục vào cửa sổ này)").style(Style::new().fg(Color::Yellow)), inner);
        }
        self.draw_rows(f, inner, &rows, hits);
    }

    /// "✓ ", "57% ", "≈57% ", "… " before a PDF name; its color.
    fn badge(&self, name: &str, focused: bool) -> (String, Color) {
        let (b, c) = match self.state(name) {
            PdfState::Done => ("✓ ".to_string(), if focused { Color::LightGreen } else { Color::Green }),
            PdfState::Part(p, est) => (format!("{}{p}% ", if est { "≈" } else { "" }), if focused { Color::LightYellow } else { Color::Yellow }),
            PdfState::New => (String::new(), if focused { Color::LightCyan } else { Color::LightBlue }),
            PdfState::Checking => ("… ".to_string(), Color::Gray),
        };
        (b, c)
    }

    /// A book row of "Mở nhanh": badge, name, then its buttons at the right.
    fn book_line(&self, i: usize, rect: Rect, focused: bool, hits: &mut Vec<(Rect, Hit)>) -> Line<'static> {
        let name = &self.pdfs[i];
        let (badge, color) = self.badge(name, focused);
        let st = Style::new().fg(color).add_modifier(if focused { Modifier::BOLD } else { Modifier::empty() });
        let acts = [(Act::Out, "Bản dịch"), (Act::Src, "Gốc"), (Act::Log, "Nhật ký")];
        let btn_w: usize = acts.iter().map(|(_, l)| width(l) + 3).sum();
        let w = rect.width as usize;
        let show_btns = w > btn_w + 20;
        let name_w = w.saturating_sub(width(&badge) + if show_btns { btn_w + 1 } else { 0 });
        let shown = clip(name, name_w);
        let mut spans = vec![Span::styled(badge.clone(), st), Span::styled(pad(&shown, name_w), st)];
        if show_btns {
            let mut x = rect.x + (width(&badge) + name_w) as u16;
            spans.push(Span::raw(" "));
            x += 1;
            for (act, l) in acts {
                let label = format!("[{l}]");
                let has = act != Act::Out || self.info.get(name).is_some_and(|x| x.out.is_some());
                let bs = if has { Style::new().fg(Color::Black).bg(Color::Gray) } else { Style::new().fg(Color::DarkGray) };
                let bw = width(&label) as u16;
                hits.push((Rect { x, y: rect.y, width: bw, height: 1 }, Hit::Act(i, act)));
                spans.push(Span::styled(label, bs));
                spans.push(Span::raw(" "));
                x += bw + 1;
            }
        }
        Line::from(spans)
    }

    fn draw_rows(&self, f: &mut Frame, area: Rect, rows: &[RowId], hits: &mut Vec<(Rect, Hit)>) {
        if area.height == 0 || area.width == 0 {
            return;
        }
        let focus = self.focused();
        let heights: Vec<u16> = rows.iter().map(|r| self.row_height(*r, area.width)).collect();
        let mut off = 0;
        if let Some(i) = rows.iter().position(|r| Some(*r) == focus) {
            while off < i && heights[off..=i].iter().sum::<u16>() > area.height {
                off += 1;
            }
        }
        let lw = LABEL_W.min(area.width as usize / 2);
        let (bottom, mut y, mut shown) = (area.y + area.height, area.y, off);
        for (k, row) in rows.iter().enumerate().skip(off) {
            if y >= bottom {
                break;
            }
            let rect = Rect { x: area.x, y, width: area.width, height: heights[k].min(bottom - y) };
            y += rect.height;
            shown = k + 1;
            let on = Some(*row) == focus;
            let (spans, arrows, cursor) = self.row_spans(*row, lw, on);
            let style = if on { Style::new().bg(Color::Blue).fg(Color::White) } else { Style::new() };
            let mut btn_hits = Vec::new();
            let lines = match row {
                RowId::Pdf(i) => vec![self.pdf_line(*i, area.width, on)],
                RowId::Book(i) => vec![self.book_line(*i, rect, on, &mut btn_hits)],
                _ => vec![Line::from(spans)],
            };
            f.render_widget(Paragraph::new(lines).style(style), rect);
            hits.push((rect, Hit::Row(*row)));
            if let RowId::Pdf(i) = row {
                if self.pdfs.get(*i).and_then(|n| self.info.get(n)).is_some_and(|x| x.out.is_some()) {
                    let (nw, pw, mw, dw, sw) = Self::columns(area.width);
                    let state = Rect { x: rect.x + (4 + nw + pw + mw + dw) as u16, width: sw as u16, ..rect };
                    btn_hits.push((state.intersection(rect), Hit::Act(*i, Act::Out)));
                }
            }
            hits.extend(btn_hits);
            if let Some((d, i)) = arrows {
                hits.push((Rect { x: rect.x + d, width: 2, ..rect }, Hit::Dec(*row)));
                hits.push((Rect { x: rect.x + i, width: 2, ..rect }, Hit::Inc(*row)));
            }
            if matches!(row, RowId::Acc(_) | RowId::Proj(_)) {
                hits.push((Rect { width: 4, ..rect }, Hit::Check(*row)));
            }
            if let Some(cx) = cursor {
                f.set_cursor_position(Position::new((rect.x + cx).min(rect.x + rect.width - 1), rect.y));
            }
        }
        if off > 0 {
            f.render_widget(Paragraph::new("▲").style(Style::new().fg(Color::Yellow)), Rect { x: area.x + area.width - 1, y: area.y, width: 1, height: 1 });
        }
        if rows.len() > shown {
            f.render_widget(
                Paragraph::new("▼").style(Style::new().fg(Color::Yellow)),
                Rect { x: area.x + area.width - 1, y: area.y + area.height - 1, width: 1, height: 1 },
            );
        }
    }

    fn row_height(&self, _row: RowId, _w: u16) -> u16 {
        1
    }

    /// One row: its spans, where its ◀ ▶ sit (numbers), where the cursor is (editing).
    fn row_spans(&self, row: RowId, lw: usize, focused: bool) -> (Vec<Span<'static>>, Option<(u16, u16)>, Option<u16>) {
        let dim = if focused { Style::new().fg(Color::Gray) } else { Style::new().fg(Color::DarkGray) };
        let check = |b: bool| {
            if b {
                Span::styled("[✓] ", Style::new().fg(Color::LightGreen).add_modifier(Modifier::BOLD))
            } else {
                Span::styled("[ ] ", dim)
            }
        };
        match row {
            RowId::Acc(i) => {
                let a = &self.reg.ai[i];
                let model = a.model.as_deref().filter(|m| !m.is_empty()).unwrap_or("mặc định");
                let mut v = vec![check(a.bat), Span::raw(pad(&a.ten, 13)), Span::styled(pad(&format!("{} · {}", kind_label(&a.loai), model), 20), dim)];
                v.push(self.status_span(i));
                (v, None, None)
            }
            RowId::BookAcc(i) => {
                let a = &self.reg.ai[i];
                let mine = self.book.sach.tai_khoan.contains(&a.ten);
                let shared = if a.bat { "đang bật chung" } else { "tắt chung" };
                (vec![check(mine), Span::raw(pad(&a.ten, 14)), Span::styled(shared.to_string(), dim)], None, None)
            }
            RowId::Pdf(i) => {
                let name = &self.pdfs[i];
                (vec![check(self.book.sach.tep.contains(name)), Span::raw(name.clone())], None, None)
            }
            RowId::Open(i) => {
                let items = self.open_items();
                let (label, how, path) = &items[i];
                let icon = match how {
                    How::Folder => "📁 ",
                    How::Text => "📄 ",
                    How::Usage => "⏱ ",
                    How::Install => "⚙ ",
                    How::Terms => "↻ ",
                };
                let mut v = vec![Span::raw(format!(" {icon}{label}"))];
                if *how == How::Folder && !path.exists() {
                    v.push(Span::styled("  (chưa có)", dim));
                }
                (v, None, None)
            }
            RowId::Book(_) => (Vec::new(), None, None),
            RowId::Proj(i) => {
                let p = &self.projects[i];
                let here = p.id == self.project.id;
                let name_st = if here { Style::new().fg(Color::LightCyan).add_modifier(Modifier::BOLD) } else { Style::new() };
                let mut v = vec![check(p.meta.chon), Span::styled(if here { "▶ " } else { "  " }, name_st), Span::styled(pad(&clip(&p.meta.ten, 24), 24), name_st)];
                match self.pstats.get(&p.id) {
                    Some(st) => {
                        let color = if st.books > 0 && st.done == st.books { Color::Green } else if st.translated > 0 { Color::Yellow } else { Color::LightBlue };
                        v.push(Span::styled(format!(" {:>3}% ", st.pct()), Style::new().fg(color).add_modifier(Modifier::BOLD)));
                        v.push(Span::styled(format!("{} sách · {} ✓ · {} dở", st.books, st.done, st.part), dim));
                        if st.running {
                            v.push(Span::styled(" · ĐANG DỊCH", Style::new().fg(Color::LightGreen).add_modifier(Modifier::BOLD)));
                        } else if let Some(t) = &st.last_run {
                            v.push(Span::styled(format!(" · chạy {t}"), dim));
                        }
                    }
                    None => v.push(Span::styled(" … đang đếm", dim)),
                }
                (v, None, None)
            }
            RowId::Src(i) => {
                let s = &self.project.meta.nguon[i];
                let n = self.src_n.get(i).copied().unwrap_or(0);
                let (icon, what) = if s.duong_dan.is_file() {
                    ("📄 ", String::new())
                } else if s.duong_dan.is_dir() {
                    ("📁 ", format!("  ({n} sách{})", if s.thu_muc_con { ", cả thư mục con" } else { "" }))
                } else {
                    ("⚠ ", "  (không thấy — ổ đĩa rút ra / đã dời?)".to_string())
                };
                let name = s.duong_dan.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| s.duong_dan.display().to_string());
                let place = s.duong_dan.parent().map(|d| format!("  — {}", d.display())).unwrap_or_default();
                (vec![Span::styled(format!(" {icon}{name}"), Style::new().add_modifier(Modifier::BOLD)), Span::styled(what, dim), Span::styled(place, dim)], None, None)
            }
            RowId::F(fid) => {
                let (label, kind, _) = meta(fid);
                let mut v = vec![Span::raw(pad(&format!(" {label}"), lw))];
                if let Some(ed) = self.editor.as_ref().filter(|e| e.f == fid) {
                    let shown: String = if matches!(kind, Kind::Secret) { "•".repeat(ed.buf.len()) } else { ed.buf.iter().collect() };
                    let before: String = if matches!(kind, Kind::Secret) { "•".repeat(ed.cur) } else { ed.buf[..ed.cur].iter().collect() };
                    v.push(Span::styled(format!("{shown} "), Style::new().fg(Color::Black).bg(Color::White)));
                    return (v, None, Some((lw + width(&before)) as u16));
                }
                match kind {
                    Kind::Bool => {
                        let b = self.get(fid).b();
                        v.push(check(b));
                        v.push(Span::raw(if b { "Có" } else { "Không" }));
                        (v, None, None)
                    }
                    Kind::Num { zero, .. } => {
                        let n = self.get(fid).n();
                        let num = n.to_string();
                        let arrows = (lw as u16, (lw + 2 + width(&num) + 1) as u16);
                        v.push(Span::styled("◀ ", Style::new().fg(Color::Yellow)));
                        v.push(Span::styled(num, Style::new().add_modifier(Modifier::BOLD)));
                        v.push(Span::styled(" ▶", Style::new().fg(Color::Yellow)));
                        if n == 0 && !zero.is_empty() {
                            v.push(Span::styled(format!("  ({zero})"), dim));
                        }
                        (v, Some(arrows), None)
                    }
                    Kind::Pick => {
                        let t = self.get(fid).t();
                        let t = SORTS.iter().find(|x| fid == Fid::SapXep && x.0 == t).map(|x| x.1.to_string()).unwrap_or(t);
                        let t = if fid == Fid::KhiXong { crate::sys::AfterRun::from_key(&t).unwrap_or(crate::sys::AfterRun::Nothing).label().to_string() } else { t };
                        let t = if fid == Fid::TheLoai { crate::theloai::find(&t).map(|g| g.ten).unwrap_or(format!("{t} (không đọc được!)")) } else { t };
                        let shown = if t.is_empty() { "(mặc định của chương trình)".to_string() } else { t };
                        v.push(Span::styled(format!("{shown} ▾"), Style::new().add_modifier(Modifier::BOLD)));
                        (v, None, None)
                    }
                    Kind::Secret => {
                        let st = self.acc().map(config::logged_in).unwrap_or(None);
                        let a = self.acc().map(|a| a.khoa.clone()).unwrap_or_default();
                        let s = if a.is_empty() {
                            Span::styled("(không cần khóa)", dim)
                        } else if st == Some(true) {
                            Span::styled("● đã có khóa — Enter để thay", Style::new().fg(Color::LightGreen))
                        } else {
                            Span::styled("○ chưa có — Enter để nhập", Style::new().fg(Color::LightRed))
                        };
                        v.push(s);
                        (v, None, None)
                    }
                    Kind::Text => {
                        let t = self.get(fid).t();
                        if t.is_empty() {
                            let empty = match fid {
                                Fid::ATaiKhoan => "(tài khoản mặc định của máy)",
                                Fid::AChuongTrinh => "(tự tìm)",
                                Fid::Trang => "(cả cuốn)",
                                Fid::TuDien => "(mọi file trong glossary)",
                                Fid::DuAnMoi => "(Enter để gõ tên)",
                                Fid::ThemNguon => "(Enter để dán đường dẫn — hoặc kéo thả vào cửa sổ)",
                                _ => "(trống)",
                            };
                            v.push(Span::styled(empty.to_string(), dim));
                        } else {
                            v.push(Span::styled(t, Style::new().add_modifier(Modifier::BOLD)));
                        }
                        (v, None, None)
                    }
                }
            }
        }
    }

    fn status_span(&self, i: usize) -> Span<'static> {
        let a = &self.reg.ai[i];
        let st = self.status.get(i).copied().flatten();
        let (text, color) = match (a.loai.as_str(), st) {
            ("api", Some(true)) if !a.khoi_dong.is_empty() => ("● AI trên máy", Color::LightGreen),
            ("api", Some(true)) if a.khoa.trim().is_empty() => ("● không cần khóa", Color::LightGreen),
            ("api", Some(true)) => ("● có khóa", Color::LightGreen),
            ("api", _) => ("○ chưa có khóa", Color::LightRed),
            (_, Some(true)) => ("● đã đăng nhập", Color::LightGreen),
            (_, Some(false)) => ("○ chưa đăng nhập", Color::LightRed),
            _ => ("", Color::Gray),
        };
        Span::styled(text.to_string(), Style::new().fg(color))
    }

    fn draw_footer(&self, f: &mut Frame, area: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let [help, msg, btn] = Layout::vertical([Constraint::Length(2), Constraint::Length(1), Constraint::Length(1)]).areas(area);
        let help_text = match self.focused() {
            Some(RowId::Acc(_)) => "Space / bấm ô [ ] = bật/tắt · Enter / → = sửa chi tiết · a thêm · l đăng nhập · Del xóa".to_string(),
            Some(RowId::BookAcc(_)) => "Space / bấm = chọn tài khoản cho riêng dự án này.".to_string(),
            Some(RowId::Proj(i)) => {
                let p = self.projects.get(i);
                let id = p.map(|p| p.id.clone()).unwrap_or_default();
                format!("Enter / bấm tên = mở dự án này (tab 3–5 đổi theo) · Space / bấm ô [ ] = đánh dấu để F5 dịch nối tiếp (ví dụ cả đêm) · n = dự án mới · Del = xóa dự án  [{id}]")
            }
            Some(RowId::Src(_)) => "Enter / bấm = mở thư mục / file · Del = bỏ nguồn này khỏi dự án (file vẫn ở chỗ cũ, bản dịch vẫn giữ).".to_string(),
            Some(RowId::Pdf(i)) => {
                let name = self.pdfs.get(i).cloned().unwrap_or_default();
                let why = self.over(&name).map(|w| format!("Bỏ qua khi dịch: {w}. ")).unwrap_or_default();
                format!("{why}{name}\nSpace / bấm = đánh dấu file cần dịch · o / bấm chữ \"✓ đã dịch\" = mở bản dịch · g = bản gốc · Del = bỏ khỏi dự án · / = tìm · c = đánh dấu hết đang hiện · u = bỏ hết dấu · bấm tiêu đề cột = sắp xếp")
            }
            Some(RowId::Open(i)) => {
                let items = self.open_items();
                let (_, how, path) = &items[i];
                match how {
                    How::Usage => "Hỏi Claude / Codex: đã dùng bao nhiêu % gói 5 giờ và gói tuần, mấy giờ hồi lại (không tốn lượt). Phím tắt: h".into(),
                    How::Install => "Cài Claude Code / Codex / Gemini (và Node.js nếu cần) trong một cửa sổ mới.".into(),
                    _ => format!("{}  [Enter / bấm = mở]", path.display()),
                }
            }
            Some(RowId::Book(i)) => {
                let name = self.pdfs.get(i).cloned().unwrap_or_default();
                let st = match self.state(&name) {
                    PdfState::Done => "đã dịch xong".to_string(),
                    PdfState::Part(p, est) => format!("đã dịch {}{p}% (bấm F5 để dịch tiếp)", if est { "khoảng " } else { "" }),
                    PdfState::New => "chưa dịch".to_string(),
                    PdfState::Checking => "đang xem…".to_string(),
                };
                let same = self.info.get(&name).and_then(|x| x.same_as.clone()).map(|k| format!(" — cùng một file với \"{k}\" (dịch một lần)")).unwrap_or_default();
                format!("{name}: {st}{same}  [Enter = bản dịch · g = gốc · n = nhật ký · w = thư mục làm việc · Del = bỏ khỏi dự án]")
            }
            Some(RowId::F(fid)) => {
                let (_, kind, h) = meta(fid);
                let how = match kind {
                    Kind::Bool => "Space / bấm = đổi",
                    Kind::Num { .. } => "←/→ hoặc bấm ◀ ▶ = tăng giảm · Enter = gõ số",
                    Kind::Pick => "Enter / bấm = mở danh sách · ←/→ = đổi nhanh",
                    _ => "Enter / bấm = sửa",
                };
                format!("{h}  [{how}]")
            }
            None => String::new(),
        };
        f.render_widget(Paragraph::new(help_text).style(Style::new().fg(Color::Gray)).wrap(Wrap { trim: true }), help);
        let (m, err) = &self.msg;
        let style = if *err { Style::new().fg(Color::LightRed).add_modifier(Modifier::BOLD) } else { Style::new().fg(Color::LightGreen) };
        f.render_widget(Paragraph::new(m.clone()).style(style), msg);
        let n = self.run_list().len();
        let run = if n > 1 { format!("F5 ▶ DỊCH {n} DỰ ÁN") } else { "F5 ▶ DỊCH NGAY".to_string() };
        let btns = [(Btn::Run, run.as_str()), (Btn::Test, "F6 Kiểm tra"), (Btn::Quit, "Esc Thoát")];
        let x = draw_buttons(f, btn, &btns, hits);
        let hint = "  Chuột: bấm · ↑↓ chọn dòng · ←→ đổi · Space/Enter";
        if x < btn.x + btn.width {
            f.render_widget(Paragraph::new(hint).style(Style::new().fg(Color::DarkGray)), Rect { x, width: btn.x + btn.width - x, ..btn });
        }
    }

    fn draw_popup(&self, f: &mut Frame, area: Rect, hits: &mut Vec<(Rect, Hit)>) {
        let (title, lines, items): (String, Vec<String>, Vec<String>) = match &self.popup {
            Some(Popup::Pick { f: fid, items, .. }) => {
                let mut v: Vec<String> = items.iter().map(|(_, l)| l.clone()).collect();
                if !fixed_list(*fid) {
                    v.push(if *fid == Fid::TheLoai { "＋ Tạo thể loại riêng (gõ tên, chép từ thể loại đang chọn)…" } else { "✎ Gõ tên khác…" }.into());
                }
                (format!(" {} ", meta(*fid).0), Vec::new(), v)
            }
            Some(Popup::Add { .. }) => (" Thêm tài khoản AI ".into(), vec!["Chọn loại tài khoản:".into()], presets().iter().map(|(l, _)| l.to_string()).collect()),
            Some(Popup::Delete { i, .. }) => {
                let name = self.reg.ai.get(*i).map(|a| a.ten.clone()).unwrap_or_default();
                (" Xóa tài khoản ".into(), vec![format!("Xóa \"{name}\" khỏi bảng tài khoản dùng chung?"), "(Thư mục đăng nhập trên máy không bị xóa.)".into()], vec!["Xóa".into(), "Thôi".into()])
            }
            Some(Popup::RemovePdf { name, .. }) => (
                " Bỏ sách khỏi dự án ".into(),
                vec![
                    format!("Bỏ \"{}\" khỏi dự án \"{}\"?", clip(name, 60), self.project.meta.ten),
                    "File gốc vẫn ở chỗ cũ, không bị xóa.".into(),
                    "Bản dịch đã lưu vẫn giữ: thêm lại là dịch tiếp.".into(),
                ],
                vec!["Bỏ khỏi dự án".into(), "Thôi".into()],
            ),
            Some(Popup::DelProj { i, .. }) => {
                let name = self.projects.get(*i).map(|p| p.meta.ten.clone()).unwrap_or_default();
                (
                    " Xóa dự án ".into(),
                    vec![
                        format!("Xóa dự án \"{}\"?", clip(&name, 50)),
                        "Thư mục dự án (cài đặt, sách đã dịch) vào Thùng rác.".into(),
                        "File PDF gốc và tiến trình trong kho vẫn giữ.".into(),
                    ],
                    vec!["Xóa (vào Thùng rác)".into(), "Thôi".into()],
                )
            }
            Some(Popup::RemoveSrc { i, .. }) => {
                let path = self.project.meta.nguon.get(*i).map(|s| s.duong_dan.display().to_string()).unwrap_or_default();
                (
                    " Bỏ nguồn khỏi dự án ".into(),
                    vec![format!("Bỏ {} khỏi dự án?", clip(&path, 60)), "File vẫn ở chỗ cũ; bản dịch đã lưu vẫn giữ.".into()],
                    vec!["Bỏ khỏi dự án".into(), "Thôi".into()],
                )
            }
            Some(Popup::Login { i, .. }) => {
                let a = self.reg.ai.get(*i).cloned().unwrap_or_default();
                let place = if a.tai_khoan.is_empty() { "tài khoản mặc định của máy".to_string() } else { format!("thư mục {}", a.tai_khoan) };
                (
                    " Đăng nhập ".into(),
                    vec![format!("Đăng nhập \"{}\" ({}) ngay?", a.ten, kind_label(&a.loai)), format!("Lưu đăng nhập vào {place}.")],
                    vec!["Đăng nhập ngay".into(), "Để sau".into()],
                )
            }
            None => return,
        };
        let sel = match &self.popup {
            Some(
                Popup::Pick { sel, .. }
                | Popup::Add { sel }
                | Popup::Delete { sel, .. }
                | Popup::Login { sel, .. }
                | Popup::RemovePdf { sel, .. }
                | Popup::DelProj { sel, .. }
                | Popup::RemoveSrc { sel, .. },
            ) => *sel,
            None => 0,
        };
        let w = lines.iter().chain(items.iter()).map(|s| width(s)).max().unwrap_or(10).max(width(&title)).max(46) as u16 + 6;
        let w = w.min(area.width.saturating_sub(4)).max(20);
        let h = (lines.len() + items.len() + 3) as u16;
        let h = h.min(area.height.saturating_sub(2));
        let r = Rect { x: area.x + (area.width.saturating_sub(w)) / 2, y: area.y + (area.height.saturating_sub(h)) / 2, width: w, height: h };
        f.render_widget(Clear, r);
        let b = Block::bordered().title(Span::styled(title, Style::new().add_modifier(Modifier::BOLD))).border_style(Style::new().fg(Color::Yellow));
        let inner = b.inner(r);
        f.render_widget(b, r);
        let mut y = inner.y;
        for l in &lines {
            if y >= inner.y + inner.height {
                break;
            }
            f.render_widget(Paragraph::new(l.clone()), Rect { y, height: 1, ..inner });
            y += 1;
        }
        let room = (inner.y + inner.height).saturating_sub(y + 1) as usize;
        let off = if sel >= room { sel + 1 - room } else { 0 };
        for (k, it) in items.iter().enumerate().skip(off).take(room) {
            let rr = Rect { y, height: 1, ..inner };
            let style = if k == sel { Style::new().bg(Color::Yellow).fg(Color::Black).add_modifier(Modifier::BOLD) } else { Style::new() };
            f.render_widget(Paragraph::new(format!("  {it}")).style(style), rr);
            hits.push((rr, Hit::Item(k)));
            y += 1;
        }
        f.render_widget(
            Paragraph::new("↑↓ chọn · Enter / bấm = đồng ý · Esc = đóng").style(Style::new().fg(Color::DarkGray)),
            Rect { y: inner.y + inner.height - 1, height: 1, ..inner },
        );
    }
}

/// Status of one PDF: its work under `work` (found by its hash, or by
/// name for old work), how far it is, its translated PDF (in the project's
/// `out` folder, else a `da-dich` beside the PDF, else in its work folder).
pub(crate) fn pdf_info(pdf: &Path, out_dir: &Path, work: &Path, sach: &config::Sach, hash: &dyn Fn(&Path) -> Option<String>) -> PdfInfo {
    let (lang, genre) = (&sach.ngon_ngu, &sach.the_loai);
    let stem = pdf.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let beside = pdf.parent().map(|d| d.join("da-dich")).unwrap_or_default();
    let ext = pdf.extension().map(|x| x.to_string_lossy().into_owned()).unwrap_or_else(|| "pdf".into());
    let name = format!("{stem}.{lang}.{ext}");
    let full = [out_dir.join(&name), beside.join(&name)].into_iter().find(|p| p.is_file());
    let dir = crate::work_dir_of(work, pdf, hash);
    let prog = dir.as_ref().and_then(|d| crate::progress_of(d, pdf, sach));
    let newest_in = |d: &Path| -> Option<PathBuf> {
        let pre = format!("{stem}.{lang}.");
        std::fs::read_dir(d)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&pre)) && p.is_file() && p.extension().is_some_and(|x| x.to_string_lossy() == *ext))
            .max_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
    };
    let out = full
        .clone()
        .or_else(|| prog.as_ref().and_then(|p| p.pdf.clone()).map(PathBuf::from).filter(|p| p.is_file()))
        .or_else(|| newest_in(out_dir))
        .or_else(|| newest_in(&beside))
        .or_else(|| dir.as_deref().and_then(newest_in));
    // The PDF there may come from another genre: only the default one, whose
    // finished books can lack a progress file (old work), trusts its presence.
    let old_ok = genre.is_empty() || genre == crate::theloai::DEFAULT;
    let has_full = full.is_some() && (old_ok || prog.as_ref().is_some_and(|p| p.xong));
    let state = match &prog {
        Some(p) if p.xong && (p.trang.is_empty() || has_full) => PdfState::Done,
        // Counted from old work (an older reader): the finished book wins.
        Some(p) if p.uoc_tinh && old_ok && (has_full || dir.as_ref().is_some_and(|d| d.join(&name).is_file())) => PdfState::Done,
        Some(p) if p.units().0 > 0 => PdfState::Part(((p.units().0 * 100) / p.units().1.max(1)).min(99) as u32, p.uoc_tinh),
        _ if has_full => PdfState::Done,
        _ => PdfState::New,
    };
    let elsewhere = out.as_ref().is_some_and(|o| !o.starts_with(out_dir));
    let m = std::fs::metadata(pdf).ok();
    PdfInfo { state, units: prog.as_ref().map(|p| p.units()), bytes: m.as_ref().map(|m| m.len()).unwrap_or(0), modified: m.and_then(|m| m.modified().ok()), pages: None, out, work: dir, same_as: None, elsewhere }
}

/// A folder in Explorer, a file in its default program (`text` = Notepad).
pub(crate) fn open_path(p: &Path, text: bool) -> Result<()> {
    let p = std::fs::canonicalize(p).map(|c| PathBuf::from(c.display().to_string().trim_start_matches(r"\\?\"))).unwrap_or_else(|_| p.to_path_buf());
    #[cfg(windows)]
    let prog = if text { "notepad.exe" } else { "explorer.exe" };
    #[cfg(not(windows))]
    let prog = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut cmd = std::process::Command::new(prog);
    #[cfg(windows)]
    {
        // Always quoted: explorer reads a comma ("11,12.pdf") as a separator.
        use std::os::windows::process::CommandExt;
        let _ = cmd.raw_arg(format!("\"{}\"", p.display()));
    }
    #[cfg(not(windows))]
    let _ = (text, cmd.arg(&p));
    cmd.spawn().with_context(|| format!("mở {}", p.display()))?;
    Ok(())
}

/// The first file under `p` another program holds open.
#[cfg(windows)]
fn file_in_use(p: &Path) -> Option<PathBuf> {
    use std::os::windows::fs::OpenOptionsExt;
    if p.is_dir() {
        return std::fs::read_dir(p).ok()?.flatten().find_map(|e| file_in_use(&e.path()));
    }
    const SHARING_VIOLATION: i32 = 32;
    let e = std::fs::OpenOptions::new().read(true).share_mode(0).open(p).err()?;
    (e.raw_os_error() == Some(SHARING_VIOLATION)).then(|| p.to_path_buf())
}

/// A file or folder into the Recycle Bin (Windows), so a mistake can be undone.
fn to_recycle_bin(p: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(f) = file_in_use(p) {
            bail!("chưa xóa được: chương trình khác đang mở {} — đóng file đó rồi xóa lại", f.display());
        }
        let call = if p.is_dir() { "DeleteDirectory" } else { "DeleteFile" };
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!(
                "[Console]::OutputEncoding = [Text.Encoding]::UTF8; Add-Type -AssemblyName Microsoft.VisualBasic; \
                 try {{ [Microsoft.VisualBasic.FileIO.FileSystem]::{call}($env:P2P_XOA, 'OnlyErrorDialogs', 'SendToRecycleBin') }} \
                 catch {{ [Console]::Out.Write($_.Exception.GetBaseException().Message); exit 1 }}"
            ))
            .env("P2P_XOA", p)
            .creation_flags(0x0800_0000)
            .output()
            .context("gọi Thùng rác")?;
        if !out.status.success() || p.exists() {
            let why = String::from_utf8_lossy(&out.stdout).trim().to_string();
            bail!("không chuyển được {} vào Thùng rác: {}", p.display(), if why.is_empty() { "Windows không báo lý do" } else { &why });
        }
    }
    #[cfg(not(windows))]
    if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) }.with_context(|| format!("xóa {}", p.display()))?;
    Ok(())
}

fn buttons_height(btns: &[(Btn, &str)], w: u16) -> u16 {
    let mut x = 0u16;
    let mut lines = 1;
    for (_, l) in btns {
        let bw = width(l) as u16 + 4;
        if x > 0 && x + bw > w {
            lines += 1;
            x = 0;
        }
        x += bw + 1;
    }
    lines
}

/// Buttons in a row (wrapping); returns the x after the last one.
fn draw_buttons(f: &mut Frame, area: Rect, btns: &[(Btn, &str)], hits: &mut Vec<(Rect, Hit)>) -> u16 {
    let (mut x, mut y) = (area.x, area.y);
    for (b, l) in btns {
        let label = format!("[ {l} ]");
        let w = width(&label) as u16;
        if x > area.x && x + w > area.x + area.width {
            x = area.x;
            y += 1;
        }
        if y >= area.y + area.height.max(1) {
            break;
        }
        let style = match b {
            Btn::Run => Style::new().fg(Color::Black).bg(Color::LightGreen).add_modifier(Modifier::BOLD),
            Btn::Delete => Style::new().fg(Color::White).bg(Color::Red),
            _ => Style::new().fg(Color::Black).bg(Color::Gray),
        };
        let r = Rect { x, y, width: w.min(area.x + area.width - x), height: 1 };
        f.render_widget(Paragraph::new(label).style(style), r);
        hits.push((r, Hit::Btn(*b)));
        x += w + 1;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;

    fn app(dir: &Path) -> App {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("a.pdf"), b"%PDF").unwrap();
        std::env::set_var("PDF2PDF_HOME", dir);
        let mut a = App::open(dir).unwrap();
        // A PC without a Claude login (CI) opens the login question first.
        a.popup = None;
        a
    }

    fn screen(a: &mut App) -> String {
        let mut t = Terminal::new(TestBackend::new(120, 36)).unwrap();
        t.draw(|f| a.draw(f)).unwrap();
        t.backend().buffer().content.iter().map(|c| c.symbol()).collect()
    }

    #[test]
    fn edits_are_saved_to_both_files() {
        let _g = crate::duan::tests::HOME.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("pdf2pdf-ui-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut a = app(&d);
        // The old book folder became a project; its books are keys.
        let label = d.file_name().unwrap().to_string_lossy().to_string();
        let ka = format!("{label}/a.pdf");
        assert_eq!(a.pdfs, [ka.clone()]);
        assert!(a.book_path.starts_with(d.join("kho").join("du-an")), "{}", a.book_path.display());
        // Accounts first, then projects.
        assert_eq!(a.tab, 0);
        a.on_key(KeyEvent::from(KeyCode::Char('2')));
        assert_eq!(a.tab, PROJ);
        a.on_key(KeyEvent::from(KeyCode::Char('1')));
        let s = screen(&mut a);
        assert!(s.contains("1 Tài khoản AI") && s.contains("2 Dự án") && s.contains("claude"), "{s}");
        // Add a second Claude: own login folder, shared file.
        a.popup = Some(Popup::Add { sel: 0 });
        a.popup_choose(0);
        assert!(matches!(a.popup, Some(Popup::Login { .. })));
        a.popup = None;
        let added = a.reg.ai.last().unwrap().clone();
        assert_eq!(added.ten, "claude-2");
        assert!(added.tai_khoan.contains("claude-2") && config::resolve_dir(&added.tai_khoan).is_dir());
        // Model through the picker, then toggled off by the check box.
        a.sel = a.reg.ai.len() - 1;
        a.set(Fid::AModel, Val::T("sonnet".into()));
        a.toggle_acc(a.sel);
        let (reg, _) = Registry::load(&a.reg_path).unwrap();
        let c2 = reg.ai.iter().find(|x| x.ten == "claude-2").unwrap();
        assert_eq!(c2.model.as_deref(), Some("sonnet"));
        assert!(!c2.bat);
        // Book settings: number with bounds, per-book account list, comments kept.
        a.set(Fid::PhanTram, Val::N(60));
        a.adjust(RowId::F(Fid::PhanTram), 1);
        a.activate(RowId::BookAcc(a.reg.ai.len() - 1));
        let text = std::fs::read_to_string(&a.book_path).unwrap();
        assert!(text.contains("phan_tram = 65") && text.contains("tai_khoan = [\"claude-2\"]"), "{text}");
        assert!(text.contains("# Được dùng tối đa bao nhiêu % sức máy"));
        let c = config::load(&a.book_path).unwrap();
        assert_eq!(c.ai.iter().filter(|x| x.bat).map(|x| x.ten.as_str()).collect::<Vec<_>>(), ["claude-2"]);
        // Rename follows into the book list.
        a.set(Fid::ATen, Val::T("claude-b".into()));
        assert_eq!(a.book.sach.tai_khoan, ["claude-b"]);
        // Out of range is refused, nothing written.
        a.open_editor(Fid::PhanTram, Some("150".into()));
        a.commit();
        assert!(a.msg.1);
        assert_eq!(a.book.may.phan_tram, 65);
        let s = screen(&mut a);
        assert!(s.contains("DỊCH NGAY"));
        // Drag and drop: a folder elsewhere (path with spaces, quoted) and a
        // file already in; the folder becomes a source (nothing copied), a
        // translation beside the PDF is found where it is.
        let ext = d.join("noi khac");
        std::fs::create_dir_all(&ext).unwrap();
        let long = "Sach rat dai ten Thoracic Surgery Atlas and Operative Techniques Volume Two Edition Five.pdf";
        std::fs::write(ext.join(long), b"%PDF long").unwrap();
        std::fs::write(ext.join("ghi-chu.txt"), b"x").unwrap();
        std::fs::create_dir_all(ext.join("da-dich")).unwrap();
        std::fs::write(ext.join("da-dich").join(long.replace(".pdf", ".vi.pdf")), b"%PDF").unwrap();
        a.on_drop(&format!("\"{}\" \"{}\"", ext.display(), d.join("a.pdf").display()));
        assert!(!a.msg.1, "{}", a.msg.0);
        let kl = format!("noi khac/{long}");
        assert!(!d.join(long).exists() && a.pdfs.len() == 2 && a.pdfs.contains(&kl) && a.tab == 2, "{:?}", a.pdfs);
        a.scan_pdfs(true);
        assert_eq!(a.state(&kl), PdfState::Done);
        assert!(a.info[&kl].elsewhere);
        std::fs::remove_file(ext.join("da-dich").join(long.replace(".pdf", ".vi.pdf"))).unwrap();
        let out = a.project.out_root().join(&label);
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("a.vi.pdf"), b"%PDF").unwrap();
        a.scan_pdfs(true);
        let mut t = Terminal::new(TestBackend::new(120, 36)).unwrap();
        t.draw(|f| a.draw(f)).unwrap();
        let buf = t.backend().buffer().clone();
        let rows: Vec<String> = (0..36).map(|y| (0..120).map(|x| buf[(x, y)].symbol()).collect()).collect();
        let first = rows.iter().position(|r| r.contains("Sach rat dai")).expect("long name shown");
        assert!(rows[first].contains("…") && rows[first].contains("chưa dịch"), "{}", rows[first]);
        let ya = rows.iter().position(|r| r.contains("a.pdf")).unwrap() as u16;
        let xa = rows[ya as usize].find("a.pdf").map(|i| rows[ya as usize][..i].chars().count()).unwrap() as u16;
        assert_eq!(buf[(xa, ya)].fg, Color::Green);
        assert_eq!(buf[(1 + rows[first].find("Sach").map(|i| rows[first][..i].chars().count()).unwrap() as u16, first as u16)].fg, Color::LightBlue);
        // "✓ đã dịch" opens the book, the rest of the row ticks it.
        let ia = a.pdfs.iter().position(|n| *n == ka).unwrap();
        let hit = |a: &App, x: u16| a.hits.iter().rev().find(|(r, _)| r.contains(Position::new(x, ya))).map(|h| h.1);
        let xs = rows[ya as usize].find("đã dịch").map(|i| rows[ya as usize][..i].chars().count()).unwrap() as u16;
        assert_eq!(hit(&a, xs), Some(Hit::Act(ia, Act::Out)));
        assert_eq!(hit(&a, xa), Some(Hit::Row(RowId::Pdf(ia))));
        assert!(buf[(xs, ya)].modifier.contains(Modifier::UNDERLINED));
        assert!(!a.hits.iter().any(|h| matches!(h.1, Hit::Act(i, _) if i != ia)));
        // Search, sort, size limits (a 1 MB limit leaves the 4-byte files in).
        a.set(Fid::Loc, Val::T("thoracic".into()));
        assert_eq!(a.shown(), [a.pdfs.iter().position(|n| *n == kl).unwrap()]);
        a.set(Fid::Loc, Val::T(String::new()));
        a.sort_by_col(Col::Ten);
        assert_eq!(a.sort, "ten-");
        assert_eq!(a.pdfs[a.shown()[0]], ka);
        a.set(Fid::ToiDaMb, Val::N(1));
        assert!(std::fs::read_to_string(&a.book_path).unwrap().contains("toi_da_mb = 1"));
        assert_eq!(a.to_translate().len(), 2);
        a.info.get_mut(&ka).unwrap().bytes = 3 << 20;
        assert!(a.over(&ka).is_some() && a.to_translate().len() == 1);
        assert!(screen(&mut a).contains("vượt giới hạn"));
        a.pick_shown(true);
        assert_eq!(a.book.sach.tep, [kl.clone()]);
        a.pick_shown(false);
        assert!(a.book.sach.tep.is_empty());
        // Counting again during a run: new state shown, same book in focus.
        let at = a.rows().iter().position(|r| matches!(r, RowId::Pdf(i) if a.pdfs[*i] == kl)).unwrap();
        a.pos[a.tab] = at;
        std::fs::remove_file(out.join("a.vi.pdf")).unwrap();
        a.recount(true);
        assert_eq!(a.focused_pdf().map(|i| a.pdfs[i].clone()), Some(kl.clone()));
        assert_ne!(a.state(&ka), PdfState::Done);
        std::fs::write(out.join("a.vi.pdf"), b"%PDF").unwrap();
        a.recount(true);
        assert_eq!(a.state(&ka), PdfState::Done);
        // Tab 3 holds the book, the PC and the run settings together.
        a.set_tab(1);
        let s = screen(&mut a);
        assert!(s.contains("Phần cứng") && s.contains("Cách dịch") && s.contains("Cài đặt dự án"), "{s}");
        assert!(s.contains("Khi dịch xong") && s.contains("Tự chạy lại"), "{s}");
        a.set(Fid::KhiXong, Val::T("tat".into()));
        assert_eq!(config::load(&a.book_path).unwrap().may.khi_xong, "tat");
        assert!(screen(&mut a).contains(crate::sys::AfterRun::Shutdown.label()));
        // Tab 5: folders to open and the books with their buttons.
        a.set_tab(3);
        let s = screen(&mut a);
        assert!(s.contains("Mở nhanh") && s.contains("Sách đã dịch") && s.contains("[Bản dịch]"), "{s}");
        assert_eq!(a.info[&ka].out.as_deref(), Some(out.join("a.vi.pdf").as_path()));
        // Tab 2: projects. A new one opens; ticking queues it for F5; the
        // source of the first can be taken out (its file stays).
        a.set_tab(PROJ);
        let first = a.project.id.clone();
        let s = screen(&mut a);
        assert!(s.contains("Dự án") && s.contains(&label) && s.contains("noi khac"), "{s}");
        a.open_editor(Fid::DuAnMoi, Some("Mạch máu".into()));
        a.commit();
        assert!(!a.msg.1, "{}", a.msg.0);
        assert_eq!(a.project.meta.ten, "Mạch máu");
        assert!(a.pdfs.is_empty() && a.projects.len() == 2);
        let i = a.projects.iter().position(|p| p.id == first).unwrap();
        a.tick_project(i).unwrap();
        assert!(screen(&mut a).contains("DỊCH 2 DỰ ÁN"));
        assert_eq!(a.run_list().iter().map(|p| p.meta.ten.as_str()).collect::<Vec<_>>(), ["Mạch máu", label.as_str()]);
        crate::duan::plan_run(&a.run_list()).unwrap();
        assert_eq!(crate::duan::take_plan().len(), 2);
        assert!(crate::duan::take_plan().is_empty());
        a.activate(RowId::Proj(i));
        assert_eq!(a.project.id, first);
        assert_eq!(a.pdfs.len(), 2);
        a.remove_src(1).unwrap();
        assert!(a.pdfs == [ka.clone()] && ext.join(long).is_file());
        a.remove_pdf(&ka).unwrap();
        assert!(a.pdfs.is_empty() && d.join("a.pdf").is_file());
        // Lo / waiting for the plan limit are settings of tab 3.
        assert_eq!(a.book.dich.lo, 8000);
        a.set(Fid::ChoHanMuc, Val::B(false));
        assert!(std::fs::read_to_string(&a.book_path).unwrap().contains("cho_han_muc = false"));
        // Genre: picked by id, or a new name makes an own one; other
        // translations, so the book counts as not translated there.
        a.set_tab(1);
        a.set(Fid::TheLoai, Val::T("van-hoc".into()));
        a.set(Fid::GhiChu, Val::T("Tom – Lan: \"cậu\" – tớ".into()));
        assert!(!a.msg.1, "{}", a.msg.0);
        assert!(screen(&mut a).contains("Truyện, tiểu thuyết"));
        a.set(Fid::TheLoai, Val::T("Kiếm hiệp".into()));
        assert!(!a.msg.1 && crate::theloai::user_dir().join("kiem-hiep.toml").is_file(), "{}", a.msg.0);
        let c = config::load(&a.book_path).unwrap();
        assert_eq!((c.sach.the_loai.as_str(), c.sach.ghi_chu.as_str()), ("kiem-hiep", "Tom – Lan: \"cậu\" – tớ"));
        a.set(Fid::TheLoai, Val::T("Y khoa".into()));
        assert_eq!(a.book.sach.the_loai, "y-khoa");
        // Typed text that is not a path is refused, nothing quits.
        a.on_drop("qqqq");
        assert!(a.msg.1 && a.done.is_none());
        assert_eq!(dropped_paths("\"C:\\a b.pdf\" D:\\c.pdf"), [PathBuf::from("C:\\a b.pdf"), PathBuf::from("D:\\c.pdf")]);
        assert_eq!(split_width("abc def ghi", 9), ("abc def ".to_string(), "ghi".to_string()));
        std::env::remove_var("PDF2PDF_HOME");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Puts small folders into the real Recycle Bin: run by hand
    /// (`cargo test recycle -- --ignored`).
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn projects_go_to_the_recycle_bin() {
        let _g = crate::duan::tests::HOME.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("pdf2pdf-ui-xoa-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut a = app(&d);
        let (first, dir) = (a.project.id.clone(), a.project.dir.clone());
        let at = |a: &App, id: &str| a.projects.iter().position(|p| p.id == id).unwrap();
        // The only project stays.
        assert!(a.delete_project(0).is_err() && dir.is_dir());
        a.new_project("Mạch máu").unwrap();
        let (second, dir2) = (a.project.id.clone(), a.project.dir.clone());
        // A translated book open in a reader: refused, and the file is named.
        let pdf = dir.join("da-dich").join("mở.vi.pdf");
        std::fs::create_dir_all(pdf.parent().unwrap()).unwrap();
        std::fs::write(&pdf, b"%PDF").unwrap();
        let held = std::fs::File::open(&pdf).unwrap();
        let i = at(&a, &first);
        let e = a.delete_project(i).unwrap_err().to_string();
        assert!(e.contains("mở.vi.pdf") && pdf.is_file(), "{e}");
        drop(held);
        a.delete_project(i).unwrap();
        assert!(!dir.exists() && a.project.id == second && a.projects.len() == 1);
        // Deleting the open one opens the other.
        a.new_project("Lồng ngực").unwrap();
        let third = a.project.id.clone();
        a.switch_project(crate::duan::Project::find(&second).unwrap()).unwrap();
        a.scan_projects(false);
        let i = at(&a, &second);
        a.delete_project(i).unwrap();
        assert!(!dir2.exists() && a.project.id == third && a.projects.len() == 1);
        std::env::remove_var("PDF2PDF_HOME");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn progress_is_found_by_name_or_hash() {
        let d = std::env::temp_dir().join(format!("pdf2pdf-ui-prog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (books, work) = (d.join("sach"), d.join("work"));
        std::fs::create_dir_all(&books).unwrap();
        std::fs::write(books.join("Sach A.pdf"), b"%PDF-1 a").unwrap();
        let h = crate::file_hash(&books.join("Sach A.pdf")).unwrap();
        // Two work folders of the same name: the hash tells which.
        let mine = work.join(format!("sach-a-{}", &h[..6]));
        std::fs::create_dir_all(&mine).unwrap();
        std::fs::create_dir_all(work.join("sach-a-000000")).unwrap();
        let p = crate::Progress { ten: "Sach A.pdf".into(), kich_thuoc: 8, doan: 200, da_dich: 114, ..Default::default() };
        std::fs::write(mine.join(crate::PROGRESS_FILE), serde_json::to_vec(&p).unwrap()).unwrap();
        let hashes = Hashes::load(&work);
        let i = pdf_info(&books.join("Sach A.pdf"), &d.join("out"), &work, &config::Sach::default(), &|p| hashes.get(p));
        assert_eq!(i.state, PdfState::Part(57, false));
        assert_eq!(i.work.as_deref(), Some(mine.as_path()));
        // Not translated anywhere.
        std::fs::write(books.join("B.pdf"), b"%PDF b").unwrap();
        assert_eq!(pdf_info(&books.join("B.pdf"), &d.join("out"), &work, &config::Sach::default(), &|p| hashes.get(p)).state, PdfState::New);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn files_are_ticked_by_type() {
        let _g = crate::duan::tests::HOME.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("pdf2pdf-ui-type-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for n in ["b.pdf", "x.srt", "y.vtt"] {
            std::fs::write(d.join(n), b"1").unwrap();
        }
        let mut a = app(&d);
        a.set_tab(2);
        let ticked = |a: &App| {
            let mut v: Vec<String> = a.book.sach.tep.iter().map(|k| k.rsplit('/').next().unwrap().to_string()).collect();
            v.sort();
            v
        };
        let press = |a: &mut App, c| a.on_key(KeyEvent::from(KeyCode::Char(c)));
        press(&mut a, 's');
        assert_eq!(ticked(&a), ["x.srt", "y.vtt"]);
        press(&mut a, 'p');
        assert_eq!(ticked(&a), ["a.pdf", "b.pdf", "x.srt", "y.vtt"]);
        let s = screen(&mut a);
        assert!(s.contains("PDF 2/2 (p)") && s.contains("(s)") && !s.contains("(m)"), "{s}");
        press(&mut a, 's');
        assert_eq!(ticked(&a), ["a.pdf", "b.pdf"]);
        // No Markdown file here: nothing changes.
        press(&mut a, 'm');
        assert_eq!(ticked(&a), ["a.pdf", "b.pdf"]);
        press(&mut a, 'p');
        assert!(ticked(&a).is_empty() && a.msg.0.contains("MỌI file"), "{}", a.msg.0);
        let _ = std::fs::remove_dir_all(&d);
    }
}

