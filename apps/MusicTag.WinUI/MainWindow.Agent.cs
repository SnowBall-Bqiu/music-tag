using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Input;
using Windows.System;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    // Owned by the UI dispatcher. The pipe can receive cancel and status
    // concurrently, but only one command may edit a given desktop at a time.
    private sealed class AgentTask(string id, bool standalone, FileStream lease) : IDisposable
    {
        internal string Id { get; } = id;
        internal bool Standalone { get; } = standalone;
        internal CancellationTokenSource Stop { get; } = new();
        internal string? RunningRequest { get; set; }
        internal string? Command { get; set; }
        internal DateTime LastActivity { get; set; } = DateTime.UtcNow;
        internal string State => Stop.IsCancellationRequested ? "stopping" : "active";
        public void Dispose()
        {
            Stop.Dispose();
            lease.Dispose();
        }
    }

    private AgentPipe? _agentPipe;
    private AgentTask? _agent;
    private readonly Dictionary<string, string> _finishedTasks = new();
    private readonly AgentRequestLedger _agentRequests = new();
    private readonly DispatcherTimer _idleCheck = new() { Interval = TimeSpan.FromSeconds(30) };
    internal bool IsAgentActive => _agent is not null;

    private void StartAgentPipe()
    {
        if (string.IsNullOrWhiteSpace(ViewModel.DataDirectory)) return;
        try
        {
            _agentPipe = new AgentPipe(ViewModel.DataDirectory, DispatchAgentRequestAsync);
            Closed += (_, _) =>
            {
                _idleCheck.Stop();
                _agentPipe.Dispose();
                _agentRequests.Dispose();
                _agent?.Dispose();
            };
            _idleCheck.Tick += (_, _) =>
            {
                if (_agent is { RunningRequest: null } task &&
                    DateTime.UtcNow - task.LastActivity > TimeSpan.FromMinutes(10))
                    StopAgentTask();
            };
            Root.PreviewKeyDown += GuardAgentKeyboard;
        }
        catch (Exception ex) { ViewModel.ShowError(ex); }
    }

    private void GuardAgentKeyboard(object sender, KeyRoutedEventArgs args)
    {
        if (!IsAgentActive) return;
        if (args.Key == VirtualKey.Escape) StopAgentTask();
        if (args.Key is VirtualKey.Enter or VirtualKey.Space && CancelAgent.FocusState != FocusState.Unfocused) return;
        args.Handled = true;
    }

    private void SetAgentControls(bool active)
    {
        CancelTask.Visibility = active ? Visibility.Collapsed : Visibility.Visible;
        CancelAgent.Visibility = AgentActivity.Visibility = active ? Visibility.Visible : Visibility.Collapsed;
        FilterBox.IsHitTestVisible = FilterFieldBox.IsHitTestVisible = SettingsButton.IsHitTestVisible = !active;
        MainCommands.IsHitTestVisible = MainEditors.IsHitTestVisible = !active;
        Root.AllowDrop = !active;
        foreach (var key in Root.KeyboardAccelerators) key.IsEnabled = !active;
        if (active)
        {
            AgentActivity.Text = "AI · Riffden";
            CancelAgent.Focus(FocusState.Programmatic);
            _idleCheck.Start();
        }
        else _idleCheck.Stop();
        RefreshAgentReviewControls();
    }

    private AgentTask BeginAgentTask(bool standalone)
    {
        if (_agentPipe is null || IsAgentActive || ViewModel.IsBusy || _selectionChanging || _closeApproved ||
            (ViewModel.HasSelection && !ViewModel.IsEditorEnabled))
            throw new AgentException("busy", "当前窗口正在执行其他任务。");
        var id = $"{_agentPipe.Instance}.{Guid.NewGuid():N}";
        FileStream lease;
        try
        {
            lease = File.Open(Path.Combine(ViewModel.DataDirectory, "cache", "desktop-task.lock"),
                FileMode.OpenOrCreate, FileAccess.ReadWrite, FileShare.Read);
        }
        catch (IOException) { throw new AgentException("busy", "另一个会话正在使用此数据目录。"); }
        _agent = new AgentTask(id, standalone, lease);
        SetAgentControls(true);
        return _agent;
    }

    private void FinishAgentTask(AgentTask task)
    {
        if (_agent != task) return;
        bool stopped = task.Stop.IsCancellationRequested;
        _agent = null;
        if (!task.Standalone)
        {
            if (_finishedTasks.Count >= 512) _finishedTasks.Remove(_finishedTasks.Keys.First());
            _finishedTasks[task.Id] = stopped ? "stopped" : "closed";
        }
        task.Dispose();
        SetAgentControls(false);
        DispatcherQueue.TryEnqueue(DrainExternalPaths);
        if (stopped || !task.Standalone)
        {
            CloseAgentReview();
            ClearAgentPreview();
        }
        if (stopped) ViewModel.Status = "AI · " + L10n.T("任务已取消，编辑内容已保留。");
    }

    internal void StopAgentTask()
    {
        if (_agent is not { } task || task.Stop.IsCancellationRequested) return;
        task.Stop.Cancel();
        if (task.RunningRequest is null) FinishAgentTask(task);
        else
        {
            AgentActivity.Text = "AI · " + L10n.T("已请求取消，正在完成当前文件…");
            _ = ViewModel.CancelAsync();
        }
    }

    private Task<object> DispatchAgentRequestAsync(AgentRequest request, Action<TaskProgress> report)
    {
        var completion = new TaskCompletionSource<object>(TaskCreationOptions.RunContinuationsAsynchronously);
        if (!DispatcherQueue.TryEnqueue(async () =>
        {
            try { completion.TrySetResult(await ExecuteAgentAsync(request, report)); }
            catch (Exception ex)
            {
                var code = ex switch
                {
                    AgentException agent => agent.Code,
                    CoreException core => core.Code,
                    OperationCanceledException => "cancelled",
                    ArgumentException or JsonException or FormatException => "invalid_argument",
                    _ => "desktop_action"
                };
                completion.TrySetResult(AgentPipe.Failure(code, ex.Message));
                if (code is not ("cancelled" or "task_stopped" or "task_closed" or "busy" or "task_unknown"))
                    ViewModel.Error = ex.Message;
            }
        })) completion.TrySetResult(AgentPipe.Failure("desktop_unavailable", "桌面已关闭。"));
        return completion.Task;
    }

    private AgentTask RequireAgentTask(string id)
    {
        if (_agent is { } current && current.Id == id) return current;
        if (_finishedTasks.TryGetValue(id, out string? state))
            throw new AgentException(state == "stopped" ? "task_stopped" : "task_closed", "AI 任务已结束。");
        throw new AgentException("task_unknown", "找不到指定的 AI 任务。");
    }

    private object AgentControl(AgentRequest request)
    {
        if (request.Command == "task_begin")
        {
            var created = BeginAgentTask(false);
            return new { ok = true, task_id = created.Id, data = new { task_id = created.Id, state = created.State } };
        }
        string? id = request.TaskId;
        if (id is null && request.Command == "task_cancel" && _agent?.RunningRequest is { } current &&
            request.Args["request_id"]?.GetValue<string>() == current)
            id = _agent.Id;
        if (id is null) throw new AgentException("invalid_argument", "请指定任务标识。");
        if (_finishedTasks.TryGetValue(id, out var terminal))
            return new { ok = true, data = new { task_id = id, state = terminal } };
        var task = RequireAgentTask(id);
        switch (request.Command)
        {
            case "task_status": break;
            case "task_cancel":
                if (request.Args["request_id"]?.GetValue<string>() is { } expected && task.RunningRequest != expected)
                    throw new AgentException("task_unknown", "原请求已结束，未取消后续命令。");
                StopAgentTask();
                break;
            case "task_end":
                if (task.RunningRequest is not null) throw new AgentException("busy", "任务仍在执行。");
                FinishAgentTask(task);
                break;
            default: throw new AgentException("unknown_command", request.Command);
        }
        var state = _finishedTasks.GetValueOrDefault(id) ?? task.State;
        return new { ok = true, data = new { task_id = id, state, request_id = task.RunningRequest, task.Command } };
    }

    private async Task<object> ExecuteAgentAsync(AgentRequest request, Action<TaskProgress> report)
    {
        if (request.Command.StartsWith("task_", StringComparison.Ordinal)) return AgentControl(request);
        if (_agentRequests.Contains(request.RequestId))
            throw new AgentException("outcome_unknown", "已收到此请求，请检查执行结果。");
        AgentTask task = request.TaskId is { } id ? RequireAgentTask(id) : BeginAgentTask(true);
        if (task.Stop.IsCancellationRequested) throw new AgentException("task_stopped", "AI 任务正在停止。");
        if (task.RunningRequest is not null) throw new AgentException("busy", "上一条命令仍在执行。");
        task.RunningRequest = request.RequestId;
        task.Command = request.Command;
        void OnProgress(TaskProgress? progress) { if (progress is not null) report(progress); }
        ViewModel.Core.TaskProgressChanged += OnProgress;
        try
        {
            _agentRequests.Add(request.RequestId);
            ViewModel.Error = "";
            AgentActivity.Text = "AI · " + request.Command.Replace('_', ' ');
            if (request.Command is not ("window_status" or "window_hide") && !IsWindowVisible(_trayWindow))
                RestoreFromTray();
            // The caller cannot reconstruct a selection after a move or a
            // partially completed batch. Keep the original target paths.
            string[]? targets = request.Command switch
            {
                "batch_apply" when request.Args["matches"] is null =>
                    ViewModel.Matches.Where(m => m.Selected && m.CanApply).Select(m => m.Path).ToArray(),
                // editor_save may resume a subset. The core accounted for exactly those paths.
                "save" or "recycle" when request.Args["paths"] is null =>
                    ViewModel.Selection.Select(f => f.Path).ToArray(),
                _ => null
            };
            var data = await RunAgentCommandAsync(request.Command, request.Args, task.Stop.Token);
            if (task.Stop.IsCancellationRequested)
                return new { ok = false, data, targets, task_id = task.Id, error = new { code = "cancelled", message = "AI 任务已终止。" } };
            return new { ok = true, data, targets, task_id = task.Standalone ? null : task.Id };
        }
        finally
        {
            ViewModel.Core.TaskProgressChanged -= OnProgress;
            task.RunningRequest = null;
            task.Command = null;
            task.LastActivity = DateTime.UtcNow;
            if (task.Standalone || task.Stop.IsCancellationRequested) FinishAgentTask(task);
        }
    }
}
