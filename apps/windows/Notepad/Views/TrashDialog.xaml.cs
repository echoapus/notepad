using System.Globalization;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Notepad.Core;

namespace Notepad.Views;

public sealed partial class TrashDialog : ContentDialog
{
    private static readonly CultureInfo TraditionalChinese = CultureInfo.GetCultureInfo("zh-Hant-TW");

    private readonly NotepadCore core;
    private readonly Action? onChanged;
    private readonly List<TrashEntry> entries = [];
    private string? restoringId;
    private bool isLoading;
    private bool isEmptying;
    private bool isClosed;

    public TrashDialog(NotepadCore core, Action? onChanged = null)
    {
        this.core = core;
        this.onChanged = onChanged;
        InitializeComponent();
        Closing += (_, args) => args.Cancel = IsWorking;
    }

    public bool HasChanges { get; private set; }

    private bool IsWorking => restoringId is not null || isEmptying;

    private async void TrashDialog_Opened(ContentDialog sender, ContentDialogOpenedEventArgs args)
    {
        isClosed = false;
        await LoadEntriesAsync();
    }

    private void TrashDialog_Closed(ContentDialog sender, ContentDialogClosedEventArgs args)
    {
        isClosed = true;
        ConfirmEmptyFlyout.Hide();
    }

    private async void RetryButton_Click(object sender, RoutedEventArgs args) => await LoadEntriesAsync();

    private void CancelEmptyButton_Click(object sender, RoutedEventArgs args) => ConfirmEmptyFlyout.Hide();

    private async void ConfirmEmptyButton_Click(object sender, RoutedEventArgs args)
    {
        ConfirmEmptyFlyout.Hide();
        await EmptyTrashAsync();
    }

    private async Task LoadEntriesAsync()
    {
        if (isLoading || isClosed)
        {
            return;
        }

        isLoading = true;
        SetError(null);
        RefreshUI();

        try
        {
            var loaded = await Task.Run(core.ListTrash);
            if (isClosed)
            {
                return;
            }

            entries.Clear();
            entries.AddRange(loaded
                .OrderByDescending(entry => entry.DeletedUnix)
                .ThenBy(entry => entry.Title, StringComparer.CurrentCultureIgnoreCase)
                .ThenBy(entry => entry.Id, StringComparer.Ordinal));
        }
        catch (Exception error)
        {
            if (!isClosed)
            {
                SetError(FormatError(error, "無法讀取垃圾桶內容。"));
            }
        }
        finally
        {
            isLoading = false;
            if (!isClosed)
            {
                RefreshUI();
            }
        }
    }

    private async Task RestoreEntryAsync(TrashEntry entry)
    {
        if (IsWorking || isLoading || isClosed)
        {
            return;
        }

        var entryId = entry.Id;
        var title = DisplayTitle(entry);
        restoringId = entryId;
        SetError(null);
        SetStatus(null);
        RefreshUI();

        try
        {
            await Task.Run(() => core.RestoreNote(entryId));
            if (isClosed)
            {
                return;
            }

            entries.RemoveAll(item => item.Id == entryId);
            HasChanges = true;
            SetStatus($"已救回「{title}」。");
            onChanged?.Invoke();
        }
        catch (Exception error)
        {
            if (!isClosed)
            {
                SetError(FormatError(error, $"無法救回「{title}」。"));
            }
        }
        finally
        {
            if (restoringId == entryId)
            {
                restoringId = null;
            }
            if (!isClosed)
            {
                RefreshUI();
            }
        }
    }

    private async Task EmptyTrashAsync()
    {
        if (IsWorking || isLoading || isClosed)
        {
            return;
        }

        isEmptying = true;
        SetError(null);
        SetStatus(null);
        RefreshUI();

        try
        {
            var count = await Task.Run(core.EmptyTrash);
            if (isClosed)
            {
                return;
            }

            entries.Clear();
            HasChanges = true;
            SetStatus($"已永久刪除 {count} 個項目。");
            onChanged?.Invoke();
        }
        catch (Exception error)
        {
            if (!isClosed)
            {
                SetError(FormatError(error, "無法清空垃圾桶，請稍後再試。"));
            }
        }
        finally
        {
            isEmptying = false;
            if (!isClosed)
            {
                RefreshUI();
            }
        }
    }

