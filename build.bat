@echo off
setlocal EnableExtensions
cd /d "%~dp0"

title fastgmad - Windows build
echo.
echo ==========================================
echo        fastgmad - Windows x64 build
echo ==========================================
echo.

where cargo >nul 2>nul
if errorlevel 1 (
    echo [ERROR] Rust / Cargo was not found.
    echo Install the Rust toolchain from https://rustup.rs/ and run build.bat again.
    echo.
    pause
    exit /b 1
)

where rustc >nul 2>nul
if errorlevel 1 (
    echo [ERROR] rustc was not found. Reinstall the stable Rust toolchain.
    pause
    exit /b 1
)

for /f "tokens=2 delims= " %%H in ('rustc -vV ^| findstr /b "host:"') do set "RUST_HOST=%%H"
echo Rust target: %RUST_HOST%
echo.

if not exist "steam_api_sdk\redistributable_bin\win64\steam_api64.dll" (
    echo [ERROR] Steam API DLL is missing:
    echo         steam_api_sdk\redistributable_bin\win64\steam_api64.dll
    pause
    exit /b 1
)

if not exist "steam_api_sdk\redistributable_bin\win64\steam_api64.lib" (
    echo [ERROR] Steam API import library is missing:
    echo         steam_api_sdk\redistributable_bin\win64\steam_api64.lib
    pause
    exit /b 1
)

if /I not "%RUST_HOST:~0,6%"=="x86_64" (
    echo [ERROR] This project package includes the 64-bit Steam API.
    echo Install the x86_64 Windows Rust target/toolchain and run the script again.
    pause
    exit /b 1
)

if not exist "dist" mkdir "dist"
if errorlevel 1 goto :error

echo [1/2] Building fastgmad.exe...
set "RUSTFLAGS="
cargo build --release --package fastgmad-bin --bin fastgmad
if errorlevel 1 goto :error

echo.
echo [2/2] Building Workshop publishing DLL...
set "RUSTFLAGS=-Ctarget-feature=+crt-static"
cargo build --release --package fastgmad-publish --features binary
if errorlevel 1 goto :error
set "RUSTFLAGS="

if not exist "target\release\fastgmad.exe" (
    echo [ERROR] fastgmad.exe was not produced.
    goto :error
)
if not exist "target\release\fastgmad_publish.dll" (
    echo [ERROR] fastgmad_publish.dll was not produced.
    goto :error
)

copy /y "target\release\fastgmad.exe" "dist\fastgmad.exe" >nul
if errorlevel 1 goto :error
copy /y "target\release\fastgmad_publish.dll" "dist\fastgmad_publish.dll" >nul
if errorlevel 1 goto :error
copy /y "steam_api_sdk\redistributable_bin\win64\steam_api64.dll" "dist\steam_api64.dll" >nul
if errorlevel 1 goto :error
copy /y "README.md" "dist\README.md" >nul

if exist "fastgmad_windows.zip" del /q "fastgmad_windows.zip"
powershell -NoProfile -ExecutionPolicy Bypass -Command "Compress-Archive -Path 'dist\*' -DestinationPath 'fastgmad_windows.zip' -Force"
if errorlevel 1 goto :error

echo.
echo ==========================================
echo BUILD SUCCESSFUL
echo ==========================================
echo Executable: %CD%\dist\fastgmad.exe
echo Package:    %CD%\fastgmad_windows.zip
echo.
echo You can run fastgmad.exe directly or drag a .gma / legacy .bin file onto it.
echo.
pause
exit /b 0

:error
set "BUILD_ERROR=%ERRORLEVEL%"
if "%BUILD_ERROR%"=="0" set "BUILD_ERROR=1"
echo.
echo [ERROR] Build failed. Exit code: %BUILD_ERROR%
echo Check the first error message above.
echo.
pause
exit /b %BUILD_ERROR%
