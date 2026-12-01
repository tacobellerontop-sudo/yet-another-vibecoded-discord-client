@echo off
setlocal
rem Litecord launcher: safe mode, starts without client mods (LITECORD_MODS=0).
rem Starts litecord-devtools.exe / litecord.exe from this folder, or else the
rem installed copy. Quit a running Litecord from the tray first: a second
rem launch only brings the open window back and ignores these settings.
set "LITECORD_SHIM="
set "LITECORD_SHIM_ABSENT="
set "LITECORD_MODS=0"
for %%E in (
  "%~dp0litecord-devtools.exe"
  "%~dp0litecord.exe"
  "%LOCALAPPDATA%\Litecord Devtools\litecord-devtools.exe"
  "%LOCALAPPDATA%\Litecord\litecord.exe"
  "%ProgramFiles%\Litecord Devtools\litecord-devtools.exe"
  "%ProgramFiles%\Litecord\litecord.exe"
) do if exist %%E (
  start "" %%E
  exit /b 0
)
echo Litecord was not found next to this file or in the usual install folders.
pause
exit /b 1
