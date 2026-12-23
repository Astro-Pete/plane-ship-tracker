#!/bin/bash
# Rebuilds the icon files from assets/icon.svg. Only needed after changing the SVG. Needs a Mac.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/icon.iconset"
draw() { # <pixels> <file>
  osascript -l JavaScript - "$PWD/assets/icon.svg" "$1" "$2" <<'JS' >/dev/null
ObjC.import('AppKit');
function run([source, pixels, target]) {
  const size = Number(pixels), image = $.NSImage.alloc.initWithContentsOfFile(source);
  const bitmap = $.NSBitmapImageRep.alloc.initWithBitmapDataPlanesPixelsWidePixelsHighBitsPerSampleSamplesPerPixelHasAlphaIsPlanarColorSpaceNameBytesPerRowBitsPerPixel(
    null, size, size, 8, 4, true, false, $.NSDeviceRGBColorSpace, 0, 0);
  $.NSGraphicsContext.setCurrentContext($.NSGraphicsContext.graphicsContextWithBitmapImageRep(bitmap));
  image.drawInRect($.NSMakeRect(0, 0, size, size));
  bitmap.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $()).writeToFileAtomically(target, true);
}
JS
}
for size in 16 32 128 256 512; do
  draw $size "$work/icon.iconset/icon_${size}x${size}.png"
  draw $((size * 2)) "$work/icon.iconset/icon_${size}x${size}@2x.png"
done
iconutil -c icns "$work/icon.iconset" -o assets/icon.icns
draw 2048 assets/icon-2048.png # For the user guide.
draw 256 assets/icon-256.png   # For Linux and the web page.
# Windows: PNG images behind a small index.
for size in 16 24 32 48 64 128 256; do draw $size "$work/$size.png"; done
python3 -I - "$work" <<'PY'
import struct, sys
sizes = [16, 24, 32, 48, 64, 128, 256]
images = [open(f"{sys.argv[1]}/{s}.png", "rb").read() for s in sizes]
offset = 6 + 16 * len(sizes)
index = struct.pack("<HHH", 0, 1, len(sizes))
for size, data in zip(sizes, images):
    index += struct.pack("<BBBBHHII", size % 256, size % 256, 0, 0, 1, 32, len(data), offset)
    offset += len(data)
open("assets/icon.ico", "wb").write(index + b"".join(images))
PY
