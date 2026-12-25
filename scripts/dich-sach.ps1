# PDF2PDF Translator: translate every PDF in a folder, one double-click (DICH-SACH.bat).
# Each folder (project) has its own settings file cau-hinh.toml; the program
# reads it and runs. New folder: settings from the default (80 %) or copied
# from the previous project.
param([string]$Nguon = "")

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Stop-WithMessage([string]$msg) {
    Write-Host ""
    Write-Host $msg -ForegroundColor Red
    Read-Host "Bấm Enter để đóng"
    exit 1
}

# --- program: build when missing or older than the source ---
$exe = Join-Path $root "target\release\pdf2pdf.exe"
# Downloaded release: the program sits next to DICH-SACH.bat, no source, nothing to build.
$packaged = Join-Path $root "pdf2pdf.exe"
$stale = -not (Test-Path $exe)
if ((Test-Path $packaged) -and -not (Test-Path (Join-Path $root "crates"))) {
    $exe = $packaged
    $stale = $false
}
if (-not $stale) {
    $built = (Get-Item $exe).LastWriteTime
    $newer = Get-ChildItem -Path (Join-Path $root "crates"), (Join-Path $root "cau-hinh.mau.toml") -Recurse -File -Include *.rs, *.toml |
        Where-Object { $_.LastWriteTime -gt $built } | Select-Object -First 1
    $stale = $null -ne $newer
}
if ($stale) {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        if (-not (Test-Path $exe)) { Stop-WithMessage "Chưa có chương trình và máy chưa cài Rust. Xem HUONG-DAN-NHANH.md, Bước 1." }
    } else {
        Write-Host "Đang dựng chương trình (lần đầu mất vài phút)..." -ForegroundColor Yellow
        & cargo build --release
        if ($LASTEXITCODE -ne 0) { Stop-WithMessage "Dựng chương trình bị lỗi (xem chữ đỏ ở trên)." }
    }
}

# --- project folder (or a single PDF dragged onto the .bat) ---
if ($Nguon -eq "") { $Nguon = Join-Path $root "sach" }
if (-not (Test-Path $Nguon)) { New-Item -ItemType Directory -Path $Nguon | Out-Null }
$only = @()
# A translated PDF dragged in (X.vi.pdf, X.vi.DO-DANG.pdf, X.vi.trang-3-4.pdf):
# work on its source book X.pdf. Saved translations are reused, only the
# missing passages go to the AI, then the PDF is built again.
$orig = $null
if (-not (Get-Item $Nguon).PSIsContainer) {
    $name = (Get-Item $Nguon).Name
    if ($name -match '^(?<stem>.+?)\.[a-z]{2,3}(\.trang-[0-9,\-]+)?(\.DO-DANG)?\.pdf$') {
        $stem = $Matches.stem
        $here = Split-Path -Parent (Resolve-Path $Nguon).Path
        $cands = @($here, (Split-Path -Parent $here), (Join-Path $root "sach")) | Select-Object -Unique
        $orig = $null
        foreach ($d in $cands) {
            $f = Join-Path $d "$stem.pdf"
            if (Test-Path -LiteralPath $f) { $orig = $f; break }
        }
        $surely = ((Split-Path -Leaf $here) -eq "da-dich") -or ($name -match '\.(DO-DANG|trang-[0-9,\-]+)\.pdf$|\.DO-DANG\.pdf$')
        if (-not $orig -and -not $surely) {
            # Just a source book whose name has a dot in it: translate it as is.
        } elseif (-not $orig) {
            Write-Host "Đây là bản đã dịch: $name" -ForegroundColor Yellow
            $orig = (Read-Host "Không thấy sách gốc $stem.pdf — dán đường dẫn file gốc (Enter = thoát)").Trim('"', ' ')
            if ($orig -eq "" -or -not (Test-Path -LiteralPath $orig)) { Stop-WithMessage "Cần file PDF gốc để dịch tiếp." }
        }
    }
    if ($orig) {
        Write-Host ""
        Write-Host "Bản đã dịch: $name" -ForegroundColor Cyan
        Write-Host "Sách gốc:    $orig" -ForegroundColor Cyan
        Write-Host "→ Giữ mọi đoạn đã dịch, lấy lại bản dịch AI đã gửi trước đây, chỉ gửi AI các đoạn còn thiếu, rồi dựng lại PDF." -ForegroundColor Cyan
        $Nguon = $orig
    }
}
if ((Get-Item $Nguon).PSIsContainer) {
    $folder = (Resolve-Path $Nguon).Path
} else {
    $folder = Split-Path -Parent (Resolve-Path $Nguon).Path
    $only = @("--tep", (Get-Item $Nguon).Name)
}
$pdfs = @(Get-ChildItem -Path $folder -Filter *.pdf -File | Sort-Object Name)
if ($pdfs.Count -eq 0) {
    Start-Process explorer.exe $folder
    Stop-WithMessage "Thư mục $folder chưa có file PDF nào. Chép sách vào đó rồi bấm lại DICH-SACH.bat."
}
$cfg = Join-Path $folder "cau-hinh.toml"

