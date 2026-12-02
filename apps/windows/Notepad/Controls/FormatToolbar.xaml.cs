using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Notepad.Core;

namespace Notepad.Controls;

public sealed partial class FormatToolbar : UserControl
{
    public static readonly DependencyProperty EditorProperty = DependencyProperty.Register(
        nameof(Editor), typeof(MarkdownEditor), typeof(FormatToolbar),
        new PropertyMetadata(null, (sender, _) => ((FormatToolbar)sender).Attach()));

    private MarkdownEditor? attachedEditor;
    private bool inVisualTree;
    private LanguageOption[]? languages;
    private LanguageOption[] matches = [];
    private string lastLanguage = "";
    private string? currentBoxLanguage;
    private Func<string, bool>? changeBoxLanguage;

    public FormatToolbar()
    {
        InitializeComponent();
        Loaded += (_, _) =>
        {
            inVisualTree = true;
            Attach();
        };
        Unloaded += (_, _) =>
        {
            inVisualTree = false;
            Attach();
        };
    }

    public MarkdownEditor? Editor
    {
        get => (MarkdownEditor?)GetValue(EditorProperty);
        set => SetValue(EditorProperty, value);
    }

    private void Attach()
    {
        if (attachedEditor is { } old)
        {
            old.StateChanged -= RefreshState;
            old.CodeBoxRequested -= ShowCodeFlyout;
            CodeFlyout.Hide();
            CodeFlyout_Closed(CodeFlyout, EventArgs.Empty);
        }
        attachedEditor = inVisualTree ? Editor : null;
        if (attachedEditor is { } editor)
        {
            editor.StateChanged += RefreshState;
            editor.CodeBoxRequested += ShowCodeFlyout;
        }
        RefreshState();
    }

    private void RefreshState()
    {
        var state = attachedEditor?.FormatState;
        var canFormat = attachedEditor?.CanFormat == true;
        var preview = attachedEditor?.IsPreview == true;
        Bar.IsEnabled = attachedEditor?.CanTogglePreview == true;
        foreach (var command in Bar.PrimaryCommands.OfType<Control>())
        {
            command.IsEnabled = command == PreviewButton || canFormat;
            command.Visibility = preview && command != PreviewButton ? Visibility.Collapsed : Visibility.Visible;
        }

        BoldButton.IsChecked = state?.Bold == true;
        ItalicButton.IsChecked = state?.Italic == true;
        StrikeButton.IsChecked = state?.Strikethrough == true;
        InlineCodeButton.IsChecked = state?.InlineCode == true;
        BulletButton.IsChecked = state?.List == ListType.Bullet;
        NumberedButton.IsChecked = state?.List == ListType.Numbered;
        TaskButton.IsChecked = state?.List == ListType.Task;
        QuoteButton.IsChecked = state?.Quote == true;

        var level = state?.Heading ?? 0;
        HeadingIcon.Glyph = level == 0 ? "H" : $"H{level}";
        Heading1.IsChecked = level == 1;
        Heading2.IsChecked = level == 2;
        Heading3.IsChecked = level == 3;
        BodyHeading.IsChecked = level == 0;

        PreviewButton.IsChecked = preview;
        PreviewButton.Label = preview ? "編輯" : "預覽";
    }

    private void Format_Click(object sender, RoutedEventArgs args)
    {
        FormatCommand? command = (((FrameworkElement)sender).Tag as string) switch
        {
            "Bold" => new FormatCommand.Bold(),
            "Italic" => new FormatCommand.Italic(),
            "Strikethrough" => new FormatCommand.Strikethrough(),
            "InlineCode" => new FormatCommand.InlineCode(),
            "BulletList" => new FormatCommand.BulletList(),
            "NumberedList" => new FormatCommand.NumberedList(),
            "TaskList" => new FormatCommand.TaskList(),
            "Quote" => new FormatCommand.Quote(),
            "Link" => new FormatCommand.Link(),
            "Mermaid" => new FormatCommand.Mermaid(),
            _ => null
        };
        if (command is not null)
        {
            attachedEditor?.ApplyFormat(command);
        }
        RefreshState();
    }

    private void Heading_Click(object sender, RoutedEventArgs args)
    {
        if (((FrameworkElement)sender).Tag is string tag && byte.TryParse(tag, out var level))
        {
            attachedEditor?.ApplyFormat(new FormatCommand.Heading(level));
        }
        RefreshState();
    }

