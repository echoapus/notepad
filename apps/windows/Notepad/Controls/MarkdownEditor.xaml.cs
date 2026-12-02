using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.Runtime.InteropServices;
using Microsoft.UI.Input;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Notepad.Core;
using Notepad.ViewModels;
using Windows.Foundation;
using Windows.System;
using Windows.UI;
using Windows.UI.Core;

namespace Notepad.Controls;

public sealed partial class MarkdownEditor : UserControl
{
    public static readonly DependencyProperty TabProperty = DependencyProperty.Register(
        nameof(Tab), typeof(NoteTabViewModel), typeof(MarkdownEditor),
        new PropertyMetadata(null, (sender, _) => ((MarkdownEditor)sender).Attach()));

    private const VirtualKey EqualsKey = (VirtualKey)0xBB; // VK_OEM_PLUS
    private const VirtualKey MinusKey = (VirtualKey)0xBD; // VK_OEM_MINUS
    private readonly TextBlock widthSample = new() { Text = "中" };
    private readonly SolidColorBrush backgroundBrush = new();
    private readonly SolidColorBrush foregroundBrush = new();
    private EditorPalette? appliedPalette;
    private NoteTabViewModel? attachedTab;
    private PreviewView? previewView;
    private EditorViewModel? displayedModel;
    private int displayedVersion;
    private bool inVisualTree;
    private bool changingDocument;
    private bool composing;

    public MarkdownEditor()
    {
        InitializeComponent();
        var transparent = new SolidColorBrush(Microsoft.UI.Colors.Transparent);
        Editor.Resources["TextControlBackgroundFocused"] = transparent;
        Editor.Resources["TextControlBackgroundPointerOver"] = transparent;
        CodeBoxBackgrounds.Clip = new RectangleGeometry();
        CodeBoxLabels.Clip = new RectangleGeometry();
        Editor.Resources["TextControlForegroundFocused"] = foregroundBrush;
        Editor.Resources["TextControlForegroundPointerOver"] = foregroundBrush;
        EditorSurface.Background = backgroundBrush;
        Editor.Foreground = foregroundBrush;
        var dark = ActualTheme == ElementTheme.Dark;
        backgroundBrush.Color = dark ? Microsoft.UI.Colors.Black : Microsoft.UI.Colors.White;
        foregroundBrush.Color = dark ? Microsoft.UI.Colors.White : Microsoft.UI.Colors.Black;
        Loaded += (_, _) =>
        {
            inVisualTree = true;
            Attach();
            AttachCodeBoxScroll();
        };
        Unloaded += (_, _) =>
        {
            inVisualTree = false;
            DetachCodeBoxScroll();
            composing = false;
            SyncText();
            if (Model is { HasPendingChanges: true } model)
            {
                _ = model.FlushAsync();
            }
            Attach();
        };
        ActualThemeChanged += (_, _) => RefreshTheme();

        AddFormatKey(VirtualKey.B, new FormatCommand.Bold());
        AddFormatKey(VirtualKey.I, new FormatCommand.Italic());
        AddFormatKey(VirtualKey.X, new FormatCommand.Strikethrough(), shift: true);
        AddFormatKey(VirtualKey.E, new FormatCommand.InlineCode());
        AddFormatKey(VirtualKey.Number1, new FormatCommand.Heading(1));
        AddFormatKey(VirtualKey.Number2, new FormatCommand.Heading(2));
        AddFormatKey(VirtualKey.Number3, new FormatCommand.Heading(3));
        AddFormatKey(VirtualKey.Number0, new FormatCommand.Heading(0));
        AddFormatKey(VirtualKey.K, new FormatCommand.Link());
        AddKey(Editor, VirtualKey.C, shift: true, () =>
        {
            if (!CanFormat || CodeBoxRequested is not { } show)
            {
                return false;
            }
            show(null, null, null);
            return true;
        });
        EditorKeys.Check();
        Debug.Assert(EditorViewModel.NormalizeLineEndings("甲\r\n😀\r\r") == "甲\n😀\n\n");
    }

    public NoteTabViewModel? Tab
    {
        get => (NoteTabViewModel?)GetValue(TabProperty);
        set => SetValue(TabProperty, value);
    }