Write-Host ""
Write-Host "=== DỊCH SÁCH PDF ===" -ForegroundColor Cyan
Write-Host "Thư mục: $folder"
foreach ($p in $pdfs) { Write-Host "  - $($p.Name)" }
if ($only.Count -gt 0) { Write-Host "Chỉ dịch file vừa kéo thả: $($only[1])" -ForegroundColor Yellow }
Write-Host ""

# --- settings file: create once per project ---
if (-not (Test-Path $cfg)) {
    $last = Join-Path $root "work\du-an-truoc.txt"
    $prev = ""
    if (Test-Path $last) { $prev = (Get-Content $last -Raw -Encoding UTF8).Trim() }
    Write-Host "Thư mục này chưa có file cài đặt (cau-hinh.toml)."
    Write-Host "  1 (Enter) = cài đặt mặc định: Claude, dùng tối đa 80% sức máy"
    if ($prev -ne "" -and (Test-Path $prev)) { Write-Host "  2         = chép cài đặt của dự án trước: $prev" }
    Write-Host "  3         = chép từ thư mục / file khác"
    $a = (Read-Host "Chọn").Trim()
    $from = @()
    if ($a -eq "2" -and $prev -ne "") { $from = @("--tu", $prev) }
    elseif ($a -eq "3") { $from = @("--tu", (Read-Host "Dán đường dẫn thư mục sách hoặc file cau-hinh.toml").Trim('"', ' ')) }
    & $exe cau-hinh $folder @from | Out-Null
    if ($LASTEXITCODE -ne 0) { Stop-WithMessage "Không tạo được file cài đặt (xem lỗi ở trên)." }
    if ((Read-Host "Mở file cài đặt để xem / sửa ngay? (c = có, Enter = không)") -eq "c") {
        Start-Process notepad.exe $cfg -Wait
    }
}

# --- menu: run, edit, test ---
while ($true) {
    Write-Host ""
    & $exe cau-hinh $folder
    if ($LASTEXITCODE -ne 0) {
        Write-Host "File cài đặt có lỗi (xem dòng đỏ ở trên). Gõ s để sửa." -ForegroundColor Red
    }
    Write-Host ""
    $a = (Read-Host "Enter = DỊCH NGAY · s = sửa cài đặt · t = kiểm tra (gọi thử từng AI) · q = thoát").Trim().ToLower()
    if ($a -eq "q") { exit 0 }
    elseif ($a -eq "s") { Start-Process notepad.exe $cfg -Wait }
    elseif ($a -eq "t") { Write-Host ""; & $exe kiem-tra $folder }
    elseif ($a -eq "" -and $LASTEXITCODE -eq 0) { break }
}

# --- run: every book; rerun continues where it stopped ---
$outDir = Join-Path $folder "da-dich"
$statsFile = Join-Path $outDir "thong-ke.json"

function Invoke-Run([string[]]$extra) {
    Write-Host ""
    & $exe sach $folder @extra | Out-Host
    return $LASTEXITCODE
}

# Books of the last run that are not done, from da-dich\thong-ke.json.
function Get-LastRun {
    if (-not (Test-Path $statsFile)) { return @() }
    try { return @((Get-Content $statsFile -Raw -Encoding UTF8 | ConvertFrom-Json).sach) } catch { return @() }
}

# PDFs of the folder with their state: done (da-dich has <name>.vi.pdf) or not.
function Show-Pdfs {
    $list = @(Get-ChildItem -Path $folder -Filter *.pdf -File | Sort-Object Name)
    for ($i = 0; $i -lt $list.Count; $i++) {
        $stem = [System.IO.Path]::GetFileNameWithoutExtension($list[$i].Name)
        $done = Test-Path (Join-Path $outDir "$stem.vi.pdf")
        $tag = if ($done) { "[đã có bản dịch]" } else { "[chưa dịch]" }
        $color = if ($done) { "Green" } else { "Gray" }
        Write-Host ("  {0,2}. {1} {2}" -f ($i + 1), $list[$i].Name, $tag) -ForegroundColor $color
    }
    return $list
}

