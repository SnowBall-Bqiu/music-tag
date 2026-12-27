using System.Buffers;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace MusicTag.WinUI;

public sealed class CoreException(string code, string message) : InvalidOperationException(L10n.CoreError(code, message))
{
    public string Code { get; } = code;
    public string TechnicalMessage { get; } = message;
}

public sealed record TaskProgress
{
    public string RequestId { get; init; } = "";
    public string Command { get; init; } = "";
    public string Phase { get; init; } = "";
    public long Completed { get; init; }
    public long? Total { get; init; }
    public string? Current { get; init; }
    public bool IsIndeterminate => Total is null or <= 0;
}

internal static partial class NativeCore
{
    [LibraryImport("music_tag_core.dll", EntryPoint = "mt_execute")]
    internal static partial nint Execute(nint request);
    [LibraryImport("music_tag_core.dll", EntryPoint = "mt_free")]
    internal static partial void Free(nint pointer);
}

public sealed class CoreClient
{
    public static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        PropertyNameCaseInsensitive = true,
        WriteIndented = false
    };
    private readonly SemaphoreSlim _gate = new(1, 1);
    private sealed class ActiveCall(string id) { internal string Id => id; internal volatile bool Cancel; }
    private ActiveCall? _activeRequest;
    public event Action<TaskProgress?>? TaskProgressChanged;

    private static bool ReportsProgress(string command) => command is "scan" or "save" or "rename_preview" or "rename_apply"
        or "organize_preview" or "organize_apply" or "filename_tags_preview" or "tags_transform_preview"
        or "filename_transform_preview" or "tags_redecode_preview" or "tags_apply" or "batch_match" or "batch_apply"
        or "recycle" or "source_merge_preview" or "search" or "cover_search" or "cover_download" or "fetch_details" or "migration_import"
        or "save_preview" or "migration_preview" or "batch_check" or "picture_plan" or "retry_exports"
        or "undo_batch" or "media_batch_preview" or "media_batch_apply" or "write_track_reference";

    public async Task<T> ExecuteAsync<T>(string command, object? args = null, CancellationToken cancellationToken = default)
    {
        await _gate.WaitAsync(cancellationToken);
        string requestId = Guid.NewGuid().ToString("N");
        var call = new ActiveCall(requestId);
        Volatile.Write(ref _activeRequest, call);
        using var progressCancellation = new CancellationTokenSource();
        Task polling = Task.CompletedTask;
        try
        {
            if (ReportsProgress(command))
            {
                PublishProgress(new TaskProgress { RequestId = requestId, Command = command, Phase = command });
                polling = PollProgressAsync(requestId, progressCancellation.Token);
            }
            // Neither the native invocation nor JSON decoding blocks the XAML thread.
            return await Task.Run(() => Invoke<T>(command, args, call, cancellationToken), cancellationToken);
        }
        finally
        {
            progressCancellation.Cancel();
            await polling.ConfigureAwait(false);
            if (ReportsProgress(command)) PublishProgress(null);
            Volatile.Write(ref _activeRequest, null);
            _gate.Release();
        }
    }

    public Task<JsonElement> ExecuteAsync(string command, object? args = null) => ExecuteAsync<JsonElement>(command, args);

    public async Task CancelAsync()
    {
        var request = Volatile.Read(ref _activeRequest);
        if (request is null) return;
        request.Cancel = true;
        // A large request may still be serializing or parsing. Keep sending
        // only the cancellation signal until the Rust task has registered.
        for (int i = 0; i < 100 && Volatile.Read(ref _activeRequest) == request; ++i)
        {
            var result = await Task.Run(() => Invoke<JsonElement>("cancel", new { id = request.Id }));
            if (result.TryGetProperty("cancelled", out var found) && found.GetBoolean()) break;
            await Task.Delay(50);
        }
    }

    private async Task PollProgressAsync(string requestId, CancellationToken cancellationToken)
    {
        try
        {
            while (true)
            {
                await Task.Delay(300, cancellationToken).ConfigureAwait(false);
                // This read-only command bypasses _gate and the Rust mutation lock.
                var response = await Task.Run(() => Invoke<JsonElement>("task_progress", new { id = requestId }), cancellationToken).ConfigureAwait(false);
                if (response.TryGetProperty("active", out var active) && active.GetBoolean()
                    && response.TryGetProperty("progress", out var progress))
                {
                    var value = progress.Deserialize<TaskProgress>(JsonOptions);
                    if (value is not null) PublishProgress(value with { RequestId = requestId });
                }
            }
        }
        catch (OperationCanceledException) { }
        // Progress is optional telemetry. An older DLL or unavailable progress
        // endpoint must not hide the result of the actual command.
        catch (Exception) { }
    }

    private void PublishProgress(TaskProgress? progress)
    {
        if (TaskProgressChanged is not { } handlers) return;
        foreach (Action<TaskProgress?> handler in handlers.GetInvocationList())
        {
            try { handler(progress); }
            catch (Exception) { /* UI observers cannot interrupt native work. */ }
        }
    }

    private static unsafe T Invoke<T>(string command, object? args = null, ActiveCall? call = null, CancellationToken token = default)
    {
        nint pointer = 0;
        try
        {
            var buffer = new ArrayBufferWriter<byte>();
            using (var writer = new Utf8JsonWriter(buffer))
            {
                JsonSerializer.Serialize(writer, new { command, args = args ?? new { }, request_id = call?.Id, compact_pictures = true }, JsonOptions);
            }
            buffer.GetSpan(1)[0] = 0;
            buffer.Advance(1);
            token.ThrowIfCancellationRequested();
            if (call?.Cancel == true) throw new CoreException("cancelled", "任务已取消。");
            fixed (byte* input = buffer.WrittenSpan) pointer = NativeCore.Execute((nint)input);
            if (pointer == 0) throw new InvalidOperationException(L10n.T("核心未返回结果。"));
            var reader = new Utf8JsonReader(MemoryMarshal.CreateReadOnlySpanFromNullTerminated((byte*)pointer));
            using var response = JsonDocument.ParseValue(ref reader);
            var root = response.RootElement;
            if (!root.GetProperty("ok").GetBoolean())
            {
                var error = root.GetProperty("error");
                throw new CoreException(error.TryGetProperty("code", out var code) ? code.GetString() ?? "unknown" : "unknown", error.GetProperty("message").GetString() ?? "操作失败。");
            }
            return root.GetProperty("data").Deserialize<T>(JsonOptions) ?? throw new InvalidOperationException(L10n.T("核心返回的数据为空。"));
        }
        catch (DllNotFoundException ex) { throw new InvalidOperationException(L10n.T("找不到音乐核心。请将 music_tag_core.dll 与 TagLib 运行库放在程序目录中。"), ex); }
        catch (BadImageFormatException ex) { throw new InvalidOperationException(L10n.T("核心与程序的架构不一致，请使用 x64 版本。"), ex); }
        finally { if (pointer != 0) NativeCore.Free(pointer); }
    }
}
