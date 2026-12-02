using System.Collections.Specialized;
using System.ComponentModel;
using System.Globalization;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Notepad.Core;
using Notepad.ViewModels;

namespace Notepad.Controls;

public sealed partial class StatusBar : UserControl
{
    private static readonly CultureInfo TraditionalChinese = CultureInfo.GetCultureInfo("zh-Hant-TW");

    public static readonly DependencyProperty SyncProperty = DependencyProperty.Register(
        nameof(Sync), typeof(SyncViewModel), typeof(StatusBar),
        new PropertyMetadata(null, (sender, _) => ((StatusBar)sender).AttachSync()));

    private readonly DispatcherQueueTimer savedTimeTimer;
    private SyncViewModel? attachedSync;
    private bool inVisualTree;
    private uint? words;
    private uint? selectionWords;
    private DateTimeOffset? lastSaved;

    public StatusBar()
    {
        InitializeComponent();

        savedTimeTimer = DispatcherQueue.CreateTimer();
        savedTimeTimer.Interval = TimeSpan.FromSeconds(30);
        savedTimeTimer.IsRepeating = true;
        savedTimeTimer.Tick += (_, _) => UpdateSavedTimeText();

        Loaded += (_, _) =>
        {
            inVisualTree = true;
            AttachSync();
            UpdateWordAndTimeSection();
            UpdateTimerState();
        };

        Unloaded += (_, _) =>
        {
            inVisualTree = false;
            savedTimeTimer.Stop();
            ConflictFlyout.Hide();
            AttachSync();
        };
    }

    public SyncViewModel? Sync
    {
        get => (SyncViewModel?)GetValue(SyncProperty);
        set => SetValue(SyncProperty, value);
    }

    public Action<string>? OpenNote { get; set; }

    internal void SetEditorStats(uint? words, uint? selectionWords, DateTimeOffset? lastSaved)
    {
        this.words = words;
        this.selectionWords = selectionWords;
        this.lastSaved = lastSaved;
        UpdateWordAndTimeSection();
        UpdateTimerState();
    }

    private void UpdateTimerState()
    {
        if (inVisualTree && lastSaved.HasValue)
        {
            if (!savedTimeTimer.IsRunning)
            {
                savedTimeTimer.Start();
            }
        }
        else
        {
            savedTimeTimer.Stop();
        }
    }

    private void AttachSync()
    {
        if (attachedSync is { } old)
        {
            old.PropertyChanged -= Sync_PropertyChanged;
            old.Conflicts.CollectionChanged -= Conflicts_CollectionChanged;
        }

        attachedSync = inVisualTree ? Sync : null;

        if (attachedSync is { } current)
        {
            current.PropertyChanged += Sync_PropertyChanged;
            current.Conflicts.CollectionChanged += Conflicts_CollectionChanged;
        }

        UpdateSyncSection();
    }