$code = Invoke-Run $only
while ($true) {
    $books = Get-LastRun
    $bad = @($books | Where-Object { $_.trang_thai -ne "xong" })
    Write-Host ""
    if ($code -eq 0 -and $bad.Count -eq 0) {
        Write-Host "=== DỊCH XONG — KHÔNG CÓ LỖI ===" -ForegroundColor Green
    } else {
        Write-Host "=== CHƯA XONG HẾT — phần đã dịch ĐÃ ĐƯỢC LƯU ===" -ForegroundColor Yellow
        foreach ($b in $bad) {
            $why = if ($b.loi) { $b.loi } elseif ($b.doan_con_thieu -gt 0) { "còn thiếu $($b.doan_con_thieu) đoạn ở $($b.trang_con_thieu) trang" } else { "chưa xong" }
            Write-Host "  - $($b.ten): $why" -ForegroundColor Yellow
        }
        Write-Host "  Nếu AI báo 'hết hạn mức': đợi vài giờ rồi chọn r — dịch tiếp từ chỗ dừng." -ForegroundColor DarkYellow
    }
    Write-Host ""
    Write-Host "  Enter = mở thư mục sách đã dịch"
    if ($bad.Count -gt 0 -or $code -ne 0) {
        Write-Host "  r     = CHẠY LẠI: dịch tiếp phần còn thiếu (giữ nguyên phần đã dịch)" -ForegroundColor Cyan
        Write-Host "  d     = dựng PDF bản dở dang (đoạn chưa dịch giữ nguyên chữ gốc, file .DO-DANG.pdf)"
        Write-Host "  n     = mở nhật ký của sách chưa xong (nhat-ky.jsonl)"
    }
    Write-Host "  f     = dịch file khác trong thư mục này (chọn theo số)"
    Write-Host "  a     = dịch lại / dịch tiếp TẤT CẢ file trong thư mục"
    Write-Host "  k     = dịch thư mục hoặc file PDF khác (dán đường dẫn)"
    Write-Host "  x     = xem lại thống kê lần chạy vừa rồi"
    Write-Host "  s     = sửa cài đặt"
    Write-Host "  q     = thoát"
    $a = (Read-Host "Chọn").Trim().ToLower()
    switch ($a) {
        "" { if (Test-Path $outDir) { Start-Process explorer.exe $outDir } }
        "q" { exit 0 }
        "r" {
            $names = @($bad | ForEach-Object { $_.ten })
            $extra = @()
            foreach ($n in $names) { $extra += @("--tep", $n) }
            if ($extra.Count -eq 0) { $extra = $only }
            $code = Invoke-Run $extra
        }
        "d" {
            $extra = @("--chi-dung")
            foreach ($b in $bad) { $extra += @("--tep", $b.ten) }
            $null = Invoke-Run $extra
            if (Test-Path $outDir) { Start-Process explorer.exe $outDir }
        }
        "n" {
            foreach ($b in $bad) {
                if ($b.nhat_ky -and (Test-Path $b.nhat_ky)) { Start-Process notepad.exe $b.nhat_ky }
                else { Write-Host "Không có nhật ký của $($b.ten)$(if ($b.loi) { ': ' + $b.loi })" -ForegroundColor Yellow }
            }
        }
        "f" {
            Write-Host ""
            $list = Show-Pdfs
            $pick = (Read-Host "Số file cần dịch (vd: 2 hoặc 1,3,5; Enter = thôi)").Trim()
            if ($pick -ne "") {
                $extra = @()
                foreach ($n in ($pick -split '[,; ]+' | Where-Object { $_ -match '^\d+$' })) {
                    $k = [int]$n - 1
                    if ($k -ge 0 -and $k -lt $list.Count) { $extra += @("--tep", $list[$k].Name) }
                }
                if ($extra.Count -gt 0) { $code = Invoke-Run $extra } else { Write-Host "Số không hợp lệ." -ForegroundColor Red }
            }
        }
        "a" { $only = @(); $code = Invoke-Run @() }
        "k" {
            $p = (Read-Host "Dán đường dẫn thư mục sách hoặc file PDF (có thể kéo thả vào đây)").Trim('"', ' ')
            if ($p -ne "" -and (Test-Path $p)) {
                & powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath $p
                exit 0
            }
            Write-Host "Không thấy: $p" -ForegroundColor Red
        }
        "x" {
            if (Test-Path $statsFile) {
                $r = Get-Content $statsFile -Raw -Encoding UTF8 | ConvertFrom-Json
                $t = [TimeSpan]::FromSeconds([double]$r.giay)
                Write-Host ""
                Write-Host ("Lần chạy: {0} giờ {1:00} phút {2:00} giây · ≈ {3:N2} USD quy đổi" -f [int][math]::Floor($t.TotalHours), $t.Minutes, $t.Seconds, [double]$r.tong_usd) -ForegroundColor Cyan
                foreach ($b in $r.sach) {
                    $bt = [TimeSpan]::FromSeconds([double]$b.giay)
                    Write-Host ("  {0} — {1} · {2} giờ {3:00} phút {4:00} giây · {5} trang · {6} đoạn (mới {7}, thiếu {8}) · {9} lần gọi AI · token vào {10:N0} / ra {11:N0}" -f `
                        $b.ten, $b.trang_thai, [int][math]::Floor($bt.TotalHours), $bt.Minutes, $bt.Seconds, $b.trang, $b.doan, $b.doan_dich_moi, $b.doan_con_thieu, `
                        $b.ai.goi, ([double]$b.ai.token_vao + [double]$b.ai.cache_doc + [double]$b.ai.cache_ghi), [double]$b.ai.token_ra)
                }
            } else { Write-Host "Chưa có thống kê." -ForegroundColor Yellow }
        }
        "s" { Start-Process notepad.exe $cfg -Wait }
        default { Write-Host "Không hiểu lựa chọn '$a'." -ForegroundColor Red }
    }
}
