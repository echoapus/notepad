# HamsterNut

[English](README.en.md)｜繁體中文

HamsterNut 是一款 Markdown 筆記 App，支援 macOS、iOS／iPadOS 與 Windows。每篇筆記都是你自己資料夾裡的一個 `.md` 檔，可以透過你自己的 WebDAV 空間在裝置間同步。

> [!WARNING]
> **早期版本（0.1.2-Beta）**：macOS 版正在實機測試；iOS 版只編譯過，尚未完成實機驗收；Windows 版於 2026-12-20 恢復開發，尚未完成實機驗收。發行版 0.1.2-Beta 包含 macOS 版與 Windows 安裝程式。試用前請備份筆記，並使用副本。

## 為什麼做這個 App

- **筆記應該是自己的檔案。** 我不想讓內容綁在某個 App 或專屬格式裡。就算哪天不用 HamsterNut，筆記仍是任何編輯器都能打開的純文字。
- **同步應該用自己的空間。** 我想把筆記放在自己選的 WebDAV 伺服器，不必依賴筆記廠商的雲端或訂閱。
- **現有的 App 太複雜。** 我要的只是好好寫筆記，再加上一個簡單的看板。

## 它能做什麼

- **寫筆記**：直接編輯 Markdown，有語法上色與格式快捷鍵（含待辦清單 `- [ ]`）；按一下切換預覽，支援圖片、程式碼區塊與 Mermaid 流程圖。
- **整理與尋找**：筆記本、釘選、全文搜尋、`[[筆記連結]]` 與反向連結。
- **看板**：用欄與卡片整理事情，底下仍是一篇普通的 Markdown 筆記。
- **行事曆與每日筆記**：從日期找到當天的筆記。
- **匯出**：輸出成 HTML 或 PDF。
- **備份**（macOS）：在 `Settings → Notes Folder` 把所有筆記與圖片存成一個 ZIP。還原時解壓縮，再用 `Change Location…` 選擇該資料夾。

## 它怎麼運作

**一篇筆記就是一個檔案。** 筆記放在一個資料夾（Vault）裡：macOS 由你選擇位置，iOS 放在 App 的 `Documents/Notes`。標題、建立時間和所屬筆記本寫在檔案開頭：

```markdown
---
title: 週末計畫
created: 2026-12-20T09:30:00+08:00
---

- [ ] 買咖啡豆
```

檔名是一組不會改變的 ID，所以改標題或換筆記本都不會搬動檔案。

**看板也是筆記。** 檔案開頭標上 `kanban: true` 後，每個 `##` 標題是一欄，每個 `- [ ]` 項目是一張卡片。拖拉卡片就是在改這份文字。

**搜尋靠本機索引。** App 另外建立一份 SQLite 索引來加快搜尋；它只是副本，刪掉後可以從筆記檔重建。

**同步時會合併，不是直接覆蓋。** App 記住上次同步的版本，再比對兩台裝置各改了什麼：

1. 改在不同地方，自動合併。
2. 改到同一段，另存一份衝突副本，兩邊的內容都留著。
3. 少掉的檔案超過你設定的門檻，先停下來問你要還原還是刪除。

刪除的筆記會先進垃圾桶，保留 30 天。macOS 也可以改用本機資料夾同步。WebDAV 密碼存在系統鑰匙圈。目前沒有端對端加密，放在伺服器上的筆記是一般文字檔。

**核心只寫一次。** 存檔、搜尋、合併與同步都在共用的 Rust 核心；macOS 與 iOS 的介面用 SwiftUI 製作。

## 資料夾裡有什麼

以名為 `MyNotes` 的 Vault 為例：

```text
MyNotes/
├── 01JE8Z3KXQ7M2T5V9B4N6R8WCD.md      一篇筆記
├── 01JE9A0B1C2D3E4F5G6H7J8K9M.md      看板與每日筆記也是 .md
├── 工作/                              你自己建的資料夾（可有可無）
│   └── 01JE7X….md
├── assets/                            筆記裡的圖片
│   └── 01JE8Z3KXQ7M2T5V9B4N6R8WCD/    每篇筆記一個資料夾，名稱是筆記 ID
│       └── 01JE8Z5P….png
├── .notebooks/                        筆記本，一個檔案記一個名稱
│   └── 01JF3K2M4N6P8Q0R2S4T6V8W0X.md
├── .trash/                            垃圾桶
│   ├── 01JE7Y….md                     刪除的筆記
│   ├── 01JE7Y….meta                   原本的位置與刪除時間
│   └── assets/01JE7Y…/                該筆記的圖片
└── .notepad/                          App 內部資料，不會同步
    ├── index.sqlite                   搜尋索引
    └── base/                          上次同步的版本，合併時用來比對
```

- **會同步的**：筆記、`assets/`、`.notebooks/` 和 `.trash/`。`.notepad/` 只留在這台裝置。
- **筆記本不是資料夾**：筆記屬於哪個筆記本，記在筆記開頭的 `notebook` 欄位。App 新增的筆記都放在最外層；你自己建的資料夾裡的 `.md` 也會列出。
- **看不到 `.` 開頭的資料夾**：它們預設是隱藏的，在 Finder 按 `⌘⇧.` 可以顯示。
- **不要手動改 `.notepad/`**：刪掉後 App 會重建，但會失去同步的比對依據；下次同步時，兩邊內容不同的筆記會另存衝突副本。

## 安裝

- **macOS 14+（Apple Silicon）**：從[發行頁面](https://github.com/echoapus/notepad/releases)下載 `HamsterNut-macOS.zip`。App 尚未經 Apple 公證，第一次開啟的步驟見 [macOS 說明](apps/macos/README.md)。
- **iOS／iPadOS 17+**：需在 Mac 上用 Xcode 簽署並安裝，見 [iOS 說明](apps/ios/README.md)。
- **Windows 10／11**：從[發行頁面](https://github.com/echoapus/notepad/releases)下載 `HamsterNut_0.1.2_x64-setup.exe`。安裝程式未簽章，SmartScreen 可能顯示警告。Windows 版尚未完成實機驗收，見 [Windows 說明](apps/windows/README.md)。

## 開發文件

從原始碼建置的步驟見上面各平台說明。設計細節見[架構與設計](docs/ARCHITECTURE.md)，另有 [FFI 契約](docs/FFI.md)、[需求與狀態](docs/RFP.md)與[開發規則](docs/WORKPLAN.md)。

## 授權

[GNU GPL 第 3 版或更新版本](LICENSE)（`GPL-3.0-or-later`）。第三方元件保留各自授權。
