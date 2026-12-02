using System.Text.Json;
using Notepad.ViewModels;

namespace Notepad.Services;

internal sealed record SavedTab(string Id, NoteTabMode Mode);

internal sealed record Settings(
    string? VaultPath = null,
    bool SortByCreated = false,
    SavedTab[]? OpenTabs = null,
    string? SelectedTabId = null,
    string ThemeFamily = "default",
    string? LastCodeLanguage = null,
    bool LimitLineWidth = true,
    double EditorFontSize = 14,
    string Appearance = "system",
    string EditorFontFamily = "",
    int TabWidth = 4,
    double AutosaveDelaySeconds = 1,
    string DefaultCodeLanguage = "")
{
    private static readonly string FilePath = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "Notepad", "settings.json");

    internal static Settings Load()
    {
        try
        {
            return JsonSerializer.Deserialize<Settings>(File.ReadAllText(FilePath)) ?? new();
        }
        catch (FileNotFoundException)
        {
            return new();
        }
        catch (DirectoryNotFoundException)
        {
            return new();
        }
    }

    internal void Save()
    {
        Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
        var temporaryPath = FilePath + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            File.WriteAllText(temporaryPath, JsonSerializer.Serialize(this));
            File.Move(temporaryPath, FilePath, overwrite: true);
        }
        finally
        {
            File.Delete(temporaryPath);
        }
    }
}
