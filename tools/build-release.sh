#!/usr/bin/env bash
# Builds the Linux packages or the universal macOS app and disk image.
# Run from the project root: bash tools/build-release.sh
# On macOS, install both Rust targets first:
#   rustup target add aarch64-apple-darwin x86_64-apple-darwin
# CI passes a new directory as the first argument to collect the release files.
set -euo pipefail

cd -P -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
root=$PWD
cargo_home=${CARGO_HOME:-$HOME/.cargo}
rustup_home=${RUSTUP_HOME:-$HOME/.rustup}
target_dir=${CARGO_TARGET_DIR:-$root/target}
if [[ $target_dir != /* ]]; then
    target_dir=$root/$target_dir
fi
export CARGO_TARGET_DIR=$target_dir

# Rust embeds source paths in error messages. Preserve existing flags and use
# Cargo's 0x1F separator so paths containing spaces stay in one argument.
sep=$'\x1f'
flags=${CARGO_ENCODED_RUSTFLAGS:+$CARGO_ENCODED_RUSTFLAGS$sep}
flags+="--remap-path-prefix=$cargo_home=cargo$sep"
flags+="--remap-path-prefix=$rustup_home=rustup$sep"
flags+="--remap-path-prefix=$root=manatray"
export CARGO_ENCODED_RUSTFLAGS=$flags

bundle_linux() (
    # Tauri CLI 2.13.1 assumes every tray-icon needs AppIndicator, even with
    # linux-ksni. Only hide that feature from the packaging pass. The binary
    # was already built with the project's full, unchanged feature set.
    stage=$(mktemp -d "$target_dir/manatray-bundle.XXXXXX")
    trap 'rm -rf -- "$stage"' EXIT
    sed -E '/^tauri[[:space:]]*=/s/"tray-icon"[[:space:]]*,?//' Cargo.toml > "$stage/Cargo.toml"
    cp Cargo.lock tauri.conf.json tauri.linux.conf.json LICENSE "$stage/"
    ln -s "$root/src" "$root/icons" "$root/ui" "$stage/"
    cd "$stage"
    cargo tauri bundle
)

platform=$(uname -s)
case "$platform" in
    Linux)
        release=$target_dir/release
        cargo tauri build --no-bundle
        bundle_linux
        ;;
    Darwin)
        release=$target_dir/universal-apple-darwin/release
        cargo tauri build --target universal-apple-darwin
        ;;
    *)
        echo "This script requires Linux or macOS." >&2
        exit 1
        ;;
esac

# Search the raw bytes, including data after NULs. Only exit status 1 means
# no match. A missing or unreadable binary must fail the release too.
if LC_ALL=C grep -aFq -- "${HOME:?}" "$release/manatray"; then
    echo "User directory still appears in the binary - do not release." >&2
    exit 1
elif [[ $? -ne 1 ]]; then
    echo "Could not check the release binary." >&2
    exit 1
fi
echo "Check passed: no user directory found in the binary."

if [[ $# -gt 0 ]]; then
    out=$1
    mkdir -- "$out"
    bundle=$release/bundle
    if [[ $platform == Darwin ]]; then
        app=$bundle/macos/ManaTray.app
        lipo "$app/Contents/MacOS/manatray" -verify_arch arm64 x86_64
        codesign --verify --strict "$app"
        [[ $(plutil -extract LSUIElement raw "$app/Contents/Info.plist") == true ]]

        # Keep the executable bits and symlinks inside the .app on GitHub.
        images=("$bundle"/dmg/*.dmg)
        if [[ ${#images[@]} -ne 1 || ! -f ${images[0]} ]]; then
            echo "Expected exactly one disk image in $bundle/dmg." >&2
            exit 1
        fi
        name=$(basename "${images[0]}" .dmg)
        cp "${images[@]}" "$out/"
        tar -czf "$out/$name.app.tar.gz" -C "$bundle/macos" ManaTray.app
    else
        # Check the final package metadata in case the CLI adds dependencies.
        packages=("$bundle"/deb/*.deb "$bundle"/rpm/*.rpm "$bundle"/appimage/*.AppImage)
        if [[ ${#packages[@]} -ne 3 || ! -f ${packages[0]} || ! -f ${packages[1]} || ! -f ${packages[2]} ]]; then
            echo "Expected exactly one package per format in $bundle." >&2
            exit 1
        fi
        deb_deps=$(dpkg-deb -f "${packages[0]}" Depends)
        rpm_deps=$(rpm -qp --requires "${packages[1]}")
        if [[ $deb_deps != *libdbus-1-3* || $deb_deps != *libssl3* ||
              $rpm_deps != *dbus-libs* || $rpm_deps != *libssl.so.3* ||
              $deb_deps$rpm_deps == *appindicator* ]]; then
            echo "Unexpected package dependencies: $deb_deps / $rpm_deps" >&2
            exit 1
        fi
        cp "${packages[@]}" "$out/"
    fi
fi
