using System.Buffers.Binary;
using System.ComponentModel;
using System.Diagnostics;
using System.IO.Pipes;
using System.Security.Cryptography;
using System.Text;
using System.Text.Json;

namespace MusicTag.WinUI;

internal sealed class ExternalFileActivation : IDisposable
{
    private const int MaxPayload = 256 * 1024;
    private const PipeOptions LocalPipe = PipeOptions.Asynchronous | PipeOptions.CurrentUserOnly;
    private static readonly byte[] Accepted = [1];
    private static readonly byte[] Rejected = [0];
    private static readonly string Executable = Path.GetFullPath(Environment.ProcessPath!);
    private static readonly string Endpoint = "Riffden.external-files.v1."
        + Convert.ToHexString(SHA256.HashData(Encoding.UTF8.GetBytes(Executable.ToUpperInvariant())));

    private readonly CancellationTokenSource _stop = new();

    internal ExternalFileActivation(Func<string[], bool> dispatch)
    {
        _ = ListenAsync(dispatch, _stop.Token);
    }

    internal static string[] LaunchPaths()
    {
        // The existing window may have been launched from another directory.
        // Resolve the original invocation's arguments in this process.
        return Environment.GetCommandLineArgs().Skip(1)
            .Select(ExistingPath)
            .OfType<string>()
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToArray();
    }

    private static string? ExistingPath(string argument)
    {
        if (string.IsNullOrWhiteSpace(argument)) return null;
        try
        {
            string path = Path.GetFullPath(argument);
            return File.Exists(path) ? path : null;
        }
        catch (ArgumentException) { return null; }
        catch (IOException) { return null; }
        catch (NotSupportedException) { return null; }
    }

    internal static async Task<bool> ForwardAsync(string[] paths)
    {
        byte[] payload = JsonSerializer.SerializeToUtf8Bytes(paths);
        if (payload.Length > MaxPayload) return false;
        byte[] prefix = new byte[4];
        BinaryPrimitives.WriteInt32LittleEndian(prefix, payload.Length);
        foreach (int processId in PreviousProcesses())
        {
            using var deadline = new CancellationTokenSource(TimeSpan.FromSeconds(2));
            using var pipe = new NamedPipeClientStream(".", Name(processId), PipeDirection.InOut, LocalPipe);
            try
            {
                await pipe.ConnectAsync(deadline.Token).ConfigureAwait(false);
                await pipe.WriteAsync(prefix, deadline.Token).ConfigureAwait(false);
                await pipe.WriteAsync(payload, deadline.Token).ConfigureAwait(false);
                await pipe.FlushAsync(deadline.Token).ConfigureAwait(false);
                byte[] reply = new byte[1];
                await pipe.ReadExactlyAsync(reply, deadline.Token).ConfigureAwait(false);
                if (reply[0] == Accepted[0]) return true;
            }
            catch (Exception error) when (error is IOException or OperationCanceledException or UnauthorizedAccessException)
            {
                Debug.WriteLine(error);
            }
        }
        return false;
    }

    private static int[] PreviousProcesses()
    {
        using var current = Process.GetCurrentProcess();
        DateTime start = current.StartTime.ToUniversalTime();
        int session = current.SessionId;
        var candidates = new List<(int Id, DateTime Start)>();
        foreach (var process in Process.GetProcessesByName(current.ProcessName))
        {
            using (process)
            {
                try
                {
                    if (process.Id == current.Id || process.SessionId != session) continue;
                    DateTime candidateStart = process.StartTime.ToUniversalTime();
                    // Two simultaneous launches must not wait on each other.
                    if (candidateStart > start || (candidateStart == start && process.Id > current.Id)) continue;
                    if (string.Equals(process.MainModule?.FileName, Executable, StringComparison.OrdinalIgnoreCase))
                        candidates.Add((process.Id, candidateStart));
                }
                catch (Exception error) when (error is InvalidOperationException or Win32Exception)
                {
                    Debug.WriteLine(error);
                }
            }
        }
        return candidates.OrderByDescending(candidate => candidate.Start)
            .ThenByDescending(candidate => candidate.Id)
            .Select(candidate => candidate.Id).ToArray();
    }

    private static string Name(int processId) => Endpoint + "." + processId;

    private static async Task ListenAsync(Func<string[], bool> dispatch, CancellationToken stop)
    {
        try
        {
            using var pipe = new NamedPipeServerStream(Name(Environment.ProcessId), PipeDirection.InOut,
                1, PipeTransmissionMode.Byte, LocalPipe);
            while (!stop.IsCancellationRequested)
            {
                await pipe.WaitForConnectionAsync(stop).ConfigureAwait(false);
                try
                {
                    using var deadline = CancellationTokenSource.CreateLinkedTokenSource(stop);
                    deadline.CancelAfter(TimeSpan.FromSeconds(2));
                    bool queued = await ReadAndDispatchAsync(pipe, dispatch, deadline.Token).ConfigureAwait(false);
                    await pipe.WriteAsync(queued ? Accepted : Rejected, deadline.Token).ConfigureAwait(false);
                    await pipe.FlushAsync(deadline.Token).ConfigureAwait(false);
                    // Disconnect would discard an acknowledgment that the
                    // sender has not read yet. It closes after reading.
                    await pipe.ReadAsync(new byte[1], deadline.Token).ConfigureAwait(false);
                }
                catch (Exception error) when (error is IOException or OperationCanceledException or JsonException)
                {
                    Debug.WriteLine(error);
                }
                finally { pipe.Disconnect(); }
            }
        }
        catch (Exception error) when (error is IOException or OperationCanceledException or UnauthorizedAccessException)
        {
            Debug.WriteLine(error);
        }
    }

    private static async Task<bool> ReadAndDispatchAsync(Stream pipe, Func<string[], bool> dispatch, CancellationToken stop)
    {
        byte[] prefix = new byte[4];
        await pipe.ReadExactlyAsync(prefix, stop).ConfigureAwait(false);
        int size = BinaryPrimitives.ReadInt32LittleEndian(prefix);
        if (size is <= 0 or > MaxPayload) return false;

        byte[] bytes = new byte[size];
        await pipe.ReadExactlyAsync(bytes, stop).ConfigureAwait(false);
        var paths = JsonSerializer.Deserialize<string[]>(bytes);
        if (paths is not { Length: > 0 } || paths.Any(path => string.IsNullOrEmpty(path) || !Path.IsPathFullyQualified(path)))
            return false;
        return dispatch(paths);
    }

    public void Dispose()
    {
        _stop.Cancel();
        _stop.Dispose();
    }
}
