using System.Globalization;
using System.Text;
using System.Text.RegularExpressions;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.Web.WebView2.Core;
using Notepad.Core;
using Windows.System;
using Windows.UI;

namespace Notepad.Controls;

public sealed partial class PreviewView : UserControl
{
    private const string AppHost = "app.notepad";
    private const string VaultHost = "vault.notepad";
    private const string PageHost = "page.notepad";

    private static readonly UTF8Encoding Utf8NoBom = new(encoderShouldEmitUTF8Identifier: false);

    private static readonly Regex VaultAttrRegex = new(
        @"(?i)\b(src|href)\s*=\s*([""'])vault://",
        RegexOptions.Compiled);

    private static readonly string PreviewPagesDir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "Notepad", "preview");

    private static readonly string WebViewUserDataDir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "Notepad", "WebView2");

    // 保留各分頁預覽捲動位置，即使切回編輯模式卸載 WebView2 後再回來也能還原。
    private static readonly Dictionary<string, double> SavedScrollPositions = new(StringComparer.Ordinal);
    private static string? cachedTemplateHtml;

    public static readonly DependencyProperty TabIdProperty = DependencyProperty.Register(
        nameof(TabId), typeof(string), typeof(PreviewView),
        new PropertyMetadata("", (sender, args) => ((PreviewView)sender).OnTabIdChanged((string?)args.OldValue, (string?)args.NewValue)));

    public static readonly DependencyProperty MarkdownProperty = DependencyProperty.Register(
        nameof(Markdown), typeof(string), typeof(PreviewView),
        new PropertyMetadata("", (sender, _) => ((PreviewView)sender).ScheduleRender()));

    public static readonly DependencyProperty ThemeIdProperty = DependencyProperty.Register(
        nameof(ThemeId), typeof(string), typeof(PreviewView),
        new PropertyMetadata("default-light", (sender, _) => ((PreviewView)sender).ScheduleRender()));

    public static readonly DependencyProperty VaultPathProperty = DependencyProperty.Register(
        nameof(VaultPath), typeof(string), typeof(PreviewView),
        new PropertyMetadata("", (sender, _) => ((PreviewView)sender).ScheduleRender()));

    private readonly DispatcherQueueTimer scrollCaptureTimer;
    private readonly string pagePrefix = Guid.NewGuid().ToString("N");
    private Task<bool>? initTask;
    private bool isInitialized;
    private bool isClosed;
    private bool isLoaded;
    private bool isPageReady;
    private bool hasRestoredScroll;
    private bool pendingPrint;
    private bool updatingContent;
    private ulong renderGeneration;
    private ulong? navigationId;
    private string? requestedPageUrl;
    private string? pagePath;
    private string? mappedVaultPath;
    private string? lastRenderedTabId;
    private string? lastRenderedMarkdown;
    private string? lastRenderedThemeId;
    private string? lastRenderedVaultPath;
    private double pendingScrollToRestore;
    private double latestScrollY;

    public PreviewView()
    {
        InitializeComponent();

        scrollCaptureTimer = DispatcherQueue.CreateTimer();
        scrollCaptureTimer.Interval = TimeSpan.FromSeconds(1.5);
        scrollCaptureTimer.IsRepeating = true;
        scrollCaptureTimer.Tick += ScrollCaptureTimer_Tick;

        Loaded += PreviewView_Loaded;
        Unloaded += PreviewView_Unloaded;
    }

    public string TabId
    {
        get => (string)GetValue(TabIdProperty);
        set => SetValue(TabIdProperty, value);
    }

    public string Markdown
    {
        get => (string)GetValue(MarkdownProperty);
        set => SetValue(MarkdownProperty, value);
    }

    public string ThemeId
    {
        get => (string)GetValue(ThemeIdProperty);
        set => SetValue(ThemeIdProperty, value);
    }

    public string VaultPath
    {
        get => (string)GetValue(VaultPathProperty);
        set => SetValue(VaultPathProperty, value);
    }

    public event Action<string, double>? ScrollPositionChanged;
    public event Action<string, Exception>? ErrorOccurred;
    internal event Action<string>? ShortcutInvoked;

    public void UpdateContent(string tabId, string markdown, string themeId, string vaultPath)
    {
        updatingContent = true;
        try
        {
            TabId = tabId;
            Markdown = markdown;
            ThemeId = themeId;
            VaultPath = vaultPath;
        }
        finally
        {
            updatingContent = false;
        }
        ScheduleRender();
    }

    public static void ClearSavedScrollPosition(string tabId)
    {
        if (!string.IsNullOrEmpty(tabId))
        {
            SavedScrollPositions.Remove(tabId);
        }
    }

    internal void PrintWhenReady()
    {
        if (isClosed)
        {
            return;
        }

        if (!isPageReady)
        {
            pendingPrint = true;
            return;
        }

        pendingPrint = false;
        try
        {
            WebView.CoreWebView2?.ShowPrintUI(CoreWebView2PrintDialogKind.System);
        }
        catch (Exception error)
        {
            ErrorOccurred?.Invoke("無法列印筆記", error);
        }
    }

    public async Task<double?> CaptureScrollPositionAsync()
    {
        var y = await ReadCurrentScrollYAsync();
        if (y is { } value && !string.IsNullOrEmpty(TabId))
        {
            SaveScrollPosition(TabId, value);
        }
        return y;
    }

    public void CloseWebView()
    {
        if (isClosed)
        {
            return;
        }

        isClosed = true;
        scrollCaptureTimer.Stop();
        scrollCaptureTimer.Tick -= ScrollCaptureTimer_Tick;

        if (hasRestoredScroll && !string.IsNullOrEmpty(TabId))
        {
            SaveScrollPosition(TabId, latestScrollY);
        }

        if (WebView.CoreWebView2 is { } core)
        {
            core.NavigationStarting -= CoreWebView2_NavigationStarting;
            core.NavigationCompleted -= CoreWebView2_NavigationCompleted;
            core.NewWindowRequested -= CoreWebView2_NewWindowRequested;
            core.WebMessageReceived -= CoreWebView2_WebMessageReceived;
        }

        try
        {
            WebView.Close();
        }
        catch
        {
        }
        DeletePage(pagePath);
    }

    private void PreviewView_Loaded(object sender, RoutedEventArgs args)
    {
        isLoaded = true;
        if (!isClosed)
        {
            ScheduleRender();
        }
    }

    private void PreviewView_Unloaded(object sender, RoutedEventArgs args)
    {
        isLoaded = false;
        scrollCaptureTimer.Stop();

        if (hasRestoredScroll && !string.IsNullOrEmpty(TabId))
        {
            SaveScrollPosition(TabId, latestScrollY);
        }
    }

    private void OnTabIdChanged(string? oldTabId, string? newTabId)
    {
        scrollCaptureTimer.Stop();
        if (hasRestoredScroll && !string.IsNullOrEmpty(oldTabId))
        {
            SaveScrollPosition(oldTabId, latestScrollY);
        }

        var restored = !string.IsNullOrEmpty(newTabId) && SavedScrollPositions.TryGetValue(newTabId, out var saved)
            ? saved
            : 0d;
        pendingScrollToRestore = restored;
        latestScrollY = restored;
        hasRestoredScroll = false;
        isPageReady = false;
        pendingPrint = false;
        lastRenderedTabId = null;

        ScheduleRender();
    }

    private async Task<bool> EnsureInitializedAsync()
    {
        if (isClosed)
        {
            return false;
        }

        if (isInitialized && WebView.CoreWebView2 is not null)
        {
            return true;
        }

        initTask ??= InitializeCoreWebView2Async();
        return await initTask;
    }

    private async Task<bool> InitializeCoreWebView2Async()
    {
        try
        {
            Directory.CreateDirectory(PreviewPagesDir);
            Directory.CreateDirectory(WebViewUserDataDir);

            // 免安裝模式可能位於唯讀目錄，指定使用者資料夾至 %LOCALAPPDATA%\Notepad\WebView2。
            if (string.IsNullOrEmpty(Environment.GetEnvironmentVariable("WEBVIEW2_USER_DATA_FOLDER")))
            {
                Environment.SetEnvironmentVariable("WEBVIEW2_USER_DATA_FOLDER", WebViewUserDataDir);
            }

            await WebView.EnsureCoreWebView2Async();
            if (isClosed || WebView.CoreWebView2 is not { } core)
            {
                return false;
            }

            core.Settings.IsStatusBarEnabled = false;
            core.Settings.IsBuiltInErrorPageEnabled = false;
            core.Settings.AreBrowserAcceleratorKeysEnabled = false;
#if !DEBUG
            core.Settings.AreDevToolsEnabled = false;
#endif

            var appPreviewDir = Path.Combine(AppContext.BaseDirectory, "Preview");
            if (Directory.Exists(appPreviewDir))
            {
                core.SetVirtualHostNameToFolderMapping(
                    AppHost, appPreviewDir, CoreWebView2HostResourceAccessKind.Allow);
            }

            core.SetVirtualHostNameToFolderMapping(
                PageHost, PreviewPagesDir, CoreWebView2HostResourceAccessKind.Allow);

            EnsureVaultHostMapping(core, VaultPath);

            core.NavigationStarting += CoreWebView2_NavigationStarting;
            core.NavigationCompleted += CoreWebView2_NavigationCompleted;
            core.NewWindowRequested += CoreWebView2_NewWindowRequested;
            core.WebMessageReceived += CoreWebView2_WebMessageReceived;

            // WebView2 取得焦點時，按鍵可能由網頁端先接收。
            await core.AddScriptToExecuteOnDocumentCreatedAsync($$"""
                if (window === window.top && location.origin === "https://{{PageHost}}") {
                  window.addEventListener("keydown", e => {
                    if (!e.ctrlKey || e.altKey || e.metaKey) return;
                    const key = e.key.toLowerCase();
                    const shortcut = key === "p" ? (e.shiftKey ? "toggle" : "print") :
                        key === "," && !e.shiftKey ? "settings" : null;
                    if (shortcut) {
                      e.preventDefault();
                      if (!e.repeat) window.chrome.webview.postMessage(shortcut);
                    }
                  }, true);
                }
                """);
            if (isClosed)
            {
                return false;
            }

            isInitialized = true;
            return true;
        }
        catch (Exception error)
        {
            initTask = null;
            if (!isClosed)
            {
                ErrorOccurred?.Invoke("無法初始化預覽元件（請確認系統已安裝 WebView2 Runtime）", error);
            }
            return false;
        }
    }

    private void EnsureVaultHostMapping(CoreWebView2 core, string? vaultPath)
    {
        if (string.IsNullOrWhiteSpace(vaultPath) || !Directory.Exists(vaultPath))
        {
            return;
        }

        if (string.Equals(mappedVaultPath, vaultPath, StringComparison.OrdinalIgnoreCase))
        {
            return;
        }

        core.SetVirtualHostNameToFolderMapping(
            VaultHost, vaultPath, CoreWebView2HostResourceAccessKind.DenyCors);
        mappedVaultPath = vaultPath;
    }

    private void ScheduleRender()
    {
        if (!isLoaded || isClosed || updatingContent)
        {
            return;
        }

        var tabId = TabId ?? "";
        var markdown = Markdown ?? "";
        var themeId = string.IsNullOrWhiteSpace(ThemeId) ? "default-light" : ThemeId;
        var vaultPath = VaultPath ?? "";

        if (string.Equals(lastRenderedTabId, tabId, StringComparison.Ordinal) &&
            string.Equals(lastRenderedMarkdown, markdown, StringComparison.Ordinal) &&
            string.Equals(lastRenderedThemeId, themeId, StringComparison.Ordinal) &&
            string.Equals(lastRenderedVaultPath, vaultPath, StringComparison.OrdinalIgnoreCase))
        {
            return;
        }

        var isSameTabRerender = string.Equals(lastRenderedTabId, tabId, StringComparison.Ordinal);
        lastRenderedTabId = tabId;
        lastRenderedMarkdown = markdown;
        lastRenderedThemeId = themeId;
        lastRenderedVaultPath = vaultPath;

        var generation = ++renderGeneration;
        isPageReady = false;
        requestedPageUrl = null;
        navigationId = null;
        scrollCaptureTimer.Stop();

        _ = RenderCoreAsync(tabId, markdown, themeId, vaultPath, isSameTabRerender, generation);
    }

    private async Task RenderCoreAsync(
        string tabId,
        string markdown,
        string themeId,
        string vaultPath,
        bool isSameTabRerender,
        ulong generation)
    {
        string? renderedPage = null;
        try
        {
            if (isSameTabRerender && hasRestoredScroll && isInitialized)
            {
                if (await ReadCurrentScrollYAsync() is { } currentY)
                {
                    if (isClosed || generation != renderGeneration)
                    {
                        return;
                    }
                    latestScrollY = currentY;
                    if (!string.IsNullOrEmpty(tabId))
                    {
                        SaveScrollPosition(tabId, currentY);
                    }
                }
                pendingScrollToRestore = latestScrollY;
            }
            else if (!isSameTabRerender)
            {
                var saved = !string.IsNullOrEmpty(tabId) && SavedScrollPositions.TryGetValue(tabId, out var y) ? y : 0d;
                pendingScrollToRestore = saved;
                latestScrollY = saved;
                hasRestoredScroll = false;
            }

            if (!await EnsureInitializedAsync() || isClosed || generation != renderGeneration)
            {
                return;
            }

            var core = WebView.CoreWebView2;
            if (core is null)
            {
                return;
            }

            EnsureVaultHostMapping(core, vaultPath);

            var fileName = $"{pagePrefix}-{generation}.html";
            var outputPath = Path.Combine(PreviewPagesDir, fileName);
            renderedPage = outputPath;

            var backgroundHex = await Task.Run(() =>
            {
                var preview = CoreApi.RenderPreview(markdown, themeId);
                var palette = CoreApi.EditorColors(themeId);
                var html = ComposeHtmlPage(preview);
                WriteFileAtomic(outputPath, html);
                return palette.Background;
            });

            if (isClosed || generation != renderGeneration || WebView.CoreWebView2 is null)
            {
                return;
            }

            if (TryParseHexColor(backgroundHex, out var bgColor))
            {
                WebView.DefaultBackgroundColor = bgColor;
            }

            requestedPageUrl = $"https://{PageHost}/{fileName}";
            core.Navigate(requestedPageUrl);
            DeletePage(pagePath);
            pagePath = outputPath;
            renderedPage = null;
        }
        catch (Exception error)
        {
            if (!isClosed && generation == renderGeneration)
            {
                ErrorOccurred?.Invoke("無法渲染預覽頁面", error);
            }
        }
        finally
        {
            DeletePage(renderedPage);
        }
    }

    private static string ComposeHtmlPage(PreviewContent content)
    {
        var safeTheme = string.Equals(content.DataTheme, "dark", StringComparison.OrdinalIgnoreCase)
            ? "dark"
            : "light";
        var rewrittenBody = RewriteVaultUrls(content.BodyHtml);
        var template = LoadTemplateHtml();

        if (template is null)
        {
            return BuildFallbackHtml(content.ThemeCss, rewrittenBody, safeTheme);
        }

        var page = template;

        // 1. 僅替換開頭標籤中的 data-theme，不動內嵌腳本以維持 CSP SHA-256 雜湊有效。
        if (!TryReplaceFirst(page, "data-theme=\"light\"", $"data-theme=\"{safeTheme}\"", out page))
        {
            TryReplaceFirst(page, "data-theme=\"dark\"", $"data-theme=\"{safeTheme}\"", out page);
        }

        // 2. 擴充預覽複本的 CSP，允許 app.notepad 與 vault.notepad 載入資源，保留原始 script hash。
        TryReplaceFirst(page,
            "style-src 'self' 'unsafe-inline';",
            $"style-src 'self' https://{AppHost} 'unsafe-inline';",
            out page);
        TryReplaceFirst(page,
            "script-src 'self' '",
            $"script-src 'self' https://{AppHost} '",
            out page);
        TryReplaceFirst(page,
            "img-src 'self' vault: data:;",
            $"img-src 'self' https://{AppHost} https://{VaultHost} vault: data:;",
            out page);
        TryReplaceFirst(page,
            "font-src 'self' data:;",
            $"font-src 'self' https://{AppHost} data:;",
            out page);

        // 3. 改由 https://app.notepad/ 載入 style.css 與 mermaid.min.js（僅修改複本的標籤屬性）。
        TryReplaceFirst(page, "href=\"style.css\"", $"href=\"https://{AppHost}/style.css\"", out page);
        TryReplaceFirst(page, "src=\"mermaid.min.js\"", $"src=\"https://{AppHost}/mermaid.min.js\"", out page);

        // 4. 替換主題 CSS 變數。
        TryReplaceFirst(page, "/*THEME_VARS*/", content.ThemeCss, out page);

        // 5. 最後替換正文 HTML，避免筆記內容含上述字串干擾前面替換。
        TryReplaceFirst(page, "<!--BODY-->", rewrittenBody, out page);

        return page;
    }

    private static string RewriteVaultUrls(string bodyHtml) =>
        VaultAttrRegex.Replace(bodyHtml, $"$1=$2https://{VaultHost}/");

    private static string? LoadTemplateHtml()
    {
        if (cachedTemplateHtml is not null)
        {
            return cachedTemplateHtml;
        }

        var templatePath = Path.Combine(AppContext.BaseDirectory, "Preview", "preview.html");
        if (!File.Exists(templatePath))
        {
            return null;
        }

        cachedTemplateHtml = File.ReadAllText(templatePath, Encoding.UTF8);
        return cachedTemplateHtml;
    }

    private static string BuildFallbackHtml(string themeCss, string bodyHtml, string dataTheme) =>
        $$"""
        <!DOCTYPE html>
        <html lang="zh-Hant" data-theme="{{dataTheme}}">
        <head>
          <meta charset="utf-8" />
          <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; img-src https://{{VaultHost}} data:;" />
          <title>筆記預覽</title>
          <style>
            {{themeCss}}
            body {
              margin: 0;
              padding: 2rem 1.5rem;
              background: var(--bg, #ffffff);
              color: var(--fg, #1f2328);
              font-family: "Segoe UI", "Microsoft JhengHei UI", sans-serif;
              line-height: 1.75;
            }
            main#content {
              max-width: 80ch;
              margin: 0 auto;
            }
          </style>
        </head>
        <body>
          <main id="content">{{bodyHtml}}</main>
        </body>
        </html>
        """;

    private static bool TryReplaceFirst(string source, string search, string replacement, out string result)
    {
        var index = source.IndexOf(search, StringComparison.Ordinal);
        if (index < 0)
        {
            result = source;
            return false;
        }

        result = string.Concat(source.AsSpan(0, index), replacement, source.AsSpan(index + search.Length));
        return true;
    }

    private static void WriteFileAtomic(string destinationPath, string content)
    {
        Directory.CreateDirectory(Path.GetDirectoryName(destinationPath)!);
        var tempPath = destinationPath + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            File.WriteAllText(tempPath, content, Utf8NoBom);
            File.Move(tempPath, destinationPath, overwrite: true);
        }
        finally
        {
            if (File.Exists(tempPath))
            {
                File.Delete(tempPath);
            }
        }
    }

    private static void DeletePage(string? path)
    {
        if (path is null)
        {
            return;
        }

        try
        {
            File.Delete(path);
        }
        catch (IOException)
        {
        }
        catch (UnauthorizedAccessException)
        {
        }
    }

    private void CoreWebView2_NavigationStarting(CoreWebView2 sender, CoreWebView2NavigationStartingEventArgs args)
    {
        if (!Uri.TryCreate(args.Uri, UriKind.Absolute, out var uri))
        {
            args.Cancel = true;
            return;
        }

        if (string.Equals(args.Uri, "about:blank", StringComparison.OrdinalIgnoreCase))
        {
            return;
        }

        if (string.Equals(uri.GetLeftPart(UriPartial.Query), requestedPageUrl, StringComparison.Ordinal))
        {
            navigationId = args.NavigationId;
            return;
        }

        args.Cancel = true;
        if (IsExternalUri(uri))
        {
            _ = Launcher.LaunchUriAsync(uri);
        }
    }

    private void CoreWebView2_WebMessageReceived(CoreWebView2 sender, CoreWebView2WebMessageReceivedEventArgs args)
    {
        if (isClosed || !isPageReady || !Uri.TryCreate(args.Source, UriKind.Absolute, out var source) ||
            !string.Equals(source.GetLeftPart(UriPartial.Query), requestedPageUrl, StringComparison.Ordinal))
        {
            return;
        }

        var shortcut = args.WebMessageAsJson switch
        {
            "\"toggle\"" => "toggle",
            "\"print\"" => "print",
            "\"settings\"" => "settings",
            _ => null
        };
        if (shortcut is not null)
        {
            DispatcherQueue.TryEnqueue(() =>
            {
                if (!isClosed && isPageReady)
                {
                    ShortcutInvoked?.Invoke(shortcut);
                }
            });
        }
    }

    private void CoreWebView2_NewWindowRequested(CoreWebView2 sender, CoreWebView2NewWindowRequestedEventArgs args)
    {
        args.Handled = true;
        if (Uri.TryCreate(args.Uri, UriKind.Absolute, out var uri) && IsExternalUri(uri))
        {
            _ = Launcher.LaunchUriAsync(uri);
        }
    }

    private async void CoreWebView2_NavigationCompleted(CoreWebView2 sender, CoreWebView2NavigationCompletedEventArgs args)
    {
        if (isClosed || navigationId != args.NavigationId)
        {
            return;
        }

        if (!args.IsSuccess)
        {
            isPageReady = false;
            ErrorOccurred?.Invoke("無法載入預覽頁面", new IOException(args.WebErrorStatus.ToString()));
            return;
        }

        var restoreY = pendingScrollToRestore;
        hasRestoredScroll = true;
        latestScrollY = restoreY;

        if (restoreY > 0)
        {
            try
            {
                var yText = restoreY.ToString("R", CultureInfo.InvariantCulture);
                await sender.ExecuteScriptAsync(
                    $"window.scrollTo(0, {yText}); requestAnimationFrame(function () {{ window.scrollTo(0, {yText}); }});");
            }
            catch
            {
            }
        }

        if (!isLoaded || isClosed || navigationId != args.NavigationId)
        {
            return;
        }

        isPageReady = true;
        scrollCaptureTimer.Start();
        if (pendingPrint)
        {
            PrintWhenReady();
        }
    }

    private static bool IsExternalUri(Uri uri)
    {
        if (string.Equals(uri.Host, PageHost, StringComparison.OrdinalIgnoreCase) ||
            string.Equals(uri.Host, AppHost, StringComparison.OrdinalIgnoreCase) ||
            string.Equals(uri.Host, VaultHost, StringComparison.OrdinalIgnoreCase))
        {
            return false;
        }

        return string.Equals(uri.Scheme, "http", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(uri.Scheme, "https", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(uri.Scheme, "mailto", StringComparison.OrdinalIgnoreCase);
    }

    private async void ScrollCaptureTimer_Tick(DispatcherQueueTimer sender, object args)
    {
        if (!hasRestoredScroll || !isPageReady || !isLoaded || isClosed)
        {
            return;
        }

        var generation = renderGeneration;
        if (await ReadCurrentScrollYAsync() is { } y && !isClosed && generation == renderGeneration)
        {
            latestScrollY = y;
            if (!string.IsNullOrEmpty(TabId))
            {
                SaveScrollPosition(TabId, y);
            }
        }
    }

    private async Task<double?> ReadCurrentScrollYAsync()
    {
        if (isClosed || !isInitialized || WebView.CoreWebView2 is not { } core)
        {
            return null;
        }

        try
        {
            var raw = await core.ExecuteScriptAsync("window.scrollY");
            if (double.TryParse(raw, NumberStyles.Float, CultureInfo.InvariantCulture, out var y) && double.IsFinite(y))
            {
                return Math.Max(0, y);
            }
        }
        catch
        {
        }

        return null;
    }

    private void SaveScrollPosition(string tabId, double scrollY)
    {
        var clamped = double.IsFinite(scrollY) ? Math.Max(0, scrollY) : 0d;
        if (SavedScrollPositions.TryGetValue(tabId, out var existing) && Math.Abs(existing - clamped) < 1.0)
        {
            return;
        }

        SavedScrollPositions[tabId] = clamped;
        ScrollPositionChanged?.Invoke(tabId, clamped);
    }

    private static bool TryParseHexColor(string? hex, out Color color)
    {
        color = default;
        if (string.IsNullOrWhiteSpace(hex))
        {
            return false;
        }

        var span = hex.AsSpan().Trim();
        if (span.Length > 0 && span[0] == '#')
        {
            span = span[1..];
        }

        if (span.Length == 6 &&
            byte.TryParse(span[0..2], NumberStyles.HexNumber, CultureInfo.InvariantCulture, out var r) &&
            byte.TryParse(span[2..4], NumberStyles.HexNumber, CultureInfo.InvariantCulture, out var g) &&
            byte.TryParse(span[4..6], NumberStyles.HexNumber, CultureInfo.InvariantCulture, out var b))
        {
            color = Microsoft.UI.ColorHelper.FromArgb(255, r, g, b);
            return true;
        }

        return false;
    }
}
