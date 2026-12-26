@echo off
setlocal EnableExtensions
rem Build the OpenLocalServer frontend, desktop executable, and installer.
rem Usage: build-installer.bat [full|inno]  (no arg = ask).
rem Handles: tool checks, stale deps, running-app locks (retry), version
rem parsing, staging, optional Inno Setup (v6/v7), artifact verification.

set "ROOT=%~dp0..\"
rem The shipped app is OLS: the staged exe, and therefore the process name the
rem user sees in Task Manager, is OLS.exe. The cargo bin stays `openlocalserver`
rem (docs/BRAND.md 4.3), so a dev build out of target\ still runs as
rem openlocalserver.exe -- LEGACY_EXE covers that and the pre-rename install.
set "APPNAME=OLS"
set "LEGACY_EXE=Open Local Server"
set "CARGO_BIN=openlocalserver"
set "HELPER_BIN=ols-helper"
set "MCP_BIN=ols-mcp"
set "VM_PKG=ols-version-manager"
set "VM_BIN=ols-vm"
rem The command line. It ships with the app: the Explorer right-click menu is
rem written to run it, and shell_menu.rs find_cli only looks beside the app or on
rem PATH -- so an install without it has no working menu at all.
rem Two names, and they are not the same thing: CLI_PKG is what cargo is asked for
rem (the package, which matches its directory), CLI_BIN is what people type (the
rem binary). They differ because the package name is a repository detail and the
rem command name is the product -- `olsc`, not `ols`, because the app ships as
rem OLS.exe and Windows does not tell two file names apart by case.
set "CLI_PKG=ols-cli"
set "CLI_BIN=olsc"
set "UI=%ROOT%ui"
set "TARGET=%ROOT%target\release"
set "EXE=%TARGET%\%CARGO_BIN%.exe"
set "HELPER_EXE=%TARGET%\%HELPER_BIN%.exe"
set "MCP_EXE=%TARGET%\%MCP_BIN%.exe"
set "CLI_EXE=%TARGET%\%CLI_BIN%.exe"
set "VM_EXE=%TARGET%\%VM_BIN%.exe"
set "DISTROOT=%ROOT%release"
rem The CPU limiter for Settings > Resources (§129). Vendored, not built: see
rem vendor\cpulimit\README.md for provenance. It is hash-checked on every build
rem and installed next to the app, so a default install needs no configuration.
set "CPULIMIT_SRC=%ROOT%vendor\cpulimit\cpulimit.exe"
set "CPULIMIT_SHA=A54EACA4BD1BCCDCBAA69E31BFFE0EEDC2019E9EFCDE7BDE06F31542B7746DA3"
rem Adminer is vendored so fresh installs (including offline) ship ready to use.
rem Users can still update to newer Adminer releases on demand from Runtimes.
set "ADMINER_SRC=%ROOT%vendor\adminer\adminer.php"
set "ADMINER_VER_SRC=%ROOT%vendor\adminer\version.txt"
set "ADMINER_SHA=97C850D110C9B3207CCDEA5F83C6314F2E4FAACFF2607E9D9D143AC89A826B70"

rem The whole build runs under that same cpulimit, capped by OLS_CPU_LIMIT (percent, 1-100,
rem default 60). Set OLS_CPU_LIMIT=off (or 0) to build without a cap. The script starts itself
rem again under the limiter once (OLS_CPU_LIMITED stops a loop), after the pinned hash of the
rem vendored cpulimit.exe is checked.
if not defined OLS_CPU_LIMIT set "OLS_CPU_LIMIT=60"
if defined OLS_CPU_LIMITED goto :cpu_ok
if /i "%OLS_CPU_LIMIT%"=="off" goto :cpu_ok
if "%OLS_CPU_LIMIT%"=="0" goto :cpu_ok
call :hash_matches "%CPULIMIT_SRC%" || goto :fail
set "OLS_CPU_LIMITED=1"
echo Building at %OLS_CPU_LIMIT%%% CPU. Set OLS_CPU_LIMIT=off to remove the cap.
"%CPULIMIT_SRC%" %OLS_CPU_LIMIT% cmd.exe /c ""%~f0" %*"
exit /b %ERRORLEVEL%
:cpu_ok

