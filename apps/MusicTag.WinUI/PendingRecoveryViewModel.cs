using System.Text.Json;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    public bool HasPendingRecovery => RecoveryDetails.Count > 0;
    public string RecoverySummary => HasPendingRecovery ? L10n.F("发现 {0} 条需要检查的文件恢复记录。请先打开操作记录，检查原路径、目标文件及恢复副本；程序不会自动回滚或删除副本。", RecoveryDetails.Count) : "";

    private readonly Dictionary<string,string> _uncertainMessages = new(StringComparer.OrdinalIgnoreCase);
    internal string[] UnconfirmedPaths => _uncertainPaths.ToArray();

    private void LoadPendingWrites(JsonElement records)
    {
        foreach (var row in records.EnumerateArray())
        {
            string path = row.GetProperty("path").GetString()!;
            _uncertainPaths.Add(path);
            RecoveryDetails.Add(L10n.F("待核对的写入或撤销 #{0}", row.GetProperty("history_id").GetInt64())
                + "\n" + path + "\n" + L10n.F("备份文件：{0}", row.GetProperty("backup").ToString()));
        }
    }

    internal async Task EnsureBatchKnownAsync(string id)
    {
        if (_uncertainPaths.Count == 0) return;
        var paths = await _core.ExecuteAsync<string[]>("batch_targets", new { id });
        AgentEnsureKnownState(paths);
    }

    internal async Task AcknowledgeVerifiedFileAsync(string path, string? checkedVersion = null)
    {
        var audio = await _core.ExecuteAsync<AudioFile>("read", new { path, versioned_preview = true });
        if (audio.SourceVersion is null || checkedVersion is not null && checkedVersion != audio.SourceVersion)
            throw new CoreException("stale_preview", "核对后文件再次变化，请重新读取待确认记录");
        var pending = await _core.ExecuteAsync("pending_moves");
        var checkedKey = AudioPathKey(path);
        var others = _uncertainPaths.Where(p => !AudioPathKey(p).Equals(checkedKey, StringComparison.OrdinalIgnoreCase)).ToArray();
        foreach (var previous in _uncertainPaths.Except(others)) _uncertainMessages.Remove(previous);
        _uncertainPaths.Clear();
        RecoveryDetails.Clear();
        var moves = pending.EnumerateArray().Where(row => !row.TryGetProperty("kind", out var kind) || kind.GetString() != "write");
        var writes = pending.EnumerateArray().Where(row => row.TryGetProperty("kind", out var kind) && kind.GetString() == "write");
        LoadPendingMoves(JsonSerializer.SerializeToElement(moves));
        LoadPendingWrites(JsonSerializer.SerializeToElement(writes));
        // An operation with an unknown outcome may not have a durable journal.
        // Checking one track must not hide or release another track's warning.
        foreach (var other in others)
            if (_uncertainPaths.Add(other))
                RecoveryDetails.Add(_uncertainMessages.GetValueOrDefault(other) ?? L10n.F("⚠ 文件状态需检查：{0}", other));
        ReplaceFile(audio);
        ApplyFilter();
        if (_uncertainPaths.Contains(path)) throw new CoreException("recovery_pending", "此文件仍有待处理的恢复记录，请保留所有副本。");
        Status = "已核对当前文件，原始音频未改动。";
    }

    private void LoadPendingMoves(JsonElement records)
    {
        if (records.ValueKind != JsonValueKind.Array) return;
        foreach (var record in records.EnumerateArray())
        {
            string journal = record.TryGetProperty("journal", out var j) ? j.ToString() : "";
            string phase = record.TryGetProperty("phase", out var p) ? p.ToString() : "";
            var lines = new List<string> { L10n.T("文件移动恢复记录"), L10n.F("记录文件：{0}", journal), L10n.F("操作阶段：{0}", phase) };
            if (record.TryGetProperty("files", out var files) && files.ValueKind == JsonValueKind.Array)
                foreach (var file in files.EnumerateArray())
                    foreach (var (key, label) in new[] { ("source", "原路径：{0}"), ("target", "目标路径：{0}"), ("staged", "临时副本：{0}"), ("recovery", "恢复副本：{0}") })
                        if (file.TryGetProperty(key, out var path) && path.ValueKind == JsonValueKind.String && !string.IsNullOrEmpty(path.GetString()))
                        {
                            lines.Add(L10n.F(label, path.GetString()));
                            _uncertainPaths.Add(path.GetString()!);
                        }
            if (record.TryGetProperty("error", out var error) && error.ValueKind != JsonValueKind.Null) lines.Add(L10n.Message(error.ToString()));
            string detail = string.Join(Environment.NewLine, lines);
            if (!RecoveryDetails.Contains(detail)) RecoveryDetails.Add(detail);
            OperationDetails.Add(detail);
        }
    }
}
