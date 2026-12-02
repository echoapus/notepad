using System.Collections.ObjectModel;
using System.ComponentModel;
using System.Diagnostics;
using CommunityToolkit.Mvvm.ComponentModel;
using CommunityToolkit.Mvvm.Input;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Notepad.Core;
using Notepad.Services;
using Notepad.Views;
using Windows.Storage.Pickers;

namespace Notepad.ViewModels;

public sealed partial class AppViewModel : ObservableObject, IDisposable
{
    private readonly Window window;
    private readonly FrameworkElement dialogHost;
    private readonly Stack<NoteTabViewModel> recentlyClosed = new();
    private Dictionary<string, NoteSummary> notes = new(StringComparer.Ordinal);
    private IReadOnlyList<TreeItemViewModel> unfilteredTree = [];
    private Settings settings = new();
    private bool disposed;
    private bool pendingSyncRefresh;

    internal AppViewModel(Window window, FrameworkElement dialogHost)
    {
        this.window = window;
        this.dialogHost = dialogHost;
        Sync = new SyncViewModel(window.DispatcherQueue);
        Sync.SyncFinished += Sync_SyncFinished;
        Sync.PropertyChanged += Sync_PropertyChanged;
    }

    public SyncViewModel Sync { get; }
    internal NotepadCore? Core { get; private set; }
    internal DispatcherQueue DispatcherQueue => window.DispatcherQueue;
    internal string ThemeFamily => string.IsNullOrWhiteSpace(settings.ThemeFamily) ? "default" : settings.ThemeFamily;
    internal string LastCodeLanguage => settings.LastCodeLanguage ?? settings.DefaultCodeLanguage ?? "";
    internal string EditorFontFamily => settings.EditorFontFamily ?? "";
    internal int TabWidth => Math.Clamp(settings.TabWidth, 1, 8);
    internal double AutosaveDelaySeconds => double.IsFinite(settings.AutosaveDelaySeconds)
        ? Math.Clamp(settings.AutosaveDelaySeconds, 0.5, 10) : 1;
    public bool LimitLineWidth
    {
        get => settings.LimitLineWidth;
        set
        {
            if (settings.LimitLineWidth == value)
            {
                return;
            }
            settings = settings with { LimitLineWidth = value };
            OnPropertyChanged(nameof(LimitLineWidth));
            SaveSession();
        }
    }
    internal double EditorFontSize => double.IsFinite(settings.EditorFontSize)
        ? Math.Clamp(settings.EditorFontSize, 8, 48)
        : 14;
    public TreeOrder CurrentTreeOrder => TreeOrder;
    internal TreeOrder TreeOrder { get; private set; } = TreeOrder.Title;
    public ObservableCollection<TreeItemViewModel> Tree { get; } = new();
    public ObservableCollection<NoteTabViewModel> Tabs { get; } = new();

    public bool HasVault => Core is not null;
    internal bool IsUpdatingTabs { get; private set; }

    [ObservableProperty]
    private string? vaultPath;

    [ObservableProperty]
    private bool isBusy;

    [ObservableProperty]
    private string filter = "";

    [ObservableProperty]
    private string errorMessage = "";

    [ObservableProperty]
    private NoteTabViewModel? selectedTab;

    internal async Task InitializeAsync()
    {
        try
        {
            settings = Settings.Load();
        }
        catch (Exception error)
        {
            ReportError("無法讀取設定", error);
        }

        TreeOrder = settings.SortByCreated ? TreeOrder.Created : TreeOrder.Title;
        ApplyAppearance();
        OnPropertyChanged(nameof(LimitLineWidth));
        if (!string.IsNullOrWhiteSpace(settings.VaultPath))
        {
            await OpenVaultAsync(settings.VaultPath);
        }
    }

