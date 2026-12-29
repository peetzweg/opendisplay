#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
d="$work/LinkTest.app/Contents/MacOS"
mkdir -p "$d"
cat > "$d/TouchBridge" <<'SH'
#!/bin/bash
test "$1" = 123 || exit 1
echo ready
cat > "$(dirname "$0")/frames"
SH
chmod +x "$d/TouchBridge"
xcrun swiftc -sdk "$(xcrun --sdk macosx --show-sdk-path)" -parse-as-library LinkTest.swift ../../Mac/NativeTouchLink.swift -o "$d/LinkTest"
"$d/LinkTest"
python3 - "$d/frames" <<'PY'
import json,sys
frames=[json.loads(l) for l in open(sys.argv[1])]
assert [[p['phase'] for p in f] for f in frames]==[['down'],['held'],['up'],['down','down']]
assert frames[1][0]['x']==0.3 and frames[3][1]['slot']==1
print('Link verified: orphan move and duplicate release ignored, 3 single frames and 1 double frame')
PY
xcrun swiftc -sdk "$(xcrun --sdk macosx --show-sdk-path)" -parse-as-library \
    TapRouterTest.swift ../../Mac/TapRouter.swift ../../Shared/TouchContact.swift -o "$work/TapRouterTest"
"$work/TapRouterTest"
