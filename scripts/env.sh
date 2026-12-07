# Source this file before building:  source scripts/env.sh
# Toolchains live in the user's home (no sudo). See scripts/setup-toolchain.sh.

export FLUTTER_ROOT="${FLUTTER_ROOT:-$HOME/develop/flutter}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export ANDROID_SDK_ROOT="$ANDROID_HOME"
export JAVA_HOME="${SORVIL_JAVA_HOME:-/usr/lib/jvm/java-17-openjdk}"
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"

# NDK: newest installed version
if [ -d "$ANDROID_HOME/ndk" ]; then
  _ndk="$(ls -1 "$ANDROID_HOME/ndk" 2>/dev/null | sort -V | tail -1)"
  [ -n "$_ndk" ] && export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/$_ndk" && export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
  unset _ndk
fi

export PATH="$JAVA_HOME/bin:$FLUTTER_ROOT/bin:$FLUTTER_ROOT/bin/cache/dart-sdk/bin:$CARGO_HOME/bin:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$PATH"

# Build limits for a 7.5 GB RAM machine (several agents may build at once)
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-3}"
export GRADLE_OPTS="${GRADLE_OPTS:--Xmx2g -Dorg.gradle.workers.max=2}"
export FLUTTER_SUPPRESS_ANALYTICS=true
export DART_SUPPRESS_ANALYTICS=true
