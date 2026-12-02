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

TARGETS=("aarch64-apple-darwin" "x86_64-apple-darwin")

echo "==> 檢查 Rust macOS 目標工具鏈..."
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

echo "==> 編譯 notepad-ffi (aarch64-apple-darwin, release)..."
(
    cd "$CORE_DIR"
    cargo build -p notepad-ffi --release --target aarch64-apple-darwin
)

echo "==> 編譯 notepad-ffi (x86_64-apple-darwin, release)..."
(
    cd "$CORE_DIR"
    cargo build -p notepad-ffi --release --target x86_64-apple-darwin
)

ARM64_LIB="$CORE_DIR/target/aarch64-apple-darwin/release/libnotepad_ffi.a"
X86_64_LIB="$CORE_DIR/target/x86_64-apple-darwin/release/libnotepad_ffi.a"
UNIVERSAL_LIB="$BUILD_TMP/libnotepad_ffi.a"

echo "==> 以 lipo 合成 universal 靜態函式庫..."
lipo -create "$ARM64_LIB" "$X86_64_LIB" -output "$UNIVERSAL_LIB"

echo "==> 產生 UniFFI Swift 綁定..."
(
    cd "$CORE_DIR"
    cargo run -p notepad-ffi --features bindgen --bin uniffi-bindgen -- \
        generate \
        --library "$UNIVERSAL_LIB" \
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
xcodebuild -create-xcframework \
    -library "$UNIVERSAL_LIB" \
    -headers "$HEADERS_DIR" \
    -output "$XCFRAMEWORK_OUT"

echo "==> 完成！"
echo "    Swift 綁定：$GENERATED_DIR/notepad_ffi.swift"
echo "    XCFramework：$XCFRAMEWORK_OUT"
