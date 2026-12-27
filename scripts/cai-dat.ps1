# PDF2PDF Translator: install what a new PC lacks — the AI programs (Claude Code,
# Codex CLI, Gemini CLI, llama.cpp for an AI on this PC), Node.js for Codex /
# Gemini, Git for Windows for Claude Code, and Rust for a source copy.
# Run by DICH-SACH.bat on a PC without any AI program, and by the settings
# screen (tab "Mở nhanh" → "Cài / cập nhật công cụ AI") with -Hoi.
param([switch]$Hoi)

$ErrorActionPreference = "Continue"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
$skipFile = Join-Path $root ".bo-qua-cai-dat"

function Update-PathNow {
    $env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" +
        [Environment]::GetEnvironmentVariable("Path", "User") + ";" + (Join-Path $env:USERPROFILE ".local\bin")
}
function Test-Tool([string]$name) { [bool](Get-Command $name -ErrorAction SilentlyContinue) }
function Test-Claude {
    (Test-Tool "claude") -or (Test-Path (Join-Path $env:USERPROFILE ".local\bin\claude.exe"))
}
function Test-Codex {
    (Test-Tool "codex") -or (Test-Path (Join-Path $env:LOCALAPPDATA "Programs\OpenAI\Codex\bin\codex.exe"))
}
function Test-Llama {
    (Test-Tool "llama-server") -or (Test-Path (Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Links\llama-server.exe"))
}
function Write-State([string]$what, [bool]$ok, [string]$note = "") {
    $tag = if ($ok) { "[có]   " } else { "[CHƯA] " }
    $color = if ($ok) { "Green" } else { "Yellow" }
    Write-Host ("  {0}{1}{2}" -f $tag, $what, $note) -ForegroundColor $color
}

# Node.js (npm) for Codex / Gemini: winget when the PC has it, else the website.
function Install-Node {
    if (Test-Tool "npm") { return $true }
    if (Test-Tool "winget") {
        Write-Host "Đang cài Node.js (winget)... Windows có thể hỏi quyền: bấm Có / Yes." -ForegroundColor Cyan
        winget install -e --id OpenJS.NodeJS.LTS --accept-source-agreements --accept-package-agreements
        Update-PathNow
        if (Test-Tool "npm") { return $true }
    }
    Write-Host "Chưa cài được Node.js tự động. Trang tải sẽ mở ra: tải bản LTS, bấm cài, rồi chạy lại." -ForegroundColor Red
    Start-Process "https://nodejs.org"
    return $false
}

# Git for Windows: Claude Code on Windows needs its Git Bash.
function Install-Git {
    if (Test-Tool "git") { return }
    if (Test-Tool "winget") {
        Write-Host "Đang cài Git for Windows (Claude Code cần trên Windows)..." -ForegroundColor Cyan
        winget install -e --id Git.Git --accept-source-agreements --accept-package-agreements
        Update-PathNow
    } else {
        Write-Host "Claude Code cần Git for Windows: trang tải mở ra, tải và bấm cài (cứ Next)." -ForegroundColor Yellow
        Start-Process "https://git-scm.com/download/win"
    }
    Write-State "Git for Windows" (Test-Tool "git")
}

function Install-Llama {
    Write-Host ""
    if (-not (Test-Tool "winget")) {
        Write-Host "Máy không có winget: trang tải llama.cpp mở ra — tải bản Windows (…-bin-win-…zip), giải nén, thêm thư mục vào PATH." -ForegroundColor Yellow
        Start-Process "https://github.com/ggml-org/llama.cpp/releases"
        return
    }
    Write-Host "Đang cài llama.cpp (winget)..." -ForegroundColor Cyan
    winget install -e --id ggml.llamacpp --accept-source-agreements --accept-package-agreements
    Update-PathNow
    if (-not (Test-Llama)) {
        winget install llama.cpp --accept-source-agreements --accept-package-agreements
        Update-PathNow
    }
    Write-State "llama.cpp" (Test-Llama)
    Write-Host "  Tiếp theo: tab 1 Tài khoản AI → + Thêm → llama.cpp trên máy. Lần dịch đầu tự tải model (vài GB)." -ForegroundColor Green
    Write-Host "  Máy cần RAM trống: gemma-3-4b ≈ 4 GB, 12b ≈ 9 GB, 27b ≈ 18 GB (card đồ họa NVIDIA thì nhanh hơn nhiều)." -ForegroundColor DarkGray
}

function Install-Claude {
    Write-Host ""
    Install-Git
    Write-Host "Đang cài Claude Code (trình cài chính thức claude.ai/install.ps1)..." -ForegroundColor Cyan
    try { Invoke-RestMethod https://claude.ai/install.ps1 | Invoke-Expression } catch { Write-Host "  lỗi: $_" -ForegroundColor Red }
    Update-PathNow
    if (-not (Test-Claude) -and (Test-Tool "npm")) {
        Write-Host "Thử cách khác: npm i -g @anthropic-ai/claude-code" -ForegroundColor Cyan
        npm i -g @anthropic-ai/claude-code
        Update-PathNow
    }
    Write-State "Claude Code" (Test-Claude)
}

function Install-Npm([string]$what, [string]$pkg, [scriptblock]$check) {
    Write-Host ""
    if (-not (Install-Node)) { return }
    Write-Host "Đang cài $what (npm i -g $pkg)..." -ForegroundColor Cyan
    npm i -g $pkg
    Update-PathNow
    Write-State $what (& $check)
}

Update-PathNow
$source = (Test-Path (Join-Path $root "crates")) -and -not (Test-Path (Join-Path $root "pdf2pdf.exe"))
$needRust = $source -and -not (Test-Path (Join-Path $root "target\release\pdf2pdf.exe")) -and -not (Test-Tool "cargo")
$have = @{ claude = (Test-Claude); codex = (Test-Codex); gemini = (Test-Tool "gemini") }
$anyAi = $have.claude -or $have.codex -or $have.gemini -or (Test-Llama)

if (-not $Hoi -and $anyAi -and -not $needRust) { exit 0 }
if (-not $Hoi -and -not $needRust -and (Test-Path $skipFile)) { exit 0 }

Write-Host ""
Write-Host "=== CÀI CÔNG CỤ CHO MÁY NÀY ===" -ForegroundColor Cyan
Write-State "Claude Code  (gói Claude Pro/Max — khuyên dùng)" $have.claude
Write-State "Codex CLI    (tài khoản ChatGPT)" $have.codex
Write-State "Gemini CLI   (tài khoản Google)" $have.gemini
Write-State "llama.cpp    (AI chạy ngay trên máy, miễn phí, không cần mạng)" (Test-Llama)
Write-State "Node.js      (cần cho Codex / Gemini)" (Test-Tool "npm")
Write-State "Git          (Claude Code cần trên Windows)" (Test-Tool "git")
Write-State "winget       (trình cài của Windows)" (Test-Tool "winget")
if ($source) { Write-State "Rust         (dựng chương trình từ mã nguồn)" (Test-Tool "cargo") }
Write-Host ""

if ($needRust) {
    Write-Host "Bản mã nguồn chưa có chương trình và máy chưa có Rust để dựng." -ForegroundColor Yellow
    Write-Host "(Dễ hơn: tải bản dựng sẵn ở trang Releases trên GitHub — không cần Rust.)" -ForegroundColor DarkYellow
    $a = (Read-Host "Cài Rust + bộ dựng C++ của Microsoft (vài GB, mất 10–30 phút)? (c = có, Enter = không)").Trim().ToLower()
    if ($a -eq "c" -and (Test-Tool "winget")) {
        winget install -e --id Microsoft.VisualStudio.2022.BuildTools --accept-source-agreements --accept-package-agreements `
            --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
        winget install -e --id Rustlang.Rustup --accept-source-agreements --accept-package-agreements
        Update-PathNow
        $env:Path += ";" + (Join-Path $env:USERPROFILE ".cargo\bin")
        Write-State "Rust" (Test-Tool "cargo")
    } elseif ($a -eq "c") {
        Write-Host "Máy không có winget: trang tải Rust mở ra, tải rustup-init.exe, bấm cài, cứ Enter." -ForegroundColor Yellow
        Start-Process "https://rustup.rs"
    }
}

Write-Host "Cài AI nào? (gõ số, nhiều cái thì cách nhau dấu phẩy, ví dụ 1,2)"
Write-Host "  1 = Claude Code     2 = Codex CLI     3 = Gemini CLI     4 = llama.cpp (AI trên máy)"
Write-Host "  Enter = $(if ($have.claude) { 'không cài thêm' } else { '1 (Claude Code)' })     0 = bỏ qua, không hỏi lại"
$pick = (Read-Host "Chọn").Trim()
if ($pick -eq "" -and -not $have.claude) { $pick = "1" }
if ($pick -eq "0") {
    Set-Content -Path $skipFile -Value "Xóa file này để DICH-SACH.bat hỏi cài công cụ AI lần nữa." -Encoding utf8
    exit 0
}
foreach ($n in ($pick -split '[,; ]+' | Where-Object { $_ -match '^[1234]$' })) {
    switch ($n) {
        "1" { Install-Claude }
        "2" { Install-Npm "Codex CLI" "@openai/codex" { Test-Codex } }
        "3" { Install-Npm "Gemini CLI" "@google/gemini-cli" { Test-Tool "gemini" } }
        "4" { Install-Llama }
    }
}

Write-Host ""
Write-Host "Xong phần cài. Bước tiếp: ĐĂNG NHẬP tài khoản AI trong màn hình cài đặt" -ForegroundColor Green
Write-Host "(tab 1 Tài khoản AI → chọn tài khoản → Đăng nhập (l)). Mỗi tài khoản chỉ đăng nhập một lần." -ForegroundColor Green
if ($Hoi) { Write-Host "Đóng cửa sổ này khi xong (màn hình cài đặt vẫn mở ở cửa sổ kia)." -ForegroundColor DarkGray }
exit 0
