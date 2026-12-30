# PDF2PDF Translator: one double-click (DICH-SACH.bat). The settings screen
# first (tab 2 Dự án: projects, their folders / PDFs anywhere on the PC; AI
# accounts shared by every project), then the run of the open project and the
# ticked ones, then a short menu; back to the screen.
# A folder or PDF dragged onto the .bat opens the project holding it (made /
# added when there is none).
param([string]$Nguon = "")

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

# Every error ends up in one small file next to DICH-SACH.bat (the program
# writes its own there too), and the window never closes without a word.
$version = "?"
function Write-ErrorLog([string]$msg) {
    $line = "[{0}] DICH-SACH (bản {1}, Windows {2}, PowerShell {3})`r`n  {4}`r`n" -f (Get-Date -Format "yyyy-MM-dd HH:mm:ss"),
        $version, [Environment]::OSVersion.Version, $PSVersionTable.PSVersion, ($msg.Trim() -replace "\r?\n", "`r`n  ")
    foreach ($dir in $root, $env:TEMP) {
        $f = Join-Path $dir "nhat-ky-loi.txt"
        try {
            if ((Test-Path -LiteralPath $f) -and (Get-Item -LiteralPath $f).Length -gt 200KB) { Move-Item -LiteralPath $f "$f.cu" -Force }
            [IO.File]::AppendAllText($f, $line, (New-Object Text.UTF8Encoding $true))
            return $f
        } catch { }
    }
}
# Exit code 9 = already explained (DICH-SACH.bat does not explain again).
trap {
    $f = Write-ErrorLog ("$_`n" + $_.InvocationInfo.PositionMessage + "`n" + $_.ScriptStackTrace)
    Write-Host ""
    Write-Host "LỖI: $_" -ForegroundColor Red
    Write-Host "Chi tiết đã ghi vào: $f (gửi file này khi cần hỗ trợ)" -ForegroundColor Yellow
    try { Read-Host "Bấm Enter để đóng" } catch { }
    exit 9
}

# Downloaded zip: drop the "from the internet" mark so Windows does not warn each time.
Get-ChildItem -LiteralPath $root, (Join-Path $root "scripts") -File -ErrorAction SilentlyContinue |
    Where-Object { $_.Extension -in ".bat", ".ps1", ".exe" } | Unblock-File -ErrorAction SilentlyContinue

function Stop-WithMessage([string]$msg) {
    Write-Host ""
    Write-Host $msg -ForegroundColor Red
    $f = Write-ErrorLog $msg
    Write-Host "Đã ghi vào: $f" -ForegroundColor DarkGray
    try { Read-Host "Bấm Enter để đóng" } catch { }
    exit 9
}

# --- first run on a new PC: offer to install the AI programs (and Rust for a
# source copy without the program). Nothing is asked when one is there. ---
# (PDF2PDF_THU: the release build's own check that this script starts; asks nothing.)
if (-not $env:PDF2PDF_THU) {
    & powershell -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot "cai-dat.ps1")
    if ($LASTEXITCODE -ne 0) { $null = Write-ErrorLog "cai-dat.ps1 dừng với mã $LASTEXITCODE" }
}
$env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" +
    [Environment]::GetEnvironmentVariable("Path", "User") + ";" + (Join-Path $env:USERPROFILE ".local\bin") + ";" + (Join-Path $env:USERPROFILE ".cargo\bin")

# --- program: build when missing or older than the source ---
$exe = Join-Path $root "target\release\pdf2pdf.exe"
# Downloaded release: the program sits next to DICH-SACH.bat, no source, nothing to build.
$packaged = Join-Path $root "pdf2pdf.exe"
$stale = -not (Test-Path $exe)
$source = Test-Path -LiteralPath (Join-Path $root "crates")
if (-not $source) {
    if (-not (Test-Path -LiteralPath $packaged)) {
        Stop-WithMessage "Không thấy pdf2pdf.exe cạnh DICH-SACH.bat. Giải nén TOÀN BỘ file zip ra một thư mục rồi mở lại; nếu vẫn thiếu, phần mềm diệt virus có thể đã xóa nó."
    }
    $exe = $packaged
    $stale = $false
}
if ($source -and -not $stale) {
    $built = (Get-Item $exe).LastWriteTime
    $newer = Get-ChildItem -Path (Join-Path $root "crates"), (Join-Path $root "cau-hinh.mau.toml") -Recurse -File -Include *.rs, *.toml |
        Where-Object { $_.LastWriteTime -gt $built } | Select-Object -First 1
    $stale = $null -ne $newer
}
if ($stale) {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        if (-not (Test-Path $exe)) { Stop-WithMessage "Chưa có chương trình và máy chưa cài Rust. Tải bản dựng sẵn (trang Releases) hoặc xem HUONG-DAN-NHANH.md, Bước 1." }
    } else {
        Write-Host "Đang dựng chương trình (lần đầu mất vài phút)..." -ForegroundColor Yellow
        & cargo build --release
        if ($LASTEXITCODE -ne 0) { Stop-WithMessage "Dựng chương trình bị lỗi (xem chữ đỏ ở trên)." }
    }
}

