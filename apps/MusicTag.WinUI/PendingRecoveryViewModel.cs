using System.Text.Json;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    public bool HasPendingRecovery => RecoveryDetails.Count > 0;
    public string RecoverySummary => HasPendingRecovery ? L10n.F("发现 {0} 条需要检查的文件恢复记录。请先打开操作记录，检查原路径、目标文件及恢复副本；程序不会自动回滚或删除副本。", RecoveryDetails.Count) : "";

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
