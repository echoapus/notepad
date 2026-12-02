using System.Collections.ObjectModel;
using System.Globalization;
using System.Net.Http;
using CommunityToolkit.Mvvm.ComponentModel;
using Microsoft.UI.Dispatching;
using Notepad.Core;
using Notepad.Services;

namespace Notepad.ViewModels;

public abstract record SyncStatus
{
    private SyncStatus()
    {
    }

    public sealed record Idle : SyncStatus;
    public sealed record Syncing : SyncStatus;
    public sealed record Offline : SyncStatus;
    public sealed record Error(string Message) : SyncStatus;

    public static SyncStatus IdleInstance { get; } = new Idle();
    public static SyncStatus SyncingInstance { get; } = new Syncing();
    public static SyncStatus OfflineInstance { get; } = new Offline();
}

public sealed partial class SyncViewModel : ObservableObject, IDisposable
{
    private static readonly CultureInfo TraditionalChinese = CultureInfo.GetCultureInfo("zh-Hant-TW");

    private readonly DispatcherQueue dispatcherQueue;
    private NotepadCore? core;
    private SyncSettings currentSettings = new();
    private ulong generation;
    private Task? lifecycleTask;
    private CancellationTokenSource? conflictCts;
    private bool isStarting;
    private bool isRunning;
    private bool disposed;

