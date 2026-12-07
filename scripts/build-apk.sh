#!/usr/bin/env bash
# Builds the release APKs (split per ABI) and copies them to dist/.
# Usage: scripts/build-apk.sh [--universal]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck source=env.sh
source "$root/scripts/env.sh"

cd "$root/app"
flutter pub get
if [ "${1:-}" = "--universal" ]; then
  flutter build apk --release
else
  flutter build apk --release --split-per-abi
fi

mkdir -p "$root/dist"
out="$root/app/build/app/outputs/flutter-apk"
shopt -s nullglob
for apk in "$out"/app-*-release.apk "$out"/app-release.apk; do
  [ -f "$apk" ] || continue
  name="$(basename "$apk" .apk)"            # app-arm64-v8a-release | app-release
  abi="${name#app-}"; abi="${abi%-release}"  # arm64-v8a | release
  [ "$abi" = "release" ] && abi="universal"
  cp -f "$apk" "$root/dist/sorvil-$abi.apk"
done

echo
echo "APKs em $root/dist:"
ls -lh "$root/dist"/*.apk
