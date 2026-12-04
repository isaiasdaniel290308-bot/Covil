@echo off
REM Compila o Covil no Windows. Precisa do Rust (https://rustup.rs) + Visual Studio Build Tools (C++).
set "CARGO_EXE=cargo"
if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
    set "CARGO_EXE=%USERPROFILE%\.cargo\bin\cargo.exe"
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
)
"%CARGO_EXE%" --version >nul 2>nul || (echo Instale o Rust primeiro: https://rustup.rs & pause & exit /b 1)
"%CARGO_EXE%" build --release || (pause & exit /b 1)
copy /Y target\release\covil.exe Covil.exe >nul
echo.
echo Pronto! O arquivo Covil.exe esta nesta pasta.
pause
