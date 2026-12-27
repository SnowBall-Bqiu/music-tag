using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private Task<JsonElement> AgentCoreAsync(string command, JsonObject args) =>
        ViewModel.Core.ExecuteAsync(command, args);

    private async Task<object?> RunAgentCommandAsync(string command, JsonObject args, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        if (command.StartsWith("list_") || command.StartsWith("editor_") || command.StartsWith("window_"))
            return await ExecuteAgentEditorAsync(command, args, token);

        if (args["selected"] is JsonValue select && select.TryGetValue<bool>(out bool useSelection)
            && useSelection && !command.StartsWith("match_"))
        {
            if (!ViewModel.HasSelection) throw new AgentException("no_selection", "请先选择音乐文件。");
            if (args["paths"] is not null || args["path"] is not null)
                throw new AgentException("argument", "请选择文件路径或当前选区。");
            if (command is "read" or "history" or "undo")
            {
                if (!ViewModel.SingleSelection) throw new AgentException("argument", "请选择一首音乐。");
                args["path"] = ViewModel.Selection[0].Path;
            }
            else args["paths"] = JsonSerializer.SerializeToNode(ViewModel.Selection.Select(file => file.Path));
        }

        if (command.StartsWith("review_") || command.StartsWith("match_") || command.StartsWith("playback_") ||
            command is "search" or "fetch_details" or "source_merge_preview" or "source_merge_stage" or
                "online_preview" or "online_stage" or "batch_match" ||
            command == "batch_apply" && args["matches"] is null)
            return await ExecuteAgentReviewAsync(command, args, token);

        // The desktop and standalone commands retain the same Rust payload.
        // Inputs such as arbitrary TagLib keys must survive the UI round trip.
        var paths = AgentTargets(command, args);
        bool changesFiles = command is "save" or "retry_exports" or "undo" or "recycle" or "rename_apply" or "tags_apply" or "organize_apply" or "batch_apply" or "undo_batch" or "media_batch_apply" or "write_track_reference";
        if (command == "undo_batch") await ViewModel.EnsureBatchKnownAsync(args["id"]!.GetValue<string>());
        if (changesFiles) ViewModel.AgentEnsureKnownState(paths);
        if (paths.Length > 0 && command != "scan")
        {
            await AgentSelectAsync(paths, args, token, allowMissing: true);
            token.ThrowIfCancellationRequested();
        }
        if ((command == "recycle" || command == "save" && args["selected"]?.GetValue<bool>() == true)
            && args["edit_revisions"] is null)
        {
            var revisions = ViewModel.AgentRevisions(paths);
            if (revisions.Count > 0) args["edit_revisions"] = JsonSerializer.SerializeToNode(revisions);
        }
        ClearAgentPreview();
        if (command == "save")
        {
            if (args["pictures"] is not null) CoverSection.StartBringIntoView();
            else if (args["updates"]?["LYRICS"] is not null) LyricsSection.StartBringIntoView();
            else EditorScroll.ChangeView(null, 0, null, true);
        }
        var result = await AgentCoreAsync(command, args);
        if (command == "confirm_write") await ViewModel.AcknowledgeVerifiedFileAsync(result.GetProperty("path").GetString()!);
        if (changesFiles)
        {
            try { await AgentSyncFilesAsync(command, result); }
            catch (Exception ex)
            {
                // The disk receipt takes precedence over an editor refresh error.
                ViewModel.OperationDetails.Add(ex.Message);
                ViewModel.Error = ex.Message;
            }
        }
        else if (command == "scan") AgentMergeScan(result);
        else if (command is "settings_save" or "migration_import") await AgentRefreshSettingsAsync();
        else if (command.EndsWith("_preview") && result.ValueKind == JsonValueKind.Array)
            ShowAgentFilePreview(command, result);
        else if (command == "batch_check")
            ShowAgentPreview(FormatBatchCheck(result).Split(Environment.NewLine));
        else if (command == "save_preview")
            ShowAgentPreview(result.GetProperty("items").EnumerateArray().Select(row =>
                row.GetProperty("path").GetString() + " · " + (row.TryGetProperty("error", out var error)
                ? L10n.Message(error.ToString()) : row.GetProperty("updates") + " · " + row.GetProperty("exports"))));
        else if (command == "media_batch_preview" && result.TryGetProperty("items", out var items))
            ShowAgentPreview(items.EnumerateArray().Select(FormatMediaPreview));
        else if (command == "cover_search" && result.TryGetProperty("results", out var covers))
        {
            ShowAgentPreview(covers.Deserialize<SearchResult[]>(CoreClient.JsonOptions)?.Select(item => $"{item.Title} · {item.Subtitle}") ?? []);
            CoverSection.StartBringIntoView();
        }
        else if (command == "resolve_track_reference" && result.TryGetProperty("track", out var track))
        {
            if (track.Deserialize<SearchResult>(CoreClient.JsonOptions) is { } found)
                ShowAgentPreview([$"{found.Title} · {found.Subtitle}"]);
        }
        else if (command == "history" && result.ValueKind == JsonValueKind.Array)
            ShowAgentPreview(result.Deserialize<HistoryItem[]>(CoreClient.JsonOptions)?.Select(item => item.Display) ?? []);
        else if (command is "cover_import" or "cover_download" or "cover_resize")
        {
            await ViewModel.PreviewCoverAsync(result.Deserialize<Picture>(CoreClient.JsonOptions));
            CoverSection.StartBringIntoView();
        }
        else if (command.StartsWith("lyrics_") && result.ValueKind == JsonValueKind.Object &&
            result.TryGetProperty("text", out var lyrics) && lyrics.GetString() is { } text)
        {
            ShowAgentPreview(text.Split('\n'));
            LyricsSection.StartBringIntoView();
        }
        return result;
    }

    private static string[] AgentTargets(string command, JsonObject args)
    {
        if (command is "read" or "undo" or "history" or "track_reference" or "write_track_reference" or "resolve_track_reference")
            return args["path"] is { } path ? [path.GetValue<string>()] : [];
        if (command is "rename_apply" or "tags_apply" or "organize_apply" or "batch_apply" or "media_batch_apply" or "retry_exports")
        {
            string key = command == "batch_apply" ? "matches" : "items";
            string source = command is "tags_apply" or "batch_apply" or "media_batch_apply" or "retry_exports" ? "path" : "from";
            return args[key] is JsonArray items
                ? items.Select(item => item?[source]?.GetValue<string>()).OfType<string>().ToArray()
                : [];
        }
        return args["paths"]?.Deserialize<string[]>() ?? [];
    }

    private void ShowAgentFilePreview(string command, JsonElement result)
    {
        if (command is "rename_preview" or "filename_transform_preview" or "organize_preview")
        {
            var items = result.Deserialize<RenameItem[]>(CoreClient.JsonOptions) ?? [];
            ShowAgentPreview(items.Select(item => (string.IsNullOrEmpty(item.Error) ? $"{item.From} → {item.To}" : item.Display)
                + (item.Sidecars.Count == 0 ? "" : Environment.NewLine + item.SidecarDisplay)));
        }
        else
        {
            var items = result.Deserialize<TagChangePreview[]>(CoreClient.JsonOptions) ?? [];
            ShowAgentPreview(items.Select(item => $"{item.FileName} · {item.Display}"));
        }
    }

    private void ShowAgentPreview(IEnumerable<string> lines)
    {
        AgentPreview.ItemsSource = lines.ToArray();
        AgentPreview.Visibility = Visibility.Visible;
    }

    private void ClearAgentPreview()
    {
        AgentPreview.Visibility = Visibility.Collapsed;
        AgentPreview.ItemsSource = null;
    }
}