for /f "tokens=2 delims==" %%v in ('findstr /b /c:"version = " "%ROOT%Cargo.toml"') do if not defined VERSION set "VERSION=%%~v"
rem Strip spaces/quotes (tokens=2 leaves a leading space, breaking %%~v).
set "VERSION=%VERSION: =%"
set "VERSION=%VERSION:"=%"
if not defined VERSION set "VERSION=0.0.1"

rem Every version builds into release\<version>\ so a build never overwrites
rem the artifacts of another one. upload-release.bat reads the same folder.
rem The staged paths are set HERE, not with the other paths above: batch expands
rem %DIST% when the line runs, so a STAGED set before VERSION is known would
rem capture a literal %DIST%.
set "DIST=%DISTROOT%\%VERSION%"
set "STAGED=%DIST%\%APPNAME%.exe"
set "STAGED_HELPER=%DIST%\%HELPER_BIN%.exe"
set "STAGED_CLI=%DIST%\%CLI_BIN%.exe"
set "STAGED_MCP=%DIST%\%MCP_BIN%.exe"
set "STAGED_VM=%DIST%\%VM_BIN%.exe"
set "STAGED_CPULIMIT=%DIST%\cpulimit.exe"
set "STAGED_ADMINER=%DIST%\adminer.php"
set "STAGED_ADMINER_VER=%DIST%\adminer-version.txt"


echo.
echo === %APPNAME% %VERSION% ===
echo.

rem Usage: build-installer.bat [full|inno]  (no arg = ask).
rem full = rebuild UI + exes + installer. inno = skip the rebuild,
rem stage the prebuilt target\release exes and compile the installer only.
set "MODE=%~1"
if "%MODE%"=="" call :ask_mode || goto :fail
if /i "%MODE%"=="1" set "MODE=full"
if /i "%MODE%"=="2" set "MODE=inno"
if /i "%MODE%"=="full" goto :mode_ok
if /i "%MODE%"=="inno" goto :mode_ok
echo Unknown mode "%MODE%". Use full or inno.
goto :fail

:mode_ok
if /i "%MODE%"=="inno" goto :inno_only


echo [0/5] Checking tools...
where cargo >nul 2>nul
if errorlevel 1 (
  echo [x] Problem: cargo not found. Cause: Rust toolchain missing.
  echo     Fix: install Rust from https://rustup.rs and run this again.
  goto :fail
)
where node >nul 2>nul
if errorlevel 1 (
  echo [x] Problem: node not found. Cause: Node.js missing.
  echo     Fix: install Node.js LTS from https://nodejs.org and run this again.
  goto :fail
)
if not exist "%UI%\package.json" (
  echo [x] Problem: ui\package.json missing. Cause: wrong working copy.
  echo     Fix: run from a full repo checkout.
  goto :fail
)
rem Refuse to build over a running app: Windows locks the exe, and the
rem staging copy below would silently (or loudly) fail. The same lock is why
rem the in-app update has to close the app first (installer\open-local-server.iss
rem CloseApplications, and updater::install_update exits after it spawns the
rem installer) -- so an install that reports success and leaves the old
rem version on disk means the app was never closed, not that the update was
rem skipped.
call :app_running
if not errorlevel 1 (
  echo [x] Problem: the app is running - check the system tray.
  echo     Fix: right-click the tray icon, Quit, then run this again.
  goto :fail
)
echo       tools ok (cargo, node).


rem Cap the build at half the CPU threads so the PC stays usable.
set /a JOBS=%NUMBER_OF_PROCESSORS% / 2
if %JOBS% LSS 1 set JOBS=1
rem CI sets BUILD_JOBS to use every core of its build machine.
if defined BUILD_JOBS set JOBS=%BUILD_JOBS%


