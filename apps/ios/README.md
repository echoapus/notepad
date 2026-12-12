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

## 筆記本（M7）

筆記依 App 內的筆記本分組，不對應實體資料夾。新筆記建在 `Documents/Notes` 根目錄；舊版資料夾在第一次開啟時移轉成筆記本，檔案留在原位。

手動驗收：

1. 用「+」新增筆記本與筆記，確認筆記本依名稱排序、可展開／收合，沒有筆記本的筆記顯示在最後的「未分類」。
2. 長按筆記本重新命名；以空白或只差大小寫的重複名稱改名，確認顯示錯誤。
3. 長按或滑動筆記選「移到筆記本…」，確認出現在新筆記本。在 iPad 上開著該筆記時移動並立即打字，確認不會出現儲存衝突。
4. 刪除有筆記的筆記本，確認對話框顯示筆記數量，確認後筆記全部進入垃圾桶。
5. 與 Mac 同步：一台改筆記本名稱、另一台同時移動筆記，確認兩邊結果一致且沒有衝突副本。
