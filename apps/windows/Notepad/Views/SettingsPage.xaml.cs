using System.ComponentModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Notepad.Core;
using Notepad.Services;
using Notepad.ViewModels;

namespace Notepad.Views;

public sealed record SettingsPreferences(
    string ThemeFamily = "default",
    string Appearance = "system",
    string EditorFontFamily = "",
    double EditorFontSize = 14,
    bool LimitLineWidth = true,
    int TabWidth = 4,
    double AutosaveDelaySeconds = 1.0,
    string DefaultCodeLanguage = "");

public sealed partial class SettingsPage : UserControl
{
    private const string SystemFontLabel = "系統字型";

    private static readonly string[] BuiltInFontChoices =
    [
        SystemFontLabel,
        "Segoe UI",
        "Microsoft JhengHei UI",
        "Noto Sans TC",
        "Cascadia Mono",
        "Cascadia Code",
        "Consolas",
        "JetBrains Mono",
        "Sarasa Mono TC",
        "Courier New",
        "Georgia"
    ];

    private sealed record ThemeFamilyOption(string Family, string DisplayName);

    private NotepadCore? core;
    private string? vaultPath;
    private SyncViewModel? syncViewModel;
    private Action? changeVaultAction;
    private Action<SettingsPreferences>? preferencesChangedCallback;
    private Action? trashChangedCallback;

    private SettingsPreferences preferences = new();
    private SyncSettings savedSyncSettings = new();
    private List<ThemeFamilyOption> themeFamilies = [];
    private List<LanguageOption> languages = [];
    private readonly List<(string Path, CheckBox Box)> unusedImageChecks = [];
    private NotepadCore? unusedImagesCore;

    private bool isPopulating;
    private bool isWorkingOnAccount;
    private bool isWorkingOnVault;
    private bool inVisualTree;

    public SettingsPage()
    {
        isPopulating = true;
        InitializeComponent();
        isPopulating = false;

        Loaded += (_, _) =>
        {
            inVisualTree = true;
            AttachSyncEvents();
            RefreshSyncStatusUI();
        };

        Unloaded += (_, _) =>
        {
            inVisualTree = false;
            DetachSyncEvents();
        };
    }

    public SettingsPage(
        NotepadCore? core,
        string? vaultPath,
        SyncViewModel? syncViewModel,
        SettingsPreferences? initialPreferences = null,
        Action? changeVault = null,
        Action<SettingsPreferences>? onPreferencesChanged = null,
        Action? onTrashChanged = null)
        : this()
    {
        Configure(core, vaultPath, syncViewModel, initialPreferences, changeVault, onPreferencesChanged, onTrashChanged);
    }

    public SettingsPreferences Preferences => preferences;

    public void Configure(
        NotepadCore? core,
        string? vaultPath,
        SyncViewModel? syncViewModel,
        SettingsPreferences? initialPreferences = null,
        Action? changeVault = null,
        Action<SettingsPreferences>? onPreferencesChanged = null,
        Action? onTrashChanged = null)
    {
        DetachSyncEvents();

        this.core = core;
        this.vaultPath = vaultPath;
        this.syncViewModel = syncViewModel;
        changeVaultAction = changeVault;
        preferencesChangedCallback = onPreferencesChanged;
        trashChangedCallback = onTrashChanged;
        preferences = initialPreferences ?? new SettingsPreferences();

        LoadStaticOptions();
        PopulateSyncControls();
        PopulateAppearanceControls();
        PopulateEditorControls();
        PopulateVaultControls();

        if (inVisualTree)
        {
            AttachSyncEvents();
        }
        RefreshSyncStatusUI();
    }

    public void UpdateVault(NotepadCore? newCore, string? newVaultPath)
    {
        core = newCore;
        vaultPath = newVaultPath;
        HideUnusedImagesPanel();
        SetVaultMessage(null);
        PopulateVaultControls();
    }

    public static ContentDialog CreateDialog(
        XamlRoot xamlRoot,
        NotepadCore? core,
        string? vaultPath,
        SyncViewModel? syncViewModel,
        SettingsPreferences? initialPreferences = null,
        Action? changeVault = null,
        Action<SettingsPreferences>? onPreferencesChanged = null,
        Action? onTrashChanged = null)
    {
        var page = new SettingsPage(
            core,
            vaultPath,
            syncViewModel,
            initialPreferences,
            changeVault,
            onPreferencesChanged,
            onTrashChanged);

        var dialog = new ContentDialog
        {
            XamlRoot = xamlRoot,
            Title = "設定",
            Content = page,
            CloseButtonText = "關閉",
            DefaultButton = ContentDialogButton.Close
        };
        dialog.Closing += (_, args) => args.Cancel = page.isWorkingOnAccount || page.isWorkingOnVault;
        return dialog;
    }

