using System.ComponentModel;
using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private Window? _agentReviewSurface;
    private string? _agentReviewSurfaceKind;
    private Action? _refreshAgentReviewSurface;
    private ContentDialog? _manualAgentReviewDialog;
    private bool? _manualAgentReviewEnabled;
    private Action? _releaseManualDialog;
    private BatchMatch? _agentFocusedMatch;
    private SearchResult? _agentFocusedResult;
    private AgentMatchPreview? _agentMatchPreview;
    private readonly Dictionary<BatchMatch, AgentReviewDraft> _agentReviewDrafts = new();
    private sealed record AgentMatchPreview(string Id, BatchMatch[] Matches, OnlineApplicationOptions Options, bool CombineSources, bool UseSuppliedLyrics = false);
    private sealed record AgentReviewDraft(long MatchRevision, string Options, bool CombineSources, string Text);

    private async Task<object?> ExecuteAgentReviewAsync(string command, JsonObject args, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        UpdateManualAgentReviewInput();
        _matchReviewWindow?.RefreshAgentReviewControls();
        switch (command)
        {
            case "search":
                ViewModel.SearchQuery = ReviewText(args, "query") ?? throw new AgentException("argument", "请指定 query。");
                _agentFocusedResult = null;
                await EnsureAgentReviewSurfaceAsync("search");
                return RequireAgentPayload(await ViewModel.SearchAsync(ReviewStrings(args, "providers")), token);

            case "fetch_details":
            {
                await EnsureAgentReviewSurfaceAsync("search");
                var result = await AgentCoreAsync(command, args);
                token.ThrowIfCancellationRequested();
                if (result.Deserialize<SearchResult>(CoreClient.JsonOptions) is { } detail)
                {
                    var previous = ViewModel.SearchResults.FirstOrDefault(item => item.Provider == detail.Provider && item.Id == detail.Id);
                    if (previous is null) ViewModel.SearchResults.Add(detail);
                    else ViewModel.SearchResults[ViewModel.SearchResults.IndexOf(previous)] = detail;
                    _agentFocusedResult = detail;
                }
                RefreshAgentReviewSurface();
                return result;
            }

            case "online_preview":
            {
                await EnsureAgentReviewSurfaceAsync("search");
                var result = await AgentCoreAsync(command, args);
                token.ThrowIfCancellationRequested();
                ShowAgentOnlinePreview(result, args);
                return result;
            }

            case "online_stage":
            {
                var result = ResolveOnlineCandidate(args);
                if (ReviewPath(args) is { } path) await SelectAgentReviewPathsAsync([path], args, token);
                if (!ViewModel.HasSelection) throw new AgentException("selection", "请选择要填入在线资料的音乐文件。");
                _agentFocusedResult = result;
                await EnsureAgentReviewSurfaceAsync("search");
                await PrepareAgentDraftAsync(args, changingSelection: false, editing: true);
                token.ThrowIfCancellationRequested();
                await ViewModel.ApplySearchAsync(result, AgentApplicationOptions(ViewModel.SearchApplicationOptions, args), ReviewBool(args, "combine_sources") ?? ViewModel.SearchApplicationOptions.CombineSources);
                CheckAgentReviewResult(token);
                CloseAgentReviewSurface();
                Activate();
                return new { staged = true, written = false, candidate = result, status = ViewModel.Status };
            }

            case "source_merge_preview":
            {
                if (ReviewPath(args) is { } path) await SelectAgentReviewPathsAsync([path], args, token);
                await EnsureAgentReviewSurfaceAsync("compose");
                if (!ViewModel.SingleSelection)
                {
                    ViewModel.SourceMergeRows.Clear();
                    ViewModel.SourceMergeCandidates.Clear();
                    RefreshAgentReviewSurface();
                    var result = await AgentCoreAsync(command, args);
                    token.ThrowIfCancellationRequested();
                    ShowAgentOnlinePreview(result, args);
                    return result;
                }
                var selected = (args["selected"] as JsonArray)?.Deserialize<SearchResult[]>(CoreClient.JsonOptions);
                var payload = await ViewModel.PreviewSourceMergeAsync(
                    ReviewText(args, "query") ?? ViewModel.SearchQuery,
                    ReviewText(args, "mode") ?? "fill_empty", selected,
                    ReviewBool(args, "include_lyrics") ?? true, ReviewBool(args, "include_cover") ?? true, args);
                return RequireAgentPayload(payload, token);
            }

            case "source_merge_stage":
            {
                if (ReviewStrings(args, "fields") is { } fields)
                {
                    if (fields.Any(field => !ViewModel.SourceMergeRows.Any(row => row.Key.Equals(field, StringComparison.OrdinalIgnoreCase))))
                        throw new AgentException("source_field", "所选字段不在当前组合预览中。");
                    foreach (var row in ViewModel.SourceMergeRows) row.Selected = fields.Contains(row.Key, StringComparer.OrdinalIgnoreCase);
                }
                if (ViewModel.SourceMergeRows.Count == 0 || !ViewModel.SingleSelection)
                    throw new AgentException("source_merge_preview", "请先为所选歌曲生成多来源组合预览。");
                ViewModel.Error = "";
                await ViewModel.ApplySourceMergeAsync();
                CheckAgentReviewResult(token);
                CloseAgentReviewSurface();
                Activate();
                return new { staged = true, written = false, status = ViewModel.Status };
            }

            case "batch_match":
                return await GenerateAgentMatchPreviewAsync(args, token);
            case "batch_apply":
            {
                if (_matchReviewWindow is not null) throw new AgentException("review_open", "请先暂存或关闭当前逐曲复核。");
                var preview = RequireAgentMatchPreview(args);
                await EnsureAgentReviewSurfaceAsync("match");
                var options = AgentApplicationOptions(preview.Options, args);
                var result = await ViewModel.ApplyMatchesAsync(options, ReviewBool(args, "combine_sources") ?? preview.CombineSources, preserveSelection: true);
                RestoreSelection();
                RefreshAgentReviewSurface();
                return result ?? RequireAgentPayload(result, token);
            }

            case "match_status":
                RequireAgentMatchPreview(args);
                return AgentMatchState();

            case "match_select":
            {
                var preview = RequireAgentMatchPreview(args);
                bool selected = ReviewBool(args, "selected") ?? true;
                var paths = ReviewStrings(args, "paths");
                BatchMatch[] matches = paths is null ? [ResolveAgentMatch(preview, args)] :
                    paths.Select(path => ResolveAgentMatch(preview, new JsonObject { ["path"] = path })).Distinct().ToArray();
                if (selected && matches.Any(match => !match.CanApply))
                    throw new AgentException("match_candidate", "没有候选资料的歌曲无法勾选。");
                foreach (var match in matches) match.Selected = selected;
                _agentFocusedMatch = matches.FirstOrDefault();
                await EnsureAgentReviewSurfaceAsync("match");
                return AgentMatchState();
            }

            case "match_candidate":
            {
                var match = ResolveAgentMatch(RequireAgentMatchPreview(args), args);
                var alternative = ResolveMatchAlternative(match, args);
                if (match.Candidate != alternative.Candidate)
                {
                    if (_matchReviewWindow?.AgentReviewSession.Match == match)
                        throw new AgentException("review_open", "请先暂存或关闭这首歌曲的逐曲复核。");
                    match.Candidate = alternative.Candidate;
                }
                match.Score = alternative.Score;
                match.Selected = true;
                _agentFocusedMatch = match;
                await EnsureAgentReviewSurfaceAsync("match");
                return AgentMatchState();
            }

            case "match_stage":
            {
                var preview = RequireAgentMatchPreview(args);
                var match = ResolveAgentMatch(preview, args);
                var result = match.Candidate ?? throw new AgentException("match_candidate", "所选歌曲没有候选资料。");
                await SelectAgentReviewPathsAsync([match.Path], args, token);
                await PrepareAgentDraftAsync(args, changingSelection: false, editing: true);
                token.ThrowIfCancellationRequested();
                await ViewModel.ApplySearchAsync(result, AgentApplicationOptions(preview.Options, args), ReviewBool(args, "combine_sources") ?? preview.CombineSources);
                CheckAgentReviewResult(token);
                CloseAgentReviewSurface();
                Activate();
                return new { path = match.Path, staged = true, written = false, candidate = result };
            }

            case "review_open":
                return await OpenAgentMatchReviewAsync(args, token);
            case "review_status":
                return RequireAgentReviewWindow(args).AgentReviewState();
            case "review_source":
            {
                var window = RequireAgentReviewWindow(args);
                await window.AgentReviewSourceAsync(ResolveReviewSource(window.AgentReviewSession, args), token);
                return window.AgentReviewState();
            }
            case "review_select":
            {
                var window = RequireAgentReviewWindow(args);
                window.AgentReviewSelect(ReviewIndices(args) ?? throw new AgentException("argument", "请指定 indices。"));
                return window.AgentReviewState();
            }
            case "review_replace":
            {
                var window = RequireAgentReviewWindow(args);
                await window.AgentReviewReplaceAsync(ReviewIndices(args), token);
                return window.AgentReviewState();
            }
            case "review_edit":
            {
                var window = RequireAgentReviewWindow(args);
                await window.AgentReviewEditAsync(ReviewText(args, "text") ?? throw new AgentException("argument", "请指定 text。"), token);
                return window.AgentReviewState();
            }
            case "review_undo":
            {
                var window = RequireAgentReviewWindow(args);
                await window.AgentReviewUndoAsync(token);
                return window.AgentReviewState();
            }
            case "review_stage":
            {
                var window = RequireAgentReviewWindow(args);
                var result = await window.AgentReviewStageAsync();
                _agentReviewDrafts.Remove(window.AgentReviewSession.Match);
                _agentReviewSurface?.Activate();
                return result;
            }
            case "review_close":
            {
                var window = RequireAgentReviewWindow(args);
                return CloseAgentMatchReview(window, ReviewText(args, "draft") ?? "preserve");
            }

            case "playback_status":
            case "playback_play":
            case "playback_pause":
            case "playback_seek":
            case "playback_volume":
            case "playback_follow":
                return await RequireAgentReviewWindow(args).AgentPlaybackAsync(command,
                    ReviewNumber<double>(args, command == "playback_volume" ? "volume" : "position_ms"),
                    ReviewBool(args, "enabled"), token);

            default:
                throw new AgentException("command", L10n.F("桌面端不支持命令 {0}。", command));
        }
    }

    private async Task<object> GenerateAgentMatchPreviewAsync(JsonObject args, CancellationToken token)
    {
        if (_matchReviewWindow is not null) throw new AgentException("review_open", "请先暂存或关闭当前逐曲复核。");
        if (ReviewStrings(args, "paths") is { Length: > 0 } paths) await SelectAgentReviewPathsAsync(paths, args, token);
        if (!ViewModel.HasSelection) throw new AgentException("selection", "请选择要自动匹配的音乐文件。");
        var options = AgentApplicationOptions(ViewModel.AutoMatchOptions, args);
        await EnsureAgentReviewSurfaceAsync("match");
        var result = RequireAgentPayload(await ViewModel.PreviewMatchesAsync(ReviewStrings(args, "providers"), options.NetworkConcurrency), token);
        var response = JsonNode.Parse(result.GetRawText())!.AsObject();
        if (response["cancelled"]?.GetValue<bool>() == true || (response["matches"] is JsonArray rows && !rows.Any(row => row?["candidate"] is not null)))
            return response;
        _agentMatchPreview = new(Guid.NewGuid().ToString("N"), ViewModel.Matches.ToArray(), options, ReviewBool(args, "combine_sources") ?? options.CombineSources);
        _agentFocusedMatch = ViewModel.Matches.FirstOrDefault();
        response["preview"] = _agentMatchPreview.Id;
        response["matches"] = JsonSerializer.SerializeToNode(_agentMatchPreview.Matches.Select(AgentMatchSummary), CoreClient.JsonOptions);
        RefreshAgentReviewSurface();
        return response;
    }

    private async Task SelectAgentReviewPathsAsync(string[] paths, JsonObject args, CancellationToken token)
    {
        if (ViewModel.Selection.Count == paths.Length && paths.All(path => ViewModel.Selection.Any(item => AgentReviewSamePath(item.Path, path)))) return;
        await AgentSelectAsync(paths, args, token);
        CheckAgentReviewResult(token);
    }

    private AgentMatchPreview RequireAgentMatchPreview(JsonObject args)
    {
        string? requested = ReviewText(args, "preview");
        var preview = _agentMatchPreview;
        if (preview is null || !preview.Matches.SequenceEqual(ViewModel.Matches))
        {
            if (requested is not null || ViewModel.Matches.Count == 0)
                throw new AgentException("match_preview", "当前匹配预览不可用，请先生成新的预览。");
            // An existing manually generated preview can also be reviewed by the agent.
            _agentMatchPreview = preview = new(Guid.NewGuid().ToString("N"), ViewModel.Matches.ToArray(), ViewModel.AutoMatchOptions.Clone(), false);
        }
        if (requested is not null && requested != preview.Id)
            throw new AgentException("match_preview", "指定的匹配预览已失效。");
        return preview;
    }

    private object AgentMatchState() => new
    {
        preview = _agentMatchPreview?.Id,
        matches = ViewModel.Matches.Select(AgentMatchSummary).ToArray(),
        status = ViewModel.Status
    };

    private static object AgentMatchSummary(BatchMatch match) => new
    {
        track = match.Path, match.Path, match.SourceVersion, match.Query, match.Candidate, match.Score, match.Selected, match.AutoSelect,
        match.Alternatives, reviewed = match.HasReviewedLyrics || match.Reviewed is not null
    };

    private BatchMatch ResolveAgentMatch(AgentMatchPreview preview, JsonObject args)
    {
        string? path = ReviewPath(args);
        if (path is not null)
        {
            var match = preview.Matches.FirstOrDefault(item => AgentReviewSamePath(path, item.Path));
            if (match is not null) return match;
            if (int.TryParse(path, out int index) && index >= 0 && index < preview.Matches.Length) return preview.Matches[index];
            throw new AgentException("match_track", "指定的歌曲不在匹配预览中。");
        }
        if (_agentFocusedMatch is { } focused && preview.Matches.Contains(focused)) return focused;
        if (preview.Matches.Length == 1) return preview.Matches[0];
        throw new AgentException("argument", "请指定 track 或 path。");
    }

    private static BatchAlternative ResolveMatchAlternative(BatchMatch match, JsonObject args)
    {
        var (id, provider) = ReviewCandidateIdentity(args);
        if (id is not null)
        {
            var choices = match.Alternatives.Where(item => item.Candidate.Id == id && (provider is null || item.Candidate.Provider == provider)).ToArray();
            if (choices.Length == 1) return choices[0];
            if (choices.Length > 1) throw new AgentException("match_candidate", "候选标识重复，请同时指定 provider。");
            if (match.Candidate is { } current && current.Id == id && (provider is null || current.Provider == provider))
                return new BatchAlternative { Candidate = current, Score = match.Score };
        }
        if (ReviewNumber<int>(args, "index") is int index && index >= 0 && index < match.Alternatives.Count) return match.Alternatives[index];
        throw new AgentException("match_candidate", "请指定有效的候选标识或候选序号。");
    }

    private async Task<object> OpenAgentMatchReviewAsync(JsonObject args, CancellationToken token)
    {
        if (args["candidate"] is not JsonObject candidate)
            return await OpenAgentMatchReviewAsync(RequireAgentMatchPreview(args), args, token);
        var previous = _agentMatchPreview;
        var previousMatches = ViewModel.Matches.ToArray();
        var previousFocus = _agentFocusedMatch;
        try
        {
            var supplied = await CreateAgentCandidatePreviewAsync(candidate, args, token);
            return await OpenAgentMatchReviewAsync(supplied, args, token);
        }
        catch
        {
            if (_agentMatchPreview != previous)
            {
                if (_matchReviewWindow is { } window && !previousMatches.Contains(window.AgentReviewSession.Match)) window.AgentReviewClose();
                ViewModel.Matches.Clear();
                foreach (var match in previousMatches) ViewModel.Matches.Add(match);
                _agentMatchPreview = previous;
                _agentFocusedMatch = previousFocus;
                RefreshAgentReviewSurface();
            }
            throw;
        }
    }

    private async Task<object> OpenAgentMatchReviewAsync(AgentMatchPreview preview, JsonObject args, CancellationToken token)
    {
        var match = ResolveAgentMatch(preview, args);
        if (!match.CanApply) throw new AgentException("match_candidate", "所选歌曲没有可复核的候选资料。");
        if (_matchReviewWindow is { } current)
        {
            if (current.AgentReviewSession.Match == match && current.AgentReviewSession.IsCurrent())
            {
                current.Activate();
                return AgentOpenReviewResult(current, preview);
            }
            CloseAgentMatchReview(current, ReviewText(args, "draft") ?? "preserve");
        }
        _agentFocusedMatch = match;
        await EnsureAgentReviewSurfaceAsync("match");
        var options = AgentApplicationOptions(preview.Options, args);
        bool combine = ReviewBool(args, "combine_sources") ?? preview.CombineSources;
        var window = await OpenMatchReviewAsync(match, options, combine, preview.UseSuppliedLyrics);
        CheckAgentReviewResult(token);
        if (window is null) throw new AgentException("review_open", "无法为所选歌曲打开逐曲复核。");
        if (_agentReviewDrafts.TryGetValue(match, out var draft) && draft.MatchRevision == match.ReviewRevision
            && draft.Options == window.AgentReviewSession.OptionsSnapshot && draft.CombineSources == combine)
        {
            await window.AgentReviewEditAsync(draft.Text, token);
            _agentReviewDrafts.Remove(match);
        }
        window.RefreshAgentReviewControls();
        return AgentOpenReviewResult(window, preview);
    }

    private async Task<AgentMatchPreview> CreateAgentCandidatePreviewAsync(JsonObject supplied, JsonObject args, CancellationToken token)
    {
        if (ReviewText(args, "preview") is not null) throw new AgentException("argument", "请指定现有预览或提供新候选。");
        string path = ReviewPath(args) ?? throw new AgentException("argument", "提供候选时请指定音频路径。");
        var match = new BatchMatch { Candidate = ReadSuppliedReviewCandidate(supplied), Selected = true, Path = path };
        match.Query = match.Candidate.Title;
        if (args["alternatives"] is JsonArray alternatives)
            foreach (var entry in alternatives)
            {
                if (entry is not JsonObject row) throw new AgentException("argument", "备选候选必须是 JSON 对象。");
                match.Alternatives.Add(new BatchAlternative
                {
                    Candidate = ReadSuppliedReviewCandidate(row["candidate"] as JsonObject ?? row),
                    Score = ReviewNumber<double>(row, "score") ?? 0
                });
            }
        var options = AgentApplicationOptions(ViewModel.AutoMatchOptions, args);
        bool combine = ReviewBool(args, "combine_sources") ?? options.CombineSources;
        if (_agentMatchPreview is { UseSuppliedLyrics: true, Matches: [var previousMatch] } previous &&
            AgentReviewSamePath(previousMatch.Path, path) && ViewModel.Matches.SequenceEqual(previous.Matches) &&
            previous.CombineSources == combine && JsonNode.DeepEquals(previous.Options.ToSettings(), options.ToSettings()) &&
            JsonNode.DeepEquals(JsonSerializer.SerializeToNode(previousMatch.Candidate), JsonSerializer.SerializeToNode(match.Candidate)) &&
            JsonNode.DeepEquals(JsonSerializer.SerializeToNode(previousMatch.Alternatives), JsonSerializer.SerializeToNode(match.Alternatives)))
            return previous;
        await SelectAgentReviewPathsAsync([path], args, token);
        token.ThrowIfCancellationRequested();
        match.Path = ViewModel.Selection.Single().Path;
        if (_matchReviewWindow is { } current) CloseAgentMatchReview(current, ReviewText(args, "draft") ?? "preserve");
        ViewModel.Matches.Clear();
        ViewModel.Matches.Add(match);
        _agentFocusedMatch = match;
        ViewModel.Status = "已将指定候选加入逐曲复核。";
        return _agentMatchPreview = new(Guid.NewGuid().ToString("N"), [match], options, combine, UseSuppliedLyrics: true);
    }

    private static SearchResult ReadSuppliedReviewCandidate(JsonObject node)
    {
        var candidate = node.Deserialize<SearchResult>(CoreClient.JsonOptions);
        if (candidate is null || string.IsNullOrWhiteSpace(candidate.Id) || string.IsNullOrWhiteSpace(candidate.Provider) || string.IsNullOrWhiteSpace(candidate.Title))
            throw new AgentException("match_candidate", "候选需包含 provider、id 和 title。");
        candidate.Artists ??= [];
        candidate.Album ??= "";
        candidate.Warnings ??= [];
        return candidate;
    }

    private static JsonObject AgentOpenReviewResult(MatchReviewWindow window, AgentMatchPreview preview)
    {
        var result = JsonSerializer.SerializeToNode(window.AgentReviewState(), CoreClient.JsonOptions)!.AsObject();
        result["preview"] = preview.Id;
        result["track"] = window.AgentReviewSession.LocalPath;
        return result;
    }

    private object CloseAgentMatchReview(MatchReviewWindow window, string draft)
    {
        if (draft is not ("preserve" or "discard"))
            throw new AgentException("argument", "关闭复核时 draft 必须为 preserve 或 discard。请使用 review stage 暂存。");
        var session = window.AgentReviewSession;
        bool preserved = session.Dirty && draft == "preserve";
        if (preserved)
            _agentReviewDrafts[session.Match] = new(session.MatchRevision, session.OptionsSnapshot, session.CombineSources, session.CurrentLyrics);
        else if (draft == "discard")
            _agentReviewDrafts.Remove(session.Match);
        window.AgentReviewClose();
        _agentReviewSurface?.Activate();
        return new { path = session.LocalPath, closed = true, preserved, written = false };
    }

    private MatchReviewWindow RequireAgentReviewWindow(JsonObject args)
    {
        var window = _matchReviewWindow ?? throw new AgentException("review_open", "请先打开一首歌曲的逐曲复核。");
        if (ReviewText(args, "preview") is not null) RequireAgentMatchPreview(args);
        if (ReviewPath(args) is { } path && !AgentReviewSamePath(window.AgentReviewSession.LocalPath, path))
            throw new AgentException("review_track", "当前打开的逐曲复核属于另一首歌曲。");
        return window;
    }

    private static MatchReviewSource ResolveReviewSource(MatchReviewSession session, JsonObject args)
    {
        var (id, provider) = ReviewCandidateIdentity(args);
        id ??= ReviewText(args, "source");
        if (ReviewBool(args, "local") == true || id == "local") return session.Sources.First(item => item.IsLocal);
        if (id is not null)
        {
            var choices = session.Sources.Where(item => item.Candidate?.Id == id && (provider is null || item.Candidate?.Provider == provider)).ToArray();
            if (choices.Length == 1) return choices[0];
            if (choices.Length > 1) throw new AgentException("review_source", "候选标识重复，请同时指定 provider。");
        }
        if (ReviewNumber<int>(args, "index") is int index && index >= 0 && index < session.Sources.Count) return session.Sources[index];
        throw new AgentException("review_source", "请指定有效的对照来源标识或序号。");
    }

    private SearchResult ResolveOnlineCandidate(JsonObject args)
    {
        if (args["candidate"] is JsonObject candidate)
            return candidate.Deserialize<SearchResult>(CoreClient.JsonOptions) ?? throw new AgentException("argument", "候选资料格式不正确。");
        if ((ReviewText(args, "candidate") ?? ReviewText(args, "id")) is { } id)
        {
            string? provider = ReviewText(args, "provider");
            var choices = ViewModel.SearchResults.Where(item => item.Id == id && (provider is null || item.Provider == provider)).ToArray();
            if (choices.Length == 1) return choices[0];
            if (choices.Length > 1) throw new AgentException("online_candidate", "候选标识重复，请同时指定 provider。");
            throw new AgentException("online_candidate", "搜索结果中没有指定的候选资料。");
        }
        if (ReviewNumber<int>(args, "index") is int index && index >= 0 && index < ViewModel.SearchResults.Count) return ViewModel.SearchResults[index];
        throw new AgentException("online_candidate", "请提供候选资料、候选标识或搜索结果序号。");
    }

    private static OnlineApplicationOptions AgentApplicationOptions(OnlineApplicationOptions defaults, JsonObject args)
    {
        var settings = defaults.ToSettings();
        foreach (string property in new[] { "lyric_translation_mode", "network_concurrency", "skip_instrumental_lyrics" })
            if (args[property] is { } value) settings[property] = value.DeepClone();
        if (args["network_concurrency"] is not null && ReviewNumber<int>(args, "network_concurrency") is not (>= 1 and <= 12))
            throw new AgentException("online_options", "网络并发数必须为 1–12。");
        if (args["lyric_translation_mode"] is not null && (ReviewText(args, "lyric_translation_mode") is not string translation || !OnlineApplicationOptions.LyricModes.Contains(translation)))
            throw new AgentException("online_options", "未知的歌词翻译合并方式。");
        if (args["lyric_cleanup"] is { } suppliedCleanup)
        {
            if (suppliedCleanup is not JsonObject cleanup)
                throw new AgentException("online_options", "歌词清理选项必须是对象。");
            if (cleanup["translation_script"] is not null
                && (ReviewText(cleanup, "translation_script") is not string script || !OnlineApplicationOptions.TranslationScripts.Contains(script)))
                throw new AgentException("online_options", "未知的译文简繁转换选项。");
            foreach (string key in new[] { "normalize_timestamps", "remove_timestamps", "remove_blank_lines", "remove_headers" })
                if (cleanup[key] is not null && ReviewBool(cleanup, key) is null)
                    throw new AgentException("online_options", L10n.F("歌词清理选项 {0} 必须是布尔值。", key));
            foreach (var (name, value) in cleanup) settings["lyric_cleanup"]![name] = value?.DeepClone();
        }
        if (args["field_options"] is JsonObject supplied)
        {
            var normalized = new JsonObject();
            foreach (var (key, value) in supplied)
            {
                var field = defaults.Fields.FirstOrDefault(field => field.Key == key);
                if (field is null || value is not JsonObject row) throw new AgentException("online_options", L10n.F("未知或无效的在线应用字段：{0}。", key));
                string mode = ReviewText(row, "write_mode") ?? "tag";
                if (mode != "tag" && (!field.SupportsFile || mode is not ("file" or "both")))
                    throw new AgentException("online_options", L10n.F("字段 {0} 不支持写入方式 {1}。", key, mode));
                normalized[key] = new JsonObject { ["enabled"] = ReviewBool(row, "enabled") ?? true,
                    ["write_mode"] = mode, ["overwrite"] = ReviewBool(row, "overwrite") ?? false };
            }
            settings["field_options"] = normalized;
        }
        var options = new OnlineApplicationOptions();
        options.Load(settings);
        if (args["field_options"] is null && (args["overwrite"] is not null || args["include_lyrics"] is not null || args["include_cover"] is not null))
        {
            bool overwrite = ReviewBool(args, "overwrite") ?? false;
            foreach (var field in options.Fields)
            {
                field.Overwrite = overwrite;
                field.WriteMode = "tag";
                field.Enabled = field.Key switch
                {
                    "LYRICS" => ReviewBool(args, "include_lyrics") ?? true,
                    "COVER" => ReviewBool(args, "include_cover") ?? true,
                    _ => true
                };
            }
        }
        return options;
    }

    private static (string? Id, string? Provider) ReviewCandidateIdentity(JsonObject args) => args["candidate"] is JsonObject candidate
        ? (ReviewText(candidate, "id"), ReviewText(args, "provider") ?? ReviewText(candidate, "provider"))
        : (ReviewText(args, "candidate") ?? ReviewText(args, "id"), ReviewText(args, "provider"));

    private static string? ReviewText(JsonObject args, string key) => args[key] is JsonValue value && value.TryGetValue<string>(out var text) ? text : null;
    private static string? ReviewPath(JsonObject args) => ReviewText(args, "path") ?? ReviewText(args, "track");
    private static bool? ReviewBool(JsonObject args, string key) => args[key] is JsonValue value && value.TryGetValue<bool>(out var parsed) ? parsed : null;
    private static T? ReviewNumber<T>(JsonObject args, string key) where T : struct => args[key] is JsonValue value && value.TryGetValue<T>(out var parsed) ? parsed : null;
    private static string[]? ReviewStrings(JsonObject args, string key) => args[key]?.Deserialize<string[]>();
    private static int[]? ReviewIndices(JsonObject args) => (args["indices"] ?? args["selected_indices"])?.Deserialize<int[]>();

    private static bool AgentReviewSamePath(string left, string right) =>
        string.Equals(MainViewModel.AgentPath(left), MainViewModel.AgentPath(right), StringComparison.OrdinalIgnoreCase);

    private void CheckAgentReviewResult(CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        if (ViewModel.HasError) throw new AgentException("desktop_action", ViewModel.Error);
    }

    private JsonElement RequireAgentPayload(JsonElement? result, CancellationToken token)
    {
        CheckAgentReviewResult(token);
        return result ?? throw new AgentException("desktop_action", ViewModel.Status);
    }

    private async Task EnsureAgentReviewSurfaceAsync(string kind)
    {
        if (_agentReviewSurface is not null && _agentReviewSurfaceKind == kind)
        {
            _agentPreviewDetails?.Children.Clear();
            RefreshAgentReviewSurface();
            if (_matchReviewWindow is null) _agentReviewSurface.Activate();
            return;
        }
        CloseAgentReviewSurface();
        switch (kind)
        {
            case "search": await ShowSearchSurfaceAsync(null, agent: true); break;
            case "match": await ShowMatchSurfaceAsync(agent: true); break;
            case "compose": await ShowSourceCompositionAsync(null, agent: true); break;
        }
    }

    private StackPanel? _agentPreviewDetails;

    private void ShowAgentOnlinePreview(JsonElement result, JsonObject args)
    {
        if (_agentPreviewDetails is not { } panel) return;
        panel.Children.Clear();
        IEnumerable<SearchResult> records = ViewModel.SearchResults;
        if (args["candidate"] is JsonObject candidate)
            records = records.Prepend(new SearchResult
            {
                Provider = ReviewText(candidate, "provider") ?? "", Id = ReviewText(candidate, "id") ?? "",
                Url = ReviewText(candidate, "url")
            });
        if (result.TryGetProperty("selected", out var selected) && selected.ValueKind == JsonValueKind.Array)
        {
            // Avoid a second copy of every candidate's full lyric text.
            static string? Read(JsonElement item, string key) =>
                item.TryGetProperty(key, out var value) && value.ValueKind == JsonValueKind.String ? value.GetString() : null;
            records = selected.EnumerateArray().Where(item => item.ValueKind == JsonValueKind.Object)
                .Select(item => new SearchResult
                {
                    Provider = Read(item, "provider") ?? "", Id = Read(item, "id") ?? "", Url = Read(item, "url")
                }).ToArray();
        }

        result.TryGetProperty("field_sources", out var sources);
        var shown = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        void AddText(string text) => panel.Children.Add(new TextBlock
            { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true });
        void AddSource(string field)
        {
            if (!shown.Add(field)) return;
            var credit = sources.ValueKind == JsonValueKind.Object && sources.TryGetProperty(field, out var source)
                ? FieldCredit.ForField(source, records, field == "COVER") : FieldCredit.Unknown;
            var line = new TextBlock { TextWrapping = TextWrapping.Wrap, FontSize = 12 };
            FieldCreditView.Set(line, credit, field);
            panel.Children.Add(line);
        }
        if (result.TryGetProperty("updates", out var updates) && updates.ValueKind == JsonValueKind.Object)
        {
            foreach (var field in updates.EnumerateObject())
            {
                if (field.Value.ValueKind != JsonValueKind.Array) continue;
                AddSource(field.Name);
                AddText(string.Join(" / ", field.Value.EnumerateArray().Select(value => value.ToString())));
            }
        }
        if (result.TryGetProperty("pictures", out var pictures) && pictures.ValueKind == JsonValueKind.Array && pictures.GetArrayLength() > 0)
        {
            AddSource("COVER");
            AddText(L10n.F("{0} 张封面", pictures.GetArrayLength()));
        }
        if (result.TryGetProperty("exports", out var exports) && exports.ValueKind == JsonValueKind.Array && exports.GetArrayLength() > 0)
        {
            foreach (var output in exports.EnumerateArray())
                if (output.TryGetProperty("field", out var key) && key.GetString() is { } field) AddSource(field);
            AddText(L10n.F("准备输出 {0} 个旁挂文件。", exports.GetArrayLength()));
        }
        if (shown.Count == 0) AddText(L10n.T("预览没有可写入的字段。"));
        if (result.TryGetProperty("warnings", out var warnings) && warnings.ValueKind == JsonValueKind.Array)
            foreach (var warning in warnings.EnumerateArray()) AddText(L10n.Message(warning.ToString()));
    }

    private void ShowAgentReviewSurface(string kind, string title, UIElement body, Action refresh)
    {
        var window = new Window { Title = $"AI · {title}" };
        var stack = new StackPanel { Spacing = 9, Padding = new Thickness(16) };
        var stop = new Button { Content = L10n.T("停止 AI") };
        var status = new TextBlock { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
        var progress = new ProgressRing { Width = 20, Height = 20 };
        var header = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 12 };
        header.Children.Add(stop);
        header.Children.Add(progress);
        stack.Children.Add(header);
        stack.Children.Add(status);
        stack.Children.Add(body);
        _agentPreviewDetails = new StackPanel { Spacing = 4 };
        stack.Children.Add(_agentPreviewDetails);
        window.Content = new ScrollViewer { Content = stack, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        var handle = WinRT.Interop.WindowNative.GetWindowHandle(window);
        var appWindow = AppWindow.GetFromWindowId(Win32Interop.GetWindowIdFromWindow(handle));
        Brand.ApplyWindowIcon(appWindow);
        var area = DisplayArea.GetFromWindowId(appWindow.Id, DisplayAreaFallback.Primary).WorkArea;
        appWindow.Resize(new Windows.Graphics.SizeInt32(Math.Min(760, area.Width), Math.Min(740, area.Height)));
        _agentReviewSurface = window;
        _agentReviewSurfaceKind = kind;
        _refreshAgentReviewSurface = () =>
        {
            status.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            progress.IsActive = ViewModel.IsBusy;
            stop.IsEnabled = IsAgentActive;
            refresh();
        };
        void OnViewChanged(object? sender, PropertyChangedEventArgs e) => RefreshAgentReviewSurface();
        ViewModel.PropertyChanged += OnViewChanged;
        stop.Click += (_, _) => StopAgentTask();
        window.Closed += (_, _) =>
        {
            ViewModel.PropertyChanged -= OnViewChanged;
            if (!ReferenceEquals(window, _agentReviewSurface)) return;
            _agentReviewSurface = null;
            _agentReviewSurfaceKind = null;
            _refreshAgentReviewSurface = null;
            _agentPreviewDetails = null;
            if (IsAgentActive) StopAgentTask();
        };
        RefreshAgentReviewSurface();
        window.Activate();
    }

    private void RefreshAgentReviewSurface() => _refreshAgentReviewSurface?.Invoke();

    private void CloseAgentReviewSurface()
    {
        if (_agentReviewSurface is not { } window) return;
        _agentReviewSurface = null;
        _agentReviewSurfaceKind = null;
        _refreshAgentReviewSurface = null;
        _agentPreviewDetails = null;
        window.Close();
    }

    private async Task ShowManualAgentReviewDialogAsync(ContentDialog dialog)
    {
        _manualAgentReviewDialog = dialog;
        _manualAgentReviewEnabled = null;
        UpdateManualAgentReviewInput();
        try { await dialog.ShowAsync(); }
        finally
        {
            _releaseManualDialog?.Invoke();
            _manualAgentReviewDialog = null;
            _manualAgentReviewEnabled = null;
        }
    }

    private void UpdateManualAgentReviewInput()
    {
        if (!IsAgentActive)
        {
            _releaseManualDialog?.Invoke();
            return;
        }
        if (_releaseManualDialog is not null) return;
        var dialog = _manualAgentReviewDialog ?? Microsoft.UI.Xaml.Media.VisualTreeHelper
            .GetOpenPopupsForXamlRoot(Root.XamlRoot)
            .Select(p => p.Child as ContentDialog).OfType<ContentDialog>().FirstOrDefault();
        if (dialog is null) return;

        // An existing modal dialog covers the main cancel button. Keep a
        // functioning stop action on that dialog while the agent owns it.
        _manualAgentReviewEnabled = dialog.IsEnabled;
        var content = dialog.Content as UIElement;
        bool interactive = content?.IsHitTestVisible ?? false;
        bool primary = dialog.IsPrimaryButtonEnabled, secondary = dialog.IsSecondaryButtonEnabled;
        string close = dialog.CloseButtonText;
        dialog.CloseButtonText = L10n.T("取消任务");
        if (content is not null) content.IsHitTestVisible = false;
        dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = false;
        void Stop(ContentDialog sender, ContentDialogClosingEventArgs e)
        {
            e.Cancel = true;
            StopAgentTask();
        }
        dialog.Closing += Stop;
        _releaseManualDialog = () =>
        {
            dialog.Closing -= Stop;
            dialog.CloseButtonText = close;
            if (content is not null) content.IsHitTestVisible = interactive;
            dialog.IsPrimaryButtonEnabled = primary;
            dialog.IsSecondaryButtonEnabled = secondary;
            dialog.IsEnabled = _manualAgentReviewEnabled ?? true;
            _manualAgentReviewEnabled = null;
            _releaseManualDialog = null;
        };
    }

    private void CloseAgentReview()
    {
        CloseAgentReviewSurface();
        RefreshAgentReviewControls();
    }

    private void RefreshAgentReviewControls()
    {
        UpdateManualAgentReviewInput();
        _matchReviewWindow?.RefreshAgentReviewControls();
        RefreshAgentReviewSurface();
    }
}
