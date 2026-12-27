using System.Buffers.Binary;
using System.Diagnostics;
using System.IO.Pipes;
using System.Text.Json;
using System.Text.Json.Nodes;

namespace MusicTag.WinUI;

internal sealed class AgentException(string code, string message) : Exception(message)
{
    public string Code { get; } = code;
}

internal sealed record AgentRequest(
    int Protocol, string Command, string RequestId, JsonObject Args, string? TaskId, bool Progress);

internal sealed class AgentPipe : IDisposable
{
    private const int MaxFrame = 256 * 1024 * 1024;
    private static readonly JsonSerializerOptions Options = new(CoreClient.JsonOptions) { WriteIndented = false };
    private readonly CancellationTokenSource _shutdown = new();
    private readonly string _registration;
    private readonly Func<AgentRequest, Action<TaskProgress>, Task<object>> _dispatch;
    public string Instance { get; } = Guid.NewGuid().ToString("N");

    public AgentPipe(string directory, Func<AgentRequest, Action<TaskProgress>, Task<object>> dispatch)
    {
        _dispatch = dispatch;
        var folder = Path.Combine(directory, "cache", "desktop");
        Directory.CreateDirectory(folder);
        _registration = Path.Combine(folder, Instance + ".json");
        using var process = Process.GetCurrentProcess();
        var descriptor = new { instance = Instance, pid = process.Id, session = process.SessionId, protocol = 1 };
        var first = Listen();
        try
        {
            File.WriteAllBytes(_registration + ".tmp", JsonSerializer.SerializeToUtf8Bytes(descriptor));
            File.Move(_registration + ".tmp", _registration);
        }
        catch
        {
            first.Dispose();
            throw;
        }
        _ = Task.Run(() => AcceptAsync(first, _shutdown.Token));
    }

    private NamedPipeServerStream Listen() => new("Riffden.v1." + Instance,
        PipeDirection.InOut, NamedPipeServerStream.MaxAllowedServerInstances, PipeTransmissionMode.Byte,
        PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly);

    private async Task AcceptAsync(NamedPipeServerStream pending, CancellationToken shutdown)
    {
        try
        {
            while (!shutdown.IsCancellationRequested)
            {
                await pending.WaitForConnectionAsync(shutdown);
                var connected = pending;
                pending = Listen();
                // Cancellation and status queries must bypass a running request.
                _ = ServeAsync(connected, shutdown);
            }
        }
        catch (OperationCanceledException) when (shutdown.IsCancellationRequested) { }
        catch (Exception ex) { Debug.WriteLine(ex); }
        finally { pending.Dispose(); }
    }

    private async Task ServeAsync(NamedPipeServerStream pipe, CancellationToken shutdown)
    {
        await using var connection = pipe;
        try
        {
            using var readDeadline = CancellationTokenSource.CreateLinkedTokenSource(shutdown);
            readDeadline.CancelAfter(TimeSpan.FromSeconds(30));
            byte[] prefix = new byte[4];
            await pipe.ReadExactlyAsync(prefix, readDeadline.Token);
            int length = BinaryPrimitives.ReadInt32LittleEndian(prefix);
            if (length is <= 0 or > MaxFrame) return;
            byte[] bytes = new byte[length];
            await pipe.ReadExactlyAsync(bytes, readDeadline.Token);
            var request = JsonSerializer.Deserialize<AgentRequest>(bytes, Options);
            if (request is null || request.Protocol != 1 || string.IsNullOrWhiteSpace(request.Command) ||
                string.IsNullOrWhiteSpace(request.RequestId) || request.RequestId.Length > 128 || request.RequestId.Any(char.IsControl) || request.Args is null)
            {
                await WriteAsync(pipe, Failure("protocol", "无效的 Riffden 请求。"), shutdown);
                return;
            }
            TaskProgress? latest = null;
            var work = _dispatch(request, progress => Interlocked.Exchange(ref latest, progress));
            while (request.Progress && !work.IsCompleted)
            {
                await Task.WhenAny(work, Task.Delay(150, shutdown));
                shutdown.ThrowIfCancellationRequested();
                if (Interlocked.Exchange(ref latest, null) is { } progress)
                    await WriteAsync(pipe, new { progress }, shutdown);
            }
            await WriteAsync(pipe, await work, shutdown);
        }
        catch (Exception ex) when (ex is not IOException and not OperationCanceledException)
        {
            try { await WriteAsync(pipe, Failure("protocol", ex.Message), shutdown); }
            catch (Exception error) { Debug.WriteLine(error); }
        }
        catch (IOException) { /* The caller can disconnect after submitting work. */ }
        catch (OperationCanceledException) { }
    }

    public static object Failure(string code, string message) => new { ok = false, error = new { code, message = L10n.T(message) } };

    private static async Task WriteAsync(Stream pipe, object response, CancellationToken shutdown)
    {
        var bytes = JsonSerializer.SerializeToUtf8Bytes(response, Options);
        if (bytes.Length > MaxFrame)
            bytes = JsonSerializer.SerializeToUtf8Bytes(Failure("outcome_unknown", "结果超出容量，请缩小选择范围并核对已提交的修改。"));
        var prefix = new byte[4];
        BinaryPrimitives.WriteInt32LittleEndian(prefix, bytes.Length);
        await pipe.WriteAsync(prefix, shutdown);
        await pipe.WriteAsync(bytes, shutdown);
        await pipe.FlushAsync(shutdown);
    }

    public void Dispose()
    {
        _shutdown.Cancel();
        try { File.Delete(_registration); }
        catch (Exception ex) { Debug.WriteLine(ex); }
    }
}
