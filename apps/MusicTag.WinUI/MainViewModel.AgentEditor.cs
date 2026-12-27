using System.Text.Json;
using System.Text.Json.Nodes;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    // A selection may have a parked human draft and a separate, active agent draft.
    // Only dirty values belong to a draft. The other fields come from a fresh read.
    private sealed record DraftField(string Key, string Value, string[]? Values, int Mode);
    private sealed record EditorDraft(
        string[] Paths, DraftField[] Fields, Picture[]? Pictures, int PictureMode, string[] FillEmpty,
        bool FillEmptyCover, OnlineExport[] Exports, string[] Following, bool OnlinePending, bool ProtectInstrumentalLyrics, Dictionary<string, SaveProgress> Progress, Dictionary<string,string> Revisions);

    private readonly List<EditorDraft> _parkedDrafts = [];
    internal sealed record PendingDraft(string Kind, string[] Paths, string Text, Func<Task> Restore, Action Discard);
    internal IReadOnlyList<PendingDraft> InactiveDrafts()
    {
        var result = new List<PendingDraft>();
        foreach (var draft in _parkedDrafts)
        {
            var text = string.Join("\n", draft.Fields.Select(f => $"{f.Key}   {f.Value}"));
            result.Add(new("编辑草稿", draft.Paths, text, async () =>
            {
                if (!_parkedDrafts.Contains(draft)) return;
                await SwitchToDraftFilesAsync(draft.Paths);
                _parkedDrafts.Remove(draft);
                _parkedDrafts.Add(draft);
                await RestoreAgentDraftAsync();
            }, () => _parkedDrafts.Remove(draft)));
        }
        foreach (var match in Matches.Where(m => m.HasReviewedLyrics))
            result.Add(LyricDraft(match.Path, match.ReviewedLyrics!, match.ClearReview, match.SourceVersion));
        foreach (var item in _orphanReviewLyrics)
            result.Add(LyricDraft(item.Path, item.Text, () => _orphanReviewLyrics.Remove(item), item.Version));
        return result;
    }

    internal PendingDraft LyricDraft(string path, string text, Action discard, string? version) =>
        new("人工复核歌词", [path], text, async () =>
        {
            if (!string.IsNullOrEmpty(version))
            {
                var current = await _core.ExecuteAsync<AudioSummary>("read", new { path, versioned_preview = true });
                if (current.SourceVersion != version) throw new CoreException("file_changed", "复核后文件已改变。草稿可复制，不能恢复至已替换的音频。");
            }
            await SwitchToDraftFilesAsync([path]);
            LyricField.SetValues([text]);
            OnPropertyChanged(nameof(Lyrics));
            OnPropertyChanged(nameof(LyricsMode));
            discard();
        }, discard);

    private async Task SwitchToDraftFilesAsync(string[] paths)
    {
        var library = _library.ToDictionary(f => AudioPathKey(f.Path), StringComparer.OrdinalIgnoreCase);
        var selection = new List<AudioSummary>();
        foreach (string path in paths)
        {
            if (!library.TryGetValue(AudioPathKey(path), out var file))
            {
                file = await _core.ExecuteAsync<AudioSummary>("read", new { path });
                file.ArtistSeparator = ArtistConnector;
            }
            selection.Add(file);
        }
        ParkAgentDraft();
        _library.AddRange(selection.Where(file => !library.ContainsKey(AudioPathKey(file.Path))));
        await SelectAsync(selection);
        ApplyFilter();
    }

    internal IReadOnlyList<AudioSummary> AgentLibrary => _library;

    internal static string AgentPath(string path) => AudioPathKey(path);

    internal void AgentEnsureKnownState(IEnumerable<string> paths)
    {
        var uncertain = _uncertainPaths.Select(AudioPathKey).ToHashSet(StringComparer.OrdinalIgnoreCase);
        if (paths.Select(AudioPathKey).Any(uncertain.Contains))
            throw new CoreException("uncertain", "文件状态待核查。请检查操作记录和恢复记录，再重新读取文件。");
    }

    internal void ParkAgentDraft()
    {
        if (!HasSelection || !IsDirty) return;
        _parkedDrafts.Add(new EditorDraft(
            _selection.Select(file => AudioPathKey(file.Path)).ToArray(),
            Fields.Append(LyricField).Where(f => f.Mode != 0).Select(f => new DraftField(f.Key, f.Value, f.StoredValues, f.Mode)).ToArray(),
            _picturesEdited ? Pictures.ToArray() : null, PictureModeIndex,
            _fillEmptyFields.ToArray(), _fillEmptyCover, _pendingOnlineExports.ToArray(),
            _onlineExportsFollowingEditor.ToArray(), _onlineApplicationPending, _protectInstrumentalLyrics, _completedEdits, _editRevisions));
    }

    internal async Task RestoreAgentDraftAsync()
    {
        if (_parkedDrafts.Count == 0 || !HasSelection || _loadingSelection || IsDirty) return;
        var paths = _selection.Select(item => AudioPathKey(item.Path)).ToHashSet(StringComparer.OrdinalIgnoreCase);
        int index = _parkedDrafts.FindLastIndex(item => paths.SetEquals(item.Paths));
        if (index < 0) return;
        var draft = _parkedDrafts[index];
        _parkedDrafts.RemoveAt(index);
        _applyingOnline = true;
        try
        {
            foreach (var entry in draft.Fields)
            {
                var field = Fields.Append(LyricField).Single(f => f.Key == entry.Key);
                if (entry.Values is { } values) field.SetValues(values);
                else field.Value = entry.Value;
                field.Mode = entry.Mode;
            }
            _fillEmptyFields.UnionWith(draft.FillEmpty);
            _fillEmptyCover = draft.FillEmptyCover;
            _pendingOnlineExports.AddRange(draft.Exports);
            _onlineExportsFollowingEditor.UnionWith(draft.Following);
            _onlineApplicationPending = draft.OnlinePending;
            _protectInstrumentalLyrics = draft.ProtectInstrumentalLyrics;
            _completedEdits = draft.Progress;
            _editRevisions = draft.Revisions;
            if (draft.Pictures is not null)
            {
                Pictures.Clear();
                foreach (var picture in draft.Pictures) Pictures.Add(picture);
                PictureModeIndex = draft.PictureMode;
                PicturesEdited = true;
            }
        }
        finally { _applyingOnline = false; }
        OnPropertyChanged(nameof(Lyrics));
        OnPropertyChanged(nameof(LyricsMode));
        OnPropertyChanged(nameof(PendingExportCount));
        OnPropertyChanged(nameof(HasPendingExports));
        NotifyEditorState();
        if (draft.Pictures is not null) await PreviewCoverAsync(Pictures.FirstOrDefault());
    }

    internal Dictionary<string, string> AgentRevisions(IEnumerable<string> paths)
    {
        var result = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (string path in paths)
            if (_editRevisions.TryGetValue(AgentPath(path), out string? revision)) result[path] = revision;
        return result;
    }

    internal object AgentEditorState() => new
    {
        paths = _selection.Select(item => item.Path).ToArray(),
        dirty = IsDirty,
        fields = Fields.Append(LyricField).ToDictionary(field => field.Key, field => new
        {
            field.Value, values = field.StoredValues,
            mode = field.Mode switch { 1 => "write", 2 => "clear", _ => "keep" },
            fill_empty = _fillEmptyFields.Contains(field.Key)
        }),
        pictures = Pictures.Select((p, index) => new { index, p.MimeType, p.PictureType, p.Description, bytes = p.Data.Length }).ToArray(),
        pictures_edited = _picturesEdited, picture_mode = PictureMode,
        fill_empty_cover = _fillEmptyCover,
        save_progress = _completedEdits,
        edit_revisions = _editRevisions,
        pending_exports = _pendingOnlineExports.Select(e => new { e.Field, e.Overwrite }).ToArray(),
        preserved_selections = _parkedDrafts.Select(draft => draft.Paths).ToArray()
    };

    internal Dictionary<TagField, string[]?> ParseAgentFields(JsonObject updates)
    {
        var pending = new Dictionary<TagField, string[]?>();
        foreach (var (key, value) in updates)
        {
            var field = Fields.Append(LyricField).FirstOrDefault(f => f.Key.Equals(key, StringComparison.OrdinalIgnoreCase));
            if (field is null)
                throw new CoreException("unknown_field", L10n.F("编辑区不支持字段 {0}。自定义字段可用 tags set。", key));
            if (value is JsonArray { Count: 0 })
                throw new CoreException("invalid_argument", "字段值数组不能为空。请用 null 明确清空字段。");
            string[]? array = value switch
            {
                null => null,
                JsonArray values => values.Select(v => v?.GetValue<string>() ?? throw new CoreException("invalid_argument", "标签数组仅接受字符串。")).ToArray(),
                _ => [value.GetValue<string>()]
            };
            pending.Add(field, array);
        }
        return pending;
    }

    internal void StageAgentFields(Dictionary<TagField, string[]?> pending)
    {
        foreach (var (field, text) in pending)
        {
            field.SetValues(text ?? [], text is null ? 2 : 1);
            _fillEmptyFields.Remove(field.Key);
        }
        OnPropertyChanged(nameof(Lyrics));
        OnPropertyChanged(nameof(LyricsMode));
    }

    internal async Task<JsonElement> SaveAgentEditorAsync()
    {
        AgentEnsureKnownState(_selection.Select(file => file.Path));
        Status = "正在备份并写入标签…";
        var result = await SaveEditorCoreAsync();
        if (!IsDirty) await RestoreAgentDraftAsync();
        return result;
    }

    internal async Task ReloadAgentSettingsAsync()
    {
        await LoadSettingsCoreAsync();
        ApplyFilter();
    }

    internal async Task SetAgentColumnsAsync(List<string> columns, Dictionary<string, int> widths, string key, bool descending)
    {
        VisibleColumns = columns;
        ColumnWidths = widths;
        _sortKey = key;
        _descending = descending;
        try { await PersistSettingsCoreAsync(); }
        catch
        {
            await LoadSettingsCoreAsync();
            throw;
        }
        ApplyFilter();
    }

    internal async Task<object> ImportAgentPathsAsync(string[] paths, bool recursive)
    {
        _cancelRequested = false;
        Status = "正在扫描音乐文件…";
        return await ScanPathsCoreAsync([(paths, recursive)], merge: true);
    }

    internal void MergeAgentScan(JsonElement result)
    {
        var scan = result.Deserialize<ScanResponse>(CoreClient.JsonOptions)!;
        var indexed = new Dictionary<string, AudioSummary>(StringComparer.OrdinalIgnoreCase);
        foreach (var file in scan.Files) indexed[AudioPathKey(file.Path)] = file;
        ApplyScanResults(indexed, true);
        OperationDetails.Clear();
        foreach (var error in scan.Errors) OperationDetails.Add(ReadableError(error));
        SetStatus("本次读取 {0:N0} 首音乐；列表共 {1:N0} 首；{2:N0} 项错误。", scan.Files.Count, _library.Count, scan.Errors.Count);
    }

    internal async Task SelectAgentFilesAsync(AudioSummary[] files)
    {
        await SelectAsync(files);
        await RestoreAgentDraftAsync();
        // Agent writes may replace rows without changing the total count or query.
        ApplyFilter();
    }

    internal async Task SyncAgentFilesAsync(string command, JsonElement result)
    {
        if (command == "undo")
        {
            var file = result.Deserialize<AudioFile>(CoreClient.JsonOptions)!;
            ReplaceFile(file);
            ParkAgentDraft();
            await SelectAgentFilesAsync([file]);
            Status = "已恢复最近一次保存前的文件。";
            return;
        }

        var batch = ReadAgentBatch(command, result);
        ReportBatch(batch, command switch
        {
            "recycle" => "移到回收站",
            "rename_apply" => "重命名",
            "organize_apply" => "目录整理",
            "batch_apply" => "自动匹配",
            "undo_batch" => "批量撤销",
            "media_batch_apply" => "批量歌词和封面",
            _ => "标签保存"
        });
        if (batch.Succeeded.Count == 0 || command == "media_batch_apply" && batch.Succeeded.All(item => item.TagSaved == false)) return;

        var moved = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        var reloaded = new Dictionary<string, AudioSummary>(StringComparer.OrdinalIgnoreCase);
        var removed = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (var success in result.GetProperty("succeeded").EnumerateArray())
        {
            if (command == "recycle")
            {
                removed.Add(AudioPathKey(success.GetString()!));
                continue;
            }
            string path = success.GetProperty("path").GetString()!;
            string key = AudioPathKey(path);
            if (success.TryGetProperty("from", out var from))
            {
                string previous = AudioPathKey(from.GetString()!);
                removed.Add(previous);
                moved[previous] = key;
            }
            try
            {
                var file = await _core.ExecuteAsync<AudioSummary>("read", new { path });
                file.ArtistSeparator = ArtistConnector;
                reloaded[key] = file;
            }
            catch (Exception error) { OperationDetails.Add(path + "：" + L10n.ExceptionMessage(error)); }
        }

        InvalidateMatchesForPaths(removed);
        ParkAgentDraft();
        foreach (var draft in _parkedDrafts)
            for (int i = 0; i < draft.Paths.Length; i++)
                if (moved.TryGetValue(draft.Paths[i], out var next))
                {
                    if (draft.Progress.Remove(draft.Paths[i], out var done)) draft.Progress[next] = done;
                    if (draft.Revisions.Remove(draft.Paths[i], out string? revision)) draft.Revisions[next] = revision;
                    draft.Paths[i] = next;
                }
        var current = _library.Where(f => !removed.Contains(AudioPathKey(f.Path)))
            .ToDictionary(f => AudioPathKey(f.Path), StringComparer.OrdinalIgnoreCase);
        foreach (var (key, file) in reloaded) current[key] = file;
        var selection = _selection.Select(f => AudioPathKey(f.Path))
            .Select(key => current.GetValueOrDefault(moved.GetValueOrDefault(key, key))).OfType<AudioSummary>().ToArray();
        _library.Clear();
        _library.AddRange(current.Values);
        await SelectAgentFilesAsync(selection);
    }

    private static BatchResult ReadAgentBatch(string command, JsonElement result)
    {
        if (command != "recycle") return result.Deserialize<BatchResult>(CoreClient.JsonOptions)!;
        // Recycle reports paths as strings. Other operations return per-file objects.
        var normalized = JsonNode.Parse(result.GetRawText())!.AsObject();
        normalized["succeeded"] = JsonSerializer.SerializeToNode(
            result.GetProperty("succeeded").EnumerateArray().Select(path => new { path = path.GetString() }));
        return normalized.Deserialize<BatchResult>(CoreClient.JsonOptions)!;
    }
}