rem Cargo never deletes old build output, so target\ only grows
rem (it reached 146 GB once). Wipe it when it passes the limit;
rem the next build is then a full ~10-15 minute rebuild. Set
rem CACHE_LIMIT_GB beforehand to change the limit.
if not defined CACHE_LIMIT_GB set CACHE_LIMIT_GB=80
set "CACHE_GB=0"
for /f %%s in ('powershell -NoProfile -Command "if (Test-Path '%TARGET%\..') { [int]((Get-ChildItem '%TARGET%\..' -Recurse -Force -File -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum / 1GB) } else { 0 }"') do set "CACHE_GB=%%s"
echo       Rust build cache: %CACHE_GB% GB (limit %CACHE_LIMIT_GB% GB)
if %CACHE_GB% GTR %CACHE_LIMIT_GB% (
  echo       Over the limit - cleaning it, this build starts from scratch...
  pushd "%ROOT%"
  cargo clean
  popd
)


echo [1/5] Building frontend...
rem Always install: no-op (~1s) when up to date, fixes stale node_modules.
pushd "%UI%"
call npm.cmd install
set "NPM_ERR=%ERRORLEVEL%"
if not "%NPM_ERR%"=="0" (
  popd
  echo [x] Problem: npm install failed. Cause: see npm output above.
  echo     Fix: delete ui\node_modules and run this again.
  goto :fail
)
call npm.cmd run build
set "BUILD_ERR=%ERRORLEVEL%"
popd
if not "%BUILD_ERR%"=="0" (
  echo [x] Problem: frontend build failed. Cause: see tsc/vite output above.
  echo     Fix: fix the reported error and run this again.
  goto :fail
)
if not exist "%UI%\dist\index.html" (
  echo [x] Problem: ui\dist\index.html missing after build.
  echo     Fix: delete ui\dist and run this again.
  goto :fail
)

echo [2/5] Building release executables (%JOBS% build jobs)...
rem Update trust baked into every build: the PUBLIC key is safe to ship.
rem A pre-set OLS_UPDATE_PUBKEY in the environment always wins.
if not defined OLS_UPDATE_PUBKEY set "OLS_UPDATE_PUBKEY=RWQTa5rn3AFu8SRjdSvz7VsUi/pRNNdk2FPuCbmgSZMV+veJMB9XCiys"
pushd "%ROOT%"
cargo build -p %CARGO_BIN% -p %HELPER_BIN% -p %MCP_BIN% -p %CLI_PKG% -p %VM_PKG% --release --jobs %JOBS%
set "BUILD_ERR=%ERRORLEVEL%"
popd
if not "%BUILD_ERR%"=="0" (
  echo [x] Problem: cargo build failed. Cause: see rustc output above.
  echo     Fix: fix the reported error and run this again.
  goto :fail
)
if not exist "%EXE%" (
  echo [x] Problem: %CARGO_BIN%.exe missing from target\release after build.
  echo     Fix: run cargo build -p %CARGO_BIN% --release manually to see why.
  goto :fail
)
if not exist "%HELPER_EXE%" (
  echo [x] Problem: %HELPER_BIN%.exe missing from target\release after build.
  echo     Fix: run cargo build -p %HELPER_BIN% --release manually to see why.
  goto :fail
)
if not exist "%MCP_EXE%" (
  echo [x] Problem: %MCP_BIN%.exe missing from target\release after build.
  echo     Fix: run cargo build -p %MCP_BIN% --release manually to see why.
  goto :fail
)
if not exist "%CLI_EXE%" (
  echo [x] Problem: %CLI_BIN%.exe missing from target\release after build. The
  echo           installer ships it and the Explorer right-click menu runs it.
  echo     Fix: run cargo build -p %CLI_PKG% --release manually to see why.
  goto :fail
)
if not exist "%VM_EXE%" (
  echo [x] Problem: %VM_BIN%.exe missing from target\release after build.
  echo     Fix: run cargo build -p %VM_PKG% --release manually to see why.
  goto :fail
)