    private void Sync_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName is nameof(SyncViewModel.Status)
            or nameof(SyncViewModel.IsEnabled)
            or nameof(SyncViewModel.LastSyncTime)
            or nameof(SyncViewModel.HasConflicts))
        {
            UpdateSyncSection();
        }
    }

    private void Conflicts_CollectionChanged(object? sender, NotifyCollectionChangedEventArgs args)
    {
        UpdateSyncSection();
        if (attachedSync is null || attachedSync.Conflicts.Count == 0)
        {
            ConflictFlyout.Hide();
        }
        else if (ConflictFlyout.IsOpen)
        {
            PopulateConflictList();
        }
    }

    private void UpdateWordAndTimeSection()
    {
        var hasWords = selectionWords.HasValue || words.HasValue;
        var hasSaved = lastSaved.HasValue;

        if (selectionWords is { } sel)
        {
            WordCountText.Text = $"選取 {sel.ToString("N0", TraditionalChinese)} 字";
            var help = words is { } documentTotal
                ? $"已選取 {sel.ToString("N0", TraditionalChinese)} 字，全文共 {documentTotal.ToString("N0", TraditionalChinese)} 字"
                : $"已選取 {sel.ToString("N0", TraditionalChinese)} 字";
            ToolTipService.SetToolTip(WordCountText, help);
            WordCountText.Visibility = Visibility.Visible;
        }
        else if (words is { } total)
        {
            WordCountText.Text = $"{total.ToString("N0", TraditionalChinese)} 字";
            ToolTipService.SetToolTip(WordCountText, null);
            WordCountText.Visibility = Visibility.Visible;
        }
        else
        {
            WordCountText.Text = "";
            ToolTipService.SetToolTip(WordCountText, null);
            WordCountText.Visibility = Visibility.Collapsed;
        }

        DotAfterWords.Visibility = hasWords && hasSaved ? Visibility.Visible : Visibility.Collapsed;
        UpdateSavedTimeText();
        DotBeforeSync.Visibility = hasWords || hasSaved ? Visibility.Visible : Visibility.Collapsed;
    }

    private void UpdateSavedTimeText()
    {
        if (lastSaved is not { } saved)
        {
            SavedTimeText.Text = "";
            ToolTipService.SetToolTip(SavedTimeText, null);
            SavedTimeText.Visibility = Visibility.Collapsed;
            return;
        }

        SavedTimeText.Text = FormatRelativeSavedTime(saved, DateTimeOffset.Now);
        ToolTipService.SetToolTip(
            SavedTimeText,
            $"上次儲存：{saved.ToLocalTime().ToString("yyyy/M/d HH:mm", TraditionalChinese)}");
        SavedTimeText.Visibility = Visibility.Visible;
    }

    private void UpdateSyncSection()
    {
        var sync = attachedSync ?? Sync;
        var conflictCount = sync?.Conflicts.Count ?? 0;
        ConflictButton.Visibility = conflictCount > 0 ? Visibility.Visible : Visibility.Collapsed;
        ConflictButtonText.Text = $"⚠ {conflictCount} 個衝突";

        if (sync is null)
        {
            SyncButton.IsEnabled = false;
            SyncProgressRing.IsActive = false;
            SyncProgressRing.Visibility = Visibility.Collapsed;
            SyncIcon.Glyph = "\uE895";
            SyncIcon.Visibility = Visibility.Visible;
            SyncStatusLabel.Text = "尚未設定同步";
            SetSyncBrush("TextFillColorTertiaryBrush");
            ToolTipService.SetToolTip(SyncButton, "尚未啟用同步，可在設定中設定同步帳號");
            return;
        }

        SyncButton.IsEnabled = sync.IsEnabled && !sync.IsSyncing;
        ToolTipService.SetToolTip(SyncButton, sync.StatusToolTip);

        switch (sync.Status)
        {
            case SyncStatus.Syncing:
                SyncProgressRing.IsActive = true;
                SyncProgressRing.Visibility = Visibility.Visible;
                SyncIcon.Visibility = Visibility.Collapsed;
                SyncStatusLabel.Text = sync.StatusText;
                SetSyncBrush("TextFillColorSecondaryBrush");
                break;

            case SyncStatus.Offline:
                SyncProgressRing.IsActive = false;
                SyncProgressRing.Visibility = Visibility.Collapsed;
                SyncIcon.Glyph = "\uE7BA";
                SyncIcon.Visibility = Visibility.Visible;
                SyncStatusLabel.Text = sync.StatusText;
                SetSyncBrush("TextFillColorSecondaryBrush");
                break;

            case SyncStatus.Error:
                SyncProgressRing.IsActive = false;
                SyncProgressRing.Visibility = Visibility.Collapsed;
                SyncIcon.Glyph = "\uEA39";
                SyncIcon.Visibility = Visibility.Visible;
                SyncStatusLabel.Text = "同步失敗";
                SetSyncBrush("SystemFillColorCriticalBrush");
                break;

            default:
                SyncProgressRing.IsActive = false;
                SyncProgressRing.Visibility = Visibility.Collapsed;
                SyncIcon.Glyph = "\uE895";
                SyncIcon.Visibility = Visibility.Visible;
                SyncStatusLabel.Text = sync.StatusText;
                SetSyncBrush(sync.IsEnabled ? "TextFillColorSecondaryBrush" : "TextFillColorTertiaryBrush");
                break;
        }
    }

    private void SetSyncBrush(string resourceKey)
    {
        if (Application.Current.Resources.TryGetValue(resourceKey, out var value) && value is Brush brush)
        {
            SyncIcon.Foreground = brush;
            SyncStatusLabel.Foreground = brush;
        }
    }

    private void SyncButton_Click(object sender, RoutedEventArgs args) => (attachedSync ?? Sync)?.SyncNow();

    private void ConflictFlyout_Opening(object sender, object args) => PopulateConflictList();

    private void PopulateConflictList()
    {
        ConflictListPanel.Children.Clear();
        var conflicts = (attachedSync ?? Sync)?.Conflicts;
        if (conflicts is null || conflicts.Count == 0)
        {
            ConflictFlyoutCountText.Text = "";
            ConflictListPanel.Children.Add(new TextBlock
            {
                Text = "目前沒有同步衝突。",
                FontSize = 13,
                Foreground = GetThemeBrush("TextFillColorSecondaryBrush"),
                HorizontalAlignment = HorizontalAlignment.Center,
                Margin = new Thickness(0, 8, 0, 8)
            });
            return;
        }

        ConflictFlyoutCountText.Text = $"{conflicts.Count} 個衝突";

        for (var i = 0; i < conflicts.Count; i++)
        {
            ConflictListPanel.Children.Add(BuildConflictRow(conflicts[i]));
            if (i < conflicts.Count - 1)
            {
                ConflictListPanel.Children.Add(new Border
                {
                    Height = 1,
                    Background = GetThemeBrush("DividerStrokeColorDefaultBrush")
                });
            }
        }
    }

    private UIElement BuildConflictRow(ConflictInfo conflict)
    {
        var secondaryBrush = GetThemeBrush("TextFillColorSecondaryBrush");
        var container = new StackPanel { Spacing = 6 };

        var copyTitle = DisplayTitle(conflict.Copy);
        var copyRow = new Grid();
        copyRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        copyRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var copyInfo = new StackPanel { Spacing = 2, VerticalAlignment = VerticalAlignment.Center };
        var copyTitleText = new TextBlock
        {
            Text = copyTitle,
            FontWeight = Microsoft.UI.Text.FontWeights.Medium,
            TextTrimming = TextTrimming.CharacterEllipsis,
            MaxLines = 2,
            TextWrapping = TextWrapping.WrapWholeWords
        };
        ToolTipService.SetToolTip(copyTitleText, copyTitle);
        copyInfo.Children.Add(copyTitleText);

        if (!string.IsNullOrEmpty(conflict.Copy.Folder))
        {
            copyInfo.Children.Add(new TextBlock
            {
                Text = conflict.Copy.Folder,
                FontSize = 11,
                Foreground = secondaryBrush,
                TextTrimming = TextTrimming.CharacterEllipsis
            });
        }

        var openCopyButton = new Button
        {
            Content = "開啟",
            Margin = new Thickness(8, 0, 0, 0),
            VerticalAlignment = VerticalAlignment.Center
        };
        var copyId = conflict.Copy.Id;
        openCopyButton.Click += (_, _) => InvokeOpenNote(copyId);
        Grid.SetColumn(openCopyButton, 1);

        copyRow.Children.Add(copyInfo);
        copyRow.Children.Add(openCopyButton);
        container.Children.Add(copyRow);

        var originalRow = new Grid { Margin = new Thickness(12, 0, 0, 0) };
        originalRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        originalRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        if (conflict.Original is { } original)
        {
            var originalTitle = DisplayTitle(original);
            var originalText = new TextBlock
            {
                Text = $"原筆記：{originalTitle}",
                FontSize = 12,
                Foreground = secondaryBrush,
                TextTrimming = TextTrimming.CharacterEllipsis,
                VerticalAlignment = VerticalAlignment.Center
            };
            ToolTipService.SetToolTip(originalText, originalTitle);

            var openOriginalButton = new Button
            {
                Content = "開啟",
                Margin = new Thickness(8, 0, 0, 0),
                VerticalAlignment = VerticalAlignment.Center
            };
            var originalId = original.Id;
            openOriginalButton.Click += (_, _) => InvokeOpenNote(originalId);
            Grid.SetColumn(openOriginalButton, 1);

            originalRow.Children.Add(originalText);
            originalRow.Children.Add(openOriginalButton);
        }
        else
        {
            originalRow.Children.Add(new TextBlock
            {
                Text = "原筆記：找不到對應的原筆記",
                FontSize = 12,
                Foreground = secondaryBrush,
                VerticalAlignment = VerticalAlignment.Center
            });
        }

        container.Children.Add(originalRow);
        return container;
    }

    private void InvokeOpenNote(string noteId)
    {
        ConflictFlyout.Hide();
        OpenNote?.Invoke(noteId);
    }

    private static string DisplayTitle(NoteSummary summary) =>
        string.IsNullOrWhiteSpace(summary.Title) ? "未命名筆記" : summary.Title;

    private static Brush? GetThemeBrush(string resourceKey) =>
        Application.Current.Resources.TryGetValue(resourceKey, out var value) && value is Brush brush
            ? brush
            : null;

    internal static string FormatRelativeSavedTime(DateTimeOffset lastSaved, DateTimeOffset now)
    {
        var elapsed = now - lastSaved;
        if (elapsed.TotalSeconds < 60 && elapsed.TotalSeconds > -60)
        {
            return "已儲存 · 剛剛";
        }

        if (elapsed.TotalMinutes < 60)
        {
            var minutes = Math.Max(1, (int)Math.Floor(elapsed.TotalMinutes));
            return $"已儲存 · {minutes} 分鐘前";
        }

        if (elapsed.TotalHours < 24)
        {
            var hours = Math.Max(1, (int)Math.Floor(elapsed.TotalHours));
            return $"已儲存 · {hours} 小時前";
        }

        var days = Math.Max(1, (int)Math.Floor(elapsed.TotalDays));
        return $"已儲存 · {days} 天前";
    }
}