# The program must start at all (blocked by antivirus, damaged download…).
$said = & $exe --version
if ($LASTEXITCODE -ne 0) { Stop-WithMessage ("Chương trình không khởi động được (mã 0x{0:X8}). Giải nén lại file zip, hoặc cho phép pdf2pdf.exe trong phần mềm diệt virus." -f $LASTEXITCODE) }
$version = "$said" -replace "^pdf2pdf ", ""
if ($env:PDF2PDF_THU) { Write-Host "OK: bản $version"; exit 0 }

# --- what was dragged onto the .bat (nothing = the project opened last time) ---
$only = @()
if ($Nguon -ne "" -and -not (Test-Path -LiteralPath $Nguon)) { Stop-WithMessage "Không thấy: $Nguon" }
# A translated PDF dragged in (X.vi.pdf, X.vi.DO-DANG.pdf, X.vi.trang-3-4.pdf):
# work on its source book X.pdf. Saved translations are reused, only the
# missing passages go to the AI, then the PDF is built again.
if ($Nguon -ne "" -and -not (Get-Item -LiteralPath $Nguon).PSIsContainer) {
    $name = (Get-Item -LiteralPath $Nguon).Name
    $orig = $null
    if ($name -match '^(?<stem>.+?)\.[a-z]{2,3}(\.trang-[0-9,\-]+)?(\.DO-DANG)?\.(?<ext>pdf|docx|pptx|epub|html|htm|xhtml|srt|vtt|txt|md)$') {
        $stem = $Matches.stem
        $ext = $Matches.ext
        $here = Split-Path -Parent (Resolve-Path -LiteralPath $Nguon).Path
        $cands = @($here, (Split-Path -Parent $here), (Join-Path $root "sach")) | Select-Object -Unique
        foreach ($d in $cands) {
            $f = Join-Path $d "$stem.$ext"
            if (Test-Path -LiteralPath $f) { $orig = $f; break }
        }
        $surely = ((Split-Path -Leaf $here) -eq "da-dich") -or ($name -match '\.(DO-DANG|trang-[0-9,\-]+)\.[a-z]+$')
        if (-not $orig -and $surely) {
            Write-Host "Đây là bản đã dịch: $name" -ForegroundColor Yellow
            $orig = (Read-Host "Không thấy file gốc $stem.$ext — dán đường dẫn file gốc (Enter = thoát)").Trim('"', ' ')
            if ($orig -eq "" -or -not (Test-Path -LiteralPath $orig)) { Stop-WithMessage "Cần file gốc để dịch tiếp." }
        }
    }
    if ($orig) {
        Write-Host ""
        Write-Host "Bản đã dịch: $name" -ForegroundColor Cyan
        Write-Host "Sách gốc:    $orig" -ForegroundColor Cyan
        Write-Host "→ Giữ mọi đoạn đã dịch, chỉ gửi AI các đoạn còn thiếu, rồi dựng lại bản dịch." -ForegroundColor Cyan
        $Nguon = $orig
    }
    $Nguon = (Resolve-Path -LiteralPath $Nguon).Path
    $only = @("--tep", $Nguon)
}

# Written by the program next to DICH-SACH.bat after every run.
$lastRun = Join-Path $root "lan-chay-cuoi.json"

function Invoke-Run([string[]]$extra) {
    Write-Host ""
    & $exe du-an chay @extra | Out-Host
    return $LASTEXITCODE
}

function Get-LastRun {
    if (-not (Test-Path $lastRun)) { return $null }
    try { return (Get-Content $lastRun -Raw -Encoding UTF8 | ConvertFrom-Json) } catch { return $null }
}

# Run again / build only the books given (project ids + book keys).
function Get-Again($books, [string[]]$first) {
    $extra = @() + $first
    foreach ($id in @($books | ForEach-Object { $_.du_an } | Where-Object { $_ } | Select-Object -Unique)) { $extra += $id }
    foreach ($b in $books) { if ($b.khoa) { $extra += @("--tep", $b.khoa) } }
    return $extra
}

function Show-Stats($r) {
    if (-not $r) { Write-Host "Chưa có thống kê." -ForegroundColor Yellow; return }
    $t = [TimeSpan]::FromSeconds([double]$r.giay)
    Write-Host ""
    Write-Host ("Lần chạy: {0} giờ {1:00} phút {2:00} giây · ≈ {3:N2} USD quy đổi" -f [int][math]::Floor($t.TotalHours), $t.Minutes, $t.Seconds, [double]$r.tong_usd) -ForegroundColor Cyan
    foreach ($b in $r.sach) {
        $bt = [TimeSpan]::FromSeconds([double]$b.giay)
        Write-Host ("  {0} — {1} · {2} giờ {3:00} phút {4:00} giây · {5} trang · {6} đoạn (mới {7}, thiếu {8}) · {9} lần gọi AI · token vào {10:N0} / ra {11:N0}" -f `
            $b.ten, $b.trang_thai, [int][math]::Floor($bt.TotalHours), $bt.Minutes, $bt.Seconds, $b.trang, $b.doan, $b.doan_dich_moi, $b.doan_con_thieu, `
            $b.ai.goi, ([double]$b.ai.token_vao + [double]$b.ai.cache_doc + [double]$b.ai.cache_ghi), [double]$b.ai.token_ra)
    }
}

