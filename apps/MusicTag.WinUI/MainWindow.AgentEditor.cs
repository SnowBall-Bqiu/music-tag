using System.Text.Json;
using System.Text.Json.Nodes;
using Windows.System;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private async Task<object?> ExecuteAgentEditorAsync(string command, JsonObject args, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        if (command.StartsWith("window_", StringComparison.Ordinal)) return await AgentWindowAsync(command, args);
        if (command is not ("list_get" or "list_selected" or "editor_get" or "list_columns")) ClearAgentPreview();
        if (command.StartsWith("list_", StringComparison.Ordinal)) return await AgentListAsync(command, args, token);
        if (command == "editor_get") return ViewModel.AgentEditorState();
        if (!ViewModel.HasSelection) throw new AgentException("no_selection", "请先选择音乐文件。");

        switch (command)
        {
            case "editor_save":
                return await ViewModel.SaveAgentEditorAsync();
            case "editor_discard":
                await ViewModel.SelectAgentFilesAsync(ViewModel.Selection.ToArray());
                break;
            case "editor_set":
                if (args["updates"] is not JsonObject { Count: > 0 } updates)
                    throw new AgentException("invalid_argument", "请提供非空的 updates 对象。");
                var changes = ViewModel.ParseAgentFields(updates);
                await PrepareAgentDraftAsync(args, changingSelection: false, editing: true);
                token.ThrowIfCancellationRequested();
                ViewModel.StageAgentFields(changes);
                if (updates.Any(p => p.Key.Equals("LYRICS", StringComparison.OrdinalIgnoreCase))) LyricsSection.StartBringIntoView();
                else EditorScroll.ChangeView(null, 0, null, true);
                break;
            case "editor_history":
                await ViewModel.LoadHistoryAsync();
                AgentEditorCheck();
                if (args["index"] is null)
                {
                    ShowAgentPreview(ViewModel.History.Select(entry => entry.Display));
                    return new { history = ViewModel.History.ToArray() };
                }
                int index = EditorIndex(args, ViewModel.History.Count);
                ViewModel.ApplyHistory(ViewModel.History[index]);
                EditorScroll.ChangeView(null, 0, null, true);
                break;
            case "editor_cover":
                await AgentCoverAsync(args, token);
                break;
            case "editor_lyrics":
                await AgentLyricsAsync(args, token);
                break;
            default:
                throw new AgentException("unknown_command", command);
        }
        AgentEditorCheck();
        return ViewModel.AgentEditorState();
    }

    private async Task<object> AgentWindowAsync(string command, JsonObject args)
    {
        switch (command)
        {
            case "window_show":
                RestoreFromTray();
                break;
            case "window_hide":
                SetTrayVisible(true);
                if (!_trayVisible) throw new AgentException("tray_unavailable", "无法显示托盘图标。");
                _appWindow.Hide();
                break;
            case "window_folder":
                var path = args["path"]?.GetValue<string>() ?? ViewModel.Selection.FirstOrDefault()?.Path;
                if (string.IsNullOrWhiteSpace(path)) throw new AgentException("no_selection", "请先选择音乐文件。");
                var directory = System.IO.Directory.Exists(path) ? path : System.IO.Path.GetDirectoryName(path);
                if (string.IsNullOrEmpty(directory)) throw new AgentException("folder_unavailable", path);
                if (!await Launcher.LaunchFolderPathAsync(directory))
                    throw new AgentException("folder_unavailable", directory);
                return new { directory };
            case "window_locate":
                var file = args["path"]?.GetValue<string>() ?? ViewModel.Selection.FirstOrDefault()?.Path;
                if (string.IsNullOrWhiteSpace(file)) throw new AgentException("no_selection", "请先选择音乐文件。");
                await LocateFileAsync(file);
                return new { path = file };
            case "window_details":
                var details = ViewModel.RecoveryDetails.Concat(ViewModel.OperationDetails).Distinct().ToArray();
                ShowAgentPreview(details.Length == 0 ? [L10n.T("最近的操作没有返回错误。")] : details);
                return new { operations = ViewModel.OperationDetails.ToArray(), recovery = ViewModel.RecoveryDetails.ToArray() };
            case "window_status":
                break;
            default:
                throw new AgentException("unknown_command", command);
        }
        return new
        {
            visible = IsWindowVisible(WindowHandle),
            tray = _trayVisible,
            review_open = _matchReviewWindow is not null,
            ViewModel.Language,
            ViewModel.Status,
            ViewModel.Error,
            ViewModel.IsBusy,
            ViewModel.IsDirty,
            visible_files = ViewModel.Files.Count,
            ViewModel.Filter,
            selected = ViewModel.Selection.Count,
            total = ViewModel.AgentLibrary.Count
        };
    }

    private async Task<object> AgentListAsync(string command, JsonObject args, CancellationToken token)
    {
        var paths = args["paths"]?.Deserialize<string[]>() ?? [];
        switch (command)
        {
            case "list_get":
                break;
            case "list_selected":
                return new { selected = ViewModel.Selection.Select(f => f.Path).ToArray(), files = ViewModel.Selection.ToArray() };
            case "list_import":
                if (paths.Length == 0) throw new AgentException("invalid_argument", "请提供文件或目录。");
                return await ViewModel.ImportAgentPathsAsync(paths, args["recursive"]?.GetValue<bool>() ?? ViewModel.Recursive);
            case "list_select":
                if (paths.Length == 0) throw new AgentException("invalid_argument", "请提供要选中的歌曲路径。");
                await AgentSelectAsync(paths, args, token);
                break;
            case "list_all":
                await AgentSelectAsync(ViewModel.Files.Select(f => f.Path).ToArray(), args, token);
                break;
            case "list_clear":
                await AgentSelectAsync([], args, token);
                break;
            case "list_invert":
                var selected = ViewModel.Selection.Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
                await AgentSelectAsync(ViewModel.Files.Where(f => !selected.Contains(f.Path)).Select(f => f.Path).ToArray(), args, token);
                break;
            case "list_remove":
                if (paths.Length > 0)
                {
                    var loaded = ViewModel.AgentLibrary.Select(f => MainViewModel.AgentPath(f.Path)).ToHashSet(StringComparer.OrdinalIgnoreCase);
                    if (paths.Any(path => !loaded.Contains(MainViewModel.AgentPath(path))))
                        throw new AgentException("not_found", "要移除的文件不在当前列表中。");
                    await AgentSelectAsync(paths, args, token);
                }
                if (!ViewModel.HasSelection) throw new AgentException("no_selection", "请先选择要移除的音乐文件。");
                await PrepareAgentDraftAsync(args, changingSelection: true);
                await ViewModel.RemoveFromLibraryAsync();
                break;
            case "list_refresh":
                await PrepareAgentDraftAsync(args, changingSelection: true);
                if (args["selected_only"]?.GetValue<bool>() == true) await ViewModel.RefreshSelectedAsync();
                else await ViewModel.RefreshAsync();
                await ViewModel.RestoreAgentDraftAsync();
                break;
            case "list_filter":
                if (args["file_field"]?.GetValue<string>() is { } field)
                {
                    if (!ViewModel.FilterFields.Any(choice => choice.Key == field)) throw new AgentException("argument", "未知文件筛选字段。");
                    ViewModel.FilterField = field;
                    BuildFilterFieldChoices();
                }
                ViewModel.Filter = args["query"]?.GetValue<string>() ?? "";
                break;
            case "list_sort":
            case "list_columns":
                return await AgentColumnsAsync(command, args);
            default:
                throw new AgentException("unknown_command", command);
        }
        AgentEditorCheck();
        return new
        {
            files = ViewModel.Files.ToArray(),
            selected = ViewModel.Selection.Select(f => f.Path).ToArray(),
            total = ViewModel.AgentLibrary.Count,
            ViewModel.Filter,
            ViewModel.FilterField,
            selection_summary = ViewModel.SelectionStatus,
            list_summary = ViewModel.LibraryInfo,
            ViewModel.SortKey,
            ViewModel.SortDescending
        };
    }

    private async Task<object> AgentColumnsAsync(string command, JsonObject args)
    {
        var keys = FileColumns.Select(column => column.Key).ToHashSet(StringComparer.Ordinal);
        if (command == "list_sort" || args["columns"] is not null || args["widths"] is not null)
        {
            string key = command == "list_sort" ? EditorArg(args, "key") : ViewModel.SortKey;
            bool descending = command == "list_sort" ? args["descending"]?.GetValue<bool>() ?? false : ViewModel.SortDescending;
            var columns = args["columns"]?.Deserialize<List<string>>() ?? ViewModel.VisibleColumns;
            var widths = new Dictionary<string, int>(ViewModel.ColumnWidths);
            if (!keys.Contains(key) || columns.Count == 0 || columns.Distinct().Count() != columns.Count || columns.Any(name => !keys.Contains(name)))
                throw new AgentException("invalid_argument", "请指定有效且不重复的列名。");
            if (args["widths"] is JsonObject changes)
            {
                foreach (var (name, width) in changes)
                {
                    int value = width?.GetValue<int>() ?? 0;
                    if (!keys.Contains(name) || value is < 45 or > 1000)
                        throw new AgentException("invalid_argument", "列宽应为 45 至 1000 像素。");
                    widths[name] = value;
                }
            }
            else if (args["widths"] is not null)
                throw new AgentException("invalid_argument", "widths 应为列名到像素宽度的映射。");
            await ViewModel.SetAgentColumnsAsync(columns, widths, key, descending);
            ClearAgentPreview();
            BuildFileColumns();
        }
        return new
        {
            available = keys,
            columns = ViewModel.VisibleColumns.ToArray(),
            widths = new Dictionary<string, int>(ViewModel.ColumnWidths),
            key = ViewModel.SortKey,
            descending = ViewModel.SortDescending
        };
    }

    private async Task AgentSelectAsync(string[] paths, JsonObject args, CancellationToken token, bool allowMissing = false)
    {
        token.ThrowIfCancellationRequested();
        var keys = paths.Select(MainViewModel.AgentPath).Distinct(StringComparer.OrdinalIgnoreCase).ToArray();
        var loaded = ViewModel.AgentLibrary.Select(file => MainViewModel.AgentPath(file.Path)).ToHashSet(StringComparer.OrdinalIgnoreCase);
        string[] missing = keys.Where(key => !loaded.Contains(key)).ToArray();
        if (missing.Length > 0)
        {
            var scan = await ViewModel.Core.ExecuteAsync("scan", new { paths = missing, recursive = false });
            token.ThrowIfCancellationRequested();
            AgentMergeScan(scan);
            loaded.UnionWith(ViewModel.AgentLibrary.Select(file => MainViewModel.AgentPath(file.Path)));
            var unresolved = missing.FirstOrDefault(key => !loaded.Contains(key));
            if (unresolved is not null && !allowMissing)
                throw new AgentException("not_found", ViewModel.OperationDetails.FirstOrDefault() ?? unresolved);
            if (unresolved is not null)
            {
                // The caller still sends every original path to the core, which
                // reports inaccessible files together with successful siblings.
                keys = keys.Where(loaded.Contains).ToArray();
                if (keys.Length == 0) return;
            }
        }

        bool changed = !ViewModel.Selection.Select(f => MainViewModel.AgentPath(f.Path)).SequenceEqual(keys, StringComparer.OrdinalIgnoreCase);
        await PrepareAgentDraftAsync(args, changed);
        token.ThrowIfCancellationRequested();
        if (changed)
        {
            var files = ViewModel.AgentLibrary.ToDictionary(file => MainViewModel.AgentPath(file.Path), StringComparer.OrdinalIgnoreCase);
            await ViewModel.SelectAgentFilesAsync(keys.Select(key => files[key]).ToArray());
            if (!allowMissing) AgentEditorCheck();
        }
        RestoreSelection();
        if (FileList.SelectedItem is AudioSummary first) FileList.ScrollIntoView(first);
    }

    private async Task PrepareAgentDraftAsync(JsonObject args, bool changingSelection, bool editing = false)
    {
        if (!ViewModel.IsDirty) return;
        string policy = args["draft"]?.GetValue<string>() ?? (editing ? "merge" : "preserve");
        switch (policy)
        {
            case "merge" when changingSelection:
                throw new AgentException("conflict", "合并草稿需要相同的歌曲选区。");
            case "merge":
                return;
            case "save":
                await ViewModel.SaveAgentEditorAsync();
                if (ViewModel.IsDirty) throw new AgentException("draft_pending", "编辑区仍有未保存的修改。");
                return;
            case "preserve":
                if (!changingSelection && !editing) return;
                ViewModel.ParkAgentDraft();
                break;
            case "discard":
                break;
            default:
                throw new AgentException("invalid_argument", "draft 应为 preserve、merge、save 或 discard。");
        }
        if (!changingSelection) await ViewModel.SelectAsync(ViewModel.Selection.ToArray());
        AgentEditorCheck();
    }

    private async Task AgentCoverAsync(JsonObject args, CancellationToken token)
    {
        string action = EditorArg(args, "action");
        if (action is not ("select" or "export" or "add" or "copy" or "remove" or "resize" or "metadata"))
            throw new AgentException("invalid_argument", action);
        if (action is "add" or "copy" or "export") EditorArg(args, "path");
        int pictureMode = (args["picture_mode"]?.GetValue<string>() ?? "append") switch
        {
            "append" => 0, "replace_front" => 1, "replace_all" => 2,
            _ => throw new AgentException("invalid_argument", "封面写入方式无效。")
        };
        if (action is not ("select" or "export"))
            await PrepareAgentDraftAsync(args, changingSelection: false, editing: true);
        token.ThrowIfCancellationRequested();
        int index;
        if (action is "add" or "copy" && ViewModel.MultiSelection) ViewModel.PictureModeIndex = pictureMode;
        if (action == "add")
        {
            await ViewModel.AddCoverAsync(EditorArg(args, "path"));
            index = ViewModel.Pictures.Count - 1;
        }
        else if (action == "copy")
        {
            var source = await ViewModel.ReadAudioPicturesAsync(EditorArg(args, "path"));
            AgentEditorCheck();
            token.ThrowIfCancellationRequested();
            await ViewModel.AddAudioPicturesAsync([source[EditorIndex(args, source.Count)]]);
            index = ViewModel.Pictures.Count - 1;
        }
        else
        {
            index = EditorIndex(args, ViewModel.Pictures.Count);
            Picture picture = ViewModel.Pictures[index];
            switch (action)
            {
                case "remove":
                    await ViewModel.RemoveCoverAsync(picture);
                    index = Math.Min(index, ViewModel.Pictures.Count - 1);
                    break;
                case "select":
                    break;
                case "export":
                    await ViewModel.ExportCoverAsync(picture, EditorArg(args, "path"));
                    break;
                case "resize":
                    int size = args["max_dimension"]?.GetValue<int>() ?? (int)ViewModel.CoverMaxDimension;
                    int quality = args["quality"]?.GetValue<int>() ?? (int)ViewModel.CoverWriteQuality;
                    string format = args["format"]?.GetValue<string>() ?? "auto";
                    long maxBytes = args["max_bytes"]?.GetValue<long>() ?? 0;
                    if (size is < 1 or > 16384 || quality is < 1 or > 100 || format is not ("auto" or "jpeg" or "png") || maxBytes is < 0 or > 104857600)
                        throw new AgentException("invalid_argument", "请检查封面像素、质量、格式和大小上限。");
                    await ViewModel.ResizeCoverAsync(picture, size, format, quality, maxBytes);
                    break;
                case "metadata":
                    int type = args["type"]?.GetValue<int>() ?? picture.PictureType;
                    if (type is < 0 or > 20) throw new AgentException("invalid_argument", "封面类型应为 0 至 20。");
                    ViewModel.UpdateCoverMetadata(picture, (uint)type, args["description"]?.GetValue<string>() ?? picture.Description);
                    break;
            }
        }
        AgentEditorCheck();
        CoverList.SelectedIndex = index;
        await ViewModel.PreviewCoverAsync(CoverList.SelectedItem as Picture);
        CoverSection.StartBringIntoView();
    }

    private async Task AgentLyricsAsync(JsonObject args, CancellationToken token)
    {
        string action = EditorArg(args, "action");
        if (action is not ("import" or "export" or "set" or "transform")) throw new AgentException("invalid_argument", action);
        if (action is "import" or "export") EditorArg(args, "path");
        if (action == "transform") EditorArg(args, "operation");
        if (action == "set" && args["text"] is null) throw new AgentException("invalid_argument", "缺少 text。");
        if (action != "export") await PrepareAgentDraftAsync(args, changingSelection: false, editing: true);
        token.ThrowIfCancellationRequested();
        switch (action)
        {
            case "set":
                ViewModel.Lyrics = args["text"]!.GetValue<string>();
                ViewModel.LyricsMode = 1;
                break;
            case "import":
                await ViewModel.ImportLyricsAsync(EditorArg(args, "path"), args["encoding"]?.GetValue<string>() ?? "auto");
                break;
            case "export":
                await ViewModel.Core.ExecuteAsync("lyrics_export", new
                {
                    text = ViewModel.Lyrics,
                    path = EditorArg(args, "path"),
                    encoding = args["encoding"]?.GetValue<string>() ?? ViewModel.LyricsEncoding
                });
                ViewModel.Status = "歌词已导出。";
                break;
            case "transform":
                var operation = EditorArg(args, "operation");
                if (operation == "replace")
                    await ViewModel.ReplaceLyricsAsync(EditorArg(args, "find"), args["replacement"]?.GetValue<string>() ?? "",
                        args["regex"]?.GetValue<bool>() ?? false, args["case_sensitive"]?.GetValue<bool>() ?? true,
                        args["match_index"]?.GetValue<int>());
                else
                {
                    ViewModel.LyricOffset = args["offset_ms"]?.GetValue<int>() ?? 0;
                    LyricOffsetBox.Value = ViewModel.LyricOffset;
                    await ViewModel.TransformLyricsAsync(operation);
                }
                break;
        }
        LyricsSection.StartBringIntoView();
    }

    private void AgentEditorCheck()
    {
        if (ViewModel.HasError) throw new AgentException("editor_error", ViewModel.Error);
    }

    private static string EditorArg(JsonObject args, string key)
    {
        string? value = args[key]?.GetValue<string>();
        return !string.IsNullOrWhiteSpace(value) ? value : throw new AgentException("invalid_argument", L10n.F("缺少 {0}。", key));
    }

    private static int EditorIndex(JsonObject args, int count)
    {
        int index = args["index"]?.GetValue<int>() ?? 0;
        if (index < 0 || index >= count) throw new AgentException("not_found", L10n.F("找不到序号 {0}。", index));
        return index;
    }

    private async Task AgentRefreshSettingsAsync()
    {
        await ViewModel.ReloadAgentSettingsAsync();
        BuildFileColumns();
        ApplyTheme();
        UpdateTray();
    }

    private void AgentMergeScan(JsonElement result) => ViewModel.MergeAgentScan(result);

    private Task AgentSyncFilesAsync(string command, JsonElement result) => ViewModel.SyncAgentFilesAsync(command, result);
}