    private void LoadStaticOptions()
    {
        if (themeFamilies.Count == 0)
        {
            try
            {
                themeFamilies = CoreApi.ListThemes()
                    .Select(theme => theme.Family)
                    .Distinct(StringComparer.OrdinalIgnoreCase)
                    .OrderBy(family => family.Equals("default", StringComparison.OrdinalIgnoreCase) ? "" : family,
                        StringComparer.OrdinalIgnoreCase)
                    .Select(family => new ThemeFamilyOption(family, FormatThemeFamilyName(family)))
                    .ToList();
            }
            catch
            {
                themeFamilies = [new ThemeFamilyOption("default", "預設")];
            }
        }

        if (languages.Count == 0)
        {
            try
            {
                languages = CoreApi.ListLanguages()
                    .Prepend(new LanguageOption("未指定", ""))
                    .ToList();
            }
            catch
            {
                languages = [new LanguageOption("未指定", "")];
            }
        }
    }

    private static string FormatThemeFamilyName(string family)
    {
        if (string.Equals(family, "default", StringComparison.OrdinalIgnoreCase))
        {
            return "預設";
        }
        if (string.IsNullOrEmpty(family))
        {
            return "預設";
        }
        return char.ToUpperInvariant(family[0]) + family[1..];
    }

    // ─── 同步帳號分頁 ───────────────────────────────────────────────

    private void PopulateSyncControls()
    {
        isPopulating = true;
        try
        {
            savedSyncSettings = vaultPath is { } path ? SyncSettings.Load(path) : new();
            SelectComboByTag(SyncKindCombo, savedSyncSettings.Kind.ToString());
            WebDavUrlBox.Text = savedSyncSettings.WebDavUrl;
            WebDavUsernameBox.Text = savedSyncSettings.WebDavUsername;
            WebDavPasswordBox.Password = "";
            LocalDirPathBox.Text = savedSyncSettings.LocalDirPath;
            SetAccountMessage(null);
            UpdateSyncFieldsVisibility();
        }
        finally
        {
            isPopulating = false;
        }
    }

    private SyncKind SelectedSyncKind
    {
        get
        {
            if (SyncKindCombo.SelectedItem is ComboBoxItem { Tag: string tag } &&
                Enum.TryParse<SyncKind>(tag, out var kind))
            {
                return kind;
            }
            return SyncKind.None;
        }
    }

    private SyncSettings ReadNormalizedDraft() => new SyncSettings(
        SelectedSyncKind,
        WebDavUrlBox.Text,
        WebDavUsernameBox.Text,
        LocalDirPathBox.Text).Normalize();

    private void UpdateSyncFieldsVisibility()
    {
        var kind = SelectedSyncKind;
        WebDavFieldsPanel.Visibility = kind == SyncKind.WebDav ? Visibility.Visible : Visibility.Collapsed;
        LocalDirFieldsPanel.Visibility = kind == SyncKind.LocalDir ? Visibility.Visible : Visibility.Collapsed;
        TestConnectionButton.Visibility = kind == SyncKind.WebDav ? Visibility.Visible : Visibility.Collapsed;
        SignOutButton.Visibility = savedSyncSettings.Kind == SyncKind.WebDav ? Visibility.Visible : Visibility.Collapsed;

        var enabled = !isWorkingOnAccount;
        SyncKindCombo.IsEnabled = enabled;
        WebDavUrlBox.IsEnabled = enabled;
        WebDavUsernameBox.IsEnabled = enabled;
        WebDavPasswordBox.IsEnabled = enabled;
        LocalDirPathBox.IsEnabled = enabled;
        TestConnectionButton.IsEnabled = enabled;
        SaveSyncButton.IsEnabled = enabled;
        SignOutButton.IsEnabled = enabled;
        AccountBusyRing.IsActive = isWorkingOnAccount;
        AccountBusyRing.Visibility = isWorkingOnAccount ? Visibility.Visible : Visibility.Collapsed;
        SyncNowButton.IsEnabled = enabled && syncViewModel is { IsEnabled: true, IsSyncing: false };
    }

