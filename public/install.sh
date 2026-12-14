#!/bin/sh
# Installs od-sender, the OpenDisplay Linux sender, from the latest release:
#
#   curl -fsSL https://opendisplay.app/install.sh | sh
#
# Options go to the tarball's install.sh after `sh -s --`:
#
#   curl -fsSL https://opendisplay.app/install.sh | sudo sh -s -- --system
#   curl -fsSL https://opendisplay.app/install.sh | sh -s -- --uninstall
#
# It downloads the tarball for this machine (x86_64 or aarch64), checks it
# against the release's SHA-256 file and runs the install.sh inside it, which
# puts od-sender in ~/.local/bin with its desktop entry and systemd user unit.
# Nothing else is changed. Source: public/install.sh in
# https://github.com/peetzweg/opendisplay
set -eu

if [ "$(uname -s)" != Linux ]; then
  echo "od-sender runs on Linux. For a Mac, see https://opendisplay.app/#download" >&2
  exit 1
fi

arch=$(uname -m)
case "$arch" in
  x86_64 | aarch64) ;;
  arm64) arch=aarch64 ;;
  *)
    echo "error: there is no od-sender build for $arch, only x86_64 and aarch64." >&2
    echo "Build it from source: https://opendisplay.app/docs/linux/install/#from-source" >&2
    exit 1
    ;;
esac

name="od-sender-$arch-unknown-linux-gnu"
url="https://github.com/peetzweg/opendisplay/releases/latest/download/$name.tar.gz"

fetch() {
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL -o "$2" "$1"
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$2" "$1"
  else
    echo "error: needs curl or wget" >&2
    exit 1
  fi
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'exit 130' INT TERM

echo "Downloading $name.tar.gz"
fetch "$url" "$tmp/$name.tar.gz"
fetch "$url.sha256" "$tmp/$name.tar.gz.sha256"
if ! (cd "$tmp" && sha256sum -c "$name.tar.gz.sha256" >/dev/null); then
  echo "error: the download does not match its SHA-256; nothing was installed" >&2
  exit 1
fi
tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
"$tmp/$name/install.sh" "$@"
