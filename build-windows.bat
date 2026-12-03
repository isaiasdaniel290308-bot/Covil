@echo off
REM Compila o Covil no Windows. Precisa do Rust: https://rustup.rs (aceite as opcoes padrao).
where cargo >nul 2>nul || (echo Instale o Rust primeiro: https://rustup.rs & pause & exit /b 1)
cargo build --release || (pause & exit /b 1)
copy /Y target\release\covil.exe Covil.exe >nul
echo.
echo Pronto! O arquivo Covil.exe esta nesta pasta.
pause
