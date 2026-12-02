using System.Runtime.InteropServices;
using Microsoft.UI.Text;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Notepad.ViewModels;
using Windows.ApplicationModel.DataTransfer;
using Windows.Foundation;
using Windows.Graphics.Imaging;
using Windows.Storage;
using Windows.Storage.Streams;

namespace Notepad.Controls;

public sealed partial class MarkdownEditor
{
    private readonly record struct EditTarget(
        EditorViewModel Model, string NoteId, int Version, string Text, int Start, int End);

    private EditTarget CaptureEditTarget(EditorViewModel model)
    {
        SyncText();
        var (start, end) = GetSelection(model.Text.Length);
        return new(model, attachedTab!.Id, model.DocumentVersion, model.Text, (int)start, (int)end);
    }

    private bool IsCurrent(EditTarget target) => CanFormat && ReferenceEquals(Model, target.Model) &&
        attachedTab?.Id == target.NoteId && target.Model.DocumentVersion == target.Version &&
        target.Model.Text == target.Text;

    private void Editor_Paste(object sender, TextControlPasteEventArgs args)
    {
        args.Handled = true;
        _ = PasteAsync();
    }

    private async Task PasteAsync()
    {
        if (!CanFormat || Model is not { } model)
        {
            return;
        }

        try
        {
            var target = CaptureEditTarget(model);
            var clipboard = Clipboard.GetContent();
            var files = await GetImageFilesAsync(clipboard);
            var hasBitmap = clipboard.Contains(StandardDataFormats.Bitmap);
            if (files.Length > 0 || hasBitmap)
            {
                if (IsCurrent(target) && SameSelection(target))
                {
                    await ImportImagesAsync(target, files, hasBitmap ? clipboard : null);
                }
            }
            else if (clipboard.Contains(StandardDataFormats.Text))
            {
                var text = EditorViewModel.NormalizeLineEndings(await clipboard.GetTextAsync());
                if (IsCurrent(target) && SameSelection(target) && text.Length > 0)
                {
                    ApplyEdit(EditorKeys.Insert(target.Start, target.End, text));
                }
            }
        }
        catch (Exception error)
        {
            model.App.ReportError("無法貼上內容", error);
        }
    }

    private bool SameSelection(EditTarget target) =>
        GetSelection(target.Text.Length) == ((uint)target.Start, (uint)target.End);

    private void Editor_DragOver(object sender, DragEventArgs args)
    {
        args.AcceptedOperation = CanFormat && args.DataView.Contains(StandardDataFormats.StorageItems)
            ? DataPackageOperation.Copy : DataPackageOperation.None;
        args.Handled = true;
    }

    private async void Editor_Drop(object sender, DragEventArgs args)
    {
        args.Handled = true;
        args.AcceptedOperation = DataPackageOperation.None;
        if (!CanFormat || Model is not { } model)
        {
            return;
        }

        var deferral = args.GetDeferral();
        try
        {
            var target = CaptureEditTarget(model);
            var position = GetDropPosition(args.GetPosition(EditorSurface), target.End, target.Text.Length);
            var files = await GetImageFilesAsync(args.DataView);
            if (files.Length > 0 && IsCurrent(target) &&
                await ImportImagesAsync(target with { Start = position, End = position }, files, null))
            {
                args.AcceptedOperation = DataPackageOperation.Copy;
            }
        }
        catch (Exception error)
        {
            model.App.ReportError("無法拖入圖片", error);
        }
        finally
        {
            deferral.Complete();
        }
    }

    private int GetDropPosition(Point dropPoint, int caret, int length)
    {
        try
        {
            if (XamlRoot is { } root)
            {
                var rootPoint = EditorSurface.TransformToVisual(null).TransformPoint(dropPoint);
                var screen = root.CoordinateConverter.ConvertLocalToScreen(rootPoint);
                var range = Document.GetRangeFromPoint(new Point(screen.X, screen.Y), PointOptions.None);
                if (range is not null)
                {
                    return Math.Clamp(range.StartPosition, 0, length);
                }
            }
        }
        catch (COMException error)
        {
            System.Diagnostics.Debug.WriteLine(error);
        }
        return caret;
    }

    private static async Task<StorageFile[]> GetImageFilesAsync(DataPackageView data) =>
        data.Contains(StandardDataFormats.StorageItems)
            ? (await data.GetStorageItemsAsync()).OfType<StorageFile>()
                .Where(file => EditorViewModel.ImageExtensions.Contains(file.FileType, StringComparer.OrdinalIgnoreCase))
                .ToArray()
            : [];

    private async Task<bool> ImportImagesAsync(EditTarget target, StorageFile[] files, DataPackageView? bitmap)
    {
        var model = target.Model;
        var links = new List<string>();
        // 與更換筆記資料夾、關閉筆記等動作互斥，直到核心寫完圖片檔。
        await model.App.ImportEditorImagesAsync(async () =>
        {
            foreach (var file in files)
            {
                try
                {
                    string asset;
                    if (string.IsNullOrEmpty(file.Path))
                    {
                        using var input = await file.OpenReadAsync();
                        asset = await model.AddAssetAsync(await ReadImageBytesAsync(input), file.FileType[1..]);
                    }
                    else
                    {
                        asset = await model.AddAssetFromPathAsync(file.Path);
                    }
                    links.Add($"![]({asset})");
                }
                catch (Exception error)
                {
                    model.App.ReportError($"無法匯入圖片「{file.Name}」", error);
                }
            }
            if (links.Count == 0 && bitmap is not null)
            {
                var bytes = await EncodeClipboardBitmapAsync(bitmap);
                var asset = await model.AddAssetAsync(bytes, "png");
                links.Add($"![]({asset})");
            }
        });

        if (links.Count == 0 || !IsCurrent(target))
        {
            return false;
        }

        ApplyEdit(EditorKeys.Insert(target.Start, target.End, string.Join("\n", links)));
        return true;
    }

    private static async Task<byte[]> EncodeClipboardBitmapAsync(DataPackageView data)
    {
        var reference = await data.GetBitmapAsync();
        using var input = await reference.OpenReadAsync();
        var decoder = await BitmapDecoder.CreateAsync(input);
        using var bitmap = await decoder.GetSoftwareBitmapAsync(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Straight);
        using var output = new InMemoryRandomAccessStream();
        var encoder = await BitmapEncoder.CreateAsync(BitmapEncoder.PngEncoderId, output);
        encoder.SetSoftwareBitmap(bitmap);
        await encoder.FlushAsync();
        return await ReadImageBytesAsync(output);
    }

    private static async Task<byte[]> ReadImageBytesAsync(IRandomAccessStream stream)
    {
        var size = checked((int)stream.Size);
        using var reader = new DataReader(stream.GetInputStreamAt(0));
        if (await reader.LoadAsync((uint)size) != (uint)size)
        {
            throw new EndOfStreamException("無法完整讀取圖片。");
        }
        var bytes = new byte[size];
        reader.ReadBytes(bytes);
        return bytes;
    }
}
