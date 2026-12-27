@echo off
setlocal
if not defined MAIDESIGN_FURNITURE set "MAIDESIGN_FURNITURE=%~dp0immersive_furniture\cache"
if "%~1"=="" (
  "%~dp0maidesign.exe" dot --help
  exit /b
)
"%~dp0maidesign.exe" dot %* --svoxel "%~dp0svoxel.exe"
exit /b %errorlevel%