    [RelayCommand]
    private Task ChooseVaultAsync() => RunBusyAsync("無法開啟筆記資料夾", async () =>
    {
        var picker = new FolderPicker();
        picker.FileTypeFilter.Add("*");
        WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(window));
        var folder = await picker.PickSingleFolderAsync();
        if (folder is not null && !disposed)
        {
            await LoadVaultAsync(folder.Path);
        }
    });

    [RelayCommand]
    private Task OpenVaultAsync(string? path) => string.IsNullOrWhiteSpace(path)
        ? Task.CompletedTask
        : RunBusyAsync("無法開啟筆記資料夾", () => LoadVaultAsync(path));

    private async Task LoadVaultAsync(string path)
    {
        if (!await FlushEditorsAsync())
        {
            return;
        }

        var order = TreeOrder;
        var opened = await Task.Run(() =>
        {
            if (!Directory.Exists(path))
            {
                throw new DirectoryNotFoundException($"找不到筆記資料夾「{path}」。");
            }

            var core = NotepadCore.Open(path);
            try
            {
                CoreException? purgeError = null;
                try
                {
                    core.PurgeTrash();
                }
                catch (CoreException error)
                {
                    purgeError = error;
                }
                return (Core: core, Path: core.VaultPath(), Root: core.Tree(order), PurgeError: purgeError);
            }
            catch
            {
                core.Dispose();
                throw;
            }
        });

        if (disposed)
        {
            opened.Core.Dispose();
            return;
        }

        var previous = Core;
        var restore = string.Equals(settings.VaultPath, opened.Path, StringComparison.OrdinalIgnoreCase);
        var sameVault = string.Equals(VaultPath, opened.Path, StringComparison.OrdinalIgnoreCase);
        if (!sameVault)
        {
            await Sync.StopAsync();
            pendingSyncRefresh = false;
            if (disposed)
            {
                opened.Core.Dispose();
                return;
            }
        }

        Core = sameVault ? previous : opened.Core;
        VaultPath = opened.Path;
        if (!sameVault)
        {
            recentlyClosed.Clear();
        }
        SetTree(opened.Root);
        UpdateTabs(() =>
        {
            if (sameVault)
            {
                ReconcileTabs();
                return;
            }

            foreach (var tab in Tabs)
            {
                ReleaseTab(tab);
            }
            Tabs.Clear();
            if (restore && settings.OpenTabs is { } savedTabs)
            {
                var restored = new HashSet<string>(StringComparer.Ordinal);
                foreach (var saved in savedTabs)
                {
                    if (saved?.Id is { } id && notes.TryGetValue(id, out var note) && restored.Add(id))
                    {
                        AddTab(note,
                            saved.Mode == NoteTabMode.Preview ? NoteTabMode.Preview : NoteTabMode.Edit);
                    }
                }
            }
            SelectedTab = (restore ? Tabs.FirstOrDefault(tab => tab.Id == settings.SelectedTabId) : null)
                ?? Tabs.FirstOrDefault();
        });
        OnPropertyChanged(nameof(HasVault));
        if (sameVault)
        {
            opened.Core.Dispose();
            Sync.RefreshConflicts();
        }
        else
        {
            previous?.Dispose();
            SyncSettings syncSettings = new();
            try
            {
                syncSettings = SyncSettings.Load(opened.Path);
            }
            catch (Exception error)
            {
                ReportError("無法讀取同步設定", error);
            }
            Sync.Start(opened.Core, syncSettings);
        }

        if (opened.PurgeError is { } error)
        {
            ReportError("無法清理過期的垃圾桶項目", error);
        }
    }

    [RelayCommand]
    private Task ReloadTreeAsync() => WithVaultAsync("無法重新載入筆記", core => RefreshTreeAsync(core, TreeOrder));

    [RelayCommand]
    private Task ChangeTreeOrderAsync(TreeOrder order) => WithVaultAsync("無法變更排序", core =>
        RefreshTreeAsync(core, order));

    private async Task RefreshTreeAsync(NotepadCore core, TreeOrder order,
        string? oldFolderPath = null, string? newFolderPath = null)
    {
        var root = await Task.Run(() => core.Tree(order));
        if (disposed || !ReferenceEquals(Core, core))
        {
            return;
        }

        var oldNotes = notes;
        TreeOrder = order;
        SetTree(root);
        UpdateTabs(() =>
        {
            if (oldFolderPath is not null && newFolderPath is not null)
            {
                var prefix = oldFolderPath + "/";
                var byPath = notes.Values.ToDictionary(note => note.Path, StringComparer.OrdinalIgnoreCase);
                foreach (var tab in Tabs.Concat(recentlyClosed))
                {
                    if (oldNotes.TryGetValue(tab.Id, out var note) &&
                        note.Path.StartsWith(prefix, StringComparison.OrdinalIgnoreCase) &&
                        byPath.TryGetValue(newFolderPath + note.Path[oldFolderPath.Length..], out var moved))
                    {
                        tab.Id = moved.Id;
                    }
                }
            }
            ReconcileTabs();
        });
        Sync.RefreshConflicts();
    }

    private void Sync_SyncFinished(SyncReport report)
    {
        if (report is { Downloaded: 0, Merged: 0, Deleted: 0, Conflicts: 0 })
        {
            return;
        }

        pendingSyncRefresh = true;
        SchedulePendingSyncRefresh();
    }

    private void SchedulePendingSyncRefresh()
    {
        if (pendingSyncRefresh && !disposed && !IsBusy)
        {
            DispatcherQueue.TryEnqueue(async () =>
            {
                if (!pendingSyncRefresh || disposed || IsBusy || Core is null)
                {
                    return;
                }

                pendingSyncRefresh = false;
                await WithVaultAsync("無法載入同步後的筆記", async core =>
                {
                    await RefreshTreeAsync(core, TreeOrder);
                    foreach (var tab in Tabs.ToArray())
                    {
                        if (notes.ContainsKey(tab.Id))
                        {
                            await tab.Editor.ReloadFromDiskAsync();
                        }
                    }
                });
            });
        }
    }

    private void Sync_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName == nameof(SyncViewModel.HasConflicts))
        {
            MarkConflicts();
        }
    }

    private void MarkConflicts()
    {
        var copies = Sync.Conflicts.Select(conflict => conflict.Copy.Id).ToHashSet(StringComparer.Ordinal);
        foreach (var item in Descendants(unfilteredTree))
        {
            item.IsConflict = item.Note is { } note && copies.Contains(note.Id);
        }
    }

    private void SetTree(FolderNode root)
    {
        var expanded = Descendants(unfilteredTree).Where(item => item.IsExpanded)
            .Select(item => item.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        unfilteredTree = TreeItemViewModel.ForFolder(root, "").Children;
        foreach (var folder in Descendants(unfilteredTree).Where(item => item.IsFolder))
        {
            folder.IsExpanded = expanded.Contains(folder.Path);
        }
        notes = Descendants(unfilteredTree).Select(item => item.Note).OfType<NoteSummary>()
            .ToDictionary(note => note.Id, StringComparer.Ordinal);
        MarkConflicts();
        ApplyFilter();
    }

    private static IEnumerable<TreeItemViewModel> Descendants(IEnumerable<TreeItemViewModel> items)
    {
        foreach (var item in items)
        {
            yield return item;
            foreach (var child in Descendants(item.Children))
            {
                yield return child;
            }
        }
    }

    partial void OnFilterChanged(string value) => ApplyFilter();

    private void ApplyFilter()
    {
        var query = Filter.Trim();
        Tree.Clear();
        foreach (var item in FilterItems(unfilteredTree, query))
        {
            Tree.Add(item);
        }
    }

    private static IEnumerable<TreeItemViewModel> FilterItems(IEnumerable<TreeItemViewModel> items, string query)
    {
        foreach (var item in items)
        {
            if (query.Length == 0 || item.Title.Contains(query, StringComparison.CurrentCultureIgnoreCase))
            {
                yield return item;
            }
            else if (item.IsFolder)
            {
                var matches = FilterItems(item.Children, query).ToArray();
                if (matches.Length > 0)
                {
                    yield return item.WithChildren(matches);
                }
            }
        }
    }

    [RelayCommand]
    private void OpenNote(TreeItemViewModel? item)
    {
        if (item?.Note is { } note)
        {
            OpenNote(note.Id);
        }
    }

    public void OpenNote(string id)
    {
        if (!IsBusy && notes.TryGetValue(id, out var note))
        {
            OpenTab(note);
        }
    }

    private void OpenTab(NoteSummary note, NoteTabMode mode = NoteTabMode.Edit)
    {
        UpdateTabs(() =>
        {
            SelectedTab = Tabs.FirstOrDefault(tab => tab.Id == note.Id) ?? AddTab(note, mode);
        });
    }

    private NoteTabViewModel AddTab(NoteSummary note, NoteTabMode mode)
    {
        var tab = new NoteTabViewModel(this, Core!, note.Id, note.Title, mode);
        tab.PropertyChanged += Tab_PropertyChanged;
        Tabs.Add(tab);
        return tab;
    }

    [RelayCommand]
    private Task CloseTabAsync(NoteTabViewModel? tab)
    {
        if (tab is null || IsBusy || !Tabs.Contains(tab))
        {
            return Task.CompletedTask;
        }

        return RunBusyAsync("無法關閉分頁", async () =>
        {
            if (await tab.Editor.FlushAsync() && !disposed)
            {
                recentlyClosed.Push(tab);
                UpdateTabs(() => RemoveTab(tab));
            }
        });
    }

    [RelayCommand]
    private void ReopenClosedTab()
    {
        if (IsBusy)
        {
            return;
        }

        while (recentlyClosed.TryPop(out var tab))
        {
            if (notes.TryGetValue(tab.Id, out var note) && Tabs.All(open => open.Id != tab.Id))
            {
                OpenTab(note, tab.Mode);
                return;
            }
        }
    }

    private void RemoveTab(NoteTabViewModel tab)
    {
        var index = Tabs.IndexOf(tab);
        ReleaseTab(tab);
        Tabs.RemoveAt(index);
        if (ReferenceEquals(SelectedTab, tab))
        {
            SelectedTab = Tabs.ElementAtOrDefault(Math.Min(index, Tabs.Count - 1));
        }
    }

    private void ReleaseTab(NoteTabViewModel tab)
    {
        tab.PropertyChanged -= Tab_PropertyChanged;
        tab.Editor.Close();
    }

    private void ReconcileTabs()
    {
        foreach (var tab in Tabs.ToArray())
        {
            if (notes.TryGetValue(tab.Id, out var note))
            {
                tab.Title = note.Title;
            }
            else if (!tab.Editor.HasPendingChanges)
            {
                RemoveTab(tab);
            }
        }
    }

    private void UpdateTabs(Action update)
    {
        IsUpdatingTabs = true;
        try
        {
            update();
            OnPropertyChanged(nameof(SelectedTab));
        }
        finally
        {
            IsUpdatingTabs = false;
        }
        SaveSession();
    }

    partial void OnSelectedTabChanged(NoteTabViewModel? oldValue, NoteTabViewModel? newValue)
    {
        _ = oldValue?.Editor.FlushAsync();
        if (!IsUpdatingTabs)
        {
            SaveSession();
        }
    }

    private void Tab_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName == nameof(NoteTabViewModel.Mode))
        {
            SaveSession();
        }
    }

    internal async Task<bool> FlushEditorsAsync()
    {
        var saved = true;
        foreach (var tab in Tabs.ToArray())
        {
            saved &= await tab.Editor.FlushAsync();
        }
        return saved;
    }

    internal async Task<bool> FlushForWindowCloseAsync()
    {
        if (IsBusy || disposed)
        {
            return false;
        }

        IsBusy = true;
        try
        {
            // 先讓 AppWindow.Closing 結束，再由 MainWindow 以程式關閉。
            await Task.Yield();
            if (!await FlushEditorsAsync())
            {
                return false;
            }
            await Sync.StopAsync();
            pendingSyncRefresh = false;
            return true;
        }
        finally
        {
            IsBusy = false;
            SchedulePendingSyncRefresh();
        }
    }

    internal void RememberCodeLanguage(string token)
    {
        settings = settings with { LastCodeLanguage = token };
        SaveSession();
    }

    internal void AdjustEditorFontSize(int delta)
    {
        var size = Math.Clamp(EditorFontSize + delta, 8, 48);
        if (size == EditorFontSize)
        {
            return;
        }
        settings = settings with { EditorFontSize = size };
        OnPropertyChanged(nameof(EditorFontSize));
        SaveSession();
    }

    internal async Task<string?> PickImageAsync(EditorViewModel editor)
    {
        string? asset = null;
        await WithVaultAsync("無法插入圖片", async _ =>
        {
            var picker = new FileOpenPicker { SuggestedStartLocation = PickerLocationId.PicturesLibrary };
            foreach (var extension in EditorViewModel.ImageExtensions)
            {
                picker.FileTypeFilter.Add(extension);
            }
            WinRT.Interop.InitializeWithWindow.Initialize(picker, WinRT.Interop.WindowNative.GetWindowHandle(window));
            if (await picker.PickSingleFileAsync() is { } image && !disposed)
            {
                asset = await editor.AddAssetFromPathAsync(image.Path);
            }
        });
        return asset;
    }

    internal Task ImportEditorImagesAsync(Func<Task> import) =>
        WithVaultAsync("無法匯入圖片", _ => import());

    internal void SaveSession()
    {
        if (disposed || VaultPath is null)
        {
            return;
        }

        settings = settings with
        {
            VaultPath = VaultPath,
            SortByCreated = TreeOrder == TreeOrder.Created,
            OpenTabs = Tabs.Select(tab => new SavedTab(tab.Id, tab.Mode)).ToArray(),
            SelectedTabId = SelectedTab?.Id
        };
        try
        {
            settings.Save();
        }
        catch (Exception error)
        {
            ReportError("無法儲存設定", error);
        }
    }

    [RelayCommand]
    private Task NewNoteAsync(TreeItemViewModel? folder) => WithVaultAsync("無法新增筆記", async core =>
    {
        var parent = folder?.Path ?? "";
        var note = await Task.Run(() => core.CreateNote("未命名筆記", parent));
        Sync.NoteEdited();
        if (!disposed)
        {
            OpenTab(note);
            await RefreshTreeAsync(core, TreeOrder);
        }
    });

    [RelayCommand]
    private Task NewFolderAsync(TreeItemViewModel? folder) =>
        WithVaultAsync("無法新增資料夾", async core =>
        {
            if (await PromptForNameAsync("新增資料夾", "資料夾名稱") is { } name && !disposed)
            {
                await Task.Run(() => core.CreateFolder(folder?.Path ?? "", name));
                await RefreshTreeAsync(core, TreeOrder);
            }
        });

    [RelayCommand]
    private Task RenameNoteAsync(TreeItemViewModel? item) => WithVaultAsync("無法重新命名筆記", async core =>
    {
        if (item?.Note is { } note &&
            await PromptForNameAsync("重新命名筆記", "筆記標題", note.Title) is { } title && !disposed)
        {
            var tab = Tabs.FirstOrDefault(tab => tab.Id == note.Id);
            if (tab is not null && !await tab.Editor.FlushAsync())
            {
                return;
            }
            var renamed = await Task.Run(() =>
            {
                var summary = core.RenameNote(note.Id, title);
                return tab is null ? null : core.ReadNote(summary.Id);
            });
            Sync.NoteEdited();
            if (!disposed)
            {
                if (tab is not null && renamed is not null)
                {
                    tab.Editor.ReplaceFromDisk(renamed);
                }
                await RefreshTreeAsync(core, TreeOrder);
            }
        }
    });

    [RelayCommand]
    private Task RenameFolderAsync(TreeItemViewModel? item) => WithVaultAsync("無法重新命名資料夾", async core =>
    {
        if (item is { IsFolder: true } &&
            await PromptForNameAsync("重新命名資料夾", "資料夾名稱", item.Title) is { } name && !disposed &&
            await FlushEditorsAsync())
        {
            var newPath = await Task.Run(() => core.RenameFolder(item.Path, name));
            Sync.NoteEdited();
            await RefreshTreeAsync(core, TreeOrder, item.Path, newPath);
        }
    });

    [RelayCommand]
    private Task DeleteNoteAsync(TreeItemViewModel? item) => WithVaultAsync("無法刪除筆記", async core =>
    {
        if (item?.Note is { } note)
        {
            var tab = Tabs.FirstOrDefault(tab => tab.Id == note.Id);
            if (tab is not null && !await tab.Editor.FlushAsync())
            {
                return;
            }
            await Task.Run(() => core.DeleteNote(note.Id));
            Sync.NoteEdited();
            if (!disposed)
            {
                notes.Remove(note.Id);
                UpdateTabs(ReconcileTabs);
                await RefreshTreeAsync(core, TreeOrder);
            }
        }
    });

    [RelayCommand]
    private Task DeleteFolderAsync(TreeItemViewModel? item) => WithVaultAsync("無法刪除資料夾", async core =>
    {
        if (item is { IsFolder: true })
        {
            await Task.Run(() => core.DeleteFolder(item.Path));
            await RefreshTreeAsync(core, TreeOrder);
        }
    });

    [RelayCommand]
    private Task MoveNoteAsync(TreeItemViewModel? item) => PromptToMoveAsync(item);

    [RelayCommand]
    private Task MoveFolderAsync(TreeItemViewModel? item) => PromptToMoveAsync(item);

    private Task PromptToMoveAsync(TreeItemViewModel? item) => WithVaultAsync("無法移動項目", async core =>
    {
        if (item is null)
        {
            return;
        }

        var destinations = Descendants(unfilteredTree).Where(folder => folder.IsFolder)
            .Select(folder => folder.Path).Prepend("").Where(path => CanMoveTo(item, path)).ToArray();
        if (destinations.Length == 0)
        {
            return;
        }

        var picker = new ComboBox
        {
            Header = "目的地",
            ItemsSource = destinations.Select(path => path.Length == 0 ? "筆記資料夾（根目錄）" : path).ToArray(),
            SelectedIndex = 0,
            HorizontalAlignment = HorizontalAlignment.Stretch
        };
        var dialog = CreateDialog(item.IsFolder ? "移動資料夾" : "移動筆記", picker, "移動");
        if (await dialog.ShowAsync() == ContentDialogResult.Primary && !disposed)
        {
            await MoveAsync(core, item, destinations[picker.SelectedIndex]);
        }
    });

    internal static bool CanMoveTo(TreeItemViewModel item, string destination) =>
        !string.Equals(item.ParentPath, destination, StringComparison.OrdinalIgnoreCase) &&
        (!item.IsFolder || (!string.Equals(item.Path, destination, StringComparison.OrdinalIgnoreCase) &&
            !destination.StartsWith(item.Path + "/", StringComparison.OrdinalIgnoreCase)));

    internal Task DropItemAsync(TreeItemViewModel item, string destination) =>
        WithVaultAsync("無法移動項目", core => MoveAsync(core, item, destination));

    private async Task MoveAsync(NotepadCore core, TreeItemViewModel item, string destination)
    {
        if (!CanMoveTo(item, destination) || !await FlushEditorsAsync())
        {
            return;
        }

        if (item.Note is { } note)
        {
            var moved = await Task.Run(() => core.MoveNote(note.Id, destination));
            Sync.NoteEdited();
            if (!disposed && note.Id != moved.Id)
            {
                foreach (var tab in Tabs.Concat(recentlyClosed).Where(tab => tab.Id == note.Id))
                {
                    tab.Id = moved.Id;
                }
                SaveSession();
            }
            await RefreshTreeAsync(core, TreeOrder);
        }
        else
        {
            var newPath = await Task.Run(() => core.MoveFolder(item.Path, destination));
            Sync.NoteEdited();
            await RefreshTreeAsync(core, TreeOrder, item.Path, newPath);
        }
    }

    [RelayCommand]
    private void RevealInExplorer(TreeItemViewModel? item)
    {
        if (VaultPath is not { } vault)
        {
            return;
        }

        try
        {
            var path = Path.GetFullPath(Path.Combine(vault, item?.Path ?? ""));
            var explorer = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Windows), "explorer.exe");
            using var process = Process.Start(explorer, item is null ? $"\"{path}\"" : $"/select,\"{path}\"");
        }
        catch (Exception error)
        {
            ReportError("無法在檔案總管中顯示項目", error);
        }
    }

    [RelayCommand]
    private Task ShowTrashAsync() => WithVaultAsync("無法讀取垃圾桶", async core =>
    {
        var dialog = new TrashDialog(core, Sync.NoteEdited)
        {
            XamlRoot = dialogHost.XamlRoot,
            RequestedTheme = dialogHost.RequestedTheme
        };
        await dialog.ShowAsync();
        if (dialog.HasChanges && !disposed)
        {
            await RefreshTreeAsync(core, TreeOrder);
        }
    });

    [RelayCommand]
    private async Task ShowSettingsAsync()
    {
        var changeVault = false;
        await WithVaultAsync("無法開啟設定", async core =>
        {
            if (!await FlushEditorsAsync())
            {
                return;
            }

            ContentDialog? dialog = null;
            dialog = SettingsPage.CreateDialog(dialogHost.XamlRoot, core, VaultPath, Sync,
                new SettingsPreferences(ThemeFamily, settings.Appearance, EditorFontFamily, EditorFontSize,
                    LimitLineWidth, TabWidth, AutosaveDelaySeconds, settings.DefaultCodeLanguage),
                changeVault: () =>
                {
                    changeVault = true;
                    dialog!.Hide();
                },
                onPreferencesChanged: preferences =>
                {
                    ApplyPreferences(preferences);
                    dialog!.RequestedTheme = dialogHost.RequestedTheme;
                },
                onTrashChanged: () => pendingSyncRefresh = true);
            dialog.RequestedTheme = dialogHost.RequestedTheme;
            await dialog.ShowAsync();
        });

        if (changeVault && !disposed)
        {
            await ChooseVaultCommand.ExecuteAsync(null);
        }
    }

    private void ApplyPreferences(SettingsPreferences preferences)
    {
        var old = settings;
        settings = settings with
        {
            ThemeFamily = preferences.ThemeFamily,
            Appearance = preferences.Appearance,
            EditorFontFamily = preferences.EditorFontFamily,
            EditorFontSize = preferences.EditorFontSize,
            LimitLineWidth = preferences.LimitLineWidth,
            TabWidth = preferences.TabWidth,
            AutosaveDelaySeconds = preferences.AutosaveDelaySeconds,
            DefaultCodeLanguage = preferences.DefaultCodeLanguage,
            LastCodeLanguage = old.DefaultCodeLanguage == preferences.DefaultCodeLanguage ? old.LastCodeLanguage : null
        };
        ApplyAppearance();
        if (old.ThemeFamily != settings.ThemeFamily)
            OnPropertyChanged(nameof(ThemeFamily));
        if (old.EditorFontFamily != settings.EditorFontFamily)
            OnPropertyChanged(nameof(EditorFontFamily));
        if (old.EditorFontSize != settings.EditorFontSize)
            OnPropertyChanged(nameof(EditorFontSize));
        if (old.LimitLineWidth != settings.LimitLineWidth)
            OnPropertyChanged(nameof(LimitLineWidth));
        if (old.TabWidth != settings.TabWidth)
            OnPropertyChanged(nameof(TabWidth));
        SaveSession();
    }

    private void ApplyAppearance() => dialogHost.RequestedTheme = settings.Appearance switch
    {
        "light" => ElementTheme.Light,
        "dark" => ElementTheme.Dark,
        _ => ElementTheme.Default
    };

    private async Task<string?> PromptForNameAsync(string title, string label, string value = "")
    {
        var input = new TextBox { Header = label, Text = value };
        var dialog = CreateDialog(title, input, "確定");
        dialog.IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(value);
        input.TextChanged += (_, _) => dialog.IsPrimaryButtonEnabled = !string.IsNullOrWhiteSpace(input.Text);
        input.Loaded += (_, _) => input.SelectAll();
        return await dialog.ShowAsync() == ContentDialogResult.Primary ? input.Text.Trim() : null;
    }

    private ContentDialog CreateDialog(string title, object content, string primary = "") => new()
    {
        XamlRoot = dialogHost.XamlRoot,
        RequestedTheme = dialogHost.RequestedTheme,
        Title = title,
        Content = content,
        CloseButtonText = primary.Length == 0 ? "關閉" : "取消",
        PrimaryButtonText = primary,
        DefaultButton = primary.Length == 0 ? ContentDialogButton.Close : ContentDialogButton.Primary
    };

    private Task WithVaultAsync(string description, Func<NotepadCore, Task> action) =>
        Core is { } core ? RunBusyAsync(description, () => action(core)) : Task.CompletedTask;

    private async Task RunBusyAsync(string description, Func<Task> action)
    {
        if (IsBusy || disposed)
        {
            return;
        }

        IsBusy = true;
        ErrorMessage = "";
        try
        {
            await action();
        }
        catch (Exception error)
        {
            if (!disposed)
            {
                ReportError(description, error);
            }
        }
        finally
        {
            IsBusy = false;
            if (disposed)
            {
                Core?.Dispose();
                Core = null;
            }
            SchedulePendingSyncRefresh();
        }
    }

    internal void ReportError(string description, Exception error)
    {
        if (!disposed)
        {
            ErrorMessage = $"{description}。{error.Message}";
        }
    }

    public void Dispose()
    {
        if (disposed)
        {
            return;
        }

        disposed = true;
        Sync.SyncFinished -= Sync_SyncFinished;
        Sync.PropertyChanged -= Sync_PropertyChanged;
        Sync.Dispose();
        foreach (var tab in Tabs)
        {
            ReleaseTab(tab);
        }
        if (!IsBusy)
        {
            Core?.Dispose();
            Core = null;
        }
    }
}