    private void SyncKindCombo_SelectionChanged(object sender, SelectionChangedEventArgs args)
    {
        if (isPopulating)
        {
            return;
        }

        UpdateSyncFieldsVisibility();
        ClearAccountMessageIfDraftChanged();
    }

    private void SyncDraft_Changed(object sender, TextChangedEventArgs args)
    {
        if (!isPopulating)
        {
            ClearAccountMessageIfDraftChanged();
        }
    }

    private void SyncPassword_Changed(object sender, RoutedEventArgs args)
    {
        if (!isPopulating)
        {
            ClearAccountMessageIfDraftChanged();
        }
    }

    private void ClearAccountMessageIfDraftChanged()
    {
        if (!isWorkingOnAccount && !ReadNormalizedDraft().Equals(savedSyncSettings))
        {
            SetAccountMessage(null);
        }
    }

    private bool ValidateWebDav(SyncSettings settings)
    {
        if (!Uri.TryCreate(settings.WebDavUrl, UriKind.Absolute, out var uri) ||
            (uri.Scheme != Uri.UriSchemeHttp && uri.Scheme != Uri.UriSchemeHttps) ||
            string.IsNullOrEmpty(uri.Host) ||
            !string.IsNullOrEmpty(uri.UserInfo) ||
            !string.IsNullOrEmpty(uri.Query) ||
            !string.IsNullOrEmpty(uri.Fragment))
        {
            SetAccountMessage("請輸入有效的 HTTP 或 HTTPS 伺服器網址，並將帳號密碼填在各自的欄位。");
            return false;
        }

        if (string.IsNullOrEmpty(settings.WebDavUsername))
        {
            SetAccountMessage("請輸入 WebDAV 帳號。");
            return false;
        }

        return true;
    }

    private async void TestConnectionButton_Click(object sender, RoutedEventArgs args)
    {
        var draft = ReadNormalizedDraft();
        if (!ValidateWebDav(draft))
        {
            return;
        }

        var password = WebDavPasswordBox.Password;
        if (string.IsNullOrEmpty(password))
        {
            SetAccountMessage("請輸入 WebDAV 密碼以測試連線。");
            return;
        }

        await RunAccountActionAsync(async () =>
        {
            await Task.Run(() => CoreApi.TestWebdav(draft.WebDavUrl, draft.WebDavUsername, password));
            return "連線成功。";
        });
    }

    private async void SaveSyncButton_Click(object sender, RoutedEventArgs args)
    {
        var draft = ReadNormalizedDraft();
        if (draft.Kind == SyncKind.WebDav && !ValidateWebDav(draft))
        {
            return;
        }

        if (draft.Kind == SyncKind.LocalDir &&
            (string.IsNullOrEmpty(draft.LocalDirPath) || !Path.IsPathFullyQualified(draft.LocalDirPath)))
        {
            SetAccountMessage("請輸入同步資料夾的完整路徑。");
            return;
        }

        var password = WebDavPasswordBox.Password;
        await RunAccountActionAsync(async () =>
        {
            if (draft.Kind == SyncKind.WebDav)
            {
                var hasPassword = await Task.Run(() =>
                {
                    if (string.IsNullOrEmpty(password))
                    {
                        return CoreApi.HasWebdavPassword(draft.WebDavUrl, draft.WebDavUsername);
                    }

                    CoreApi.StoreWebdavPassword(draft.WebDavUrl, draft.WebDavUsername, password);
                    return true;
                });

                if (!hasPassword)
                {
                    return "請輸入 WebDAV 密碼。";
                }
            }

            ApplySyncSettings(draft);
            return "已儲存同步設定。";
        });
    }

    private async void SignOutButton_Click(object sender, RoutedEventArgs args)
    {
        var account = savedSyncSettings;
        await RunAccountActionAsync(async () =>
        {
            await Task.Run(() =>
            {
                try
                {
                    CoreApi.RemoveWebdavPassword(account.WebDavUrl, account.WebDavUsername);
                }
                catch (CoreException.Auth)
                {
                    // 憑證管理員中的項目已不存在，仍可完成登出。
                }
            });

            var disabled = account with { Kind = SyncKind.None };
            ApplySyncSettings(disabled);
            return "已登出 WebDAV。";
        });
    }

    private void SyncNowButton_Click(object sender, RoutedEventArgs args) => syncViewModel?.SyncNow();

