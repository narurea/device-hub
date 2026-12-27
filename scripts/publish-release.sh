#!/usr/bin/env bash
# CI (main) から呼ぶ: crates/device-hub/Cargo.toml の版の Release がまだ無ければ作る。
# 版を上げずに main へ push したときは何もしない。
#   使い方: scripts/publish-release.sh <dist フォルダ>
# アプリの自己更新は添付の device-hub.exe を使う (名前を変えないこと — devhub-update/src/app.rs)。
set -euo pipefail

dist=$1
ver=$(sed -n 's/^version = "\([0-9][0-9.]*\)"$/\1/p' crates/device-hub/Cargo.toml | head -1)
[ -n "$ver" ] || { echo "version が読めません" >&2; exit 1; }
[ -f "$dist/device-hub.exe" ] || { echo "$dist/device-hub.exe がありません" >&2; exit 1; }

if gh api "repos/$GITHUB_REPOSITORY/releases/tags/v$ver" >/dev/null 2>&1; then
  echo "v$ver は公開済み — 何もしません"
  exit 0
fi

notes=$(awk -v h="## $ver" '$0 == h {on = 1; next} /^## / {on = 0} on' CHANGELOG.md | sed '/./,$!d')
[ -n "$notes" ] || { echo "CHANGELOG.md に「## $ver」の節がありません" >&2; exit 1; }

zip="$PWD/device-hub-windows-x64.zip"
rm -f "$zip"
(cd "$dist" && zip -qr "$zip" .)
gh release create "v$ver" "$dist/device-hub.exe" "$zip" \
  --repo "$GITHUB_REPOSITORY" --target "$GITHUB_SHA" --title "Device HUB v$ver" --notes "$notes"