    private void InsertTable_Click(object sender, RoutedEventArgs args)
    {
        if (Rows.Value is >= 1 and <= 20 && Columns.Value is >= 1 and <= 20)
        {
            TableFlyout.Hide();
            attachedEditor?.ApplyFormat(new FormatCommand.Table((byte)Rows.Value, (byte)Columns.Value));
        }
    }

    private void ShowCodeFlyout(FrameworkElement? anchor, string? currentLanguage, Func<string, bool>? changeLanguage)
    {
        currentBoxLanguage = currentLanguage;
        changeBoxLanguage = changeLanguage;
        CodeFlyout.ShowAt(anchor ?? CodeButton);
    }

    private void CodeFlyout_Opening(object sender, object args)
    {
        var app = attachedEditor?.Tab?.Editor.App;
        if (app is null)
        {
            return;
        }

        try
        {
            languages ??= CoreApi.ListLanguages()
                .Prepend(new LanguageOption("純文字", ""))
                .Append(new LanguageOption("Mermaid", "mermaid"))
                .DistinctBy(language => language.Token, StringComparer.OrdinalIgnoreCase)
                .ToArray();
            lastLanguage = currentBoxLanguage ?? app.LastCodeLanguage;
            var recent = languages.FirstOrDefault(language =>
                language.Token.Equals(lastLanguage, StringComparison.OrdinalIgnoreCase));
            LanguageSearch.Text = "";
            LanguageSearch.PlaceholderText = recent is null ? "搜尋語言或代碼" : $"搜尋語言或代碼（預設為 {recent.Name}）";
            InsertCodeButton.Content = changeBoxLanguage is null ? "插入程式碼區塊" : "變更程式語言";
            FilterLanguages();
        }
        catch (Exception error)
        {
            app.ReportError("無法讀取程式語言清單", error);
        }
    }

    private void CodeFlyout_Opened(object sender, object args) => LanguageSearch.Focus(FocusState.Programmatic);

    private void CodeFlyout_Closed(object sender, object args)
    {
        currentBoxLanguage = null;
        changeBoxLanguage = null;
    }

    private void LanguageSearch_TextChanged(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs args)
    {
        if (args.Reason == AutoSuggestionBoxTextChangeReason.UserInput)
        {
            FilterLanguages();
        }
    }

    private void FilterLanguages()
    {
        if (languages is null)
        {
            return;
        }

        var query = LanguageSearch.Text.Trim();
        matches = languages.Where(language =>
            language.Name.Contains(query, StringComparison.CurrentCultureIgnoreCase) ||
            language.Token.Contains(query, StringComparison.OrdinalIgnoreCase))
            .OrderByDescending(language => query.Length == 0
                ? language.Token.Equals(lastLanguage, StringComparison.OrdinalIgnoreCase)
                : language.Token.Equals(query, StringComparison.OrdinalIgnoreCase) ||
                    language.Name.Equals(query, StringComparison.CurrentCultureIgnoreCase))
            .ToArray();
        LanguageSearch.ItemsSource = matches;
        InsertCodeButton.IsEnabled = matches.Length > 0;
    }

    private void LanguageSearch_QuerySubmitted(AutoSuggestBox sender, AutoSuggestBoxQuerySubmittedEventArgs args) =>
        InsertCode(args.ChosenSuggestion as LanguageOption ?? FindLanguage());

    private void InsertCode_Click(object sender, RoutedEventArgs args) => InsertCode(FindLanguage());

    private LanguageOption? FindLanguage()
    {
        var text = LanguageSearch.Text.Trim();
        return matches.FirstOrDefault(language => language.Name.Equals(text, StringComparison.CurrentCultureIgnoreCase))
            ?? matches.FirstOrDefault();
    }

    private void InsertCode(LanguageOption? language)
    {
        if (language is null || attachedEditor is not { CanFormat: true, Tab: { } tab } editor)
        {
            return;
        }

        var changeLanguage = changeBoxLanguage;
        CodeFlyout.Hide();
        if (changeLanguage?.Invoke(language.Token) ?? editor.ApplyFormat(new FormatCommand.CodeBlock(language.Token)))
        {
            tab.Editor.App.RememberCodeLanguage(language.Token);
        }
    }

    private async void Image_Click(object sender, RoutedEventArgs args)
    {
        if (attachedEditor is { CanFormat: true, Tab: { } tab } editor &&
            await tab.Editor.App.PickImageAsync(tab.Editor) is { } asset)
        {
            editor.InsertImage(asset);
        }
    }

    private void Preview_Click(object sender, RoutedEventArgs args)
    {
        attachedEditor?.TogglePreview();
        RefreshState();
    }
}
