@echo off
rem One click: next version, commit, push to GitHub (creates the repo the first time).
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\dang-github.ps1"
