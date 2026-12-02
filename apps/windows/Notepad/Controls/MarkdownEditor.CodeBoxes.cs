using System.Diagnostics;
using System.Runtime.InteropServices;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Notepad.Core;
using Windows.Foundation;
using Windows.Graphics;

namespace Notepad.Controls;

public sealed partial class MarkdownEditor
{
    private sealed record CodeBoxVisual(ITextRange Positions, Rectangle Background, Button Label);

    private readonly List<CodeBoxVisual> codeBoxVisuals = [];
    private ScrollViewer? editorScroll;
    private string? codeBoxText;
    private CodeBoxRange[]? highlightedCodeBoxes;
    private bool codeBoxLayoutQueued;

    private void AttachCodeBoxScroll()
    {
        Editor.ApplyTemplate();
        if (FindEditorScroll(Editor) is not { } scroll || ReferenceEquals(editorScroll, scroll))
        {
            return;
        }
        DetachCodeBoxScroll();
        editorScroll = scroll;
        scroll.ViewChanged += EditorScroll_ViewChanged;
        scroll.SizeChanged += EditorSurface_SizeChanged;
        QueueCodeBoxLayout();
    }

    private void DetachCodeBoxScroll()
    {
        if (editorScroll is { } scroll)
        {
            scroll.ViewChanged -= EditorScroll_ViewChanged;
            scroll.SizeChanged -= EditorSurface_SizeChanged;
            editorScroll = null;
        }
    }