    private void RefreshUI()
    {
        CountText.Text = entries.Count > 0 ? $"共 {entries.Count} 則筆記" : "目前沒有項目";

        LoadingPanel.Visibility = isLoading && entries.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        EmptyPanel.Visibility = !isLoading && entries.Count == 0 ? Visibility.Visible : Visibility.Collapsed;
        ListScrollViewer.Visibility = entries.Count > 0 ? Visibility.Visible : Visibility.Collapsed;

        EmptyingRing.IsActive = isEmptying;
        EmptyingRing.Visibility = isEmptying ? Visibility.Visible : Visibility.Collapsed;
        EmptyAllButton.IsEnabled = entries.Count > 0 && !IsWorking && !isLoading;
        RetryButton.IsEnabled = !isLoading && !IsWorking;

        RebuildEntryRows();
    }

    private void RebuildEntryRows()
    {
        EntriesPanel.Children.Clear();
        var secondaryBrush = GetThemeBrush("TextFillColorSecondaryBrush");
        var dividerBrush = GetThemeBrush("DividerStrokeColorDefaultBrush");

        for (var i = 0; i < entries.Count; i++)
        {
            var entry = entries[i];
            EntriesPanel.Children.Add(BuildEntryRow(entry, secondaryBrush));
            if (i < entries.Count - 1)
            {
                EntriesPanel.Children.Add(new Border
                {
                    Height = 1,
                    Background = dividerBrush
                });
            }
        }
    }

    private UIElement BuildEntryRow(TrashEntry entry, Brush? secondaryBrush)
    {
        var title = DisplayTitle(entry);
        var folder = string.IsNullOrEmpty(entry.OriginalFolder) ? "根目錄" : entry.OriginalFolder;
        var deletedLabel = entry.DeletedUnix > 0
            ? $"刪除於 {DateTimeOffset.FromUnixTimeSeconds(entry.DeletedUnix).ToLocalTime().ToString("yyyy/M/d HH:mm", TraditionalChinese)}"
            : "刪除時間未知";

        var row = new Grid { Padding = new Thickness(0, 4, 0, 4) };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var info = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
        var titleBlock = new TextBlock
        {
            Text = title,
            FontWeight = Microsoft.UI.Text.FontWeights.Medium,
            TextTrimming = TextTrimming.CharacterEllipsis
        };
        ToolTipService.SetToolTip(titleBlock, title);
        info.Children.Add(titleBlock);

        var metaBlock = new TextBlock
        {
            Text = $"{folder} · {deletedLabel}",
            FontSize = 12,
            Foreground = secondaryBrush,
            TextTrimming = TextTrimming.CharacterEllipsis
        };
        ToolTipService.SetToolTip(metaBlock, $"{folder} · {deletedLabel}");
        info.Children.Add(metaBlock);
        row.Children.Add(info);

        if (restoringId == entry.Id)
        {
            var ring = new ProgressRing
            {
                Width = 16,
                Height = 16,
                IsActive = true,
                Margin = new Thickness(8, 0, 0, 0),
                VerticalAlignment = VerticalAlignment.Center
            };
            Grid.SetColumn(ring, 1);
            row.Children.Add(ring);
        }

        var restoreButton = new Button
        {
            Content = "救回",
            IsEnabled = !IsWorking && !isLoading,
            Margin = new Thickness(8, 0, 0, 0),
            VerticalAlignment = VerticalAlignment.Center
        };
        restoreButton.Click += async (_, _) => await RestoreEntryAsync(entry);
        Grid.SetColumn(restoreButton, 2);
        row.Children.Add(restoreButton);

        return row;
    }

    private void SetError(string? message)
    {
        ErrorText.Text = message ?? "";
        ErrorBanner.Visibility = string.IsNullOrEmpty(message) ? Visibility.Collapsed : Visibility.Visible;
        if (!string.IsNullOrEmpty(message))
        {
            StatusText.Visibility = Visibility.Collapsed;
        }
    }

    private void SetStatus(string? message)
    {
        StatusText.Text = message ?? "";
        StatusText.Visibility = string.IsNullOrEmpty(message) ? Visibility.Collapsed : Visibility.Visible;
    }

    private static string DisplayTitle(TrashEntry entry) =>
        string.IsNullOrWhiteSpace(entry.Title) ? "未命名筆記" : entry.Title;

    private static Brush? GetThemeBrush(string resourceKey) =>
        Application.Current.Resources.TryGetValue(resourceKey, out var value) && value is Brush brush
            ? brush
            : null;

    private static string FormatError(Exception error, string fallback) => error switch
    {
        CoreException.NotFound e => $"找不到項目：{e.Message}",
        CoreException.InvalidInput e => $"輸入無效：{e.Message}",
        CoreException.Io e => $"檔案讀寫錯誤：{e.Message}",
        CoreException.Sync e => $"同步失敗：{e.Message}",
        CoreException.Auth e => $"驗證失敗：{e.Message}",
        CoreException.Unsupported e => $"目前平台不支援：{e.Message}",
        _ => fallback
    };
}