echo       Embedding icons into executables...
pushd "%ROOT%"
if not exist "node_modules\rcedit" (
  call npm.cmd install
  if errorlevel 1 (
    popd
    echo [x] Problem: npm install failed while preparing rcedit for icon embedding.
    goto :fail
  )
)
node "scripts\build-installer\embed-icons-release.js"
set "EMBED_ERR=%ERRORLEVEL%"
popd
if not "%EMBED_ERR%"=="0" (
  echo [!] Warning: icon embedding failed, executables will have default icons.
)

if not exist "%DIST%" mkdir "%DIST%"
rem Copy with retries: antivirus or a just-exited app can hold the file briefly.
call :copy_retry "%EXE%" "%STAGED%" || goto :fail
call :copy_retry "%HELPER_EXE%" "%STAGED_HELPER%" || goto :fail
call :copy_retry "%CLI_EXE%" "%STAGED_CLI%" || goto :fail
call :copy_retry "%MCP_EXE%" "%STAGED_MCP%" || goto :fail
call :copy_retry "%VM_EXE%" "%STAGED_VM%" || goto :fail
call :stage_cpulimit || goto :fail
call :stage_adminer || goto :fail
for %%d in ("%TARGET%\*.dll") do if exist "%%~d" (
  call :copy_retry "%%~d" "%DIST%\%%~nxd" || goto :fail
)
echo       portable exe: "%STAGED%"

echo [3/5] Looking for Inno Setup...
set "ISCC="
for %%p in ("%ProgramFiles%\Inno Setup 7\ISCC.exe" "%ProgramFiles(x86)%\Inno Setup 7\ISCC.exe" "%ProgramFiles%\Inno Setup 6\ISCC.exe" "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" "%LocalAppData%\Programs\Inno Setup 7\ISCC.exe") do (
  if not defined ISCC if exist "%%~p" set "ISCC=%%~p"
)
if not defined ISCC for /f "delims=" %%p in ('where iscc 2^>nul') do if not defined ISCC set "ISCC=%%p"
if not defined ISCC (
  echo [!] Inno Setup not found, so no setup file was made.
  echo     Install it from https://jrsoftware.org/isdl.php and run this again.
  echo     The portable executable is still available in "%DIST%".
  goto :verify
)


set "ADMINER_VERSION="
if exist "%ADMINER_VER_SRC%" set /p "ADMINER_VERSION="<"%ADMINER_VER_SRC%"
if not defined ADMINER_VERSION set "ADMINER_VERSION=6.3.4"
echo [4/5] Creating installer...
"%ISCC%" /Q "/DAppVersion=%VERSION%" "/DAdminerVersion=%ADMINER_VERSION%" "/DSourceExe=%STAGED%" "/DLibDir=%DIST%" "/DOutputDir=%DIST%" "%ROOT%installer\open-local-server.iss"
if errorlevel 1 (
  echo [x] Problem: Inno Setup failed. Cause: see ISCC output above.
  echo     Fix: fix the reported error and run this again.
  goto :fail
)