    private static ScrollViewer? FindEditorScroll(DependencyObject parent)
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(parent); index++)
        {
            var child = VisualTreeHelper.GetChild(parent, index);
            if (child is ScrollViewer { Name: "ContentElement" } scroll)
            {
                return scroll;
            }
            if (FindEditorScroll(child) is { } nested)
            {
                return nested;
            }
        }
        return null;
    }

    private void SetCodeBoxes(CodeBoxRange[] boxes, string text)
    {
        if (codeBoxText != text || highlightedCodeBoxes is null || !highlightedCodeBoxes.SequenceEqual(boxes))
        {
            ClearCodeBoxes();
            foreach (var box in boxes)
            {
                if (box.Start >= box.End || box.End > (uint)text.Length)
                {
                    continue;
                }

                var fill = new SolidColorBrush(ParseColor(box.Background));
                var border = new SolidColorBrush(ParseColor(box.Border));
                var rectangle = new Rectangle
                {
                    RadiusX = 6,
                    RadiusY = 6,
                    StrokeThickness = 1,
                    Fill = fill,
                    Stroke = border,
                    Visibility = Visibility.Collapsed
                };
                var language = box.Language is EditorKeys.PlainTextLanguage ? "" : box.Language ?? "";
                var title = box.IsMermaid ? "Mermaid" :
                    string.IsNullOrWhiteSpace(language) ? "純文字" : language;
                var label = new Button
                {
                    Content = new TextBlock { Text = title, TextTrimming = TextTrimming.CharacterEllipsis },
                    Padding = new Thickness(6, 0, 6, 0),
                    MinHeight = 0,
                    FontSize = 11,
                    Background = fill,
                    BorderBrush = border,
                    Foreground = foregroundBrush,
                    Visibility = Visibility.Collapsed
                };
                AutomationProperties.SetName(label, $"變更程式語言（{title}）");
                label.Click += (_, _) => ShowBoxLanguage(label, box.Start, language);
                CodeBoxBackgrounds.Children.Add(rectangle);
                CodeBoxLabels.Children.Add(label);
                codeBoxVisuals.Add(new(Document.GetRange((int)box.Start, (int)box.End), rectangle, label));
            }
        }
        highlightedCodeBoxes = boxes;
        codeBoxText = text;
        QueueCodeBoxLayout();
    }

    private void ClearCodeBoxes()
    {
        codeBoxText = null;
        highlightedCodeBoxes = null;
        codeBoxVisuals.Clear();
        CodeBoxBackgrounds.Children.Clear();
        CodeBoxLabels.Children.Clear();
    }

    private void EditorScroll_ViewChanged(object? sender, ScrollViewerViewChangedEventArgs args) =>
        QueueCodeBoxLayout();

    private void QueueCodeBoxLayout()
    {
        if (!codeBoxLayoutQueued && inVisualTree && codeBoxVisuals.Count > 0)
        {
            codeBoxLayoutQueued = DispatcherQueue.TryEnqueue(DispatcherQueuePriority.Low, () =>
            {
                codeBoxLayoutQueued = false;
                LayoutCodeBoxes();
            });
        }
    }

    private void LayoutCodeBoxes()
    {
        if (!inVisualTree || IsPreview || !HasDocument || Model is not { Text: var text } ||
            editorScroll is not { ActualWidth: > 0, ActualHeight: > 0 } scroll || XamlRoot is not { } root)
        {
            return;
        }

        if (composing)
        {
            text = ReadText();
        }
        var origin = scroll.TransformToVisual(EditorSurface).TransformPoint(default);
        var surfaceInRoot = EditorSurface.TransformToVisual(null).TransformPoint(default);
        var width = scroll.ActualWidth - Editor.Padding.Left - Editor.Padding.Right;
        var left = origin.X + Editor.Padding.Left;
        var bottom = origin.Y + scroll.ActualHeight;
        var clip = new Rect(origin.X, origin.Y, scroll.ActualWidth, scroll.ActualHeight);
        CodeBoxBackgrounds.Clip.Rect = clip;
        CodeBoxLabels.Clip.Rect = clip;

        var converter = root.CoordinateConverter;
        var screenOrigin = converter.ConvertLocalToScreen(default(Point));
        double ToSurfaceY(double screenY) =>
            converter.ConvertScreenToLocal(new PointInt32 { X = screenOrigin.X, Y = (int)screenY }).Y - surfaceInRoot.Y;

        foreach (var visual in codeBoxVisuals)
        {
            var endPosition = Math.Min(visual.Positions.EndPosition, text.Length);
            if (visual.Positions.StartPosition >= endPosition)
            {
                visual.Background.Visibility = visual.Label.Visibility = Visibility.Collapsed;
                continue;
            }

            var first = EditorKeys.LineStart(text, visual.Positions.StartPosition);
            var firstEnd = first + (char.IsHighSurrogate(text[first]) && first + 1 < text.Length &&
                char.IsLowSurrogate(text[first + 1]) ? 2 : 1);
            var last = endPosition - 1;
            if (char.IsLowSurrogate(text[last]) && last > first && char.IsHighSurrogate(text[last - 1]))
            {
                last--;
            }

            // TOM 回傳螢幕實體像素，先轉成 XAML DIPs。允許未露出的圍欄定位，方框再裁切至捲動區。
            if (width <= 0 || !TryGetRect(first, firstEnd, out var firstRect) ||
                !TryGetRect(last, endPosition, out var lastRect))
            {
                visual.Background.Visibility = visual.Label.Visibility = Visibility.Collapsed;
                continue;
            }

            var top = ToSurfaceY(firstRect.Top);
            var end = ToSurfaceY(lastRect.Bottom);
            visual.Background.Visibility = end > origin.Y && top < bottom && end > top
                ? Visibility.Visible : Visibility.Collapsed;
            if (visual.Background.Visibility != Visibility.Visible)
            {
                visual.Label.Visibility = Visibility.Collapsed;
                continue;
            }

            Canvas.SetLeft(visual.Background, left);
            Canvas.SetTop(visual.Background, top);
            visual.Background.Width = width;
            visual.Background.Height = end - top;

            visual.Label.MaxWidth = Math.Max(0, width - 8);
            visual.Label.IsEnabled = CanFormat && codeBoxText == text;
            visual.Label.Visibility = top >= origin.Y && top < bottom && width > 8
                ? Visibility.Visible : Visibility.Collapsed;
            if (visual.Label.Visibility == Visibility.Visible)
            {
                visual.Label.Measure(new Size(visual.Label.MaxWidth, double.PositiveInfinity));
                Canvas.SetLeft(visual.Label, left + width - visual.Label.DesiredSize.Width - 4);
                Canvas.SetTop(visual.Label, top);
            }
        }
    }

    private bool TryGetRect(int start, int end, out Rect rect)
    {
        try
        {
            Document.GetRange(start, end).GetRect(PointOptions.None | PointOptions.AllowOffClient, out rect, out _);
            return double.IsFinite(rect.Top) && double.IsFinite(rect.Bottom) && rect.Height > 0;
        }
        catch (COMException error)
        {
            // 若原生版面暫時取不到座標，字元底色仍由上色結果保留。
            Debug.WriteLine(error);
            rect = default;
            return false;
        }
    }

    private void ShowBoxLanguage(Button label, uint opening, string currentLanguage)
    {
        if (!CanFormat || Model is not { } model || codeBoxText is not { } snapshot || model.Text != snapshot)
        {
            return;
        }

        var target = CaptureEditTarget(model);
        CodeBoxRequested?.Invoke(label, currentLanguage, language =>
        {
            if (!IsCurrent(target))
            {
                return false;
            }

            try
            {
                var selection = GetSelection(snapshot.Length);
                var edit = EditorKeys.ChangeLanguage(snapshot, (int)opening, language,
                    (int)selection.Start, (int)selection.End);
                if (edit is null)
                {
                    return false;
                }
                ApplyEdit(edit);
                return true;
            }
            catch (Exception error)
            {
                model.App.ReportError("無法變更程式語言", error);
                return false;
            }
        });
    }
}