    private void ApplySyncSettings(SyncSettings settings)
    {
        if (core is null || vaultPath is not { } path)
        {
            throw new InvalidOperationException("請先選擇筆記資料夾。");
        }

        settings.Save(path);
        savedSyncSettings = settings;

        isPopulating = true;
        try
        {
            SelectComboByTag(SyncKindCombo, settings.Kind.ToString());
            WebDavUrlBox.Text = settings.WebDavUrl;
            WebDavUsernameBox.Text = settings.WebDavUsername;
            WebDavPasswordBox.Password = "";
            LocalDirPathBox.Text = settings.LocalDirPath;
        }
        finally
        {
            isPopulating = false;
        }

        syncViewModel?.Start(core, settings);

        UpdateSyncFieldsVisibility();
        RefreshSyncStatusUI();
    }

    private async Task RunAccountActionAsync(Func<Task<string>> action)
    {
        if (isWorkingOnAccount)
        {
            return;
        }

        isWorkingOnAccount = true;
        SetAccountMessage(null);
        UpdateSyncFieldsVisibility();
        UpdateVaultButtonsEnabled();
        try
        {
            var message = await action();
            SetAccountMessage(message);
        }
        catch (Exception error)
        {
            var status = SyncViewModel.ClassifyFailure(error);
            SetAccountMessage(status switch
            {
                SyncStatus.Offline => "目前無法連線，請確認網路與伺服器狀態。",
                SyncStatus.Error(var message) => message,
                _ => "操作失敗，請稍後再試。"
            });
        }
        finally
        {
            isWorkingOnAccount = false;
            UpdateSyncFieldsVisibility();
            UpdateVaultButtonsEnabled();
        }
    }

    private void SetAccountMessage(string? message)
    {
        AccountMessageText.Text = message ?? "";
        AccountMessageText.Visibility = string.IsNullOrEmpty(message) ? Visibility.Collapsed : Visibility.Visible;
    }

    private void AttachSyncEvents()
    {
        if (syncViewModel is not null)
        {
            syncViewModel.PropertyChanged += SyncViewModel_PropertyChanged;
        }
    }

    private void DetachSyncEvents()
    {
        if (syncViewModel is not null)
        {
            syncViewModel.PropertyChanged -= SyncViewModel_PropertyChanged;
        }
    }

