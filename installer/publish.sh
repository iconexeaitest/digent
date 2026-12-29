#!/usr/bin/env bash
# Commits the tested installer, its SHA-256, a README and the download (Digent-<version>-x64.zip with the installer,
# the user guide and the test report) to installers/Digent-<version>/ on the branch.
#   installer/publish.sh <folder with the installer> <branch> <commit it was built from>
#   installer/publish.sh --check        only looks whether the two documents are there
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n 's/^version = "\([0-9]*\.[0-9]*\).*/\1/p' "$here/Cargo.toml" | head -1)
papers=("docs/guide/Digent $version - User guide.docx" "docs/test-report/Digent $version - Test report.docx")
for f in "${papers[@]}"; do
  if [ ! -s "$here/$f" ]; then echo "Nothing is published: $f is missing"; exit 1; fi
done
if [ "${1:-}" = --check ]; then echo "The user guide and the test report are there"; exit 0; fi
package=$1 branch=$2 built=$3
if [ "$branch" = main ]; then echo "Never on main"; exit 1; fi
name=Digent-$version-setup-x64.exe
title=Digent-$version
folder=installers/$title
[ -f "$package/$name" ] || { echo "$name was expected in $package"; exit 1; }
sum=$(sha256sum "$package/$name" | cut -d' ' -f1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/in"
cp "$package/$name" "$work/in/"
for f in "${papers[@]}"; do cp "$here/$f" "$work/in/"; done
zip=$title-x64.zip
(cd "$work/in" && zip -q -X -9 "../$zip" ./*)
if [ "$(stat -c %s "$work/$zip")" -ge $((95 * 1024 * 1024)) ]; then echo "$zip is larger than 95 MB"; exit 1; fi
zipsum=$(sha256sum "$work/$zip" | cut -d' ' -f1)
git config user.name 'github-actions[bot]'
git config user.email '41898282+github-actions[bot]@users.noreply.github.com'
for try in 1 2 3 4 5; do
  git fetch --no-tags origin "+refs/heads/$branch:refs/remotes/origin/$branch"
  git checkout --quiet --force --detach "refs/remotes/origin/$branch"
  if ! git merge-base --is-ancestor "$built" HEAD; then echo "$branch no longer holds $built"; exit 1; fi
  before=$(sed -n 's/^Built from commit \([0-9a-f]\{40\}\).*/\1/p' "$folder/README.md" 2>/dev/null || true)
  if [ -n "$before" ] && [ "$before" != "$built" ] && git merge-base --is-ancestor "$built" "$before" 2>/dev/null; then
    echo "A newer installer is there already, built from $before"; exit 0
  fi
  rm -rf "$folder"
  mkdir -p "$folder"
  cp "$package/$name" "$work/$zip" "$folder/"
  echo "$sum  $name" > "$folder/$name.sha256"
  cat > "$folder/README.md" <<EOF
# Digent $version for Windows

1. Download **$zip** (open it above, then choose Download raw file) and unzip it. It holds the installer, the user guide and the test report.
2. Open **$name**. The program is not signed, so Windows may show "Windows protected your PC". Choose More info, then Run anyway.
3. Open **Digent** from the desktop. The first page creates the admin.

It needs 64-bit Windows 10 or 11 and no administrator rights. Your data is kept in \`%LOCALAPPDATA%\\Digent\` and stays when the program is updated or removed.

To check a download, run \`Get-FileHash\` with its name in PowerShell. It must show:

    $sum  $name
    $zipsum  $zip

Built from commit $built
EOF
  git add --all --force "$folder"
  if git diff --cached --quiet; then echo "This installer is there already"; exit 0; fi
  git commit --quiet -m "Installer $name [skip ci]"
  if git push origin "HEAD:refs/heads/$branch"; then exit 0; fi
  echo "Try $try: the branch moved on"
  sleep $((try * 3))
done
echo "The installer could not be put on $branch"
exit 1