# --- settings screen (mouse / arrow keys), then the run, then the menu; again.
# Called at script level, never captured: the screen needs the real console.
$target = $Nguon
while ($true) {
    while ($true) {
        if ($target -ne "") { & $exe giao-dien $target } else { & $exe giao-dien }
        $ui = $LASTEXITCODE
        if ($ui -eq 0) { break }
        if ($ui -eq 3) { exit 0 }
        Write-Host ""
        $f = Write-ErrorLog "Màn hình cài đặt dừng với mã $ui"
        Write-Host "Màn hình cài đặt bị lỗi (xem dòng đỏ ở trên; đã ghi vào $f)." -ForegroundColor Red
        $a = (Read-Host "Enter = mở lại · q = thoát").Trim().ToLower()
        if ($a -eq "q") { exit 0 }
    }
    # Later rounds: the project open in the screen (remembered by the program).
    $target = ""

    $code = Invoke-Run $only
    $only = @()
    $back = $false
    while (-not $back) {
        $r = Get-LastRun
        $books = if ($r) { @($r.sach) } else { @() }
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
            Write-Host "  Nếu AI báo 'hết hạn mức': chọn r (hoặc bật 'Chờ hạn mức hồi' ở tab 3 để máy tự chờ). Xem giờ hồi: h." -ForegroundColor DarkYellow
        }
        Write-Host ""
        Write-Host "  Enter = mở thư mục sách đã dịch"
        if ($bad.Count -gt 0 -or $code -ne 0) {
            Write-Host "  r     = CHẠY LẠI: dịch tiếp phần còn thiếu (giữ nguyên phần đã dịch)" -ForegroundColor Cyan
            Write-Host "  d     = dựng bản dở dang (đoạn chưa dịch giữ nguyên chữ gốc, file có .DO-DANG trong tên)"
            Write-Host "  n     = mở nhật ký của sách chưa xong (nhat-ky.jsonl)"
        }
        Write-Host "  t     = BẢNG TỪ: sửa thuật ngữ rồi cập nhật các sách vừa dịch (không gọi AI)" -ForegroundColor Cyan
        Write-Host "  s     = về màn hình cài đặt (dự án khác, thêm sách, chọn sách…)" -ForegroundColor Cyan
        Write-Host "  x     = xem lại thống kê lần chạy vừa rồi"
        Write-Host "  h     = xem hạn mức Claude / Codex (đã dùng bao nhiêu %, mấy giờ hồi)"
        Write-Host "  q     = thoát"
        $a = (Read-Host "Chọn").Trim().ToLower()
        switch ($a) {
            "" {
                $dirs = @()
                if ($r) { $dirs = @($r.du_an | ForEach-Object { $_.da_dich } | Where-Object { $_ -and (Test-Path $_) }) }
                if ($dirs.Count -eq 0) { Write-Host "Chưa có thư mục bản dịch." -ForegroundColor Yellow }
                foreach ($d in $dirs) { Start-Process explorer.exe $d }
            }
            "q" { exit 0 }
            "s" { $back = $true }
            "h" { & $exe han-muc | Out-Host }
            "x" { Show-Stats $r }
            "t" {
                $ids = if ($r) { @($r.du_an | ForEach-Object { $_.id }) } else { @() }
                # No pipe here: Notepad would hold it open and the menu would wait for Notepad to close.
                & $exe du-an cap-nhat --mo @ids
                if ($LASTEXITCODE -eq 0) {
                    $e = (Read-Host "Sửa CỘT 1 rồi LƯU file; xong quay lại đây. Enter = cập nhật sách · b = bỏ").Trim().ToLower()
                    if ($e -ne "b") { & $exe du-an cap-nhat @ids | Out-Host }
                }
            }
            "r" {
                $extra = if ($bad.Count -gt 0) { Get-Again $bad @() } elseif ($r) { @($r.du_an | ForEach-Object { $_.id }) } else { @() }
                $code = Invoke-Run $extra
            }
            "d" {
                $null = Invoke-Run (Get-Again $bad @("--chi-dung"))
                $r2 = Get-LastRun
                if ($r2) { foreach ($d in @($r2.du_an | ForEach-Object { $_.da_dich } | Where-Object { $_ -and (Test-Path $_) })) { Start-Process explorer.exe $d } }
            }
            "n" {
                foreach ($b in $bad) {
                    if ($b.nhat_ky -and (Test-Path $b.nhat_ky)) { Start-Process notepad.exe $b.nhat_ky }
                    else { Write-Host "Không có nhật ký của $($b.ten)$(if ($b.loi) { ': ' + $b.loi })" -ForegroundColor Yellow }
                }
            }
            default { Write-Host "Không hiểu lựa chọn '$a'." -ForegroundColor Red }
        }
    }
}
