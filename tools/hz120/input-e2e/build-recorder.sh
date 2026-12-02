#!/bin/sh
# Builds the input recorder. Idempotent; exits non-zero on failure.
set -eu
cd "$(dirname "$0")"
swiftc -O -swift-version 5 -parse-as-library -framework AppKit -o recorder recorder.swift
echo "built $(pwd)/recorder"
