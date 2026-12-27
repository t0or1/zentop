#!/usr/bin/env bash
# Stage a self-contained makepkg source directory from this checkout.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
mode=${1-}
if (( $# > 1 )) || [[ -n $mode && $mode != --source-only && $mode != --install ]]; then
    echo 'Usage: bash release-arch.sh [--source-only | --install]' >&2
    exit 2
fi
crate='ZENTOP RUST'
version=$(sed -n 's/^version = "\([0-9][0-9.]*\)"$/\1/p' "$crate/Cargo.toml")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo 'Invalid desktop version' >&2; exit 1; }
name=zentop-$version
dest=$PWD/dist/arch
mkdir -p "$dest"
stage=$(mktemp -d "$dest/.stage.XXXXXXXX")
trap 'rm -rf -- "$stage"' EXIT
mkdir -p "$stage/$name/$crate"
cp -R -- "$crate"/{Cargo.toml,Cargo.lock,src,tests,assets,install.sh} "$stage/$name/$crate/"
cp -R -- fonts themes install.sh LICENSE README.md "$stage/$name/"
# Keep the same desktop metadata as the per-user installer.
sed -n '/^\[Desktop Entry\]$/,/^DESKTOP$/ { /^DESKTOP$/d; s|^Exec=.*|Exec=/usr/bin/zentop|; p; }' \
    install.sh > "$stage/$name/zentop.desktop"
grep -Fxq 'Exec=/usr/bin/zentop' "$stage/$name/zentop.desktop"
tar --sort=name --mtime="@${SOURCE_DATE_EPOCH:-0}" --owner=0 --group=0 --numeric-owner \
    --mode='u+rwX,go+rX,go-w' -C "$stage" -czf "$stage/$name.tar.gz" "$name"
hash=$(sha256sum "$stage/$name.tar.gz")
sed -e "s/@VERSION@/$version/g" -e "s/@SHA256@/${hash%% *}/g" \
    packaging/arch/PKGBUILD.in > "$stage/PKGBUILD"
mv -f -- "$stage/$name.tar.gz" "$stage/PKGBUILD" "$dest/"
if [[ $mode == --source-only ]]; then
    printf 'Source and PKGBUILD ready in %s\n' "$dest"
    exit 0
fi
cd "$dest"
if ! command -v makepkg >/dev/null; then
    echo "Use makepkg on Arch or copy the PKGBUILD and source archive from $dest to an Arch system." >&2
    exit 1
fi
flags=(--syncdeps --force --cleanbuild)
if [[ $mode == --install ]]; then flags+=(--install); fi
makepkg "${flags[@]}"
