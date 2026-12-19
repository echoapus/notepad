#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MACOS_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$MACOS_DIR/../.." && pwd)"
CORE_DIR="$REPO_ROOT/core"

GENERATED_DIR="$MACOS_DIR/Notepad/Generated"
FRAMEWORKS_DIR="$MACOS_DIR/Frameworks"
XCFRAMEWORK_OUT="$FRAMEWORKS_DIR/NotepadFFI.xcframework"
BUILD_TMP="$(mktemp -d "${TMPDIR:-/tmp}/notepad-ffi-build.XXXXXX")"

cleanup() {
    rm -rf "$BUILD_TMP"
}
trap cleanup EXIT

export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-14.0}"
export IPHONEOS_DEPLOYMENT_TARGET=17.0
TARGETS=("aarch64-apple-darwin" "aarch64-apple-ios" "aarch64-apple-ios-sim")

echo "==> 檢查 Rust Apple 平台目標工具鏈..."
INSTALLED_TARGETS="$(rustup target list --installed)"
for target in "${TARGETS[@]}"; do
    if ! grep -qx "$target" <<< "$INSTALLED_TARGETS"; then
        echo "    安裝 rustup target: $target"
        rustup target add "$target"
    fi
done

echo "==> 清除先前建置產物..."
rm -rf "$XCFRAMEWORK_OUT" "$GENERATED_DIR"
mkdir -p "$GENERATED_DIR" "$FRAMEWORKS_DIR"

(
    cd "$CORE_DIR"
    for target in "${TARGETS[@]}"; do
        echo "==> 編譯 notepad-ffi ($target, release)..."
        # 只產生 staticlib：同時產生 rlib 時 Cargo 不會套用 LTO
        cargo rustc -p notepad-ffi --lib --release --target "$target" --crate-type staticlib
    done
)

ARM64_LIB="$CORE_DIR/target/aarch64-apple-darwin/release/libnotepad_ffi.a"

echo "==> 產生 UniFFI Swift 綁定..."
(
    cd "$CORE_DIR"
    cargo run -p notepad-ffi --features bindgen --bin uniffi-bindgen -- \
        generate \
        --metadata-no-deps \
        --library "$ARM64_LIB" \
        --language swift \
        --out-dir "$GENERATED_DIR"
)

HEADERS_DIR="$BUILD_TMP/headers"
mkdir -p "$HEADERS_DIR"

echo "==> 整理 C 標頭與 module.modulemap..."
HEADER_FOUND=0
for header in "$GENERATED_DIR"/*.h; do
    if [[ -f "$header" ]]; then
        mv "$header" "$HEADERS_DIR/"
        HEADER_FOUND=1
    fi
done
if [[ "$HEADER_FOUND" -eq 0 ]]; then
    echo "錯誤：在 $GENERATED_DIR 找不到產生的 .h 標頭檔" >&2
    exit 1
fi

MODULEMAP_SRC=""
for mm in "$GENERATED_DIR"/*.modulemap; do
    if [[ -f "$mm" ]]; then
        MODULEMAP_SRC="$mm"
        break
    fi
done
if [[ -z "$MODULEMAP_SRC" ]]; then
    echo "錯誤：在 $GENERATED_DIR 找不到產生的 .modulemap 檔" >&2
    exit 1
fi
mv "$MODULEMAP_SRC" "$HEADERS_DIR/module.modulemap"

echo "==> 建立 $XCFRAMEWORK_OUT..."
LIBRARY_ARGS=()
for target in "${TARGETS[@]}"; do
    LIBRARY_ARGS+=(-library "$CORE_DIR/target/$target/release/libnotepad_ffi.a" -headers "$HEADERS_DIR")
done
xcodebuild -create-xcframework \
    "${LIBRARY_ARGS[@]}" \
    -output "$XCFRAMEWORK_OUT"

echo "==> 完成！"
echo "    Swift 綁定：$GENERATED_DIR/notepad_ffi.swift"
echo "    XCFramework：$XCFRAMEWORK_OUT"
