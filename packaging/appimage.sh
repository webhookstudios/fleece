#!/usr/bin/env bash
# Wrap a built .deb as an AppImage.   Usage: packaging/appimage.sh <file.deb> <out-dir>
# Needs dpkg-deb and mksquashfs. RUNTIME may point at a type2-runtime already on disk.
# System libraries the .deb depends on (FFmpeg, libmpv, WebKit) are not bundled.
set -euo pipefail
deb=$(readlink -f "$1"); outdir=$(readlink -f "$2")
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
app="$work/AppDir"
dpkg-deb -x "$deb" "$app"

desktop=$(find "$app/usr/share/applications" -name '*.desktop' | head -1)
[ -n "$desktop" ] || { echo "no .desktop file in $deb" >&2; exit 1; }
cp "$desktop" "$app/"
bin=$(sed -n 's/^Exec=\([^ ]*\).*/\1/p' "$desktop" | head -1); bin=${bin##*/}
[ -e "$app/usr/bin/$bin" ] || { echo "no usr/bin/$bin in $deb" >&2; exit 1; }

icon=$(sed -n 's/^Icon=//p' "$desktop" | head -1)
src=$(find "$app/usr/share/icons" -name "$icon.svg" | head -1)
[ -n "$src" ] || src=$(find "$app/usr/share/icons" -name "$icon.png" | sort -V | tail -1)
[ -n "$src" ] || { echo "no icon $icon in $deb" >&2; exit 1; }
cp "$src" "$app/"
ln -s "$(basename "$src")" "$app/.DirIcon"

cat > "$app/AppRun" <<RUN
#!/bin/sh
here=\$(dirname "\$(readlink -f "\$0")")
export XDG_DATA_DIRS="\$here/usr/share:\${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "\$here/usr/bin/$bin" "\$@"
RUN
chmod 755 "$app/AppRun"

runtime=${RUNTIME:-}
if [ -z "$runtime" ]; then
  runtime="$work/runtime"
  curl -fsSL -o "$runtime" https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
  echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  $runtime" | sha256sum -c - >/dev/null
fi
name=$(sed -n 's/^Name=//p' "$desktop" | head -1)
version=$(dpkg-deb -f "$deb" Version); version=${version%-[0-9]}
out="$outdir/${name// /-}-$version-linux-x86_64.AppImage"
mksquashfs "$app" "$work/fs" -root-owned -noappend -comp zstd -quiet -no-progress
cat "$runtime" "$work/fs" > "$out"
chmod 755 "$out"
echo "wrote $out"
