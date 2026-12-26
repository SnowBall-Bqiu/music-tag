using System.Text.Json;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    // A draft can span many files. Keep audio changes and each independent
    // output separate so retrying never appends a picture twice.
    private sealed class SaveProgress
    {
        public HashSet<string> Fields { get; } = new(StringComparer.OrdinalIgnoreCase);
        public HashSet<string> Exports { get; } = new(StringComparer.OrdinalIgnoreCase);
        public string? AutomaticPath { get; set; }
        public string? SourceVersion { get; set; }

        internal bool NeedsAction(IEnumerable<string> fields, IEnumerable<OnlineExport> exports) =>
            AutomaticPath is not null || fields.Any(f => !Fields.Contains(f)) || exports.Any(e => !Exports.Contains(e.Field));
    }

    // Preserve the identities seen by the editor, including parked drafts.
    // A later scan cannot silently authorize a draft for a replacement file.
    private Dictionary<string, string> _editRevisions = new(StringComparer.OrdinalIgnoreCase);
    private Dictionary<string, SaveProgress> _completedEdits = new(StringComparer.OrdinalIgnoreCase);
    private void ChangedSinceSave(string key, bool export = true)
    {
        foreach (var item in _completedEdits.Values)
        {
            item.Fields.Remove(key);
            if (export) item.Exports.Remove(key);
            if (key == "LYRICS") item.AutomaticPath = null;
        }
    }

    private void RecordProgress(BatchResult result, string[] fields, OnlineExport[] exports)
    {
        foreach (var row in result.Succeeded)
        {
            if (row.Status == "duplicate") continue;
            if (!_completedEdits.TryGetValue(row.Path, out var done)) _completedEdits[row.Path] = done = new();
            if (row.EditRevision is { Length: > 0 } current)
            {
                if (_editRevisions.TryGetValue(row.Path, out string? prior))
                    foreach (var draft in _parkedDrafts)
                        if (draft.Revisions.GetValueOrDefault(row.Path) == prior) draft.Revisions[row.Path] = current;
                _editRevisions[row.Path] = current;
            }
            done.Fields.UnionWith(fields);
            foreach (var export in exports)
            {
                if (row.Partial && (!row.Exports.Any(x => x.Field == export.Field) ||
                    row.Exports.Any(x => x.Field == export.Field && x.Status is "failed" or "uncertain"))) continue;
                done.Exports.Add(export.Field);
            }
            done.SourceVersion = row.Retry?.TryGetProperty("source_version", out var version) == true ? version.GetString() : null;
            done.AutomaticPath = row.Exports.FirstOrDefault(e => e.Automatic && e.Status == "failed")?.Path;
        }
        foreach (var row in result.Failed)
        {
            if (row.Retry is not JsonElement retry) continue;
            if (!_completedEdits.TryGetValue(row.Path, out var done)) _completedEdits[row.Path] = done = new();
            // A retry receipt on a failed item means the tag was already a no-op.
            done.Fields.UnionWith(fields);
            done.SourceVersion = retry.GetProperty("source_version").GetString();
            foreach (var export in row.Exports.Where(e => e.Status is "skipped" or "written")) done.Exports.Add(export.Field);
        }
        OnPropertyChanged(nameof(PendingExportCount));
        OnPropertyChanged(nameof(HasPendingExports));
    }

    internal Func<string, Task<bool>>? ConfirmSavePlan { get; set; }
    private async Task<bool> ConfirmSavePlanAsync(Dictionary<string, object?> args, string[] paths)
    {
        if (ConfirmSavePlan is null) return true;
        var preview = await _core.ExecuteAsync("save_preview", args);
        if (preview.GetProperty("cancelled").GetBoolean()) return false;
        var messages = new List<string>();
        var versions = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (var row in preview.GetProperty("items").EnumerateArray())
        {
            string path = row.GetProperty("path").GetString()!;
            if (row.TryGetProperty("error", out var error))
            {
                messages.Add(System.IO.Path.GetFileName(path) + " · " + L10n.CoreError(row.GetProperty("code").GetString(), error.GetString()!));
                versions[path] = "unavailable";
                continue;
            }
            versions[path] = row.GetProperty("source_version").GetString()!;
            foreach (var warning in row.GetProperty("warnings").EnumerateArray())
                messages.Add(System.IO.Path.GetFileName(path) + " · " + L10n.Message(warning.GetString()!));
            if (row.TryGetProperty("layer_conflicts", out var conflicts))
                foreach (var conflict in conflicts.EnumerateArray())
                {
                    string action = conflict.GetProperty("action").GetString() switch
                    {
                        "remove_layer" => "移除旧层", "sync" => "同步", "sync_if_representable" => "可表示时同步", _ => "保留旧值"
                    };
                    messages.Add($"{conflict.GetProperty("family")} · {conflict.GetProperty("field")} · {L10n.T(action)}");
                }
            foreach (var output in row.GetProperty("exports").EnumerateArray())
            {
                string action = output.GetProperty("action").GetString() switch
                {
                    "create" => "新建", "skip" => "跳过已有文件", "overwrite" => "覆盖已有文件", _ => "已有文件受保护，仅保存音频"
                };
                messages.Add(L10n.T(action) + " · " + output.GetProperty("path").GetString());
            }
        }
        if (paths.Any(path => !versions.ContainsKey(path))) return false;
        if (args.TryGetValue("source_versions", out var data) && data is Dictionary<string,string> prior
            && prior.Any(pair => versions.GetValueOrDefault(pair.Key) != pair.Value))
            throw new CoreException("stale_preview", "确认期间文件已变化，请重新预览。");
        args["source_versions"] = versions;
        args["preview_id"] = preview.GetProperty("preview_id").GetString();
        return messages.Count == 0 || await ConfirmSavePlan(string.Join("\n", messages));
    }
}
