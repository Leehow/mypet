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

# Copy crisp single-frame DaFeiYu PNG sprites + 100-expression catalog + multi-skin packs (DeepSeek / Grok / Claude)
mkdir -p "$APP_DIR/Contents/Resources/Sprites/expressions" "$APP_DIR/Contents/Resources/Sprites/skins"
cp "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/"*.png "$APP_DIR/Contents/Resources/Sprites/"
if [[ -f "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/expressions.json" ]]; then
  cp "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/expressions.json" "$APP_DIR/Contents/Resources/Sprites/"
fi
if [[ -d "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/expressions" ]]; then
  cp "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/expressions/"*.png "$APP_DIR/Contents/Resources/Sprites/expressions/" 2>/dev/null || true
fi
for skin in grok kimi doubao minimax glm claude chatgpt gemini qwen; do
  if [[ -d "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/skins/$skin" ]]; then
    mkdir -p "$APP_DIR/Contents/Resources/Sprites/skins/$skin"
    cp "$ROOT_DIR/macos-shell/Sources/CyberPetShell/Resources/Sprites/skins/$skin/"*.png "$APP_DIR/Contents/Resources/Sprites/skins/$skin/" 2>/dev/null || true
  fi
done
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
    <key>NSSpeechRecognitionUsageDescription</key>
    <string>一起看视频/听歌时，大肥鱼用 macOS 端侧语音识别把正在播放的台词转成文字（只在本机处理，不上传）。</string>
    <key>NSAppleEventsUsageDescription</key>
    <string>大肥鱼在你明确请求桌面协助时，通过 macOS 自动化 (CUA) 安全操作窗口与应用（高危操作会先弹出签字单，且鼠标一动即避让）。</string>
</dict>
</plist>
EOF

# Prefer stable local self-signed identity ("DaFeiYu Dev") so macOS TCC permissions
# (Accessibility / Screen Recording / Automation) persist across future rebuilds!
SIGN_IDENTITY="${DAFEIYU_SIGN_IDENTITY:-}"
if [[ -z "$SIGN_IDENTITY" ]]; then
  if security find-identity -p codesigning 2>/dev/null | grep -q '"DaFeiYu Dev"'; then
    SIGN_IDENTITY="DaFeiYu Dev"
  else
    SIGN_IDENTITY="-"
  fi
fi
echo "==> Signing $APP_DIR with identity: $SIGN_IDENTITY..."
codesign --force --deep --sign "$SIGN_IDENTITY" "$APP_DIR"
codesign --verify --deep --strict "$APP_DIR"

# Sync to /Applications/大肥鱼.app when --install is passed or /Applications/大肥鱼.app already exists
INSTALL_APP="/Applications/大肥鱼.app"
if [[ "${1:-}" == "--install" || -d "$INSTALL_APP" ]]; then
  echo "==> Syncing signed bundle to $INSTALL_APP..."
  rm -rf "$INSTALL_APP"
  ditto "$APP_DIR" "$INSTALL_APP"
  codesign --verify --deep --strict "$INSTALL_APP"
  echo "✅ Installed/Updated: $INSTALL_APP"
fi

echo ""
echo "✅ Packaged standalone macOS app: $APP_DIR"
echo "👉 Double-click it in Finder or launch directly with:"
if [[ -d "$INSTALL_APP" ]]; then
  echo "   open \"$INSTALL_APP\""
else
  echo "   open \"$APP_DIR\""
fi
