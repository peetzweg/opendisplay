@echo off
title OpenDisplay (log) - close this window to stop
"%~dp0od-sender.exe" run --wait --stay --log
pause
