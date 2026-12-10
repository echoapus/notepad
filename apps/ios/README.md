# 筆記（iOS／iPadOS）

同一個 App 支援 iOS／iPadOS 17 以上。筆記存放在 App 的 `Documents/Notes`，可從「檔案」App 的「我的 iPhone」或「我的 iPad」開啟。WebDAV 同步在 App 前景執行。

## 在 Apple Silicon Mac 建置

準備 Xcode 15.3 以上（Swift 5.10 以上）、對應的 iOS SDK／模擬器執行環境、Rust（rustup）及 XcodeGen（`brew install xcodegen`）。從儲存庫根目錄執行：

```sh
./apps/macos/scripts/build-core.sh
cd apps/ios && xcodegen
open Notepad.xcodeproj
```

共用腳本會補裝缺少的 Rust 目標、產生 Swift 綁定，並建立包含 macOS、iOS 真機和 iOS 模擬器的 ARM64 XCFramework。

在 Xcode 選取 `Notepad` target，於 **Signing & Capabilities** 選擇自己的 **Team**，再選 iPhone／iPad 真機或 Apple Silicon 模擬器執行。重新執行 XcodeGen 後，若要部署到真機，請重新選擇 Team。