    private void SyncViewModel_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName is nameof(SyncViewModel.Status)
            or nameof(SyncViewModel.IsEnabled)
            or nameof(SyncViewModel.LastSyncTime))
        {
            RefreshSyncStatusUI();
        }
    }

    private void RefreshSyncStatusUI()
    {
        if (syncViewModel is null)
        {
            SyncStatusValueText.Text = "未啟用同步";
            LastSyncValueText.Text = "尚未同步";
            SyncNowButton.IsEnabled = false;
            return;
        }

        SyncStatusValueText.Text = syncViewModel.StatusText;
        LastSyncValueText.Text = syncViewModel.LastSyncTimeText;
        SyncNowButton.IsEnabled = !isWorkingOnAccount && syncViewModel.IsEnabled && !syncViewModel.IsSyncing;
    }

    // ─── 外觀分頁 ───────────────────────────────────────────────────

    private void PopulateAppearanceControls()
    {
        isPopulating = true;
        try
        {
            var options = new List<ThemeFamilyOption>(themeFamilies);
            var currentFamily = string.IsNullOrWhiteSpace(preferences.ThemeFamily) ? "default" : preferences.ThemeFamily;
            if (!options.Any(o => o.Family.Equals(currentFamily, StringComparison.OrdinalIgnoreCase)))
            {
                options.Add(new ThemeFamilyOption(currentFamily, FormatThemeFamilyName(currentFamily)));
            }
            ThemeFamilyCombo.ItemsSource = options;
            ThemeFamilyCombo.SelectedItem = options.FirstOrDefault(o =>
                o.Family.Equals(currentFamily, StringComparison.OrdinalIgnoreCase)) ?? options.FirstOrDefault();

            var appearance = preferences.Appearance is "light" or "dark" ? preferences.Appearance : "system";
            SelectComboByTag(AppearanceCombo, appearance);

            var fonts = new List<string>(BuiltInFontChoices);
            if (!string.IsNullOrWhiteSpace(preferences.EditorFontFamily) &&
                !fonts.Contains(preferences.EditorFontFamily, StringComparer.OrdinalIgnoreCase))
            {
                fonts.Add(preferences.EditorFontFamily);
            }
            EditorFontCombo.ItemsSource = fonts;
            var selectedFontLabel = string.IsNullOrWhiteSpace(preferences.EditorFontFamily)
                ? SystemFontLabel
                : preferences.EditorFontFamily;
            EditorFontCombo.SelectedItem = fonts.FirstOrDefault(f =>
                f.Equals(selectedFontLabel, StringComparison.OrdinalIgnoreCase));
            EditorFontCombo.Text = selectedFontLabel;

            EditorFontSizeBox.Value = double.IsFinite(preferences.EditorFontSize)
                ? Math.Clamp(preferences.EditorFontSize, 8, 48)
                : 14;
            LimitLineWidthToggle.IsOn = preferences.LimitLineWidth;
        }
        finally
        {
            isPopulating = false;
        }
    }

    private void AppearanceSetting_Changed(object sender, SelectionChangedEventArgs args)
    {
        if (isPopulating)
        {
            return;
        }

        var family = (ThemeFamilyCombo.SelectedItem as ThemeFamilyOption)?.Family ?? preferences.ThemeFamily;
        var appearance = (AppearanceCombo.SelectedItem as ComboBoxItem)?.Tag as string ?? preferences.Appearance;
        UpdatePreferences(preferences with { ThemeFamily = family, Appearance = appearance });
    }

    private void EditorFontCombo_SelectionChanged(object sender, SelectionChangedEventArgs args)
    {
        if (isPopulating)
        {
            return;
        }

        if (EditorFontCombo.SelectedItem is string chosen)
        {
            ApplyEditorFontChoice(chosen);
        }
    }

    private void EditorFontCombo_TextSubmitted(ComboBox sender, ComboBoxTextSubmittedEventArgs args)
    {
        if (isPopulating)
        {
            return;
        }

        args.Handled = true;
        ApplyEditorFontChoice(args.Text);
    }

    private void EditorFontCombo_LostFocus(object sender, RoutedEventArgs args)
    {
        if (!isPopulating)
        {
            ApplyEditorFontChoice(EditorFontCombo.Text);
        }
    }

    private void ApplyEditorFontChoice(string? rawFont)
    {
        var trimmed = (rawFont ?? "").Trim();
        var normalized = string.IsNullOrEmpty(trimmed) || trimmed == SystemFontLabel ? "" : trimmed;
        UpdatePreferences(preferences with { EditorFontFamily = normalized });
    }

    private void EditorFontSizeBox_ValueChanged(NumberBox sender, NumberBoxValueChangedEventArgs args)
    {
        if (isPopulating || double.IsNaN(args.NewValue) || !double.IsFinite(args.NewValue))
        {
            return;
        }

        var clamped = Math.Clamp(Math.Round(args.NewValue), 8, 48);
        UpdatePreferences(preferences with { EditorFontSize = clamped });
    }

    private void LimitLineWidthToggle_Toggled(object sender, RoutedEventArgs args)
    {
        if (!isPopulating)
        {
            UpdatePreferences(preferences with { LimitLineWidth = LimitLineWidthToggle.IsOn });
        }
    }

    // ─── 編輯器分頁 ─────────────────────────────────────────────────

    private void PopulateEditorControls()
    {
        isPopulating = true;
        try
        {
            TabWidthBox.Value = Math.Clamp(preferences.TabWidth, 1, 8);
            AutosaveDelayBox.Value = double.IsFinite(preferences.AutosaveDelaySeconds)
                ? Math.Clamp(preferences.AutosaveDelaySeconds, 0.5, 10.0)
                : 1.0;

            var langOptions = new List<LanguageOption>(languages);
            var currentToken = preferences.DefaultCodeLanguage ?? "";
            if (!string.IsNullOrEmpty(currentToken) &&
                !langOptions.Any(l => l.Token.Equals(currentToken, StringComparison.OrdinalIgnoreCase)))
            {
                langOptions.Add(new LanguageOption(currentToken, currentToken));
            }

            DefaultLanguageCombo.ItemsSource = langOptions;
            DefaultLanguageCombo.SelectedItem = langOptions.FirstOrDefault(l =>
                l.Token.Equals(currentToken, StringComparison.OrdinalIgnoreCase)) ?? langOptions.FirstOrDefault();
        }
        finally
        {
            isPopulating = false;
        }
    }

    private void EditorSettingNumber_ValueChanged(NumberBox sender, NumberBoxValueChangedEventArgs args)
    {
        if (isPopulating || double.IsNaN(args.NewValue) || !double.IsFinite(args.NewValue))
        {
            return;
        }

        if (ReferenceEquals(sender, TabWidthBox))
        {
            var tabWidth = Math.Clamp((int)Math.Round(args.NewValue), 1, 8);
            UpdatePreferences(preferences with { TabWidth = tabWidth });
        }
        else if (ReferenceEquals(sender, AutosaveDelayBox))
        {
            var delay = Math.Clamp(Math.Round(args.NewValue * 2.0) / 2.0, 0.5, 10.0);
            UpdatePreferences(preferences with { AutosaveDelaySeconds = delay });
        }
    }

    private void DefaultLanguageCombo_SelectionChanged(object sender, SelectionChangedEventArgs args)
    {
        if (isPopulating)
        {
            return;
        }

        if (DefaultLanguageCombo.SelectedItem is LanguageOption option)
        {
            UpdatePreferences(preferences with { DefaultCodeLanguage = option.Token });
        }
    }

    private void UpdatePreferences(SettingsPreferences updated)
    {
        if (updated.Equals(preferences))
        {
            return;
        }

        preferences = updated;
        preferencesChangedCallback?.Invoke(updated);
    }

    // ─── Vault 分頁 ─────────────────────────────────────────────────

    private void PopulateVaultControls()
    {
        VaultPathText.Text = string.IsNullOrWhiteSpace(vaultPath) ? "尚未選擇" : vaultPath;
        UpdateVaultButtonsEnabled();
    }

    private void UpdateVaultButtonsEnabled()
    {
        var hasVault = core is not null;
        ChangeVaultButton.IsEnabled = !isWorkingOnVault && !isWorkingOnAccount && changeVaultAction is not null;
        CleanUnusedImagesButton.IsEnabled = hasVault && !isWorkingOnVault;
        EmptyTrashButton.IsEnabled = hasVault && !isWorkingOnVault;
        VaultBusyRing.IsActive = isWorkingOnVault;
        VaultBusyRing.Visibility = isWorkingOnVault ? Visibility.Visible : Visibility.Collapsed;
    }

    private void ChangeVaultButton_Click(object sender, RoutedEventArgs args)
    {
        if (!isWorkingOnAccount && !isWorkingOnVault)
        {
            changeVaultAction?.Invoke();
        }
    }

    private async void CleanUnusedImagesButton_Click(object sender, RoutedEventArgs args)
    {
        var activeCore = core;
        if (activeCore is null || isWorkingOnVault)
        {
            return;
        }

        isWorkingOnVault = true;
        SetVaultMessage(null);
        HideUnusedImagesPanel();
        UpdateVaultButtonsEnabled();

        try
        {
            var paths = await Task.Run(activeCore.UnusedImages);
            if (!ReferenceEquals(core, activeCore))
            {
                return;
            }

            var sorted = paths.OrderBy(p => p, StringComparer.OrdinalIgnoreCase).ToArray();
            if (sorted.Length == 0)
            {
                SetVaultMessage("沒有未使用的圖片。");
            }
            else
            {
                ShowUnusedImagesPanel(activeCore, sorted);
            }
        }
        catch
        {
            if (ReferenceEquals(core, activeCore))
            {
                SetVaultMessage("無法掃描未使用的圖片，請稍後再試。");
            }
        }
        finally
        {
            isWorkingOnVault = false;
            UpdateVaultButtonsEnabled();
        }
    }

    private void ShowUnusedImagesPanel(NotepadCore targetCore, string[] paths)
    {
        unusedImagesCore = targetCore;
        unusedImageChecks.Clear();
        UnusedImagesListPanel.Children.Clear();

        foreach (var path in paths)
        {
            var box = new CheckBox
            {
                Content = new TextBlock
                {
                    Text = path,
                    FontSize = 12,
                    TextTrimming = TextTrimming.CharacterEllipsis
                },
                IsChecked = false
            };
            ToolTipService.SetToolTip(box, path);
            box.Checked += (_, _) => UpdateTrashSelectedImagesButton();
            box.Unchecked += (_, _) => UpdateTrashSelectedImagesButton();

            unusedImageChecks.Add((path, box));
            UnusedImagesListPanel.Children.Add(box);
        }

        UpdateTrashSelectedImagesButton();
        UnusedImagesPanel.Visibility = Visibility.Visible;
    }

    private void HideUnusedImagesPanel()
    {
        unusedImagesCore = null;
        unusedImageChecks.Clear();
        UnusedImagesListPanel.Children.Clear();
        UnusedImagesPanel.Visibility = Visibility.Collapsed;
        TrashSelectedImagesButton.IsEnabled = false;
    }

    private void UpdateTrashSelectedImagesButton() =>
        TrashSelectedImagesButton.IsEnabled = !isWorkingOnVault && unusedImageChecks.Any(item => item.Box.IsChecked == true);

    private void SelectAllImagesButton_Click(object sender, RoutedEventArgs args)
    {
        foreach (var (_, box) in unusedImageChecks)
        {
            box.IsChecked = true;
        }
        UpdateTrashSelectedImagesButton();
    }

    private void ClearSelectedImagesButton_Click(object sender, RoutedEventArgs args)
    {
        foreach (var (_, box) in unusedImageChecks)
        {
            box.IsChecked = false;
        }
        UpdateTrashSelectedImagesButton();
    }

    private void CancelUnusedImagesButton_Click(object sender, RoutedEventArgs args) => HideUnusedImagesPanel();

    private async void TrashSelectedImagesButton_Click(object sender, RoutedEventArgs args)
    {
        var targetCore = unusedImagesCore;
        if (targetCore is null || !ReferenceEquals(core, targetCore))
        {
            HideUnusedImagesPanel();
            SetVaultMessage("Vault 位置已變更，請重新掃描。");
            return;
        }

        var selected = unusedImageChecks
            .Where(item => item.Box.IsChecked == true)
            .Select(item => item.Path)
            .ToArray();

        if (selected.Length == 0 || isWorkingOnVault)
        {
            return;
        }

        HideUnusedImagesPanel();
        await RunVaultActionAsync(
            targetCore,
            failureMessage: "無法移動圖片，請重新掃描後再試。",
            action: () =>
            {
                targetCore.TrashUnusedImages(selected);
                return $"已將 {selected.Length} 張圖片移到垃圾桶。";
            });
    }

    private void CancelEmptyTrashButton_Click(object sender, RoutedEventArgs args) => EmptyTrashConfirmFlyout.Hide();

    private async void ConfirmEmptyTrashButton_Click(object sender, RoutedEventArgs args)
    {
        EmptyTrashConfirmFlyout.Hide();
        var activeCore = core;
        if (activeCore is null || isWorkingOnVault)
        {
            return;
        }

        await RunVaultActionAsync(
            activeCore,
            failureMessage: "無法清空垃圾桶，請稍後再試。",
            action: () =>
            {
                var count = activeCore.EmptyTrash();
                return $"已永久刪除 {count} 個項目。";
            },
            notifyTrashChanged: true);
    }

    private async Task RunVaultActionAsync(
        NotepadCore targetCore,
        string failureMessage,
        Func<string> action,
        bool notifyTrashChanged = false)
    {
        if (isWorkingOnVault)
        {
            return;
        }

        isWorkingOnVault = true;
        SetVaultMessage(null);
        UpdateVaultButtonsEnabled();

        try
        {
            var message = await Task.Run(action);
            if (!ReferenceEquals(core, targetCore))
            {
                return;
            }

            syncViewModel?.NoteEdited();
            if (notifyTrashChanged)
            {
                trashChangedCallback?.Invoke();
            }
            SetVaultMessage(message);
        }
        catch
        {
            if (ReferenceEquals(core, targetCore))
            {
                SetVaultMessage(failureMessage);
            }
        }
        finally
        {
            isWorkingOnVault = false;
            UpdateVaultButtonsEnabled();
        }
    }

    private void SetVaultMessage(string? message)
    {
        VaultMessageText.Text = message ?? "";
        VaultMessageText.Visibility = string.IsNullOrEmpty(message) ? Visibility.Collapsed : Visibility.Visible;
    }

    private static void SelectComboByTag(ComboBox combo, string tag)
    {
        foreach (var item in combo.Items)
        {
            if (item is ComboBoxItem { Tag: string itemTag } &&
                string.Equals(itemTag, tag, StringComparison.OrdinalIgnoreCase))
            {
                combo.SelectedItem = item;
                return;
            }
        }
    }
}
