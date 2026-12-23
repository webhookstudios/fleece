#!/bin/sh
# Builds dist/fleece_<version>_<arch>.deb from a release build. Needs cargo and dpkg-deb.
#
#   /usr/bin/fleece              the program (one file; fonts, icons and highlighting are built in)
#   /usr/share/applications/     the menu entry
#   /usr/share/icons/hicolor/    the app icon
#
# The package is named 'fleece', like Fleece 1.x, so installing it upgrades 1.x. It keeps
# the same chats and settings files.
set -e

ROOT="$(cd "$(dirname "$0")" && pwd)"
PKG=fleece
APP_ID=io.github.webhookstudios.Fleece
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -1 | sed 's/-/~/')"
ARCH="$(dpkg --print-architecture)"

cargo build --release -p fleece --manifest-path "$ROOT/Cargo.toml"

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
install -d "$STAGE/DEBIAN" "$STAGE/usr/bin" "$STAGE/usr/share/applications" \
    "$STAGE/usr/share/icons/hicolor/scalable/apps" "$STAGE/usr/share/icons/hicolor/256x256/apps" \
    "$STAGE/usr/share/doc/$PKG"
install -m 755 "$ROOT/target/release/fleece" "$STAGE/usr/bin/fleece"
install -m 644 "$ROOT/packaging/linux/$APP_ID.desktop" "$STAGE/usr/share/applications/"
install -m 644 "$ROOT/packaging/linux/$APP_ID.svg" "$STAGE/usr/share/icons/hicolor/scalable/apps/"
install -m 644 "$ROOT/app/assets/fleece-256.png" "$STAGE/usr/share/icons/hicolor/256x256/apps/$APP_ID.png"

cat > "$STAGE/usr/share/doc/$PKG/copyright" <<EOT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Fleece
Source: https://github.com/webhookstudios/fleece

Files: *
Copyright: $(date +%Y) webhookstudios
License: GPL-2+
 On Debian systems, the full text of the GNU General Public License
 version 2 can be found in /usr/share/common-licenses/GPL-2.

Files: fonts (built into the program)
Copyright: 2023 The Young Serif Project Authors; 2015 The Public Sans Project Authors
License: OFL-1.1

Files: libraries (built into the program)
Copyright: their authors
License: MIT, Apache-2.0, LGPL-2.0, BSD-2-Clause
 Fleece's Credits window (Policies > Credits) lists them.
EOT
chmod 644 "$STAGE/usr/share/doc/$PKG/copyright"

# The window needs EGL and xkbcommon, loaded when Fleece starts. The glibc floor is whatever
# this build machine linked against, so official builds are made on an older system (see
# .github/workflows/release.yml).
GLIBC="$(objdump -T "$STAGE/usr/bin/fleece" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -1)"
cat > "$STAGE/DEBIAN/control" <<EOT
Package: $PKG
Version: $VERSION
Architecture: $ARCH
Maintainer: webhookstudios <354619278+webhookstudios@users.noreply.github.com>
Installed-Size: $(du -sk "$STAGE/usr" | cut -f1)
Depends: libc6 (>= $GLIBC), libgcc-s1, libasound2t64 | libasound2, libegl1, libxkbcommon0, libwayland-client0 | libx11-xcb1
Recommends: xdg-desktop-portal, libvulkan1, libgomp1, libstdc++6, mesa-vulkan-drivers, pipewire-alsa | pulseaudio
Section: utils
Priority: optional
Homepage: https://webhookstudioapps.netlify.app
Description: Chat, code, make pictures and speech with AI on your computer
 Fleece is a chat window and a small coding workspace for local Ollama
 models. Pick a model, type, and get streamed answers with formatted text,
 tables and highlighted code. Download models with progress bars, keep your
 chats in a searchable sidebar, and switch to Code mode to edit a project
 with an assistant that suggests changes you review and apply, then run it.
 .
 Images turns words into pictures on your graphics card; its engine and
 models are downloaded only when you set it up. Speech reads text aloud in
 natural voices and saves it as sound files.
 .
 Chat and Code need Ollama, installed separately. Part of the Sedge family of
 webhookstudios apps.
EOT

mkdir -p "$ROOT/dist"
OUT="$ROOT/dist/${PKG}_${VERSION}_${ARCH}.deb"
dpkg-deb --root-owner-group --build "$STAGE" "$OUT" >/dev/null
echo "Built $OUT"
