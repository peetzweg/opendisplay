#!/bin/zsh
# Installs the "iPad (OpenDisplay)" audio device. Run this yourself: it needs your admin password.
set -euo pipefail

HERE="${0:A:h}"
REPO="${HERE:h:h}"
BUNDLE="$REPO/build-audio-driver/OpenDisplayAudio.driver"
DEST="/Library/Audio/Plug-Ins/HAL/OpenDisplayAudio.driver"

if [[ ! -d "$BUNDLE" ]]; then
    echo "Building the driver first..."
    "$HERE/build.sh"
fi

echo "Installing to $DEST (asks for your admin password)."
sudo rm -rf "$DEST"
sudo cp -R "$BUNDLE" "$DEST"

echo
echo "Restarting Core Audio. All Mac sound pauses for a few seconds, then resumes on its own."
sudo killall coreaudiod || true
sleep 5

echo
echo "Checking that macOS sees the device:"
if system_profiler SPAudioDataType | grep -A3 "iPad (OpenDisplay)"; then
    echo
    echo "Installed. Choose it in System Settings > Sound > Output (or Option-click the menu-bar volume icon)."
else
    echo
    echo "The device did not show up yet. Wait a few seconds and run:"
    echo "  system_profiler SPAudioDataType | grep -A3 \"iPad (OpenDisplay)\""
    echo "If sound is broken, run $HERE/uninstall.sh"
    exit 1
fi
