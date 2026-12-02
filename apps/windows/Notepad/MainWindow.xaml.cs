using System.ComponentModel;
using System.Windows.Input;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Input;
using Notepad.Controls;
using Notepad.Core;
using Notepad.ViewModels;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace Notepad;

public sealed partial class MainWindow : Window
{
    private const string TreeDragFormat = "Notepad.TreeItem";
    private const VirtualKey BackslashKey = (VirtualKey)0xDC; // VK_OEM_5
    private const VirtualKey CommaKey = (VirtualKey)0xBC; // VK_OEM_COMMA
    private TreeItemViewModel? draggedItem;
    private NoteTabViewModel? selectionBeforeTabDrag;
    private bool isDraggingTab;
    private bool closeApproved;
    private EditorViewModel? statusEditor;

    public AppViewModel ViewModel { get; }

    public MainWindow()
    {
        InitializeComponent();
        ViewModel = new AppViewModel(this, Root);
        EditorStatusBar.OpenNote = ViewModel.OpenNote;
        ViewModel.PropertyChanged += ViewModel_PropertyChanged;
        Activated += MainWindow_Activated;
        AppWindow.Closing += AppWindow_Closing;
        Closed += MainWindow_Closed;

        var toggle = new KeyboardAccelerator { Key = BackslashKey, Modifiers = VirtualKeyModifiers.Control };
        toggle.Invoked += (_, args) =>
        {
            if (ViewModel.HasVault)
            {
                SetSidebarVisible(!Navigation.IsPaneVisible);
                args.Handled = true;
            }
        };
        Root.KeyboardAccelerators.Add(toggle);
        var settings = new KeyboardAccelerator { Key = CommaKey, Modifiers = VirtualKeyModifiers.Control };
        settings.Invoked += (_, args) =>
        {
            if (ViewModel.HasVault && !ViewModel.IsBusy)
            {
                ViewModel.ShowSettingsCommand.Execute(null);
                args.Handled = true;
            }
        };
        Root.KeyboardAccelerators.Add(settings);
    }

    private async void Root_Loaded(object sender, RoutedEventArgs args)
    {
        Root.Loaded -= Root_Loaded;
        await ViewModel.InitializeAsync();
    }

    private void MainWindow_Closed(object sender, WindowEventArgs args)
    {
        Activated -= MainWindow_Activated;
        AppWindow.Closing -= AppWindow_Closing;
        ViewModel.PropertyChanged -= ViewModel_PropertyChanged;
        AttachStatusEditor(null);
        ViewModel.Dispose();
    }

    private async void MainWindow_Activated(object sender, WindowActivatedEventArgs args)
    {
        if (args.WindowActivationState == WindowActivationState.Deactivated)
        {
            await Task.Yield();
            await ViewModel.FlushEditorsAsync();
        }
        else
        {
            ViewModel.Sync.SyncIfRunning();
        }
    }

    private async void AppWindow_Closing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (closeApproved)
        {
            return;
        }

