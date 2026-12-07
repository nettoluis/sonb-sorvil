#!/usr/bin/env bash
# Installs Rust, Flutter, Android SDK/NDK and flutter_rust_bridge_codegen into $HOME (no sudo).
# Idempotent: re-running skips what is already installed.
set -euo pipefail

FLUTTER_VERSION="${FLUTTER_VERSION:-3.50.2}"
CMDLINE_TOOLS_ZIP="${CMDLINE_TOOLS_ZIP:-commandlinetools-linux-17093898_latest.zip}"
FRB_VERSION="${FRB_VERSION:-}"   # empty = latest

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=env.sh
source "$here/env.sh"
dl="$(mktemp -d)"
trap 'rm -rf "$dl"' EXIT

step() { echo; echo "==> $*"; }

# --- Rust -------------------------------------------------------------------
if ! command -v rustup >/dev/null 2>&1; then
  step "Installing rustup (stable, minimal + clippy/rustfmt)"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o "$dl/rustup-init.sh"
  sh "$dl/rustup-init.sh" -y --no-modify-path --profile minimal -c clippy,rustfmt
fi
step "Rust Android targets"
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android

# --- Flutter ----------------------------------------------------------------
if [ ! -x "$FLUTTER_ROOT/bin/flutter" ]; then
  step "Installing Flutter $FLUTTER_VERSION into $FLUTTER_ROOT"
  mkdir -p "$(dirname "$FLUTTER_ROOT")"
  curl -fSL "https://storage.googleapis.com/flutter_infra_release/releases/stable/linux/flutter_linux_${FLUTTER_VERSION}-stable.tar.xz" -o "$dl/flutter.tar.xz"
  tar -xJf "$dl/flutter.tar.xz" -C "$(dirname "$FLUTTER_ROOT")"
  rm -f "$dl/flutter.tar.xz"
fi
flutter config --no-analytics >/dev/null
dart --disable-analytics >/dev/null 2>&1 || true
flutter config --jdk-dir "$JAVA_HOME" >/dev/null
flutter config --android-sdk "$ANDROID_HOME" >/dev/null
flutter config --no-enable-web --no-enable-linux-desktop >/dev/null || true

# --- Android SDK ------------------------------------------------------------
if [ ! -x "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" ]; then
  step "Installing Android cmdline-tools"
  mkdir -p "$ANDROID_HOME/cmdline-tools"
  curl -fSL "https://dl.google.com/android/repository/$CMDLINE_TOOLS_ZIP" -o "$dl/cmdline.zip"
  unzip -q "$dl/cmdline.zip" -d "$dl/cmdline"
  rm -rf "$ANDROID_HOME/cmdline-tools/latest"
  mv "$dl/cmdline/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"
fi

# Versions Flutter's Gradle plugin expects
fgp="$FLUTTER_ROOT/packages/flutter_tools/gradle/src/main/kotlin/FlutterExtension.kt"
compile_sdk="$(grep -oE 'compileSdkVersion: Int = [0-9]+' "$fgp" | grep -oE '[0-9]+$' | head -1 || true)"
ndk_ver="$(grep -oE 'ndkVersion: String = "[0-9.]+"' "$fgp" | grep -oE '[0-9.]+' | head -1 || true)"
compile_sdk="${compile_sdk:-36}"
step "Android packages (platform android-$compile_sdk, NDK ${ndk_ver:-latest})"
yes | sdkmanager --licenses >/dev/null 2>&1 || true
pkgs=("platform-tools" "platforms;android-$compile_sdk" "build-tools;$compile_sdk.0.0")
[ -n "$ndk_ver" ] && pkgs+=("ndk;$ndk_ver")
sdkmanager --install "${pkgs[@]}" || {
  echo "Retrying build-tools with latest available..."
  bt="$(sdkmanager --list 2>/dev/null | grep -oE 'build-tools;[0-9.]+ ' | sort -V | tail -1 | tr -d ' ')"
  sdkmanager --install "platform-tools" "platforms;android-$compile_sdk" "$bt" ${ndk_ver:+"ndk;$ndk_ver"}
}
yes | flutter doctor --android-licenses >/dev/null 2>&1 || true
step "Flutter precache (android)"
flutter precache --android

# --- flutter_rust_bridge codegen -------------------------------------------
if ! command -v flutter_rust_bridge_codegen >/dev/null 2>&1; then
  step "Installing flutter_rust_bridge_codegen ${FRB_VERSION:-latest}"
  if [ -n "$FRB_VERSION" ]; then
    cargo install flutter_rust_bridge_codegen --version "$FRB_VERSION" --locked
  else
    cargo install flutter_rust_bridge_codegen --locked
  fi
fi

step "Done"
source "$here/env.sh"
flutter --version
rustc --version
flutter_rust_bridge_codegen --version || true