    public SyncViewModel(DispatcherQueue dispatcherQueue)
    {
        this.dispatcherQueue = dispatcherQueue;
    }

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(StatusText))]
    [NotifyPropertyChangedFor(nameof(StatusToolTip))]
    [NotifyPropertyChangedFor(nameof(IsSyncing))]
    [NotifyPropertyChangedFor(nameof(IsError))]
    [NotifyPropertyChangedFor(nameof(IsOffline))]
    private SyncStatus status = SyncStatus.IdleInstance;

    [ObservableProperty]
    private SyncReport? lastReport;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(StatusText))]
    [NotifyPropertyChangedFor(nameof(StatusToolTip))]
    [NotifyPropertyChangedFor(nameof(LastSyncTimeText))]
    private DateTimeOffset? lastSyncTime;

    [ObservableProperty]
    [NotifyPropertyChangedFor(nameof(StatusText))]
    [NotifyPropertyChangedFor(nameof(StatusToolTip))]
    private bool isEnabled;

    public ObservableCollection<ConflictInfo> Conflicts { get; } = new();

    public bool HasConflicts => Conflicts.Count > 0;
    public bool IsSyncing => Status is SyncStatus.Syncing;
    public bool IsOffline => Status is SyncStatus.Offline;
    public bool IsError => Status is SyncStatus.Error;

    public string StatusText => Status switch
    {
        SyncStatus.Idle => !IsEnabled ? "未啟用同步" : LastSyncTime is null ? "尚未同步" : "已同步",
        SyncStatus.Syncing => "同步中",
        SyncStatus.Offline => "離線",
        SyncStatus.Error(var message) => message,
        _ => "未啟用同步"
    };

    public string LastSyncTimeText => LastSyncTime is { } time
        ? time.ToLocalTime().ToString("yyyy/M/d HH:mm", TraditionalChinese)
        : "尚未同步";

    public string StatusToolTip => Status switch
    {
        SyncStatus.Syncing => "正在同步…",
        SyncStatus.Offline => "目前離線，點一下重試同步",
        SyncStatus.Error(var message) => $"{message}（點一下重試）",
        SyncStatus.Idle when !IsEnabled => "尚未啟用同步，可在設定中設定同步帳號",
        SyncStatus.Idle when LastSyncTime is { } time =>
            $"上次同步：{time.ToLocalTime().ToString("yyyy/M/d HH:mm", TraditionalChinese)}（點一下立即同步）",
        _ => "點一下立即同步"
    };

    public event Action<SyncReport>? SyncFinished;

    public void Start(NotepadCore core, SyncSettings settings)
    {
        if (disposed)
        {
            return;
        }

        var normalized = settings.Normalize();
        var sameVault = ReferenceEquals(this.core, core);
        var sameTarget = currentSettings.TargetMatches(normalized);

        StopScheduler();

        if (!sameVault)
        {
            ReplaceConflicts([]);
        }
        if (!sameVault || !sameTarget)
        {
            LastReport = null;
            LastSyncTime = null;
        }

        this.core = core;
        currentSettings = normalized;
        IsEnabled = normalized.Kind is SyncKind.WebDav or SyncKind.LocalDir;

        RefreshConflicts(core);

        if (!IsEnabled)
        {
            return;
        }

        var currentGen = generation;
        var previous = lifecycleTask;
        var target = normalized.ToTarget();

        var listener = new ListenerBridge(
            dispatcherQueue,
            onStarted: () =>
            {
                if (!disposed && generation == currentGen)
                {
                    Status = SyncStatus.SyncingInstance;
                }
            },
            onFinished: report =>
            {
                if (disposed || generation != currentGen)
                {
                    return;
                }

                LastReport = report;
                LastSyncTime = report.FinishedUnix > 0
                    ? DateTimeOffset.FromUnixTimeSeconds(report.FinishedUnix)
                    : DateTimeOffset.Now;
                Status = SyncStatus.IdleInstance;
                if (this.core is { } activeCore)
                {
                    RefreshConflicts(activeCore);
                }
                SyncFinished?.Invoke(report);
            },
            onFailed: error =>
            {
                if (!disposed && generation == currentGen)
                {
                    Status = ClassifyFailure(error);
                    RefreshConflicts();
                }
            });

        isStarting = true;
        lifecycleTask = StartSchedulerAsync(previous, core, target, listener, currentGen);
    }

    internal Task StopAsync()
    {
        StopScheduler();
        core = null;
        currentSettings = new SyncSettings();
        IsEnabled = false;
        LastReport = null;
        LastSyncTime = null;
        ReplaceConflicts([]);
        return lifecycleTask ?? Task.CompletedTask;
    }

    public void SyncNow()
    {
        if (disposed || core is null || !IsEnabled || isStarting)
        {
            return;
        }

        if (isRunning)
        {
            core.TriggerSync();
        }
        else
        {
            Start(core, currentSettings);
        }
    }

    public void SyncIfRunning()
    {
        if (disposed || core is null || !IsEnabled || !isRunning || Status is SyncStatus.Syncing)
        {
            return;
        }

        core.TriggerSync();
    }

    public void NoteEdited()
    {
        if (!disposed && isRunning)
        {
            core?.NotifyEdited();
        }
    }

    public void RefreshConflicts()
    {
        if (disposed || core is null)
        {
            ReplaceConflicts([]);
            return;
        }

        RefreshConflicts(core);
    }

    private void RefreshConflicts(NotepadCore targetCore)
    {
        if (disposed || (core is not null && !ReferenceEquals(core, targetCore)))
        {
            return;
        }

        conflictCts?.Cancel();
        var cts = new CancellationTokenSource();
        conflictCts = cts;

        _ = RefreshConflictsCoreAsync(targetCore, cts);
    }

    private async Task StartSchedulerAsync(
        Task? previous,
        NotepadCore targetCore,
        SyncTarget target,
        SyncListener listener,
        ulong expectedGeneration)
    {
        if (previous is not null)
        {
            try
            {
                await previous;
            }
            catch
            {
                // 前一個生命週期任務的例外不應阻擋重新啟動。
            }
        }

        if (disposed || generation != expectedGeneration)
        {
            return;
        }

        try
        {
            await Task.Run(() => targetCore.StartAutoSync(target, listener));
            if (disposed || generation != expectedGeneration)
            {
                return;
            }

            isStarting = false;
            isRunning = true;
            targetCore.TriggerSync();
        }
        catch (Exception error)
        {
            if (disposed || generation != expectedGeneration)
            {
                return;
            }

            isStarting = false;
            Status = ClassifyFailure(error);
        }
    }

    private async Task RefreshConflictsCoreAsync(NotepadCore targetCore, CancellationTokenSource cts)
    {
        try
        {
            var latest = await Task.Run(targetCore.Conflicts, cts.Token);
            if (disposed || cts.IsCancellationRequested || !ReferenceEquals(core, targetCore))
            {
                return;
            }

            ReplaceConflicts(latest);
        }
        catch (OperationCanceledException)
        {
        }
        catch
        {
            // 衝突清單讀取失敗時保留現狀，待下次同步或手動重整時再試。
        }
        finally
        {
            if (ReferenceEquals(conflictCts, cts))
            {
                conflictCts = null;
            }
            cts.Dispose();
        }
    }

    private void ReplaceConflicts(IReadOnlyList<ConflictInfo> items)
    {
        if (Conflicts.SequenceEqual(items))
        {
            return;
        }

        // 先加入新項目，避免非空清單在更新時關閉已開啟的選單。
        foreach (var item in items)
        {
            if (!Conflicts.Contains(item))
            {
                Conflicts.Add(item);
            }
        }
        for (var index = Conflicts.Count - 1; index >= 0; index--)
        {
            if (!items.Contains(Conflicts[index]))
            {
                Conflicts.RemoveAt(index);
            }
        }
        OnPropertyChanged(nameof(HasConflicts));
    }

    private void StopScheduler()
    {
        unchecked
        {
            generation++;
        }

        conflictCts?.Cancel();
        conflictCts = null;
        isStarting = false;
        isRunning = false;
        Status = SyncStatus.IdleInstance;

        var activeCore = core;
        if (activeCore is null || !IsEnabled)
        {
            return;
        }

        // Rust 端會等待背景同步執行緒結束，下一次啟動必須等這次停止完成。
        var previous = lifecycleTask;
        lifecycleTask = StopSchedulerCoreAsync(previous, activeCore);
    }

    private static async Task StopSchedulerCoreAsync(Task? previous, NotepadCore targetCore)
    {
        if (previous is not null)
        {
            try
            {
                await previous;
            }
            catch
            {
            }
        }

        try
        {
            await Task.Run(targetCore.StopAutoSync);
        }
        catch
        {
        }
    }

    public static SyncStatus ClassifyFailure(Exception error)
    {
        switch (error)
        {
            case CoreException.Auth:
                return new SyncStatus.Error("WebDAV 驗證失敗，請確認帳號、密碼與存取權限。");

            case CoreException.Sync syncError:
            {
                // shortcut: FFI 只回傳錯誤字串，提供結構化網路錯誤後改用錯誤類別。
                var detail = (syncError.Message ?? "").ToLowerInvariant();
                if (detail.Contains("error sending request", StringComparison.Ordinal) ||
                    detail.Contains("connection reset by peer", StringComparison.Ordinal) ||
                    detail.Contains("network is unreachable", StringComparison.Ordinal) ||
                    detail.Contains("operation timed out", StringComparison.Ordinal) ||
                    detail.Contains("timed out", StringComparison.Ordinal) ||
                    detail.Contains("dns error", StringComparison.Ordinal))
                {
                    return SyncStatus.OfflineInstance;
                }

                if (detail.Contains("expected an http(s) webdav collection url", StringComparison.Ordinal) ||
                    detail.Contains("relative url without a base", StringComparison.Ordinal))
                {
                    return new SyncStatus.Error("WebDAV 伺服器網址無效。");
                }

                if (detail.Contains("vault and remote folders overlap", StringComparison.Ordinal))
                {
                    return new SyncStatus.Error("同步資料夾與 Vault 不可位於彼此的路徑內。");
                }

                return new SyncStatus.Error("同步失敗，請確認同步設定與遠端資料夾。");
            }

            case CoreException.Io:
                return new SyncStatus.Error("無法讀寫同步所需的資料，請確認存取權限。");

            case CoreException.InvalidInput:
                return new SyncStatus.Error("同步設定有誤，請確認輸入的資料。");

            case CoreException.NotFound:
                return new SyncStatus.Error("找不到同步所需的項目。");

            case CoreException.Unsupported:
                return new SyncStatus.Error("目前的系統不支援這項同步操作。");

            case HttpRequestException:
            case TimeoutException:
                return SyncStatus.OfflineInstance;

            default:
                return new SyncStatus.Error("同步失敗，請稍後再試。");
        }
    }

    public void Dispose()
    {
        if (disposed)
        {
            return;
        }

        disposed = true;
        _ = StopAsync();
    }

    private sealed class ListenerBridge(
        DispatcherQueue dispatcherQueue,
        Action onStarted,
        Action<SyncReport> onFinished,
        Action<CoreException> onFailed) : SyncListener
    {
        public void OnSyncStarted() => dispatcherQueue.TryEnqueue(() => onStarted());

        public void OnSyncFinished(SyncReport report) => dispatcherQueue.TryEnqueue(() => onFinished(report));

        public void OnSyncFailed(CoreException error) => dispatcherQueue.TryEnqueue(() => onFailed(error));
    }
}
