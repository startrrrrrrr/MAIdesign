@echo off
setlocal
if not defined MAIDESIGN_FURNITURE set "MAIDESIGN_FURNITURE=%~dp0immersive_furniture\cache"
if /i "%~1"=="library" goto library
if /i "%~1"=="pair" goto library
if "%~1"=="" (
  "%~dp0maidesign.exe" dot --help
  exit /b
)
"%~dp0maidesign.exe" dot %* --svoxel "%~dp0svoxel.exe"
exit /b %errorlevel%
:library
"%~dp0maidesign.exe" %*
exit /b %errorlevel%
