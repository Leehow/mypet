#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
APP_DIR="$ROOT_DIR/大肥鱼.app"

echo "==> 1/4 Building Rust kernel binaries (pet-stem + pet-kernel + petctl)..."
(cd "$ROOT_DIR/kernel" && cargo build --release --bin pet-stem --bin pet-kernel --bin petctl)

echo "==> 2/4 Building macOS SwiftUI shell (release)..."
(cd "$ROOT_DIR/macos-shell" && swift build -c release)

echo "==> 3/4 Building macOS App Icon (.icns) from 大肥鱼 sprite..."
ICONSET_DIR="$(mktemp -d /tmp/dafeiyu.iconset.XXXXXX)/AppIcon.iconset"
mkdir -p "$ICONSET_DIR"
SRC_ICON="$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/active_happy_3.png"
for sz in 16 32 64 128 256 512; do
  sips -z "$sz" "$sz" "$SRC_ICON" --out "$ICONSET_DIR/icon_${sz}x${sz}.png" >/dev/null 2>&1 || true
  sz2=$((sz * 2))
  if [[ "$sz2" -le 1024 ]]; then
    sips -z "$sz2" "$sz2" "$SRC_ICON" --out "$ICONSET_DIR/icon_${sz}x${sz}@2x.png" >/dev/null 2>&1 || true
  fi
done

echo "==> 4/4 Assembling standalone bundle: $APP_DIR..."
rm -rf "$APP_DIR"
mkdir -p "$APP_DIR/Contents/MacOS" "$APP_DIR/Contents/Resources/Sprites"

# Copy SwiftUI shell + bundled Rust brainstem, kernel & CLI
cp "$ROOT_DIR/macos-shell/.build/release/CyberPetShell" "$APP_DIR/Contents/MacOS/CyberPetShell"
cp "$ROOT_DIR/kernel/target/release/pet-stem" "$APP_DIR/Contents/MacOS/pet-stem"
cp "$ROOT_DIR/kernel/target/release/pet-kernel" "$APP_DIR/Contents/MacOS/pet-kernel"
cp "$ROOT_DIR/kernel/target/release/petctl" "$APP_DIR/Contents/MacOS/petctl"

# Copy all DaFeiYu smooth 16fps APNG animations, fallback PNG frames & generator tools
cp "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/"*.apng "$APP_DIR/Contents/Resources/Sprites/" 2>/dev/null || true
cp "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/"*.png "$APP_DIR/Contents/Resources/Sprites/"
cp "$ROOT_DIR/scripts/generate-dafeiyu-sprites.sh" "$APP_DIR/Contents/Resources/generate-dafeiyu-sprites.sh"
cp "$ROOT_DIR/scripts/generate-dafeiyu-video.sh" "$APP_DIR/Contents/Resources/generate-dafeiyu-video.sh"
cp "$ROOT_DIR/scripts/process_sprites.py" "$APP_DIR/Contents/Resources/process_sprites.py"
cp "$ROOT_DIR/scripts/video_to_anim.py" "$APP_DIR/Contents/Resources/video_to_anim.py"
cp "$ROOT_DIR/assets/reference_dafeiyu.jpg" "$APP_DIR/Contents/Resources/reference_dafeiyu.jpg"
chmod +x "$APP_DIR/Contents/Resources/generate-dafeiyu-sprites.sh" "$APP_DIR/Contents/Resources/generate-dafeiyu-video.sh" "$APP_DIR/Contents/Resources/process_sprites.py" "$APP_DIR/Contents/Resources/video_to_anim.py"

iconutil -c icns "$ICONSET_DIR" -o "$APP_DIR/Contents/Resources/AppIcon.icns" >/dev/null 2>&1 || true
rm -rf "$(dirname "$ICONSET_DIR")"

cat > "$APP_DIR/Contents/Info.plist" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>
    <string>CyberPetShell</string>
    <key>CFBundleIdentifier</key>
    <string>dev.cyberpet.dafeiyu</string>
    <key>CFBundleName</key>
    <string>大肥鱼</string>
    <key>CFBundleDisplayName</key>
    <string>大肥鱼</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleVersion</key>
    <string>0.2.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.2.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSScreenCaptureUsageDescription</key>
    <string>大肥鱼使用按需 ScreenCaptureKit 与端侧 Vision OCR 感知桌面状态（密码管理器与网银页面自动隐私遮蔽）。</string>
</dict>
</plist>
EOF

# Ad-hoc codesign so macOS Gatekeeper / Accessibility permissions bind smoothly
codesign --force --deep --sign - "$APP_DIR" >/dev/null 2>&1 || true

echo ""
echo "✅ Packaged standalone macOS app: $APP_DIR"
echo "👉 Double-click it in Finder or launch directly with:"
echo "   open \"$APP_DIR\""
