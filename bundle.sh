#!/bin/zsh
# Builds "Checkmarkdown.app".
# Usage: ./bundle.sh [--install] [--universal] [--dmg] [--zip] [--preview] [--sandbox] [--outlook]
#   (no flags)   build for this Mac into target/bundle.noindex
#   --preview    build a separate preview with its own app data and bundle ID
#   --sandbox    add development sandbox entitlements to the preview
#   --outlook    include the unfinished Outlook flags feature
#   --install    also quit, update and reopen the installed app (in /Applications or ~/Applications)
#   --universal  build one app that runs on Apple Silicon and Intel Macs
#   --dmg        also write target/Checkmarkdown-<version>.dmg, the installer used for releases
#   --zip        also write target/Checkmarkdown-<version>-macOS.zip for sharing
# The ".noindex" folder keeps Spotlight from listing build copies as extra apps.
set -e
cd "$(dirname "$0")"
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

INSTALL=0; UNIVERSAL=0; DMG=0; ZIP=0; PREVIEW=0; SANDBOX=0; OUTLOOK=0
for arg in "$@"; do
  case "$arg" in
    --install) INSTALL=1 ;;
    --universal) UNIVERSAL=1 ;;
    --dmg) DMG=1 ;;
    --zip) ZIP=1 ;;
    --preview) PREVIEW=1 ;;
    --sandbox) SANDBOX=1; PREVIEW=1 ;;
    --outlook) OUTLOOK=1 ;;
    *) echo "Unknown option: $arg"; exit 1 ;;
  esac
done

VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)

NAME="Checkmarkdown"
# The app was called Vault Tasks before 0.4.0. The bundle ID, settings folder and
# program name keep that name so settings and permissions carry over.
IDENTIFIER=com.local.vault-tasks
BUILD_ARGS=(--locked --release)
SIGN_ARGS=()
if [[ $PREVIEW == 1 ]]; then
  NAME="Checkmarkdown Preview"
  IDENTIFIER=com.local.vault-tasks.preview
  BUILD_ARGS+=(--features preview)
fi
if [[ $OUTLOOK == 1 ]]; then
  BUILD_ARGS+=(--features outlook)
fi
if [[ $SANDBOX == 1 ]]; then
  NAME="Checkmarkdown Sandbox"
  IDENTIFIER=com.local.vault-tasks.sandbox
  SIGN_ARGS+=(--entitlements VaultTasks.entitlements)
fi
if [[ $UNIVERSAL == 1 ]]; then
  rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
  cargo build "${BUILD_ARGS[@]}" --target aarch64-apple-darwin
  cargo build "${BUILD_ARGS[@]}" --target x86_64-apple-darwin
  mkdir -p target/universal
  lipo -create -output target/universal/vault-tasks \
    target/aarch64-apple-darwin/release/vault-tasks \
    target/x86_64-apple-darwin/release/vault-tasks
  BIN=target/universal/vault-tasks
else
  cargo build "${BUILD_ARGS[@]}"
  BIN=target/release/vault-tasks
fi

# Assemble and sign outside iCloud Drive. iCloud can tag a new folder with Finder
# metadata at any moment, which makes codesign fail.
STAGE=$(mktemp -d "${TMPDIR:-/tmp}/vault-tasks-bundle.XXXXXX")
trap 'rm -rf "$STAGE"' EXIT
APP="$STAGE/$NAME.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/vault-tasks"
cp assets/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>$NAME</string>
  <key>CFBundleDisplayName</key><string>$NAME</string>
  <key>CFBundleIdentifier</key><string>$IDENTIFIER</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleExecutable</key><string>vault-tasks</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSAppleEventsUsageDescription</key><string>Checkmarkdown reads your flagged messages in Mail and clears a flag when you check the message off.</string>
</dict>
</plist>
PLIST
xattr -cr "$APP" 2>/dev/null || true
codesign --force --sign - "${SIGN_ARGS[@]}" "$APP"
codesign --verify --strict "$APP"
# Keep a copy in the project for opening directly.
OUT_APP="target/bundle.noindex/$NAME.app"
mkdir -p target/bundle.noindex
rm -rf "$OUT_APP"
ditto "$APP" "$OUT_APP"
echo "Built $OUT_APP ($VERSION)"

if [[ $DMG == 1 ]]; then
  OUT="target/${NAME// /-}-$VERSION.dmg"
  # The window shows the app next to a shortcut to Applications, ready to drag across.
  DMG_ROOT="$STAGE/dmg"
  mkdir -p "$DMG_ROOT"
  ditto "$APP" "$DMG_ROOT/$NAME.app"
  ln -s /Applications "$DMG_ROOT/Applications"
  # hdiutil sometimes reports "Resource busy" on build servers, so try a few times.
  for attempt in 1 2 3; do
    if hdiutil create -volname "$NAME" -srcfolder "$DMG_ROOT" -fs HFS+ -format UDZO -ov "$OUT"; then
      break
    elif [[ $attempt == 3 ]]; then
      echo "Couldn't create $OUT"
      exit 1
    fi
    sleep 5
  done
  hdiutil verify -quiet "$OUT"
  echo "Created $OUT"
fi

if [[ $ZIP == 1 ]]; then
  OUT="target/${NAME// /-}-$VERSION-macOS.zip"
  rm -f "$OUT"
  # ditto keeps the app's metadata and signature intact.
  ditto -c -k --keepParent "$APP" "$OUT"
  echo "Zipped $OUT"
fi

if [[ $INSTALL == 1 ]]; then
  # Update the copy you already have, in /Applications or ~/Applications. New installs go to ~/Applications.
  DEST=~/Applications/"$NAME.app"
  if [[ -d "/Applications/$NAME.app" && -w "/Applications/$NAME.app" ]]; then
    DEST="/Applications/$NAME.app"
  fi
  running() { [[ $(osascript -e "application id \"$IDENTIFIER\" is running" 2>/dev/null) == true ]] }
  if running; then
    echo "Quitting $NAME…"
    # A normal quit, so the app can finish saving.
    osascript -e "tell application id \"$IDENTIFIER\" to quit" >/dev/null 2>&1 || true
    for _ in {1..40}; do running || break; sleep 0.25; done
    if running; then
      echo "$NAME is still open. Quit it, then run this again. Nothing was installed."
      exit 1
    fi
  fi
  # Rename a copy installed under the app's old name, so there aren't two.
  for dir in /Applications ~/Applications; do
    OLD="$dir/${NAME/Checkmarkdown/Vault Tasks}.app"
    if [[ -d "$OLD" && -w "$OLD" && ! -e "$dir/$NAME.app" ]] && mv "$OLD" "$dir/$NAME.app"; then
      DEST="$dir/$NAME.app"
      echo "Renamed $OLD to $NAME.app"
      break
    fi
  done
  mkdir -p "$DEST"
  # Update in place so macOS keeps treating it as the same app.
  rsync -a --delete "$APP/" "$DEST/"
  /System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$DEST"
  touch "$DEST"  # nudge Finder/Dock to reload the icon
  echo "Installed to $DEST"
  open "$DEST"
fi
