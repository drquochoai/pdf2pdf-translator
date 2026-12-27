# PDF2PDF Translator: one click (DANG-GITHUB.bat) → next version, commit, tag, push.
# First time: creates the public GitHub repo. GitHub Actions then tests, builds
# the Windows zip and publishes the Release for that tag.
param([string]$Note = "")

[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$repo = "pdf2pdf-translator"
$utf8 = New-Object System.Text.UTF8Encoding $false

function Stop-WithMessage([string]$msg) {
    Write-Host ""
    Write-Host $msg -ForegroundColor Red
    if (-not $env:CI) { Read-Host "Bấm Enter để đóng" }
    exit 1
}
function Invoke-Git { & git @args; if ($LASTEXITCODE -ne 0) { Stop-WithMessage "Lệnh git $($args -join ' ') bị lỗi." } }

if (-not (Get-Command git -ErrorAction SilentlyContinue)) { Stop-WithMessage "Máy chưa cài git (https://git-scm.com)." }
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) { Stop-WithMessage "Máy chưa cài GitHub CLI (https://cli.github.com), rồi chạy: gh auth login" }
& gh auth status *> $null
if ($LASTEXITCODE -ne 0) { Stop-WithMessage "Chưa đăng nhập GitHub. Mở PowerShell, chạy: gh auth login" }

Invoke-Git branch -M main

# --- next version: whole numbers 1, 2, 3… (tag vN, Cargo "N.0.0"): highest so far + 1 ---
$cargo = Get-Content Cargo.toml -Raw
$cur = [regex]::Match($cargo, '(?ms)\[workspace\.package\].*?^version = "([^"]+)"').Groups[1].Value
$top = 0
foreach ($t in (& git tag --list "v*")) {
    $m = [regex]::Match($t, '^v(\d+)')
    if ($m.Success -and $t -notmatch '^v0\.') { $top = [Math]::Max($top, [int]$m.Groups[1].Value) }
}
$n = $top + 1
$next = "$n.0.0"

# --- anything to publish? ---
Invoke-Git add -A
$changed = & git diff --cached --name-only
$hasHead = $true
& git rev-parse --verify HEAD *> $null
if ($LASTEXITCODE -ne 0) { $hasHead = $false }
if ($hasHead -and -not $changed) {
    Write-Host "Không có thay đổi nào mới, không cần đăng." -ForegroundColor Yellow
    if (-not $env:CI) { Read-Host "Bấm Enter để đóng" }
    exit 0
} else {
    # Never publish a book, a key or a work folder, whatever .gitignore says.
    $bad = $changed | Where-Object { $_ -match '(\.pdf$|\.env$|khoa-api|credentials|^work|^sach/|settings\.local\.json)' }
    if ($bad) { Invoke-Git reset -q; Stop-WithMessage "Dừng: các file này không được đăng lên mạng:`n$($bad -join "`n")" }

    if ($next -ne $cur) {
        $cargo = [regex]::Replace($cargo, '(?ms)(\[workspace\.package\].*?^version = ")[^"]+(")', "`${1}$next`${2}")
        [IO.File]::WriteAllText((Join-Path $root "Cargo.toml"), $cargo, $utf8)
        $lock = Get-Content Cargo.lock -Raw
        $lock = [regex]::Replace($lock, '(name = "(?:pdf2pdf|odt-base)"\r?\nversion = ")[^"]+(")', "`${1}$next`${2}")
        [IO.File]::WriteAllText((Join-Path $root "Cargo.lock"), $lock, $utf8)
        Invoke-Git add Cargo.toml Cargo.lock
    }
    $msg = "Phiên bản $n"
    if ($Note) { $msg = "$msg`n`n$Note" }
    Invoke-Git commit -q -m $msg
}

$tag = "v$n"
& git rev-parse -q --verify "refs/tags/$tag" *> $null
if ($LASTEXITCODE -ne 0) { Invoke-Git tag $tag }

# --- first time: create the public repo ---
& git remote get-url origin *> $null
if ($LASTEXITCODE -ne 0) {
    Write-Host "Tạo repo GitHub $repo (công khai)..." -ForegroundColor Yellow
    & gh repo create $repo --public --source . --remote origin `
        --description "Translate a whole PDF book into any language, same layout — PDF in, PDF out. Uses Claude Code / Codex / Gemini CLI."
    if ($LASTEXITCODE -ne 0) { Stop-WithMessage "Không tạo được repo trên GitHub." }
    & gh repo edit --add-topic pdf,pdf-translator,translation,book-translation,ai,llm,claude,codex,gemini,rust *> $null
}

Write-Host "Đẩy lên GitHub ($tag)..." -ForegroundColor Yellow
Invoke-Git push -u origin main
Invoke-Git push origin $tag

$url = (& gh repo view --json url -q .url)
Write-Host ""
Write-Host "Xong: $url" -ForegroundColor Green
Write-Host "GitHub đang dựng bản $tag (khoảng 10 phút), rồi tự đăng ở: $url/releases" -ForegroundColor Green
if (-not $env:CI -and -not $Note) { Start-Process "$url/actions"; Read-Host "Bấm Enter để đóng" }
