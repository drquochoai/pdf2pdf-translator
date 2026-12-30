@echo off
rem Double-click: translate the PDFs in the "sach" folder. Drag a folder or a PDF onto this file to use it instead.
if not exist "%~dp0scripts\dich-sach.ps1" goto missing
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\dich-sach.ps1" "%~1"
set "CODE=%ERRORLEVEL%"
if "%CODE%"=="0" exit /b 0
rem 9 = the script explained the error itself and waited for a key.
if "%CODE%"=="9" exit /b 9
>>"%~dp0nhat-ky-loi.txt" echo [%DATE% %TIME%] DICH-SACH.bat: PowerShell dung voi ma %CODE%
echo.
echo LOI: chuong trinh dung bat ngo (ma %CODE%). Xem dong loi o tren.
echo Da ghi vao: %~dp0nhat-ky-loi.txt
pause
exit /b %CODE%

:missing
echo.
echo LOI: khong thay thu muc "scripts" canh file nay.
echo Ban dang mo DICH-SACH.bat ngay trong file zip?
echo Hay bam chuot phai vao file zip, chon "Extract All" (Giai nen tat ca),
echo roi mo DICH-SACH.bat trong thu muc vua giai nen.
pause
exit /b 1
