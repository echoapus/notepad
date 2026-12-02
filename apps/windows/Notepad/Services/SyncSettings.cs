using System.Security.Cryptography;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using Notepad.Core;

namespace Notepad.Services;

[JsonConverter(typeof(JsonStringEnumConverter))]
public enum SyncKind
{
    None,
    WebDav,
    LocalDir
}

public sealed record SyncSettings(
    SyncKind Kind = SyncKind.None,
    string WebDavUrl = "",
    string WebDavUsername = "",
    string LocalDirPath = "")
{
    private static readonly string SettingsDirectory = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        "Notepad", "sync");

    private static string FilePath(string vaultPath)
    {
        var key = Path.TrimEndingDirectorySeparator(Path.GetFullPath(vaultPath)).ToUpperInvariant();
        var hash = Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(key)));
        return Path.Combine(SettingsDirectory, hash + ".json");
    }

    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = false
    };

    public SyncTarget ToTarget() => Kind switch
    {
        SyncKind.WebDav => new SyncTarget.WebDav(WebDavUrl, WebDavUsername),
        SyncKind.LocalDir => new SyncTarget.LocalDir(LocalDirPath),
        _ => new SyncTarget.None()
    };

    public SyncSettings Normalize() => new(
        Kind,
        (WebDavUrl ?? "").Trim(),
        (WebDavUsername ?? "").Trim(),
        Environment.ExpandEnvironmentVariables((LocalDirPath ?? "").Trim()));

    public bool TargetMatches(SyncSettings other)
    {
        if (Kind != other.Kind)
        {
            return false;
        }

        return Kind switch
        {
            SyncKind.None => true,
            SyncKind.WebDav => string.Equals(WebDavUrl, other.WebDavUrl, StringComparison.Ordinal) &&
                string.Equals(WebDavUsername, other.WebDavUsername, StringComparison.Ordinal),
            SyncKind.LocalDir => string.Equals(LocalDirPath, other.LocalDirPath, StringComparison.OrdinalIgnoreCase),
            _ => false
        };
    }

    public static SyncSettings Load(string vaultPath)
    {
        try
        {
            var json = File.ReadAllText(FilePath(vaultPath));
            return JsonSerializer.Deserialize<SyncSettings>(json, JsonOptions)?.Normalize() ?? new();
        }
        catch (FileNotFoundException)
        {
            return new();
        }
        catch (DirectoryNotFoundException)
        {
            return new();
        }
        catch (JsonException)
        {
            return new();
        }
    }

    public void Save(string vaultPath)
    {
        var path = FilePath(vaultPath);
        Directory.CreateDirectory(SettingsDirectory);
        var temporaryPath = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            File.WriteAllText(temporaryPath, JsonSerializer.Serialize(Normalize(), JsonOptions));
            File.Move(temporaryPath, path, overwrite: true);
        }
        finally
        {
            if (File.Exists(temporaryPath))
            {
                File.Delete(temporaryPath);
            }
        }
    }
}
