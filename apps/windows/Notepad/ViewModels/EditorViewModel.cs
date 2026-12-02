using CommunityToolkit.Mvvm.ComponentModel;
using Microsoft.UI.Dispatching;
using Notepad.Core;

namespace Notepad.ViewModels;

public sealed partial class EditorViewModel : ObservableObject
{
    internal static IReadOnlyList<string> ImageExtensions { get; } =
        [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp", ".ico", ".svg",
         ".tif", ".tiff", ".avif", ".heic", ".heif"];

    private readonly NoteTabViewModel tab;
    private readonly NotepadCore core;
    private readonly DispatcherQueueTimer saveTimer;
    private readonly SemaphoreSlim saveGate = new(1);
    private string savedText = "";
    private CancellationTokenSource? highlightDelay;
    private int highlightGeneration;
    private int selectionGeneration;
    private Task? loadTask;
    private bool isClosed;
    private int editRevision;
    private uint selectionStart;
    private uint selectionEnd;

    internal EditorViewModel(NoteTabViewModel tab, AppViewModel app, NotepadCore core)
    {
        this.tab = tab;
        App = app;
        this.core = core;
        saveTimer = app.DispatcherQueue.CreateTimer();
        saveTimer.IsRepeating = false;
        saveTimer.Tick += SaveTimer_Tick;
    }

    internal AppViewModel App { get; }
    internal string Text { get; private set; } = "";
    internal int DocumentVersion { get; private set; }
    internal string ThemeId { get; private set; } = "";
    internal EditorPalette? Palette { get; private set; }
    internal bool HasPendingChanges => Text != savedText || saveGate.CurrentCount == 0;
    internal event Action<HighlightResult, string>? HighlightReady;
    internal event Action? DocumentReplaced;

    [ObservableProperty]
    private bool isLoaded;

    [ObservableProperty]
    private WordStats? documentStats;

    [ObservableProperty]
    private WordStats? selectionStats;

    [ObservableProperty]
    private FormatStateInfo? formatState;

    [ObservableProperty]
    private DateTimeOffset? lastSaved;

    internal Task LoadAsync()
    {
        if (IsLoaded || isClosed)
        {
            return Task.CompletedTask;
        }
        return loadTask is { IsCompleted: false } loading ? loading : (loadTask = LoadCoreAsync());
    }

    private async Task LoadCoreAsync()
    {
        while (!isClosed && !IsLoaded)
        {
            var id = tab.Id;
            try
            {
                var document = await Task.Run(() => core.ReadNote(id));
                if (!isClosed && id == tab.Id)
                {
                    ReplaceFromDisk(document);
                }
            }
            catch (Exception error)
            {
                if (!isClosed && id == tab.Id)
                {
                    App.ReportError("無法讀取筆記", error);
                    return;
                }
            }
        }
    }

    internal async Task ReloadFromDiskAsync()
    {
        if (loadTask is { IsCompleted: false } loading)
        {
            await loading;
        }
        if (isClosed || !IsLoaded || HasPendingChanges)
        {
            return;
        }

        var id = tab.Id;
        var revision = editRevision;
        var document = await Task.Run(() => core.ReadNote(id));
        if (!isClosed && tab.Id == id && editRevision == revision && !HasPendingChanges)
        {
            ReplaceFromDisk(document);
        }
    }

    internal static string NormalizeLineEndings(string text) =>
        text.Replace("\r\n", "\n", StringComparison.Ordinal).Replace('\r', '\n');

    internal void ReplaceFromDisk(NoteDocument document)
    {
        var text = NormalizeLineEndings(document.Text);
        var replaced = IsLoaded && Text != text;
        if (!IsLoaded || replaced)
        {
            DocumentVersion++;
            editRevision++;
        }
        Text = savedText = text;
        tab.Title = document.Summary.Title;
        LastSaved = document.Summary.ModifiedUnix > 0
            ? DateTimeOffset.FromUnixTimeSeconds(document.Summary.ModifiedUnix) : null;
        IsLoaded = true;
        if (replaced)
        {
            DocumentReplaced?.Invoke();
        }
        ScheduleHighlight();
    }

