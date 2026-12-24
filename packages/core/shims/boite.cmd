@echo off
rem The `boite` CLI of an installed Boite: the core beside this file answers it. That is the runtime, which runs the
rem bundle in `core`, or one program without any.
setlocal
set boite_bundle=
if exist "%~dp0core\main.js" set boite_bundle="%~dp0core\main.js"
"%~dp0boite-core.exe" %boite_bundle% cli %*