    private EditorViewModel? Model => attachedTab?.Editor;
    private RichEditTextDocument Document => Editor.TextDocument;
    internal FormatStateInfo? FormatState => Model?.FormatState;
    internal bool IsPreview => attachedTab?.Mode == NoteTabMode.Preview;
    internal bool CanTogglePreview => Model is { } model &&
        ReferenceEquals(model.App.SelectedTab, attachedTab) && !model.App.IsBusy;
    private bool HasDocument => Model is { IsLoaded: true } model &&
        ReferenceEquals(model, displayedModel) && displayedVersion == model.DocumentVersion;
    internal bool CanFormat => CanTogglePreview && HasDocument && !IsPreview && !composing;
    internal event Action? StateChanged;
    internal event Action<FrameworkElement?, string?, Func<string, bool>?>? CodeBoxRequested;

    private void Attach()
    {
        if (attachedTab is { } old)
        {
            old.PropertyChanged -= Tab_PropertyChanged;
            old.Editor.PropertyChanged -= Model_PropertyChanged;
            old.Editor.DocumentReplaced -= OnDocumentReplaced;
            old.Editor.HighlightReady -= ApplyHighlight;
            old.Editor.App.PropertyChanged -= App_PropertyChanged;
        }
        var nextTab = inVisualTree ? Tab : null;
        if (!ReferenceEquals(attachedTab, nextTab))
        {
            ClearCodeBoxes();
            ClosePreview();
        }
        attachedTab = nextTab;
        if (attachedTab is { } tab)
        {
            tab.PropertyChanged += Tab_PropertyChanged;
            tab.Editor.PropertyChanged += Model_PropertyChanged;
            tab.Editor.DocumentReplaced += OnDocumentReplaced;
            tab.Editor.HighlightReady += ApplyHighlight;
            tab.Editor.App.PropertyChanged += App_PropertyChanged;
            RefreshEditorSettings();
            RefreshTheme();
            ShowLoadedText();
            _ = tab.Editor.LoadAsync();
        }
        RefreshState();
    }