        args.Cancel = true;
        if (await ViewModel.FlushForWindowCloseAsync())
        {
            closeApproved = true;
            Close();
        }
    }

    private void ViewModel_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        switch (args.PropertyName)
        {
            case nameof(AppViewModel.HasVault):
                Welcome.Visibility = ViewModel.HasVault ? Visibility.Collapsed : Visibility.Visible;
                Workspace.Visibility = ViewModel.HasVault ? Visibility.Visible : Visibility.Collapsed;
                break;
            case nameof(AppViewModel.IsBusy):
                Welcome.IsEnabled = !ViewModel.IsBusy;
                Sidebar.IsHitTestVisible = !ViewModel.IsBusy;
                NoteTree.CanDragItems = !ViewModel.IsBusy;
                NoteTabs.IsEnabled = !ViewModel.IsBusy;
                NoteTabs.CanDragTabs = !ViewModel.IsBusy;
                EditorStatusBar.IsEnabled = !ViewModel.IsBusy;
                PrintMenuItem.IsEnabled = ViewModel.SelectedTab is not null && !ViewModel.IsBusy;
                BusyProgress.Visibility = ViewModel.IsBusy ? Visibility.Visible : Visibility.Collapsed;
                break;
            case nameof(AppViewModel.ErrorMessage):
                ErrorBar.IsOpen = ViewModel.ErrorMessage.Length > 0;
                break;
            case nameof(AppViewModel.VaultPath):
                draggedItem = null;
                break;
            case nameof(AppViewModel.SelectedTab):
                AttachStatusEditor(ViewModel.SelectedTab?.Editor);
                PrintMenuItem.IsEnabled = ViewModel.SelectedTab is not null && !ViewModel.IsBusy;
                break;
        }
    }

    private void AttachStatusEditor(EditorViewModel? editor)
    {
        if (!ReferenceEquals(statusEditor, editor))
        {
            if (statusEditor is not null)
                statusEditor.PropertyChanged -= StatusEditor_PropertyChanged;
            statusEditor = editor;
            if (statusEditor is not null)
                statusEditor.PropertyChanged += StatusEditor_PropertyChanged;
        }
        UpdateEditorStatus();
    }

    private void StatusEditor_PropertyChanged(object? sender, PropertyChangedEventArgs args)
    {
        if (args.PropertyName is nameof(EditorViewModel.DocumentStats) or nameof(EditorViewModel.SelectionStats)
            or nameof(EditorViewModel.LastSaved))
        {
            UpdateEditorStatus();
        }
    }

    private void UpdateEditorStatus() => EditorStatusBar.SetEditorStats(
        statusEditor?.DocumentStats?.Total, statusEditor?.SelectionStats?.Total, statusEditor?.LastSaved);

    private MarkdownEditor? ActiveEditor =>
        ViewModel.SelectedTab is { } tab && NoteTabs.ContainerFromItem(tab) is TabViewItem { Content: Grid grid }
            ? grid.Children.OfType<MarkdownEditor>().FirstOrDefault()
            : null;

    private void TogglePreview_Invoked(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) =>
        args.Handled = ActiveEditor?.TogglePreview() == true;

    private async void Print_Invoked(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        if (!ViewModel.IsBusy && ActiveEditor is { } editor)
        {
            args.Handled = true;
            await editor.PrintAsync();
        }
    }

    private async void PrintMenuItem_Click(object sender, RoutedEventArgs args)
    {
        if (ActiveEditor is { } editor)
        {
            await editor.PrintAsync();
        }
    }

    private void Navigation_SizeChanged(object sender, SizeChangedEventArgs args) =>
        Sidebar.Height = args.NewSize.Height;

    private void SidebarMenuItem_Click(object sender, RoutedEventArgs args) =>
        SetSidebarVisible(SidebarMenuItem.IsChecked);

    private void SetSidebarVisible(bool visible)
    {
        Navigation.IsPaneVisible = visible;
        Navigation.IsPaneOpen = visible;
        SidebarMenuItem.IsChecked = visible;
    }

    private void NewNote_Invoked(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        if (ViewModel.HasVault && !ViewModel.IsBusy)
        {
            ViewModel.NewNoteCommand.Execute(null);
            args.Handled = true;
        }
    }

    private void CloseTab_Invoked(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        if (ViewModel.SelectedTab is { } tab && !ViewModel.IsBusy)
        {
            ViewModel.CloseTabCommand.Execute(tab);
            args.Handled = true;
        }
    }

    private void ReopenTab_Invoked(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        if (ViewModel.HasVault && !ViewModel.IsBusy)
        {
            ViewModel.ReopenClosedTabCommand.Execute(null);
            args.Handled = true;
        }
    }

    private void NoteTabs_AddTabButtonClick(TabView sender, object args) =>
        ViewModel.NewNoteCommand.Execute(null);

    private void NoteTabs_TabCloseRequested(TabView sender, TabViewTabCloseRequestedEventArgs args) =>
        ViewModel.CloseTabCommand.Execute(args.Item as NoteTabViewModel);

    private void NoteTabs_SelectionChanged(object sender, SelectionChangedEventArgs args)
    {
        if (ViewModel is { IsUpdatingTabs: false } && !isDraggingTab &&
            NoteTabs.SelectedItem is NoteTabViewModel tab && ViewModel.Tabs.Contains(tab))
        {
            ViewModel.SelectedTab = tab;
        }
    }

    private void NoteTabs_TabDragStarting(TabView sender, TabViewTabDragStartingEventArgs args)
    {
        isDraggingTab = true;
        selectionBeforeTabDrag = ViewModel.SelectedTab;
    }

    private void NoteTabs_TabDragCompleted(TabView sender, TabViewTabDragCompletedEventArgs args)
    {
        if (selectionBeforeTabDrag is { } tab && ViewModel.Tabs.Contains(tab))
        {
            sender.SelectedItem = tab;
        }
        selectionBeforeTabDrag = null;
        isDraggingTab = false;
        ViewModel.SaveSession();
    }

    private static TreeItemViewModel? GetTreeItem(object? source) => source switch
    {
        TreeItemViewModel item => item,
        TreeViewNode { Content: TreeItemViewModel item } => item,
        FrameworkElement { Tag: TreeItemViewModel item } => item,
        _ => null
    };

    private void NoteTree_ItemInvoked(TreeView sender, TreeViewItemInvokedEventArgs args)
    {
        if (GetTreeItem(args.InvokedItem) is { IsFolder: false } note)
        {
            ViewModel.OpenNoteCommand.Execute(note);
        }
    }

    private void TreeTarget_ContextRequested(UIElement sender, ContextRequestedEventArgs args)
    {
        if (ViewModel.IsBusy || sender is not FrameworkElement target)
        {
            return;
        }

        var item = GetTreeItem(target);
        if (item is null && !ReferenceEquals(target, VaultDropTarget))
        {
            return;
        }

        var menu = new MenuFlyout();
        if (item is null or { IsFolder: true })
        {
            menu.Items.Add(MenuItem("新增筆記", ViewModel.NewNoteCommand, item));
            menu.Items.Add(MenuItem("新增資料夾", ViewModel.NewFolderCommand, item));
        }

        if (item is { IsFolder: true })
        {
            menu.Items.Add(MenuItem("重新命名資料夾", ViewModel.RenameFolderCommand, item));
            menu.Items.Add(MenuItem("移動資料夾", ViewModel.MoveFolderCommand, item));
            menu.Items.Add(MenuItem("刪除空資料夾", ViewModel.DeleteFolderCommand, item));
        }
        else if (item is not null)
        {
            menu.Items.Add(MenuItem("重新命名筆記", ViewModel.RenameNoteCommand, item));
            menu.Items.Add(MenuItem("移動筆記", ViewModel.MoveNoteCommand, item));
            menu.Items.Add(MenuItem("移到垃圾桶", ViewModel.DeleteNoteCommand, item));
        }
        else
        {
            var sort = new MenuFlyoutSubItem { Text = "排序方式" };
            sort.Items.Add(SortItem("標題", TreeOrder.Title));
            sort.Items.Add(SortItem("建立時間", TreeOrder.Created));
            menu.Items.Add(sort);
        }

        menu.Items.Add(MenuItem("在檔案總管中顯示", ViewModel.RevealInExplorerCommand, item));
        args.Handled = true;
        if (args.TryGetPosition(target, out var position))
        {
            menu.ShowAt(target, position);
        }
        else
        {
            menu.ShowAt(target);
        }
    }

    private static MenuFlyoutItem MenuItem(string text, ICommand command, object? parameter) =>
        new() { Text = text, Command = command, CommandParameter = parameter };

    private ToggleMenuFlyoutItem SortItem(string text, TreeOrder order) => new()
    {
        Text = text,
        IsChecked = ViewModel.CurrentTreeOrder == order,
        Command = ViewModel.ChangeTreeOrderCommand,
        CommandParameter = order
    };

    private void NoteTree_DragItemsStarting(TreeView sender, TreeViewDragItemsStartingEventArgs args)
    {
        draggedItem = !ViewModel.IsBusy && args.Items.Count == 1 ? GetTreeItem(args.Items[0]) : null;
        if (draggedItem is null)
        {
            args.Cancel = true;
            return;
        }

        args.Data.SetData(TreeDragFormat, "1");
        args.Data.RequestedOperation = DataPackageOperation.Move;
    }

    private void NoteTree_DragItemsCompleted(TreeView sender, TreeViewDragItemsCompletedEventArgs args) =>
        draggedItem = null;

    private string? GetDropDestination(object sender, DragEventArgs args)
    {
        if (ViewModel.IsBusy || draggedItem is not { } source || !args.DataView.Contains(TreeDragFormat))
        {
            return null;
        }

        var destination = ReferenceEquals(sender, VaultDropTarget) ? ""
            : GetTreeItem(sender) is { IsFolder: true } folder ? folder.Path : null;
        return destination is not null && AppViewModel.CanMoveTo(source, destination) ? destination : null;
    }

    private void TreeTarget_DragOver(object sender, DragEventArgs args)
    {
        var destination = GetDropDestination(sender, args);
        args.AcceptedOperation = destination is null ? DataPackageOperation.None : DataPackageOperation.Move;
        args.Handled = true;
    }

    private async void TreeTarget_Drop(object sender, DragEventArgs args)
    {
        var destination = GetDropDestination(sender, args);
        args.Handled = true;
        if (destination is not null && draggedItem is { } item)
        {
            await ViewModel.DropItemAsync(item, destination);
        }
    }
}
