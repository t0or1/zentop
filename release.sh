#!/usr/bin/env bash
# Build a Linux release archive and SHA-256 checksum in dist/.
set -euo pipefail

project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
crate_dir="$project_dir/ZENTOP RUST"
target_dir="$crate_dir/target"
dist_dir="$project_dir/dist"

cd -- "$project_dir"
cargo build --release --locked --manifest-path "$crate_dir/Cargo.toml" --target-dir "$target_dir"
binary="$target_dir/release/zentop"
version_line=$("$binary" --version)
if [[ ! $version_line =~ ^zentop\ ([0-9]+\.[0-9]+\.[0-9]+([-+][0-9A-Za-z.+-]+)?)$ ]]; then
    printf 'The release binary reported an invalid version [%s].\n' "$version_line" >&2
    exit 1
fi
version=${BASH_REMATCH[1]}
name="zentop-$version-linux-$(uname -m)"
archive="$name.tar.gz"

mkdir -p -- "$dist_dir"
staging_dir=$(mktemp -d -- "$dist_dir/.release.XXXXXX")
trap 'rm -rf -- "$staging_dir"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

bundle="$staging_dir/$name"
mkdir -p -- "$bundle/ZENTOP RUST"
install -m 755 -- "$binary" "$bundle/zentop"
strip --strip-unneeded -- "$bundle/zentop"
if [[ $("$bundle/zentop" --version) != "$version_line" ]]; then
    printf 'The staged binary reported the wrong version.\n' >&2
    exit 1
fi
install -m 755 -- "$project_dir/install.sh" "$bundle/install.sh"
install -m 644 -- "$project_dir/README.md" "$project_dir/LICENSE" "$bundle/"
install -m 644 -- "$crate_dir/PORT.md" "$bundle/ZENTOP RUST/PORT.md"
if [[ -f $project_dir/CHANGELOG.md ]]; then
    install -m 644 -- "$project_dir/CHANGELOG.md" "$bundle/"
fi
cp -RL -- "$project_dir/themes" "$project_dir/fonts" "$bundle/"
if [[ ! -s $bundle/themes/default.css || ! -s $bundle/themes/upgraded/default.css ||
      ! -s $bundle/themes/common/selection.css || ! -s $bundle/fonts/Inter-Regular.otf ]]; then
    printf 'The release is missing required themes or fonts.\n' >&2
    exit 1
fi
chmod 755 -- "$bundle/fonts/get-fonts.sh"

tar -C "$staging_dir" --owner=0 --group=0 --mode='u+rwX,go+rX,go-w' \
    -czf "$staging_dir/$archive" "$name"
(cd -- "$staging_dir" && sha256sum -- "$archive" > "$archive.sha256")

exec {release_lock}>"$dist_dir/.release.lock"
flock "$release_lock"
for destination in "$dist_dir/$archive" "$dist_dir/$archive.sha256"; do
    if [[ -d $destination && ! -L $destination ]]; then
        printf 'Cannot replace a directory at %s\n' "$destination" >&2
        exit 1
    fi
done
mv -Tf -- "$staging_dir/$archive" "$dist_dir/$archive"
mv -Tf -- "$staging_dir/$archive.sha256" "$dist_dir/$archive.sha256"
printf 'dist/%s (%s)\n' "$archive" "$(du -h -- "$dist_dir/$archive" | cut -f1)"
cat -- "$dist_dir/$archive.sha256"
