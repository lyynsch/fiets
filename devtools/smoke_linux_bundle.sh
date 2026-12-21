#!/usr/bin/env bash
# Starts a built Linux bundle (.AppImage, .deb or .rpm) in a container of a current distribution,
# on a virtual display with Mesa's software rendering, and fails unless the app and its web
# process are still running after a while. It catches what the build can't: a bundle that
# doesn't start on another system, such as v0.2.0's AppImage on Fedora 44 (its bundled
# libwayland and the system's EGL: "Could not create default EGL display").
#
#   devtools/smoke_linux_bundle.sh <image> <bundle>
#   devtools/smoke_linux_bundle.sh fedora:latest target/release/bundle/appimage/Fiets_0.2.0_amd64.AppImage
#
# Images: fedora:*, ubuntu:*, debian:* and archlinux:* (an .rpm needs Fedora, a .deb Ubuntu or
# Debian). Uses podman, or docker if there's no podman. Bluetooth isn't there, which the app
# handles (its status says unavailable).
set -euo pipefail

if [ "$#" -ne 2 ]; then
  echo "usage: $0 <image> <bundle>" >&2
  exit 2
fi
image=$1
bundle=$(realpath "$2")
seconds=${SMOKE_SECONDS:-20}
engine=$(command -v podman || command -v docker)

# Runs inside the container: installs a desktop's base libraries, the display and the bundle,
# starts it and checks on it.
inner=$(cat <<'EOF'
set -euo pipefail
bundle=/bundle/$BUNDLE_NAME
case "$(. /etc/os-release && echo "$ID")" in
  fedora)
    dnf install -y -q xorg-x11-server-Xvfb xorg-x11-xauth mesa-dri-drivers mesa-libEGL mesa-libgbm \
      gtk3 dbus-x11 procps-ng findutils >/dev/null ;;
  ubuntu|debian)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    apt-get install -y -qq xvfb xauth libgl1-mesa-dri libegl1 libgles2 libgbm1 libgtk-3-0t64 dbus-x11 \
      procps >/dev/null 2>&1 \
      || apt-get install -y -qq xvfb xauth libgl1-mesa-dri libegl1 libgles2 libgbm1 libgtk-3-0 dbus-x11 \
        procps >/dev/null ;;
  arch)
    pacman -Syu --noconfirm -q xorg-server-xvfb xorg-xauth mesa gtk3 procps-ng >/dev/null ;;
  *) echo "unknown distribution" >&2; exit 2 ;;
esac

case "$bundle" in
  *.AppImage)
    cp "$bundle" /tmp/app.AppImage && chmod +x /tmp/app.AppImage
    export APPIMAGE_EXTRACT_AND_RUN=1
    cmd=/tmp/app.AppImage ;;
  *.rpm) dnf install -y -q "$bundle" >/dev/null; cmd=fiets ;;
  *.deb) apt-get install -y -qq "$bundle" >/dev/null; cmd=fiets ;;
  *) echo "unknown bundle: $bundle" >&2; exit 2 ;;
esac

export LIBGL_ALWAYS_SOFTWARE=1 NO_AT_BRIDGE=1
xvfb-run -a -s "-screen 0 1280x800x24" dbus-launch --exit-with-session "$cmd" >/tmp/app.log 2>&1 &
sleep "$SMOKE_SECONDS"

failed=""
pgrep -f WebKitWebProcess >/dev/null || failed="the web process isn't running"
pgrep -x fiets >/dev/null || failed="${failed:+$failed; }the app isn't running"
if grep -E -i "Aborting|panicked|Segmentation|EGL_BAD|core dumped" /tmp/app.log >/dev/null; then
  failed="${failed:+$failed; }its log shows a crash"
fi
echo "--- the app's log"
cat /tmp/app.log
if [ -n "$failed" ]; then
  echo "FAILED: $failed" >&2
  exit 1
fi
echo "OK: running after ${SMOKE_SECONDS} s"
EOF
)

echo "Starting $(basename "$bundle") on $image"
"$engine" run --rm \
  -v "$(dirname "$bundle"):/bundle:ro,z" \
  -e BUNDLE_NAME="$(basename "$bundle")" -e SMOKE_SECONDS="$seconds" \
  "$image" bash -c "$inner"
