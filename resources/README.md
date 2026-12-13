# 預覽資源說明（`resources/`）

此資料夾存放 macOS、iOS／iPadOS 的 WKWebView 與 CLI 預覽共用的前端資源與主題設定檔。

## 檔案清單

| 路徑 | 用途 |
|---|---|
| `preview.html` | 獨立預覽頁 HTML 範本。包含嚴格 CSP、`<style id="theme-vars">/*THEME_VARS*/</style>` 與 `<main id="content"><!--BODY--></main>` 佔位符、`<html>` 上的 `data-theme` 屬性（`light`／`dark`），以及內嵌腳本（程式碼複製按鈕、Mermaid 按需動態載入／初始化與逐區塊錯誤處理、外部連結補上 `rel="noopener"`）。 |
| `style.css` | 預覽頁樣式表。使用 `notepad-theme` 產生的全部 22 個 CSS 變數（附預設淺／深色 fallback），含中文友善字型堆疊、約 40 個中文字（`80ch`）置中內文寬度、codebox 標題列與水平捲動、Mermaid 置中，以及 `@media print` 白底黑字列印規則。 |
| `mermaid.min.js` | Mermaid **11.17.2** 官方 UMD 打包檔（MIT 授權），會定義 `window.mermaid`；`preview.html` 僅在頁面含有 `pre.mermaid` 區塊時動態載入此檔，並以 `startOnLoad:false`、`securityLevel:"strict"`、`flowchart.htmlLabels:false` 初始化後呼叫 `mermaid.run()`。 |
| `themes/*.toml` | 內建淺色／深色配色主題定義（Default、Solarized、Nord），由 `notepad-theme` 讀取並轉為 CSS 變數。 |

## 範本替換約定（App 與 CLI）

載入 `preview.html` 產生實際預覽頁時，替換下列三個位置：

1. `data-theme="light"` → 依外觀替換為 `data-theme="light"` 或 `data-theme="dark"`
2. `/*THEME_VARS*/` → 替換為 `Theme::to_css_variables()` 產生的 `:root { ... }` 區塊
3. `<!--BODY-->` → 替換為 `notepad_markdown::render(...)` 產生的 HTML 片段

預覽範本使用 `lang="en"`，頁面標題為 `Note Preview`。程式碼按鈕使用 `Copy`、`Copied`、`Copy failed`，Mermaid 的載入與渲染錯誤提示也使用英文。

App 預覽保留 CSP 並從資源目錄載入樣式與 Mermaid。CLI 的 `render` 輸出則內嵌樣式與 Mermaid 並移除 CSP meta，產生供本機瀏覽器開啟的獨立 HTML。相對圖片路徑以原始筆記所屬的 Vault 為基準，找不到 Vault 時以原始筆記的資料夾為準。

> **CSP 雜湊提醒**：`preview.html` 的 CSP `script-src` 只允許同資料夾腳本（`'self'`）與該份內嵌 `<script>` 的 SHA-256 雜湊（不啟用 `'unsafe-inline'`）。日後若修改 `preview.html` 內的 `<script>` 內容，請重新計算雜湊並更新 `<meta http-equiv="Content-Security-Policy">` 中的 `'sha256-...'`：
>
> ```bash
> python3 -c 'import base64, hashlib, re; m = re.search(rb"<script>(.*?)</script>", open("resources/preview.html", "rb").read(), re.S); print("sha256-" + base64.b64encode(hashlib.sha256(m.group(1)).digest()).decode())'
> ```

## Mermaid 版本與更新方式

- **目前版本**：`11.17.2`（升級前需確認 `initialize`／`run` API 與 `preview.html` 相容）
- **來源**：`https://cdn.jsdelivr.net/npm/mermaid@11.17.2/dist/mermaid.min.js`
- **SHA-256（hex）**：`581ed7d74bd9048d0e3a91363927d72ef22942d7722546b27f7cc29e35390eb8`
- **SHA-256（base64，與 jsDelivr 公布值一致）**：`WB7X10vZBI0OOpE2OSfXLvIpQtdyJUayf3zCnjU5Drg=`
- **大小**：約 3.5 MB
- **下載日期**：2026-12-02

### 更新步驟

```bash
VER=11.17.2
curl -fsSL "https://cdn.jsdelivr.net/npm/mermaid@${VER}/dist/mermaid.min.js" -o resources/mermaid.min.js
sha256sum resources/mermaid.min.js                       # macOS：shasum -a 256
openssl dgst -sha256 -binary resources/mermaid.min.js | base64
curl -s "https://data.jsdelivr.com/v1/packages/npm/mermaid@${VER}?structure=flat"   # 比對 /dist/mermaid.min.js 的 hash
```

更新後請同步修改本節的版本、雜湊與日期，並在預覽中確認流程圖可正常顯示（`cargo run -p notepad-cli -- render <含 mermaid 的筆記>.md` 後用瀏覽器開啟）。