    internal void SetText(string text)
    {
        if (!IsLoaded || isClosed || Text == text)
        {
            return;
        }

        Text = text;
        editRevision++;
        saveTimer.Stop();
        saveTimer.Interval = TimeSpan.FromSeconds(App.AutosaveDelaySeconds);
        saveTimer.Start();
        ScheduleHighlight();
    }

    internal async Task<bool> FlushAsync()
    {
        saveTimer.Stop();
        await saveGate.WaitAsync();
        try
        {
            while (!isClosed && IsLoaded && Text != savedText)
            {
                var snapshot = Text;
                var id = tab.Id;
                var saved = await Task.Run(() => core.SaveNote(id, snapshot));
                savedText = snapshot;
                tab.Title = saved.Title;
                LastSaved = saved.ModifiedUnix > 0
                    ? DateTimeOffset.FromUnixTimeSeconds(saved.ModifiedUnix) : DateTimeOffset.Now;
                App.Sync.NoteEdited();
            }
            return true;
        }
        catch (Exception error)
        {
            App.ReportError("無法儲存筆記", error);
            return false;
        }
        finally
        {
            saveGate.Release();
        }
    }

    internal void SetTheme(string family, bool isDark)
    {
        var themeId = CoreApi.ResolveTheme(family, isDark);
        if (ThemeId != themeId)
        {
            Palette = CoreApi.EditorColors(themeId);
            ThemeId = themeId;
        }
        ScheduleHighlight();
    }

    internal async void UpdateSelection(uint start, uint end, bool textChanged = false)
    {
        if (!IsLoaded || isClosed || (!textChanged && start == selectionStart && end == selectionEnd))
        {
            return;
        }

        selectionStart = start;
        selectionEnd = end;
        var generation = ++selectionGeneration;
        var snapshot = Text;
        if (start == end)
        {
            SelectionStats = null;
        }

        // 拖曳選取時會連續重算，合併事件以免每次移動都跨 FFI 複製全文。
        await Task.Delay(25);
        if (isClosed || generation != selectionGeneration)
        {
            return;
        }

        try
        {
            var state = await Task.Run(() =>
                (Format: CoreApi.FormatState(snapshot, start),
                 Stats: start == end ? null : CoreApi.WordStatsRange(snapshot, start, end)));
            if (!isClosed && generation == selectionGeneration)
            {
                FormatState = state.Format;
                SelectionStats = state.Stats;
            }
        }
        catch (Exception error)
        {
            if (!isClosed && generation == selectionGeneration)
            {
                App.ReportError("無法更新筆記選取狀態", error);
            }
        }
    }

    internal async void ScheduleHighlight()
    {
        highlightDelay?.Cancel();
        if (!IsLoaded || isClosed || ThemeId.Length == 0)
        {
            return;
        }

        using var delay = new CancellationTokenSource();
        highlightDelay = delay;
        var generation = ++highlightGeneration;
        var snapshot = Text;
        var themeId = ThemeId;
        try
        {
            await Task.Delay(50, delay.Token);
            var result = await Task.Run(() =>
                (Highlight: CoreApi.Highlight(snapshot, themeId), Stats: CoreApi.WordStats(snapshot)), delay.Token);
            if (!isClosed && generation == highlightGeneration)
            {
                DocumentStats = result.Stats;
                HighlightReady?.Invoke(result.Highlight, snapshot);
            }
        }
        catch (OperationCanceledException) when (delay.IsCancellationRequested)
        {
        }
        catch (Exception error)
        {
            if (!isClosed && generation == highlightGeneration)
            {
                App.ReportError("無法更新筆記上色", error);
            }
        }
        finally
        {
            if (ReferenceEquals(highlightDelay, delay))
            {
                highlightDelay = null;
            }
        }
    }

    internal Task<string> AddAssetFromPathAsync(string path)
    {
        var id = tab.Id;
        return Task.Run(() => core.AddAssetFromPath(id, path));
    }

    internal Task<string> AddAssetAsync(byte[] bytes, string extension)
    {
        var id = tab.Id;
        return Task.Run(() => core.AddAsset(id, bytes, extension));
    }

    private async void SaveTimer_Tick(DispatcherQueueTimer sender, object args) => await FlushAsync();

    internal void Close()
    {
        isClosed = true;
        saveTimer.Stop();
        saveTimer.Tick -= SaveTimer_Tick;
        highlightDelay?.Cancel();
        Text = savedText = "";
    }
}
