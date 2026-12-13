# 筆記（iOS／iPadOS）

同一個 App 支援 iOS／iPadOS 17 以上。筆記存放在 App 的 `Documents/Notes`，可從「檔案」App 的「我的 iPhone」或「我的 iPad」開啟。WebDAV 同步在 App 前景執行。

## 在 Apple Silicon Mac 建置

準備 Xcode 15.3 以上、對應的 iOS SDK／模擬器執行環境、Rust（rustup）及 XcodeGen（`brew install xcodegen`）。專案使用 Swift 5 語言模式（`SWIFT_VERSION: "5.0"`）。從儲存庫根目錄執行：

```sh
./apps/macos/scripts/build-core.sh
cd apps/ios && xcodegen
open Notepad.xcodeproj
```

共用腳本會補裝缺少的 Rust 目標、產生 Swift 綁定，並建立包含 macOS、iOS 真機和 iOS 模擬器的 ARM64 XCFramework。

在 Xcode 可選 Apple Silicon 模擬器執行。GitHub Actions 只為模擬器編譯 App 與 `NotepadTests`，不執行測試，CI 產物無法安裝到 iPhone 或 iPad。

## 安裝到 iPhone／iPad

1. 在 Mac 的 **Xcode → Settings → Accounts** 登入免費 Apple ID。
2. 在 `Notepad` target 的 **Signing & Capabilities** 勾選 **Automatically manage signing**，將 **Team** 選為自己的 **Personal Team**。重新執行 XcodeGen 後，部署前請重新選擇 Team。
3. 連接 iPhone 或 iPad 並與 Mac 配對，在裝置的「設定 → 隱私權與安全性」開啟「開發者模式」，依畫面指示重新啟動並確認。[Apple 開發者模式說明](https://developer.apple.com/documentation/xcode/enabling-developer-mode-on-a-device)
4. 在 Xcode 選取該裝置並按 `⌘R` 建置安裝。Personal Team 的簽署描述檔 7 天後到期，屆時從 Xcode 重新建置並安裝。[Apple 帳號與 Personal Team 說明](https://developer.apple.com/help/account/basics/about-your-developer-account)

App Store 與 TestFlight 發佈需加入 Apple Developer Program（US$99／年）。[Apple Developer Program](https://developer.apple.com/programs/)

## 筆記本（M7）

筆記依 App 內的筆記本分組。新筆記建在 `Documents/Notes` 根目錄。每台裝置首次用新版開啟 Vault 時會移轉舊資料夾，筆記檔案留在原位。

手動驗收：

1. 用「+」新增筆記本與筆記，確認筆記本依名稱排序、可展開／收合，沒有筆記本的筆記顯示在最後的「未分類」。
2. 長按筆記本重新命名；以空白或只差大小寫的重複名稱改名，確認顯示錯誤。
3. 長按或滑動筆記選「移到筆記本…」，確認出現在新筆記本。在 iPad 上開著該筆記時移動並立即打字，確認不會出現儲存衝突。
4. 刪除有筆記的筆記本，確認對話框顯示筆記數量，確認後筆記全部進入垃圾桶。
5. 與 Mac 同步：一台改筆記本名稱、另一台同時移動筆記，確認兩邊結果一致且沒有衝突副本。
