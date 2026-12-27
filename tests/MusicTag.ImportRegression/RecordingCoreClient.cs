using System.Text.Json;
using System.Text.Json.Nodes;

namespace MusicTag.WinUI;

public sealed class CoreException(string code, string message) : InvalidOperationException(message)
{
    public string Code { get; } = code;
    public string TechnicalMessage { get; } = message;
}

public sealed record CoreCall(string Command, JsonElement Args)
{
    public string[] Paths => Args.GetProperty("paths").EnumerateArray().Select(p => p.GetString()!).ToArray();
    public bool Recursive => Args.GetProperty("recursive").GetBoolean();
}

/// <summary>
/// In-memory transport double. Production view models still build every native
/// request, deserialize every response, and perform all their own state changes.
/// Unexpected commands fail closed rather than silently inventing a response.
/// </summary>
public sealed class CoreClient
{
    public static readonly JsonSerializerOptions JsonOptions = new()
    {
        PropertyNamingPolicy = JsonNamingPolicy.SnakeCaseLower,
        PropertyNameCaseInsensitive = true
    };

    public List<CoreCall> Calls { get; } = [];
    public List<AudioFile> Catalog { get; } = [];
    public JsonObject Settings { get; set; } = new();
    public Func<CoreCall, Task<object>>? ScanOverride { get; set; }
    public Func<CoreCall, Task<object>>? OrganizeOverride { get; set; }
    public Dictionary<string, Func<CoreCall, Task<object>>> Handlers { get; } = [];
    public Action? OnCancel { get; set; }

    public async Task<T> ExecuteAsync<T>(string command, object? args = null, CancellationToken cancellationToken = default)
    {
        cancellationToken.ThrowIfCancellationRequested();
        var call = new CoreCall(command, JsonSerializer.SerializeToElement(args ?? new { }, JsonOptions));
        Calls.Add(call);
        object response;
        if (Handlers.TryGetValue(command, out var handler)) response = await handler(call);
        else switch (command)
        {
            case "info": response = new { data_directory = "in-memory-test-data", pending_moves = Array.Empty<object>() }; break;
            case "settings_get": response = Settings.DeepClone(); break;
            case "settings_save":
                var patch = JsonNode.Parse(call.Args.GetProperty("settings").GetRawText())!.AsObject();
                foreach (var (key, value) in patch)
                {
                    if (key is "online_application_options" or "auto_match_options" && value is JsonObject options)
                    {
                        var target = (Settings[key] ??= new JsonObject()).AsObject();
                        foreach (var (field, next) in options)
                        {
                            if (field == "lyric_cleanup" && next is JsonObject cleanup)
                            {
                                var flags = (target[field] ??= new JsonObject()).AsObject();
                                foreach (var (name, flag) in cleanup) flags[name] = flag?.DeepClone();
                            }
                            else target[field] = next?.DeepClone();
                        }
                    }
                    else if (key != "lastfm_api_key") Settings[key] = value?.DeepClone();
                }
                response = Settings.DeepClone(); break;
            case "scan":
                response = ScanOverride is null ? Scan(call) : await ScanOverride(call); break;
            case "read":
                string path = call.Args.GetProperty("path").GetString()!;
                response = Catalog.SingleOrDefault(f => SamePath(f.Path, path))
                    ?? throw new CoreException("test_unknown_path", "No in-memory audio fixture: " + path);
                break;
            case "organize_apply":
                response = OrganizeOverride is null
                    ? throw new InvalidOperationException("organize_apply requires an explicit test response")
                    : await OrganizeOverride(call);
                break;
            default: throw new InvalidOperationException("Unexpected core command in regression: " + command);
        }
        cancellationToken.ThrowIfCancellationRequested();
        return JsonSerializer.Deserialize<T>(JsonSerializer.Serialize(response, JsonOptions), JsonOptions)
            ?? throw new InvalidOperationException("The test transport returned an empty response");
    }

    public Task<JsonElement> ExecuteAsync(string command, object? args = null) => ExecuteAsync<JsonElement>(command, args);

    public Task CancelAsync()
    {
        Calls.Add(new CoreCall("cancel", JsonSerializer.SerializeToElement(new { })));
        OnCancel?.Invoke();
        return Task.CompletedTask;
    }

    public object Scan(CoreCall call, bool cancelled = false) => ScanResult(Catalog.Where(file => call.Paths.Any(path =>
        SamePath(path, file.Path) || IsUnder(path, file.Path, call.Recursive))).ToArray(), cancelled);

    public static object ScanResult(IEnumerable<AudioSummary> files, bool cancelled = false) =>
        new { files, errors = Array.Empty<object>(), cancelled, filtered_video = 0 };

    public static bool SamePath(string left, string right) => string.Equals(left, right, StringComparison.OrdinalIgnoreCase);

    private static bool IsUnder(string directory, string file, bool recursive)
    {
        // The fixture creates directories only; no audio file is read/written.
        if (!Directory.Exists(directory)) return false;
        string relative = Path.GetRelativePath(directory, file);
        bool within = !Path.IsPathRooted(relative) && relative != ".." && !relative.StartsWith(".." + Path.DirectorySeparatorChar, StringComparison.Ordinal);
        return within && (recursive || !relative.Contains(Path.DirectorySeparatorChar));
    }
}
