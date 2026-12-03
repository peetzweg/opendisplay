#!/bin/zsh
# Removes the "iPad (OpenDisplay)" audio device. Run this yourself: it needs your admin password.
set -euo pipefail

DEST="/Library/Audio/Plug-Ins/HAL/OpenDisplayAudio.driver"

echo "Removing $DEST (asks for your admin password)."
sudo rm -rf "$DEST"

echo "Restarting Core Audio. All Mac sound pauses for a few seconds, then resumes on its own."
sudo killall coreaudiod || true
sleep 3
echo "Done. Pick your usual output in System Settings > Sound if macOS did not switch back."
