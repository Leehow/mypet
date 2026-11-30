#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_DIR="$ROOT_DIR/macos-shell/CyberPet.app"

echo "==> Building release CyberPetShell..."
(cd "$ROOT_DIR/macos-shell" && swift build -c release)

echo "==> Packaging $APP_DIR..."
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources"

cp "$ROOT_DIR/macos-shell/.build/release/CyberPetShell" "$APP_DIR/Contents/MacOS/CyberPetShell"

cat > "$APP_DIR/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>
    <string>CyberPetShell</string>
    <key>CFBundleIdentifier</key>
    <string>dev.cyberpet.shell</string>
    <key>CFBundleName</key>
    <string>Cyber-Pet</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSScreenCaptureUsageDescription</key>
    <string>Cyber-Pet uses on-demand ScreenCaptureKit and local ANE Vision OCR for L1/L2 desktop awareness (strictly blocked on password/banking apps).</string>
</dict>
</plist>
EOF

echo "Packaged app bundle at: $APP_DIR"
echo "You can launch it with: open \"$APP_DIR\""