:verify
echo [5/5] Verifying artifacts...
set "VERIFY_FAIL="
if not exist "%STAGED%" (
  echo [x] Missing "%STAGED%"
  set "VERIFY_FAIL=1"
)
if not exist "%STAGED_HELPER%" (
  echo [x] Missing "%STAGED_HELPER%"
  set "VERIFY_FAIL=1"
)
if not exist "%STAGED_CLI%" (
  echo [x] Missing "%STAGED_CLI%" - CLI executable required for command line and shell integration.
  set "VERIFY_FAIL=1"
)
if not exist "%STAGED_MCP%" (
  echo [x] Missing "%STAGED_MCP%" - MCP server required for AI control.
  set "VERIFY_FAIL=1"
)
if not exist "%STAGED_VM%" (
  echo [x] Missing "%STAGED_VM%" - Version Manager standalone executable missing.
  set "VERIFY_FAIL=1"
)
rem Flat lines, not a block: %VAR% inside a parenthesised block is expanded when the whole
rem block is parsed, so a value set by a for/f in the same block reads back empty. The
rem staged copy is re-hashed, not just the source, because this is the file that ships.
if not defined VERIFY_FAIL call :hash_matches "%STAGED_CPULIMIT%" || goto :fail
if not defined VERIFY_FAIL call :hash_matches "%STAGED_ADMINER%" "%ADMINER_SHA%" || goto :fail
if not exist "%STAGED_ADMINER_VER%" (
  echo [x] Missing "%STAGED_ADMINER_VER%" - bundled Adminer version marker missing.
  set "VERIFY_FAIL=1"
)
set "SETUP=%DIST%\OLS-%VERSION%-setup.exe"
if defined ISCC (
  if not exist "%SETUP%" (
    echo [x] Missing "%SETUP%" - ISCC ran but produced no setup file.
    set "VERIFY_FAIL=1"
  )
) else (
  echo       no installer - Inno Setup not installed, portable only
)
if defined VERIFY_FAIL goto :fail
echo.
echo       Artifacts:
for %%f in ("%STAGED%" "%STAGED_HELPER%" "%STAGED_CLI%" "%STAGED_CPULIMIT%" "%STAGED_MCP%" "%STAGED_VM%") do echo       %%~nxf - %%~zf bytes
if exist "%SETUP%" for %%f in ("%SETUP%") do echo       %%~nxf - %%~zf bytes
echo.
echo       SHA-256:
for %%f in ("%STAGED%" "%STAGED_HELPER%" "%STAGED_CLI%" "%STAGED_CPULIMIT%" "%STAGED_MCP%" "%STAGED_VM%") do call :show_hash "%%~f"
if exist "%SETUP%" call :show_hash "%SETUP%"
echo.
echo === Done: %APPNAME% %VERSION% ===
echo     Run:      "%STAGED%"
if exist "%SETUP%" echo     Installer: "%SETUP%"
echo     Publish:  scripts\upload-release.bat v%VERSION%
echo.
exit /b 0


