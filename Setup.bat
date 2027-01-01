@echo off
setlocal
cd /d "%~dp0" || exit /b 1
set "PATH=%CD%;%LOCALAPPDATA%\Microsoft\WinGet\Links;%PATH%"
if not exist ReuzOverlay.exe goto incomplete
if not exist PresentMon.exe if exist "%ProgramFiles%\NVIDIA Corporation\FrameViewSDK\bin\PresentMon_x64.exe" copy /y "%ProgramFiles%\NVIDIA Corporation\FrameViewSDK\bin\PresentMon_x64.exe" PresentMon.exe
if not exist PresentMon.exe echo PresentMon optional - FPS unavailable.
where.exe ffmpeg.exe >nul 2>&1 && goto verify
if /i "%~1"=="--check" goto missing
echo Installing FFmpeg via WinGet...
winget.exe install --id Gyan.FFmpeg -e --source winget --scope user
where.exe ffmpeg.exe >nul 2>&1 || goto missing
:verify
ffmpeg.exe -hide_banner -filters 2>nul | findstr /i "ddagrab" >nul || goto missing
ffmpeg.exe -hide_banner -encoders 2>nul | findstr /i "h264_nvenc" >nul || goto missing
echo FFmpeg supports ddagrab and NVENC.
if /i "%~1"=="--check" exit /b 0
start "" ReuzOverlay.exe
exit /b 0
:incomplete
echo Missing ReuzOverlay.exe.
goto failed
:missing
echo FFmpeg with ddagrab and h264_nvenc is required for replay.
echo Place ffmpeg.exe next to Setup.bat or use Start.bat without replay.
:failed
if /i not "%~1"=="--check" pause
exit /b 1

