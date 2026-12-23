@echo off
rem Double-click: translate the PDFs in the "sach" folder. Drag a folder or a PDF onto this file to use it instead.
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\dich-sach.ps1" "%~1"