rem Inno-only mode: no rebuild. Stage prebuilt exes, compile installer.
:inno_only
echo [inno] Skipping rebuild - staging prebuilt exes...
rem An installer built this way ships whatever is in target\release right now,
rem which is the whole reason a release can look "older than the source":
rem nothing here recompiles. Print what is being staged so a stale build is
rem visible before it ships.
echo       staged from:
for %%f in ("%STAGED%" "%STAGED_HELPER%" "%STAGED_CLI%" "%STAGED_MCP%" "%STAGED_VM%") do echo         %%~nxf  %%~t  %%~zf bytes
echo       (run "full" to rebuild these from the current source)
call :app_running
if not errorlevel 1 (
  echo [x] Problem: the app is running - check the system tray.
  echo     Fix: right-click the tray icon, Quit, then run this again.
  goto :fail
)
rem In inno_only mode ensure icons are embedded in target\release exes before packaging
echo       Embedding icons into executables...
pushd "%ROOT%"
if not exist "node_modules\rcedit" (
  call npm.cmd install
  if errorlevel 1 (
    popd
    echo [x] Problem: npm install failed while preparing rcedit for icon embedding.
    goto :fail
  )
)
node "scripts\build-installer\embed-icons-release.js"
set "EMBED_ERR=%ERRORLEVEL%"
popd
if not "%EMBED_ERR%"=="0" (
  echo [!] Warning: icon embedding failed, executables will have default icons.
)
if not exist "%DIST%" mkdir "%DIST%"
call :copy_retry "%EXE%" "%STAGED%" || goto :fail
call :copy_retry "%HELPER_EXE%" "%STAGED_HELPER%" || goto :fail
call :copy_retry "%CLI_EXE%" "%STAGED_CLI%" || goto :fail
call :copy_retry "%MCP_EXE%" "%STAGED_MCP%" || goto :fail
call :copy_retry "%VM_EXE%" "%STAGED_VM%" || goto :fail
call :stage_cpulimit || goto :fail
call :stage_adminer || goto :fail
for %%d in ("%TARGET%\*.dll") do if exist "%%~d" (
  call :copy_retry "%%~d" "%DIST%\%%~nxd" || goto :fail
)
echo       portable exe: "%STAGED%"
set "ISCC="
for %%p in ("%ProgramFiles%\Inno Setup 7\ISCC.exe" "%ProgramFiles(x86)%\Inno Setup 7\ISCC.exe" "%ProgramFiles%\Inno Setup 6\ISCC.exe" "%ProgramFiles(x86)%\Inno Setup 6\ISCC.exe" "%LocalAppData%\Programs\Inno Setup 7\ISCC.exe") do (
  if not defined ISCC if exist "%%~p" set "ISCC=%%~p"
)
if not defined ISCC for /f "delims=" %%p in ('where iscc 2^>nul') do if not defined ISCC set "ISCC=%%p"
if not defined ISCC (
  echo [!] Inno Setup not found, so no setup file was made.
  echo     Install it from https://jrsoftware.org/isdl.php and run this again.
  echo     The portable executable is still available in "%DIST%".
  goto :verify
)
set "ADMINER_VERSION="
if exist "%ADMINER_VER_SRC%" set /p "ADMINER_VERSION="<"%ADMINER_VER_SRC%"
if not defined ADMINER_VERSION set "ADMINER_VERSION=6.3.4"
echo [inno] Creating installer...
"%ISCC%" /Q "/DAppVersion=%VERSION%" "/DAdminerVersion=%ADMINER_VERSION%" "/DSourceExe=%STAGED%" "/DLibDir=%DIST%" "/DOutputDir=%DIST%" "%ROOT%installer\open-local-server.iss"
if errorlevel 1 (
  echo [x] Problem: Inno Setup failed. Cause: see ISCC output above.
  echo     Fix: fix the reported error and run this again.
  goto :fail
)
goto :verify


rem Prompt for build mode when the first argument is missing.
:ask_mode
echo Select build mode:
echo   1 - full: rebuild UI + exes + installer
echo   2 - inno: installer only from prebuilt exes
set "CHOICE="
set /p "CHOICE=Enter 1 or 2 [1]: "
if "%CHOICE%"=="" set "CHOICE=1"
if "%CHOICE%"=="1" set "MODE=full" & exit /b 0
if "%CHOICE%"=="2" set "MODE=inno" & exit /b 0
if /i "%CHOICE%"=="full" set "MODE=full" & exit /b 0
if /i "%CHOICE%"=="inno" set "MODE=inno" & exit /b 0
echo Invalid choice. & exit /b 1


rem Print SHA-256 via certutil (present on every Windows; Get-FileHash is not).
:show_hash
set "SH_HASH="
for /f "skip=1 delims=" %%h in ('certutil -hashfile "%~1" SHA256 2^>nul') do if not defined SH_HASH set "SH_HASH=%%h"
if defined SH_HASH (echo       %SH_HASH%  %~nx1) else (echo       hash failed for %~nx1)
set "SH_HASH="
exit /b 0