    private void Tab_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName == nameof(NoteTabViewModel.Mode))
        {
            RefreshState();
            UpdatePreview();
            if (!IsPreview && CanFormat)
            {
                AttachCodeBoxScroll();
                Editor.Focus(FocusState.Programmatic);
                RefreshTheme();
            }
        }
    }

    private void App_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName is nameof(AppViewModel.LimitLineWidth) or nameof(AppViewModel.EditorFontSize)
            or nameof(AppViewModel.EditorFontFamily) or nameof(AppViewModel.TabWidth))
        {
            RefreshEditorSettings();
        }
        else if (args.PropertyName == nameof(AppViewModel.ThemeFamily))
        {
            RefreshTheme();
        }
        else if (args.PropertyName is nameof(AppViewModel.IsBusy) or nameof(AppViewModel.SelectedTab))
        {
            RefreshState();
            if (args.PropertyName == nameof(AppViewModel.SelectedTab))
            {
                UpdatePreview();
            }
            if (CanTogglePreview && Model is { IsLoaded: false } model)
            {
                _ = model.LoadAsync();
            }
        }
    }

    private void Model_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName == nameof(EditorViewModel.IsLoaded))
        {
            ShowLoadedText();
            RefreshState();
            UpdatePreview();
        }
        else if (args.PropertyName == nameof(EditorViewModel.FormatState))
        {
            StateChanged?.Invoke();
        }
    }

    private void OnDocumentReplaced()
    {
        ShowLoadedText();
        UpdatePreview();
    }

    private void ShowLoadedText()
    {
        if (Model is not { IsLoaded: true } model ||
            (ReferenceEquals(displayedModel, model) && displayedVersion == model.DocumentVersion))
        {
            return;
        }

        ClearCodeBoxes();
        changingDocument = true;
        try
        {
            Document.SetText(TextSetOptions.None, EditorLineEndings(model.Text));
            if (ReadText() != model.Text)
            {
                throw new InvalidDataException("編輯器無法完整保留筆記的純文字內容。");
            }
            Document.Selection.SetRange(0, 0);
            Document.ClearUndoRedoHistory();
            displayedModel = model;
            displayedVersion = model.DocumentVersion;
        }
        catch (Exception error)
        {
            displayedModel = null;
            model.App.ReportError("無法載入筆記到編輯器", error);
        }
        finally
        {
            changingDocument = false;
        }
        SyncSelection(textChanged: true);
    }

    private void RefreshState()
    {
        Editor.IsEnabled = CanTogglePreview && HasDocument && !IsPreview;
        EditorSurface.Visibility = IsPreview ? Visibility.Collapsed : Visibility.Visible;
        PreviewHost.Visibility = IsPreview ? Visibility.Visible : Visibility.Collapsed;
        QueueCodeBoxLayout();
        StateChanged?.Invoke();
    }

    private void RefreshTheme()
    {
        if (Model is { } model)
        {
            model.SetTheme(model.App.ThemeFamily, ActualTheme == ElementTheme.Dark);
            UpdatePreview();
        }
    }

    private void UpdatePreview()
    {
        if (Model is not { IsLoaded: true, App.VaultPath: { } vaultPath } model || !IsPreview ||
            !ReferenceEquals(model.App.SelectedTab, attachedTab))
        {
            ClosePreview();
            return;
        }

        var created = previewView is null;
        if (previewView is null)
        {
            previewView = new PreviewView();
            previewView.ErrorOccurred += model.App.ReportError;
            previewView.ShortcutInvoked += PreviewShortcut_Invoked;
        }

        previewView.UpdateContent($"{vaultPath}\n{attachedTab!.Id}", model.Text, model.ThemeId, vaultPath);
        if (created)
        {
            PreviewHost.Children.Add(previewView);
        }
    }

    private void ClosePreview()
    {
        if (previewView is { } preview)
        {
            previewView = null;
            preview.CloseWebView();
            PreviewHost.Children.Remove(preview);
        }
    }

    private void PreviewShortcut_Invoked(string shortcut)
    {
        switch (shortcut)
        {
            case "toggle":
                TogglePreview();
                break;
            case "print":
                _ = PrintAsync();
                break;
            case "settings":
                Model?.App.ShowSettingsCommand.Execute(null);
                break;
        }
    }

    internal async Task PrintAsync()
    {
        if (!CanTogglePreview || composing || Model is not { } model)
        {
            return;
        }

        if (!IsPreview && !TogglePreview())
        {
            return;
        }
        await model.LoadAsync();
        if (ReferenceEquals(model, Model) && CanTogglePreview && previewView is { } preview)
        {
            preview.PrintWhenReady();
        }
    }

    // RichEdit 的每個 CR 和核心的每個 LF 都各佔一個 UTF-16 code unit，選取和上色位置可直接共用。
    // CRLF 在送進 RichEdit 前先正規化，避免兩個 code unit 對應到一個換行。
    private static string EditorLineEndings(string text) =>
        EditorViewModel.NormalizeLineEndings(text).Replace('\n', '\r');

    private string ReadText()
    {
        Document.GetText(TextGetOptions.None, out var text);
        // RichEdit 的 story 長度含一個不可刪除的段尾記號，保留原文中使用者輸入的最後換行。
        var storyLength = Document.GetRange(0, 0).StoryLength;
        if (text.Length == storyLength && text.EndsWith('\r'))
        {
            text = text[..^1];
        }
        return EditorViewModel.NormalizeLineEndings(text);
    }

    private (uint Start, uint End) GetSelection(int textLength)
    {
        var selection = Document.Selection;
        return ((uint)Math.Clamp(selection.StartPosition, 0, textLength),
            (uint)Math.Clamp(selection.EndPosition, 0, textLength));
    }

    private void SyncText()
    {
        if (changingDocument || composing || !HasDocument || Model is not { } model)
        {
            return;
        }

        var text = ReadText();
        var changed = model.Text != text;
        if (changed)
        {
            model.SetText(text);
            // TOM 範圍會隨文字移動。語言選單要等上色更新後才使用新的核心範圍。
            codeBoxText = null;
            QueueCodeBoxLayout();
        }
        SyncSelection(changed);
    }

    private void SyncSelection(bool textChanged = false)
    {
        if (!changingDocument && !composing && HasDocument && Model is { } model)
        {
            var selection = GetSelection(model.Text.Length);
            model.UpdateSelection(selection.Start, selection.End, textChanged);
        }
    }

    private void Editor_TextChanged(object sender, RoutedEventArgs args)
    {
        if (composing)
        {
            QueueCodeBoxLayout();
        }
        else
        {
            SyncText();
        }
    }

    private void Editor_SelectionChanged(object sender, RoutedEventArgs args) => SyncSelection();

    private void Editor_CompositionStarted(RichEditBox sender, TextCompositionStartedEventArgs args)
    {
        composing = true;
        QueueCodeBoxLayout();
        StateChanged?.Invoke();
    }

    private void Editor_CompositionEnded(RichEditBox sender, TextCompositionEndedEventArgs args)
    {
        composing = false;
        SyncText();
        RefreshTheme();
        StateChanged?.Invoke();
    }

    private void EditorSurface_SizeChanged(object sender, SizeChangedEventArgs args)
    {
        UpdateLineWidth();
        QueueCodeBoxLayout();
    }

    private void RefreshEditorSettings()
    {
        if (Model is { } model)
        {
            var font = string.IsNullOrWhiteSpace(model.App.EditorFontFamily) ? "Segoe UI" : model.App.EditorFontFamily;
            if (Editor.FontSize != model.App.EditorFontSize || Editor.FontFamily.Source != font)
            {
                Editor.FontSize = model.App.EditorFontSize;
                Editor.FontFamily = new FontFamily(font);
                model.ScheduleHighlight();
            }
            var marker = new TextBlock { FontFamily = Editor.FontFamily, FontSize = Editor.FontSize, Text = "||" };
            var size = new Size(double.PositiveInfinity, double.PositiveInfinity);
            marker.Measure(size);
            var withoutSpaces = marker.DesiredSize.Width;
            marker.Text = "|" + new string(' ', model.App.TabWidth) + "|";
            marker.Measure(size);
            // RichEdit 的預設定位點以點為單位，WinUI 量測值使用 DIPs。
            Document.DefaultTabStop = (float)(Math.Max(1, marker.DesiredSize.Width - withoutSpaces) * 72 / 96);
        }
        UpdateLineWidth();
        QueueCodeBoxLayout();
    }

    private void UpdateLineWidth()
    {
        const double padding = 24;
        var available = EditorSurface.ActualWidth;
        var horizontal = padding;
        if (Model?.App.LimitLineWidth != false && available > 480 + 2 * padding)
        {
            widthSample.FontFamily = Editor.FontFamily;
            widthSample.FontSize = Editor.FontSize;
            widthSample.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
            var textWidth = Math.Max(480, widthSample.DesiredSize.Width * 40);
            horizontal = Math.Max(horizontal, (available - textWidth) / 2);
        }
        if (available > 0 && Editor.Padding.Left != horizontal)
        {
            Editor.Padding = new Thickness(horizontal, 8, horizontal, 8);
        }
    }

    private void Editor_PreviewKeyDown(object sender, KeyRoutedEventArgs args)
    {
        if (!CanFormat || Model is not { } model || IsKeyDown(VirtualKey.Menu))
        {
            return;
        }

        var shift = IsKeyDown(VirtualKey.Shift);
        var control = IsKeyDown(VirtualKey.Control);
        if ((control && !shift && args.Key == VirtualKey.V) ||
            (shift && !control && args.Key == VirtualKey.Insert))
        {
            // 讓檔案剪貼簿也能貼上，即使 RichEdit 本身無法貼入其格式。
            args.Handled = true;
            _ = PasteAsync();
            return;
        }
        if (control)
        {
            if (args.OriginalKey is EqualsKey or MinusKey or VirtualKey.Add or VirtualKey.Subtract)
            {
                args.Handled = true;
                model.App.AdjustEditorFontSize(args.OriginalKey is EqualsKey or VirtualKey.Add ? 1 : -1);
            }
            return;
        }
        if (args.Key is not (VirtualKey.Tab or VirtualKey.Enter) || (shift && args.Key == VirtualKey.Enter))
        {
            return;
        }

        try
        {
            SyncText();
            var text = model.Text;
            var (start, end) = GetSelection(text.Length);
            var boxes = codeBoxText == text ? highlightedCodeBoxes : null;
            if (EditorKeys.TryEdit(text, (int)start, (int)end, args.Key == VirtualKey.Tab, shift, boxes, out var edit,
                model.App.TabWidth))
            {
                args.Handled = true;
                if (edit is not null)
                {
                    ApplyEdit(edit);
                }
            }
        }
        catch (Exception error)
        {
            args.Handled = true;
            model.App.ReportError("無法套用編輯器按鍵", error);
        }
    }

    private static bool IsKeyDown(VirtualKey key) =>
        InputKeyboardSource.GetKeyStateForCurrentThread(key).HasFlag(CoreVirtualKeyStates.Down);

    internal bool ApplyFormat(FormatCommand command)
    {
        if (!CanFormat || Model is not { } model)
        {
            return false;
        }

        try
        {
            SyncText();
            var (start, end) = GetSelection(model.Text.Length);
            ApplyEdit(CoreApi.ApplyFormat(model.Text, start, end, command));
            return true;
        }
        catch (Exception error)
        {
            model.App.ReportError("無法套用 Markdown 格式", error);
            return false;
        }
    }

    internal bool TogglePreview()
    {
        if (!CanTogglePreview || composing || attachedTab is not { } tab)
        {
            return false;
        }

        if (!IsPreview)
        {
            SyncText();
        }
        tab.Mode = IsPreview ? NoteTabMode.Edit : NoteTabMode.Preview;
        return true;
    }

    internal void InsertImage(string asset)
    {
        if (CanFormat && Model is { } model)
        {
            try
            {
                var text = $"![]({asset})";
                var (start, end) = GetSelection(model.Text.Length);
                var caret = start + (uint)text.Length;
                ApplyEdit(new TextEdit(start, end, text, caret, caret));
            }
            catch (Exception error)
            {
                model.App.ReportError("無法插入圖片連結", error);
            }
        }
    }

    private void ApplyEdit(TextEdit edit)
    {
        changingDocument = true;
        try
        {
            if (edit.Start != edit.End || edit.NewText.Length != 0)
            {
                Document.BeginUndoGroup();
                try
                {
                    Document.GetRange((int)edit.Start, (int)edit.End)
                        .SetText(TextSetOptions.None, EditorLineEndings(edit.NewText));
                }
                finally
                {
                    Document.EndUndoGroup();
                }
            }
            Document.Selection.SetRange((int)edit.SelStart, (int)edit.SelEnd);
        }
        finally
        {
            changingDocument = false;
            SyncText();
        }
        Editor.Focus(FocusState.Programmatic);
        StateChanged?.Invoke();
    }

    private void AddFormatKey(VirtualKey key, FormatCommand command, bool shift = false) =>
        AddKey(Editor, key, shift, () => ApplyFormat(command));

    private static void AddKey(UIElement owner, VirtualKey key, bool shift, Func<bool> invoke)
    {
        var accelerator = new KeyboardAccelerator
        {
            Key = key,
            Modifiers = shift ? VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift : VirtualKeyModifiers.Control,
            ScopeOwner = owner is RichEditBox ? owner : null
        };
        accelerator.Invoked += (_, args) => args.Handled = invoke();
        owner.KeyboardAccelerators.Add(accelerator);
    }

    private void ApplyHighlight(HighlightResult result, string text)
    {
        if (composing || changingDocument || IsPreview || !HasDocument ||
            Model is not { Palette: { } palette } model || model.Text != text)
        {
            return;
        }

        var document = Document;
        var elapsed = Stopwatch.StartNew();
        changingDocument = true;
        try
        {
            ApplyWithoutUndo(document, () =>
            {
                var foreground = ParseColor(palette.Foreground);
                var background = ParseColor(palette.Background);
                if (!ReferenceEquals(appliedPalette, palette))
                {
                    backgroundBrush.Color = background;
                    foregroundBrush.Color = foreground;
                    var selection = new SolidColorBrush(ParseColor(palette.Selection));
                    Editor.SelectionHighlightColor = selection;
                    Editor.SelectionHighlightColorWhenNotFocused = selection;
                    appliedPalette = palette;
                }
                // WinUI font sizes are DIPs. TOM character sizes are points.
                var baseSize = (float)(Editor.FontSize * 72 / 96);
                var baseFormat = document.GetDefaultCharacterFormat();
                baseFormat.Name = Editor.FontFamily.Source;
                baseFormat.Size = baseSize;
                baseFormat.ForegroundColor = foreground;
                baseFormat.BackgroundColor = TextConstants.AutoColor;
                baseFormat.Bold = FormatEffect.Off;
                baseFormat.Italic = FormatEffect.Off;
                baseFormat.Underline = UnderlineType.None;
                baseFormat.Strikethrough = FormatEffect.Off;
                document.SetDefaultCharacterFormat(baseFormat);
                if (text.Length > 0)
                {
                    document.GetRange(0, text.Length).CharacterFormat = baseFormat;
                }
                foreach (var span in result.Spans)
                {
                    if (span.Start >= span.End || span.End > (uint)text.Length)
                    {
                        continue;
                    }

                    // 巢狀 Markdown 的區段會重疊。每個區段只覆寫它有指定的屬性。
                    var format = document.GetRange((int)span.Start, (int)span.End).CharacterFormat;
                    if (span.Color is { } color)
                        format.ForegroundColor = ParseColor(color);
                    if (span.Background is { } fill)
                        format.BackgroundColor = ParseColor(fill);
                    if (span.Bold)
                        format.Bold = FormatEffect.On;
                    if (span.Italic)
                        format.Italic = FormatEffect.On;
                    if (span.Underline)
                        format.Underline = UnderlineType.Single;
                    if (span.Strikethrough)
                        format.Strikethrough = FormatEffect.On;
                    if (span.Monospace)
                        format.Name = "Consolas";
                    if (span.FontScale != 1)
                        format.Size = baseSize * span.FontScale;
                }
            });
            AttachCodeBoxScroll();
            SetCodeBoxes(result.CodeBoxes, text);
        }
        finally
        {
            changingDocument = false;
            Debug.WriteLine($"Markdown highlight application: {elapsed.Elapsed.TotalMilliseconds:F1} ms, " +
                $"{text.Length:N0} UTF-16 units, {result.Spans.Count():N0} spans");
        }
    }

    private static Color ParseColor(string hex)
    {
        var rgb = uint.Parse(hex.AsSpan(1), NumberStyles.HexNumber, CultureInfo.InvariantCulture);
        return Microsoft.UI.ColorHelper.FromArgb(255, (byte)(rgb >> 16), (byte)(rgb >> 8), (byte)rgb);
    }

    private static unsafe void ApplyWithoutUndo(RichEditTextDocument document, Action apply)
    {
        // WinUI 以同一個 RichEdit COM 物件提供 WinRT TextDocument 與原生 TOM ITextDocument2。
        // 使用 tomSuspend／tomResume 保留現有復原與重做記錄。
        var iid = new Guid("C241F5E0-7206-11D8-A2C7-00A0D1D6C6B3");
        var source = ((WinRT.IWinRTObject)document).NativeObject;
        Marshal.ThrowExceptionForHR(Marshal.QueryInterface(source.ThisPtr, ref iid, out var native));
        try
        {
            const int tomSuspend = -9999995;
            const int tomResume = -9999994;
            const int undoSlot = 22; // TOM.h: ITextDocument2Vtbl.Undo
            var undo = (delegate* unmanaged[Stdcall]<nint, int, int*, int>)(*(nint**)native)[undoSlot];
            Marshal.ThrowExceptionForHR(undo(native, tomSuspend, null));
            try
            {
                document.BatchDisplayUpdates();
                try
                {
                    apply();
                }
                finally
                {
                    document.ApplyDisplayUpdates();
                }
            }
            finally
            {
                Marshal.ThrowExceptionForHR(undo(native, tomResume, null));
            }
        }
        finally
        {
            Marshal.Release(native);
            GC.KeepAlive(source);
        }
    }
}
