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
Write-Host ""
& $exe sach $folder @only
$code = $LASTEXITCODE
$outDir = Join-Path $folder "da-dich"
if ($code -ne 0) {
    Write-Host ""
    Write-Host "Chưa xong hết. Phần đã dịch ĐÃ ĐƯỢC LƯU." -ForegroundColor Yellow
    Write-Host "Nếu mọi AI báo 'hết hạn mức': đợi vài giờ rồi bấm lại DICH-SACH.bat, Enter — dịch tiếp từ chỗ dừng." -ForegroundColor Yellow
}
if (Test-Path $outDir) { Start-Process explorer.exe $outDir }
Read-Host "Bấm Enter để đóng"