rem Stage the vendored CPU limiter, verifying the pinned hash on the SOURCE before
rem it is copied. The staged copy is re-hashed in :verify, so what ships is checked
rem too. A binary nobody vouched for is a shipped binary with a CVE attached.
:stage_cpulimit
if not exist "%CPULIMIT_SRC%" (
  echo [x] Problem: %CPULIMIT_SRC% is missing.
  echo     Cause: the vendored CPU limiter was deleted or never checked out.
  echo     Fix: restore it per vendor\cpulimit\README.md, which records the source URL and SHA-256.
  exit /b 1
)
call :hash_matches "%CPULIMIT_SRC%" "%CPULIMIT_SHA%" || exit /b 1
call :copy_retry "%CPULIMIT_SRC%" "%STAGED_CPULIMIT%" || exit /b 1
exit /b 0


:stage_adminer
if not exist "%ADMINER_SRC%" (
  echo [x] Problem: %ADMINER_SRC% is missing.
  echo     Cause: the vendored Adminer file was deleted or never checked out.
  echo     Fix: restore it per vendor\adminer\README.md, which records the source URL and SHA-256.
  exit /b 1
)
if not exist "%ADMINER_VER_SRC%" (
  echo [x] Problem: %ADMINER_VER_SRC% is missing.
  echo     Fix: restore vendor\adminer\version.txt per vendor\adminer\README.md.
  exit /b 1
)
call :hash_matches "%ADMINER_SRC%" "%ADMINER_SHA%" || exit /b 1
call :copy_retry "%ADMINER_SRC%" "%STAGED_ADMINER%" || exit /b 1
call :copy_retry "%ADMINER_VER_SRC%" "%STAGED_ADMINER_VER%" || exit /b 1
exit /b 0


rem Fails unless %1's SHA-256 matches %2 (defaults to CPULIMIT_SHA).
:hash_matches
set "HM_PATH=%~1"
set "HM_EXPECT=%~2"
if not defined HM_EXPECT set "HM_EXPECT=%CPULIMIT_SHA%"
set "HM_SHA="
for /f "skip=1 delims=" %%h in ('certutil -hashfile "%HM_PATH%" SHA256 2^>nul') do if not defined HM_SHA set "HM_SHA=%%h"
if /i "%HM_SHA%"=="%HM_EXPECT%" exit /b 0
echo [x] Problem: "%HM_PATH%" does not match the pinned hash.
echo     Expected: %HM_EXPECT%
echo     Got:      %HM_SHA%
echo     Fix: verify the vendored file and update its pinned SHA-256 in this script in the same commit.
exit /b 1


rem True (errorlevel 0) when any copy of the app is running.
rem All three names, not just the shipped one: OLS.exe is what this script
rem stages, but a dev build out of target\ runs as the cargo bin
rem (openlocalserver.exe) and an install made before the rename runs as
rem "Open Local Server.exe". Any of the three holds a lock on the file the
rem staging copy is about to overwrite, and a lock on a name this script
rem never asks about is an install that reports success and changes nothing.
rem :app_running is a subroutine, not inline, because both build modes need
rem the same list and a second copy of it is how the two drift apart.
:app_running
for %%n in ("%APPNAME%.exe" "%LEGACY_EXE%.exe" "%CARGO_BIN%.exe") do (
  tasklist /FI "IMAGENAME eq %%~n" 2>nul | find /I "%%~n" >nul
  if not errorlevel 1 exit /b 0
)
exit /b 1


rem Retry copy: %1 = source, %2 = dest. Survives brief AV locks.
:copy_retry
set "CR_SRC=%~1"
set "CR_DST=%~2"
for /l %%r in (1,1,4) do (
  copy /y "%CR_SRC%" "%CR_DST%" >nul 2>&1
  if not errorlevel 1 exit /b 0
  if "%%r"=="4" (
    echo [x] Problem: could not write "%CR_DST%".
    echo     Cause: file locked - app still running or antivirus hold.
    echo     Fix: quit the app via tray icon, pause AV, run this again.
    exit /b 1
  )
  rem ping wait works headless; timeout.exe needs a console and dies redirected.
  ping -n 4 127.0.0.1 >nul 2>&1
)
exit /b 1


:fail
echo.
exit /b 1
