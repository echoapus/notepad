using CommunityToolkit.Mvvm.ComponentModel;
using Notepad.Core;

namespace Notepad.ViewModels;

public enum NoteTabMode
{
    Edit,
    Preview
}

public sealed partial class NoteTabViewModel : ObservableObject
{
    internal NoteTabViewModel(AppViewModel app, NotepadCore core, string id, string title,
        NoteTabMode mode = NoteTabMode.Edit)
    {
        Id = id;
        this.title = title;
        this.mode = mode;
        Editor = new EditorViewModel(this, app, core);
    }

    public string Id { get; internal set; }
    public EditorViewModel Editor { get; }

    [ObservableProperty]
    private string title;

    [ObservableProperty]
    private NoteTabMode mode;
}
