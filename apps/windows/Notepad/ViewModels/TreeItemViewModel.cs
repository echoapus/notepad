using CommunityToolkit.Mvvm.ComponentModel;
using Notepad.Core;

namespace Notepad.ViewModels;

public sealed partial class TreeItemViewModel : ObservableObject
{
    private TreeItemViewModel(string title, string path, string parentPath, NoteSummary? note,
        IReadOnlyList<TreeItemViewModel> children)
    {
        Title = title;
        Path = path;
        ParentPath = parentPath;
        Note = note;
        Children = children;
    }

    public string Title { get; }
    public string DisplayTitle => IsConflict ? $"⚠ {Title}" : Title;
    public string Path { get; }
    public string ParentPath { get; }
    public bool IsFolder => Note is null;
    public IReadOnlyList<TreeItemViewModel> Children { get; }
    internal NoteSummary? Note { get; }

    [ObservableProperty]
    private bool isExpanded;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(DisplayTitle))]
    private bool isConflict;

    internal TreeItemViewModel WithChildren(IReadOnlyList<TreeItemViewModel> children) =>
        new(Title, Path, ParentPath, Note, children) { IsExpanded = this.IsExpanded };

    internal static TreeItemViewModel ForFolder(FolderNode folder, string parentPath) =>
        new(folder.Name, folder.Path, parentPath, null,
            folder.Folders.Select(child => ForFolder(child, folder.Path))
                .Concat(folder.Notes.Select(ForNote)).ToArray());

    internal static TreeItemViewModel ForNote(NoteSummary note) =>
        new(note.Title, note.Path, note.Folder, note, []);
}
