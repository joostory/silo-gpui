#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="Silo"
BUNDLE_ID="dev.joostory.silo-gpui"
DIST_DIR="$ROOT_DIR/dist"
APP_DIR="$DIST_DIR/${APP_NAME}.app"
CONTENTS_DIR="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS_DIR/MacOS"
RESOURCES_DIR="$CONTENTS_DIR/Resources"

cd "$ROOT_DIR"

echo "==> Building release binary..."
cargo build --release --offline

echo "==> Creating ${APP_NAME}.app bundle..."
rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$RESOURCES_DIR"

cp "$ROOT_DIR/target/release/silo-gpui" "$MACOS_DIR/silo-gpui"
chmod +x "$MACOS_DIR/silo-gpui"

# Generate a crisp macOS .icns icon for Silo directly (PNG-in-ICNS format)
python3 - "$RESOURCES_DIR/AppIcon.icns" <<'PY'
import struct, zlib, sys

out_icns = sys.argv[1]

def make_png(size):
    w = h = size
    rows = []
    cx = cy = size / 2.0
    for y in range(h):
        row = bytearray([0])
        for x in range(w):
            dx = max(abs(x + 0.5 - cx) - size * 0.30, 0.0)
            dy = max(abs(y + 0.5 - cy) - size * 0.30, 0.0)
            dist = (dx * dx + dy * dy) ** 0.5
            corner_r = size * 0.14
            if dist > corner_r:
                row.extend((0, 0, 0, 0))
                continue

            alpha = 255
            if dist > corner_r - 1.5:
                alpha = int(max(0.0, min(1.0, (corner_r - dist) / 1.5)) * 255)

            t = y / max(h - 1, 1)
            r = int(32 * (1 - t) + 16 * t)
            g = int(42 * (1 - t) + 23 * t)
            b = int(60 * (1 - t) + 42 * t)

            nx = (x + 0.5) / size
            ny = (y + 0.5) / size
            if 0.22 <= nx <= 0.42 and 0.28 <= ny <= 0.72:
                r, g, b = 10, 132, 255
            elif 0.46 <= nx <= 0.78 and 0.28 <= ny <= 0.72:
                if (0.33 <= ny <= 0.39) or (0.47 <= ny <= 0.53) or (0.61 <= ny <= 0.67):
                    r, g, b = 226, 232, 240
                else:
                    r, g, b = 51, 65, 85

            row.extend((r, g, b, alpha))
        rows.append(bytes(row))

    raw = b"".join(rows)
    def chunk(tag, data):
        return struct.pack("!I", len(data)) + tag + data + struct.pack("!I", zlib.crc32(tag + data) & 0xffffffff)

    ihdr = struct.pack("!IIBBBBB", w, h, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")

# Standard macOS ICNS PNG OSTypes
entries = [
    (b"icp4", 16),
    (b"icp5", 32),
    (b"icp6", 64),
    (b"ic07", 128),
    (b"ic08", 256),
    (b"ic09", 512),
    (b"ic10", 1024),
    (b"ic11", 32),
    (b"ic12", 64),
    (b"ic13", 256),
    (b"ic14", 512),
]

cache = {}
body = bytearray()
for ostype, sz in entries:
    if sz not in cache:
        cache[sz] = make_png(sz)
    png = cache[sz]
    body.extend(ostype)
    body.extend(struct.pack("!I", 8 + len(png)))
    body.extend(png)

with open(out_icns, "wb") as f:
    f.write(b"icns")
    f.write(struct.pack("!I", 8 + len(body)))
    f.write(body)
PY

cat > "$CONTENTS_DIR/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleDisplayName</key>
    <string>${APP_NAME}</string>
    <key>CFBundleIdentifier</key>
    <string>${BUNDLE_ID}</string>
    <key>CFBundleVersion</key>
    <string>0.1.0</string>
    <key>CFBundleShortVersionString</key>
    <string>0.1.0</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleExecutable</key>
    <string>silo-gpui</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.utilities</string>
</dict>
</plist>
EOF

echo "==> Ad-hoc code signing ${APP_NAME}.app..."
codesign --force --deep --sign - "$APP_DIR"

if [[ "${1:-}" == "--install" ]]; then
    echo "==> Installing ${APP_NAME}.app to ~/Applications/..."
    mkdir -p "$HOME/Applications"
    rm -rf "$HOME/Applications/${APP_NAME}.app"
    cp -R "$APP_DIR" "$HOME/Applications/${APP_NAME}.app"

    echo "==> Installing CLI binary to ~/.local/bin/silo-gpui..."
    mkdir -p "$HOME/.local/bin"
    cp "$ROOT_DIR/target/release/silo-gpui" "$HOME/.local/bin/silo-gpui"
    chmod +x "$HOME/.local/bin/silo-gpui"

    echo "==> Installed!"
    echo "    App: ~/Applications/${APP_NAME}.app (searchable in Spotlight)"
    echo "    CLI: ~/.local/bin/silo-gpui"
    echo "    (Optional) Link default 'silo' command:"
    echo "    ln -sf ~/.local/bin/silo-gpui ~/.local/bin/silo"
else
    echo "==> Done: $APP_DIR"
    echo "    Run with --install to install to ~/Applications and ~/.local/bin:"
    echo "    ./scripts/bundle-app.sh --install"
fi
