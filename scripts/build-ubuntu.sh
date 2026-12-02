#!/usr/bin/env bash
# Native Ubuntu 24.04 amd64 build. No root privileges or Tauri CLI required.
set -euo pipefail
ROOT=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
# Do not produce a package claiming compatibility with a different build distro.
. /etc/os-release
[[ $ID == ubuntu && $VERSION_ID == 24.04 && $(dpkg --print-architecture) == amd64 ]] || {
  printf '%s\n' 'Build on Ubuntu 24.04 amd64 (for example the release CI runner).' >&2
  exit 1
}
for tool in cargo npm node python3 dpkg-deb dpkg-shlibdeps readelf desktop-file-validate; do
  command -v "$tool" >/dev/null || { printf 'Missing build tool: %s\n' "$tool" >&2; exit 1; }
done
VERSION=${AGENT_DESK_VERSION:-$(python3 -I -c 'import sys,tomllib; print(tomllib.load(open(sys.argv[1],"rb"))["package"]["version"])' "$ROOT/Cargo.toml")}
[[ $VERSION =~ ^[0-9]+\.[0-9]+\.[0-9]+([~+.-][a-zA-Z0-9.+~-]+)?$ ]] || { printf 'Invalid package version\n' >&2; exit 1; }
OUT=${AGENT_DESK_PACKAGE_DIR:-$ROOT/dist}
mkdir -p "$OUT"
OUT=$(cd -- "$OUT" && pwd)
WORK=$(mktemp -d)
trap 'rm -rf -- "$WORK"' EXIT
STAGE=$WORK/package
LIB=$STAGE/usr/lib/agent-desk
mkdir -p "$LIB/bridge" "$STAGE/DEBIAN" "$STAGE/usr/bin" \
  "$STAGE/usr/share/applications" "$STAGE/usr/share/icons/hicolor/scalable/apps" \
  "$STAGE/usr/share/doc/agent-desk" "$WORK/debian"

# Resolve symlinks: setup-node and version managers often expose wrappers/symlinks.
NODE=$(readlink -f -- "$(command -v node)")
readelf -h "$NODE" | grep -q 'Advanced Micro Devices X86-64' || { printf 'Node must be an amd64 ELF executable\n' >&2; exit 1; }
"$NODE" -e 'if (Number(process.versions.node.split(".")[0]) < 22) process.exit(1)'
install -m755 "$NODE" "$LIB/node"
"$LIB/node" --version > "$STAGE/usr/share/doc/agent-desk/node-version"
NODE_LICENSE=$(dirname -- "$(dirname -- "$NODE")")/LICENSE
[[ -f $NODE_LICENSE ]] || { printf 'Node distribution LICENSE missing next to bin directory\n' >&2; exit 1; }
install -m644 "$NODE_LICENSE" "$STAGE/usr/share/doc/agent-desk/node-license"

npm --prefix "$ROOT/ui" ci
npm --prefix "$ROOT/ui" run check
npm --prefix "$ROOT/ui" test
npm --prefix "$ROOT/ui" run build
# Install into staging, not the developer's node_modules; retain SDK native optional packages.
cp "$ROOT/bridge/package.json" "$ROOT/bridge/package-lock.json" "$LIB/bridge/"
cp "$ROOT/bridge/bridge.js" "$LIB/bridge/"
cp -a "$ROOT/bridge/src" "$LIB/bridge/"
npm --prefix "$LIB/bridge" ci --omit=dev --ignore-scripts
# Ensure the Linux SDK executable is actually included (not only JS wrappers).
find "$LIB/bridge/node_modules/@anthropic-ai" -path '*linux-x64*/claude' -type f -executable -print -quit | grep -q .
"$LIB/node" --input-type=module -e 'await import(process.argv[1])' \
  "file://$LIB/bridge/node_modules/@anthropic-ai/claude-agent-sdk/sdk.mjs"
cp -a "$ROOT/ui/dist" "$LIB/ui"

# Keep Linux distro artifacts separate from developer builds on other hosts.
export CARGO_TARGET_DIR="$ROOT/target/ubuntu-24.04"
cargo build --locked --release --manifest-path "$ROOT/Cargo.toml"
cargo test --locked --manifest-path "$ROOT/desktop/Cargo.toml"
cargo build --locked --release --manifest-path "$ROOT/desktop/Cargo.toml"
install -m755 "$CARGO_TARGET_DIR/release/agent-desk" "$LIB/agent-desk"
install -m755 "$CARGO_TARGET_DIR/release/agent-desk-desktop" "$LIB/agent-desk-desktop"
install -m755 "$ROOT/desktop/agent-desk" "$STAGE/usr/bin/agent-desk"
install -m644 "$ROOT/desktop/agent-desk.desktop" "$STAGE/usr/share/applications/dev.agentdesk.desktop"
install -m644 "$ROOT/assets/logo.svg" "$STAGE/usr/share/icons/hicolor/scalable/apps/agent-desk.svg"
install -m644 "$ROOT/LICENSE" "$STAGE/usr/share/doc/agent-desk/copyright"
desktop-file-validate "$STAGE/usr/share/applications/dev.agentdesk.desktop"

# Derive distro library dependencies for ALL ELF payloads, including Node and SDK.
# Bundling glibc/GTK is unsafe; apt installs the matching Ubuntu libraries instead.
printf 'Source: agent-desk\nSection: utils\nPriority: optional\nMaintainer: Agent Desk contributors <noreply@example.invalid>\nStandards-Version: 4.6.2\n\nPackage: agent-desk\nArchitecture: amd64\nDescription: Agent Desk desktop\n' > "$WORK/debian/control"
ELFS=()
while IFS= read -r -d '' file; do
  if readelf -h "$file" >/dev/null 2>&1 && readelf -d "$file" 2>/dev/null | grep -q '(NEEDED)'; then
    ELFS+=("-e$file")
  fi
done < <(find "$LIB" -type f -perm /111 -print0)
DEPS=$(cd "$WORK" && dpkg-shlibdeps -O "${ELFS[@]}")
DEPS=${DEPS#shlibs:Depends=}
[[ -n $DEPS && $DEPS != *$'\n'* ]] || { printf 'Invalid dependency discovery\n' >&2; exit 1; }
SIZE=$(du -sk "$STAGE/usr" | cut -f1)
cat > "$STAGE/DEBIAN/control" <<EOF
Package: agent-desk
Version: $VERSION
Section: devel
Priority: optional
Architecture: amd64
Maintainer: Agent Desk contributors <noreply@example.invalid>
Installed-Size: $SIZE
Depends: $DEPS, ca-certificates, git, libsecret-tools, gnome-keyring, dbus-user-session
Description: Local task and session workspace for coding agents
 Agent Desk packages its Tauri desktop, local server, UI, bridge and Node runtime.
 Built for Ubuntu 24.04 amd64. No user-installed Node or npm is required.
EOF
NAME=agent-desk_${VERSION}_amd64.deb
DEB=$WORK/$NAME
dpkg-deb --root-owner-group --build "$STAGE" "$DEB"
python3 -I "$ROOT/desktop/verify-package.py" "$DEB"
(cd "$WORK" && sha256sum "$NAME" > "$NAME.sha256")
# Never overwrite a previous verified package with a partial/failed build.
install -m644 "$DEB" "$OUT/$NAME"
install -m644 "$DEB.sha256" "$OUT/$NAME.sha256"
printf 'Verified package: %s\n' "$OUT/$NAME"
