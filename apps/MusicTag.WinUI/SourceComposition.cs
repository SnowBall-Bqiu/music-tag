using System.Collections.ObjectModel;
using System.Text.Json;
using System.Text.Json.Nodes;
using System.Text.Json.Serialization;
using CommunityToolkit.Mvvm.ComponentModel;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    public Dictionary<string, string[]> SourceFieldPriority { get; set; } = [];
    public ObservableCollection<SourceMergeRow> SourceMergeRows { get; } = [];
    public ObservableCollection<SourceCandidate> SourceMergeCandidates { get; } = [];
    private SourceMergeResponse? _sourceMergePreview;
    private string? _sourceMergePath;
    private int _sourceMergeSelectionVersion;
    private bool _sourceMergeFillEmpty;

    public string[] FieldPriority(string field) => SourceFieldPriority.TryGetValue(field, out var values) ? values : EnabledProviders();

    public Task PreviewSourceMergeAsync(string query, string mode, SearchResult[]? selected, bool includeLyrics, bool includeCover) =>
        PreviewSourceMergeAsync(query, mode, selected, includeLyrics, includeCover, null);

    internal async Task<JsonElement?> PreviewSourceMergeAsync(string query, string mode, SearchResult[]? selected,
        bool includeLyrics, bool includeCover, JsonObject? request)
    {
        JsonElement? payload = null;
        await RunAsync("正在按字段优先级组合资料…", async () =>
        {
            SourceMergeRows.Clear(); _sourceMergePreview = null;
            if (!SingleSelection) throw new InvalidOperationException("请选择一首本地音乐以预览多来源组合。");
            if (mode is not ("fill_empty" or "overwrite")) throw new ArgumentException("Unknown source merge mode", nameof(mode));
            string path = _selection[0].Path;
            int selectionVersion = _selectionVersion;
            var editor = await EditorValuesAsync();
            var existing = new Dictionary<string, string[]>(_selection[0].Tags, StringComparer.OrdinalIgnoreCase);
            foreach (var field in Fields.Append(LyricField))
            {
                if (field.Mode == 2) existing.Remove(field.Key);
                else if (field.Mode == 1) existing[field.Key] = editor[field.Key];
            }
            var requestedProviders = request?["providers"]?.Deserialize<string[]>(CoreClient.JsonOptions);
            var requestedPriority = request?["priority"]?.Deserialize<Dictionary<string, string[]>>(CoreClient.JsonOptions);
            payload = await _core.ExecuteAsync("source_merge_preview", new
            {
                query, mode, selected = selected ?? [],
                existing = request?["existing"]?.Deserialize<Dictionary<string, string[]>>(CoreClient.JsonOptions) ?? existing,
                has_cover = request?["has_cover"]?.GetValue<bool>() ?? (Pictures.Count > 0),
                providers = requestedProviders ?? EnabledProviders(), priority = requestedPriority ?? SourceFieldPriority,
                include_lyrics = includeLyrics, include_cover = includeCover,
                expand_selected = request?["expand_selected"]?.GetValue<bool>() ?? false,
                lyric_translation_mode = request?["lyric_translation_mode"]?.GetValue<string>(),
                lyric_cleanup = request?["lyric_cleanup"]
            });
            var result = payload.Value.Deserialize<SourceMergeResponse>(CoreClient.JsonOptions) ?? new SourceMergeResponse();
            if (result.Cancelled || _cancelRequested) { Status = "组合预览已取消，编辑内容保持不变。"; return; }
            if (selectionVersion != _selectionVersion || !SingleSelection || !_selection[0].Path.Equals(path, StringComparison.OrdinalIgnoreCase))
            {
                Status = "所选文件已变化，请重新生成组合预览。"; return;
            }
            _sourceMergePreview = result;
            _sourceMergeFillEmpty = mode == "fill_empty";
            _sourceMergePath = path; _sourceMergeSelectionVersion = selectionVersion;
            foreach (var pair in result.Updates)
            {
                result.FieldSources.TryGetValue(pair.Key, out var source);
                SourceMergeRows.Add(new SourceMergeRow { Key = pair.Key, Values = pair.Value, Source = source, Selected = true });
            }
            if (result.Pictures is { Count: > 0 })
            {
                result.FieldSources.TryGetValue("COVER", out var source);
                SourceMergeRows.Add(new SourceMergeRow { Key = "COVER", Values = [L10n.F("{0} 张封面", result.Pictures.Count)], Source = source, Selected = true });
            }
            SourceMergeCandidates.Clear();
            var chosen = result.Selected.Select(item => (item.Provider, item.Id)).ToHashSet();
            foreach (var candidate in result.Candidates) { candidate.Selected = chosen.Contains((candidate.Candidate.Provider, candidate.Candidate.Id)); SourceMergeCandidates.Add(candidate); }
            OperationDetails.Clear(); foreach (var warning in result.Warnings) OperationDetails.Add(L10n.Message(warning));
            if (SourceMergeRows.Count > 0) SetStatus("组合预览包含 {0} 个字段，请核对来源和值后填入编辑区。", SourceMergeRows.Count);
            else Status = "没有可自动填入的字段。可人工勾选候选后重新组合；空值会保留。";
        });
        return payload;
    }

    public async Task ApplySourceMergeAsync()
    {
        if (_sourceMergePreview is null || !SingleSelection) return;
        if (_sourceMergeSelectionVersion != _selectionVersion || !_selection[0].Path.Equals(_sourceMergePath, StringComparison.OrdinalIgnoreCase))
        {
            Error = "所选文件已变化，请重新生成组合预览。"; return;
        }
        if (!SourceMergeRows.Any(row => row.Selected)) { Error = "请勾选需要填入的字段。"; return; }
        foreach (var row in SourceMergeRows.Where(row => row.Selected && row.Key != "COVER"))
        {
            var field = Fields.Append(LyricField).FirstOrDefault(f => f.Key == row.Key);
            if (field is null || row.Values.Length == 0 || row.Values.All(string.IsNullOrWhiteSpace)) continue;
            field.SetValues(row.Values);
            // Keep the preview's policy through Save, which rereads the file.
            // Set the guard after editor events so explicit later edits still clear it.
            if (_sourceMergeFillEmpty) _fillEmptyFields.Add(field.Key); else _fillEmptyFields.Remove(field.Key);
        }
        if (SourceMergeRows.Any(row => row.Key == "COVER" && row.Selected) && _sourceMergePreview.Pictures is { Count: > 0 } pictures)
        {
            StageFrontPictures(pictures);
            _fillEmptyCover = _sourceMergeFillEmpty;
            await PreviewCoverAsync(pictures[0]);
        }
        OnPropertyChanged(nameof(Lyrics)); OnPropertyChanged(nameof(LyricsMode));
        Status = "多来源资料已填入编辑区，检查后保存。";
    }
}

public sealed class SourceMergeResponse
{
    public Dictionary<string, string[]> Updates { get; set; } = [];
    public Dictionary<string, SourceFieldOrigin> FieldSources { get; set; } = [];
    public List<Picture>? Pictures { get; set; }
    public string? CoverUrl { get; set; }
    public List<string> Warnings { get; set; } = [];
    public List<SourceCandidate> Candidates { get; set; } = [];
    public List<SearchResult> Selected { get; set; } = [];
    public bool Cancelled { get; set; }
}
public sealed class SourceFieldOrigin
{
    public string Provider { get; set; } = "";
    public string Id { get; set; } = "";
    public string Title { get; set; } = "";
}
public sealed class SourceMergeRow : ObservableObject
{
    public string Key { get; set; } = "";
    public string[] Values { get; set; } = [];
    public SourceFieldOrigin? Source { get; set; }
    private bool _selected;
    public bool Selected { get => _selected; set => SetProperty(ref _selected, value); }
    public string Label => L10n.T(Key switch { "TITLE" => "标题", "ARTIST" => "艺术家", "ALBUM" => "专辑", "DATE" => "年份 / 日期", "TRACKNUMBER" => "音轨", "DISCNUMBER" => "碟号", "GENRE" => "流派", "COMMENT" => "备注", "LYRICS" => "歌词", "COVER" => "封面", _ => Key });
    public string Display => string.Join(Key == "LYRICS" ? Environment.NewLine : "; ", Values);
    public string SourceDisplay => Source is null ? "" : $"{Source.Provider} · {Source.Title} · {Source.Id}";
}
public sealed class SourceCandidate : ObservableObject
{
    public SearchResult Candidate { get; set; } = new();
    public double Score { get; set; }
    public bool Accepted { get; set; }
    public string Reason { get; set; } = "";
    public string ReasonCode { get; set; } = "";
    private bool _selected;
    public bool Selected { get => _selected; set => SetProperty(ref _selected, value); }
    [JsonIgnore] public string Display => $"{Candidate.Title} · {Candidate.Subtitle}";
    [JsonIgnore] public string ScoreDisplay => L10n.F("匹配度 {0:P0} · {1}", Score, L10n.T(ReasonCode switch
    {
        "missing_identity" => "缺少可核对的曲名/艺术家，请人工选定候选。",
        "title_artist_mismatch" => "曲名或艺术家未能严格一致，请人工核对。",
        "provider_duplicate" => "同来源已人工选择其他记录，未采用此候选。",
        "identity_mismatch" => "曲名、艺术家或版本标识不一致，已隔离，不能与主候选组合。",
        "release_ambiguous" => "歌曲身份一致，发行版本不明确：仅允许标题/艺术家/歌词，专辑资料不混用。",
        "verified_release" => "曲名与艺术家一致，发行版本可核对。", _ => L10n.Message(Reason)
    }));
}
