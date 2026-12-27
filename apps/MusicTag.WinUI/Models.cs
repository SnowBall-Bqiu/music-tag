using System.Text.Json;
using System.Text.Json.Serialization;
using CommunityToolkit.Mvvm.ComponentModel;

namespace MusicTag.WinUI;

internal sealed record DesktopWindowPlacement(int X, int Y, int Width, int Height, bool Maximized)
{
    internal bool HasRestorableSize => Width >= 300 && Height >= 240;

    internal DesktopWindowPlacement? FitToWorkArea(int areaX, int areaY, int areaWidth, int areaHeight)
    {
        if (!HasRestorableSize || areaWidth <= 0 || areaHeight <= 0) return null;
        int width = Math.Min(Width, areaWidth);
        int height = Math.Min(Height, areaHeight);
        int x = (int)Math.Clamp((long)X, areaX, (long)areaX + areaWidth - width);
        int y = (int)Math.Clamp((long)Y, areaY, (long)areaY + areaHeight - height);
        return this with { X = x, Y = y, Width = width, Height = height };
    }
}

internal static class StartupUpdateNotice
{
    internal static async Task<JsonElement> CheckAsync(bool enabled, Func<Task<JsonElement>> checkUpdate)
    {
        if (!enabled) return default;
        try { return await checkUpdate(); }
        catch (Exception error)
        {
            System.Diagnostics.Debug.WriteLine(error);
            return default;
        }
    }

    internal static string? VersionToShow(JsonElement result, string ignoredVersion)
    {
        if (result.ValueKind != JsonValueKind.Object ||
            !result.TryGetProperty("available", out var available) || available.ValueKind != JsonValueKind.True ||
            !result.TryGetProperty("latest_version", out var latest) || latest.ValueKind != JsonValueKind.String)
            return null;

        string? version = latest.GetString()?.Trim();
        return string.IsNullOrEmpty(version) || string.Equals(version.TrimStart('v', 'V'),
            ignoredVersion.Trim().TrimStart('v', 'V'), StringComparison.Ordinal) ? null : version;
    }
}

internal sealed record FileColumnSchema(string Key, string Title, string Property, int Width, string? Tag, string? Join)
{
    internal static readonly FileColumnSchema[] All = Load();
    internal static readonly FileColumnSchema[] Searchable = All.Where(c => c.Tag is not null).ToArray();
    private static FileColumnSchema[] Load()
    {
        using var stream = typeof(FileColumnSchema).Assembly.GetManifestResourceStream("Riffden.Columns.json")
            ?? throw new InvalidOperationException("Missing column definitions");
        return JsonSerializer.Deserialize<FileColumnSchema[]>(stream, new JsonSerializerOptions(JsonSerializerDefaults.Web))!;
    }
}

public sealed class FileRows : ResettableRows<AudioSummary> { }

public class ResettableRows<T> : System.Collections.ObjectModel.ObservableCollection<T>
{
    internal bool ReplaceRows(IReadOnlyList<T> rows)
    {
        if (Count == rows.Count && this.SequenceEqual(rows)) return false;
        CheckReentrancy();
        Items.Clear();
        foreach (var row in rows) Items.Add(row);
        OnPropertyChanged(new System.ComponentModel.PropertyChangedEventArgs(nameof(Count)));
        OnPropertyChanged(new System.ComponentModel.PropertyChangedEventArgs("Item[]"));
        OnCollectionChanged(new System.Collections.Specialized.NotifyCollectionChangedEventArgs(
            System.Collections.Specialized.NotifyCollectionChangedAction.Reset));
        return true;
    }
}

public class AudioSummary
{
    public string Path { get; set; } = "";
    private string _name = "";
    public string Name { get => string.IsNullOrEmpty(_name) ? System.IO.Path.GetFileName(Path) : _name; set => _name = value; }
    public string Format { get; set; } = "";
    public long DurationMs { get; set; }
    public int Bitrate { get; set; }
    public int SampleRate { get; set; }
    public int Channels { get; set; }
    public int BitsPerSample { get; set; }
    public long? FileSizeBytes { get; set; }
    public long? ModifiedUnixSeconds { get; set; }
    public string[] TagFormats { get; set; } = [];
    private string _artistSeparator = "; ";
    private (string Key, string Text)[]? _searchTerms;
    [JsonIgnore] public string ArtistSeparator { get => _artistSeparator; set { if (_artistSeparator != value) { _artistSeparator = value; _searchTerms = null; } } }
    public bool? IsVideo { get; set; }
    public bool HasPicture { get; set; }
    public int? PictureCount { get; set; }
    public string? EditRevision { get; set; }
    public string? SourceVersion { get; set; }
    public Dictionary<string, string[]> Tags { get; set; } = new(StringComparer.OrdinalIgnoreCase);
    public string Title => Tag("TITLE") is { Length: > 0 } title ? title : Name;
    public string Artist => OpenTag("ARTIST", ArtistSeparator);
    public string Album => Tag("ALBUM");
    public string AlbumArtist => OpenTag("ALBUMARTIST", ArtistSeparator);
    public string Year => Tag("DATE");
    public string Track => Tag("TRACKNUMBER");
    public string Disc => Tag("DISCNUMBER");
    public string Genre => Tag("GENRE");
    public string Composer => Tag("COMPOSER");
    public string Lyricist => Tag("LYRICIST");
    public string Comment => Tag("COMMENT");
    public string LyricsText => Tag("LYRICS");
    public string TagFormatsText => string.Join(", ", TagFormats);
    public string PictureText => HasPicture ? L10n.T("有") : "";
    public string BitsText => BitsPerSample > 0 ? BitsPerSample.ToString() : "";
    public string ChannelsText => Channels > 0 ? Channels.ToString() : "";
    public string ModifiedText => ModifiedUnixSeconds is { } seconds
        ? DateTimeOffset.FromUnixTimeSeconds(seconds).ToLocalTime().ToString("g") : "";
    public string Directory => System.IO.Path.GetDirectoryName(Path) ?? "";
    public string BitrateText => Bitrate > 0 ? $"{Bitrate} kbps" : "";
    public string SampleRateText => SampleRate > 0 ? $"{SampleRate:N0} Hz" : "";
    public string Duration => TimeSpan.FromMilliseconds(Math.Max(0, DurationMs)).ToString(DurationMs >= 3600000 ? @"h\:mm\:ss" : @"m\:ss");
    public string Technical => $"{Format.ToUpperInvariant()} · {SampleRate / 1000d:0.#} kHz · {Bitrate} kbps";
    public string Tag(string key) => OpenTag(key, "; ");
    private string[] Values(string key) => Tags.TryGetValue(key, out var values) ? values :
        Tags.Comparer == StringComparer.OrdinalIgnoreCase ? [] : Tags.FirstOrDefault(p => p.Key.Equals(key, StringComparison.OrdinalIgnoreCase)).Value ?? [];
    private string OpenTag(string key, string separator) => string.Join(separator, Values(key));

    private (string, string)[] SearchTerms()
    {
        var terms = new List<(string, string)>(FileColumnSchema.Searchable.Length + 2) { ("path", Path), ("name", Name) };
        foreach (var column in FileColumnSchema.Searchable)
        {
            var values = Values(column.Tag!);
            if (column.Key == "title" && values.All(string.IsNullOrEmpty)) terms.Add(("title", Name));
            else if (values.Length == 1) terms.Add((column.Key, values[0]));
            else if (values.Length > 1)
            {
                terms.Add((column.Key, string.Join("; ", values)));
                if (column.Join == "artist" && ArtistSeparator != "; ") terms.Add((column.Key, string.Join(ArtistSeparator, values)));
            }
        }
        return terms.ToArray();
    }
    internal bool Matches(string field, string query)
    {
        foreach (var (key, text) in _searchTerms ??= SearchTerms())
            if ((field == "any" || field == key) && text.Contains(query, StringComparison.OrdinalIgnoreCase)) return true;
        return false;
    }
}

public sealed class AudioFile : AudioSummary
{
    public List<Picture> Pictures { get; set; } = [];
    public List<string> Warnings { get; set; } = [];
}

public sealed class Picture
{
    public string MimeType { get; set; } = "image/jpeg";
    public int PictureType { get; set; } = 3;
    public string Description { get; set; } = "";
    [JsonConverter(typeof(ByteArrayConverter))]
    public byte[] Data { get; set; } = [];
    [JsonIgnore] public string Display => $"{(string.IsNullOrEmpty(Description) ? L10n.T("封面") : Description)} · #{PictureType} · {MimeType} · {Data.Length / 1024d:0.#} KB";
}

public sealed class SearchResult
{
    public ulong? DurationMs { get; set; }
    public string Provider { get; set; } = "";
    public string Id { get; set; } = "";
    public string Title { get; set; } = "";
    public string[] Artists { get; set; } = [];
    public string Album { get; set; } = "";
    public string? Year { get; set; }
    public string? Track { get; set; }
    public string? Disc { get; set; }
    public string? Genre { get; set; }
    public string? Comment { get; set; }
    public string? CoverUrl { get; set; }
    public string? Lyrics { get; set; }
    public string? Url { get; set; }
    public string? TranslatedLyrics { get; set; }
    public List<string> Warnings { get; set; } = [];
    [JsonIgnore] public string ProviderLabel => SourceAttribution.Label(Provider);
    [JsonIgnore] public Uri? SourcePage => SourceAttribution.Link(Provider, Url);
    [JsonIgnore] public string SourceCredit => SourceAttribution.Credit(Provider);
    [JsonIgnore] public string CoverCredit => SourceAttribution.CoverCredit(Provider);
    [JsonIgnore] public string ArtistAlbum => string.Join(" · ",
        new[] { string.Join(" / ", Artists), Album == Title ? "" : Album }
            .Where(value => !string.IsNullOrWhiteSpace(value)));
    [JsonIgnore] public string Subtitle => string.Join(" · ",
        new[] { ArtistAlbum, SourceCredit }
            .Where(value => !string.IsNullOrWhiteSpace(value)));

    internal static SearchResult? OtherCoverSource(IReadOnlyList<SearchResult> results, int current)
    {
        if (current < 0 || current >= results.Count) return null;
        var selected = results[current];
        for (int step = 1; step < results.Count; step++)
        {
            var next = results[(current + step) % results.Count];
            if (!string.IsNullOrWhiteSpace(next.CoverUrl) && next.CoverUrl != selected.CoverUrl
                && next.Provider != selected.Provider) return next;
        }
        return null;
    }
}

public sealed record SidecarMove(string From, string To, string SourceVersion);

public sealed class RenameItem : ObservableObject
{
    public string From { get; set; } = "";
    public string To { get; set; } = "";
    public string? SourceVersion { get; set; }
    public string? PlanId { get; set; }
    public bool IncludeSidecars { get; set; }
    public string? DestinationRoot { get; set; }
    public List<SidecarMove> Sidecars { get; set; } = [];
    [JsonIgnore] public string SidecarDisplay => string.Join(Environment.NewLine, Sidecars.Select(s => $"{s.From} → {s.To}"));
    private string? _error;
    public string? Error { get => _error is null ? null : L10n.Message(_error); set => _error = value; }
    private bool _selected = true;
    public bool Selected { get => _selected; set => SetProperty(ref _selected, value); }
    [JsonIgnore] public bool CanApply => string.IsNullOrEmpty(Error) && !string.IsNullOrEmpty(SourceVersion) && !string.IsNullOrEmpty(PlanId) && !From.Equals(To, StringComparison.Ordinal);
    [JsonIgnore] public string Display => $"{System.IO.Path.GetFileName(From)}  →  {System.IO.Path.GetFileName(To)}{(string.IsNullOrEmpty(Error) ? "" : "  ⚠ " + Error)}";
}

public sealed class HistoryItem
{
    public long Id { get; set; }
    public bool CanUndo { get; set; }
    public bool HasBackup { get; set; }
    public string? Backup { get; set; }
    public string BackupStatus { get; set; } = "";
    public string OperationState { get; set; } = "";
    [JsonIgnore] public string RestoreState => L10n.T(BackupStatus switch
    {
        "verified" => "已校验，可撤销",
        "older" => "有备份，需先撤销后续保存",
        "missing" => "备份缺失",
        "file_changed" => "文件已改变",
        "backup_changed" => "备份已改变",
        "readonly" => "文件只读",
        "pending" => "待核对",
        "acknowledged" => "已接受外部修改，仅保留备份",
        "imported" => "迁入记录，仅供回填",
        "no_backup" => "无备份",
        _ => "无法撤销"
    });
    public string Path { get; set; } = "";
    public string CreatedAt { get; set; } = "";
    public Dictionary<string, string[]> Tags { get; set; } = [];
    [JsonIgnore] public string ArtistSeparator { get; set; } = "; ";
    public string Tag(string key) => string.Join(key is "ARTIST" or "ALBUMARTIST" ? ArtistSeparator : "; ", Tags.GetValueOrDefault(key) ?? []);
    public Dictionary<string, string[]?>? TagChanges { get; set; }
    [JsonIgnore] public string DisplayTime => DateTimeOffset.TryParse(CreatedAt, out var timestamp)
        ? timestamp.ToLocalTime().ToString("yyyy-MM-dd HH:mm:ss") : CreatedAt;
    [JsonIgnore] public string Display => $"{CreatedAt} · {RestoreState} · {Tag("TITLE")} · {Tag("ARTIST")} · {Tag("ALBUM")} · "
        + L10n.F("年份 {0} · 音轨 {1} · 碟号 {2}", Tag("DATE"), Tag("TRACKNUMBER"), Tag("DISCNUMBER"));

    internal IEnumerable<(string Key, string Before, string After)> Differences(AudioSummary current)
    {
        IEnumerable<string> keys = TagChanges is null
            ? Tags.Keys.Union(current.Tags.Keys, StringComparer.OrdinalIgnoreCase)
            : TagChanges.Keys;
        foreach (string key in keys.Order(StringComparer.OrdinalIgnoreCase))
        {
            var after = TagChanges is null ? current.Tags.GetValueOrDefault(key) : TagChanges[key];
            if ((Tags.GetValueOrDefault(key) ?? []).SequenceEqual(after ?? [])) continue;
            yield return (key, Tag(key), string.Join(key is "ARTIST" or "ALBUMARTIST" ? ArtistSeparator : "; ", after ?? []));
        }
    }
}

public sealed class BatchMatch : ObservableObject
{
    public string? SourceVersion { get; set; }
    public bool? AutoSelect { get; set; }
    public string? Status { get; set; }
    [JsonIgnore] internal JsonElement? Retry { get; set; }
    [JsonIgnore] internal OnlinePreviewResponse? Reviewed { get; set; }
    public string Path { get; set; } = "";
    public string Query { get; set; } = "";
    private SearchResult? _candidate;
    public SearchResult? Candidate { get => _candidate; set { if (SetProperty(ref _candidate, value)) { ClearReview(); OnPropertyChanged(nameof(CanApply)); OnPropertyChanged(nameof(MatchInfo)); } } }
    private string? _reviewedLyrics;
    [JsonIgnore] public string? ReviewedLyrics { get => _reviewedLyrics; internal set { if (SetProperty(ref _reviewedLyrics, value)) { OnPropertyChanged(nameof(HasReviewedLyrics)); OnPropertyChanged(nameof(ScoreInfo)); } } }
    [JsonIgnore] public bool HasReviewedLyrics => ReviewedLyrics is not null;
    [JsonIgnore] internal long ReviewRevision { get; private set; }
    internal void ClearReview() { ReviewRevision++; ReviewedLyrics = null; Reviewed = null; Retry = null; }
    private double _score;
    public double Score { get => _score; set { if (SetProperty(ref _score, value)) OnPropertyChanged(nameof(ScoreInfo)); } }
    public List<BatchAlternative> Alternatives { get; set; } = [];
    private bool _selected;
    public bool Selected { get => _selected; set => SetProperty(ref _selected, value); }
    [JsonIgnore] public bool CanApply => Candidate is not null;
    [JsonIgnore] public string FileName => System.IO.Path.GetFileName(Path);
    [JsonIgnore] public string MatchInfo => Candidate is null ? L10n.T("未找到候选资料") : $"{Candidate.Title} · {Candidate.Subtitle}";
    [JsonIgnore] public string ScoreInfo => string.Format(L10n.T("匹配度 {0:P0} · {1}"), Score, L10n.T(HasReviewedLyrics ? "人工歌词修改已暂存" : (AutoSelect ?? Score >= 0.9) ? "已按高匹配度预选，请复核" : "请人工核对后勾选"));
}

public sealed class BatchAlternative
{
    public SearchResult Candidate { get; set; } = new();
    public double Score { get; set; }
    [JsonIgnore] public string Display => $"{Score:P0} · {Candidate.Title} · {Candidate.Subtitle}";
}

public sealed class TagField : ObservableObject
{
    public string Key { get; }
    private readonly string _label;
    public string Label => L10n.T(_label);
    private string _value = "";
    private int _mode;
    private IReadOnlyList<string> _existingValues = [];
    public IReadOnlyList<string> ExistingValues { get => _existingValues; private set { if (SetProperty(ref _existingValues, value)) OnPropertyChanged(nameof(HasExistingValues)); } }
    public bool HasExistingValues => ExistingValues.Count > 0;
    private string[]? _storedValues = [];
    private readonly Dictionary<string, string[]> _choices = new(StringComparer.Ordinal);
    public string[]? StoredValues => _storedValues?.ToArray();
    public string Value
    {
        get => _value;
        set
        {
            if (_value == value) return;
            _storedValues = null;
            SetProperty(ref _value, value);
            Mode = 1;
        }
    }
    private string DisplayValues(string[] values)
    {
        if (Key == "LYRICS") return string.Join(Environment.NewLine, values);
        if (Key is "ARTIST" or "ALBUMARTIST" or "GENRE" or "COMPOSER" or "LYRICIST" or "CONDUCTOR" or "PERFORMER")
            return string.Join("; ", values.Select(value => value.Replace("\\", "\\\\").Replace(";", "\\;")));
        return string.Join("; ", values);
    }
    public void SetValues(string[] values, int mode = 1)
    {
        _storedValues = [.. values];
        SetProperty(ref _value, DisplayValues(values), nameof(Value));
        Mode = mode;
    }
    public void LoadArrays(IEnumerable<string[]> choices)
    {
        _choices.Clear();
        foreach (var values in choices)
        {
            string name = DisplayValues(values);
            if (_choices.TryGetValue(name, out var same) && !same.SequenceEqual(values))
                name += "  " + JsonSerializer.Serialize(values);
            _choices.TryAdd(name, values);
        }
        SetValues(_choices.Count == 1 ? _choices.Values.First() : [], 0);
        ExistingValues = _choices.Count > 1 ? _choices.Keys.Where(k => k.Length > 0).ToArray() : [];
    }
    public void Choose(string text) => SetValues(_choices.GetValueOrDefault(text) ?? [text]);
    // 0 preserves each file's own value, 1 writes a value, 2 explicitly removes the field.
    public int Mode { get => _mode; set => SetProperty(ref _mode, value); }
    public TagField(string key, string label) { Key = key; _label = label; }
    public void RefreshLanguage() => OnPropertyChanged(nameof(Label));
    public void Load(string value, IReadOnlyList<string>? existingValues = null)
    {
        _choices.Clear();
        SetValues(value.Length == 0 ? [] : [value], 0);
        ExistingValues = existingValues ?? [];
    }
}

public sealed record TagFieldPair(TagField Left, TagField Right);

public sealed class TagChangePreview : ObservableObject
{
    public string Path { get; set; } = "";
    public Dictionary<string, string[]> Updates { get; set; } = [];
    public string? SourceVersion { get; set; }
    private string? _error;
    public string? Error { get => _error is null ? null : L10n.Message(_error); set => _error = value; }
    private bool _selected;
    public bool Selected { get => _selected; set => SetProperty(ref _selected, value); }
    [JsonIgnore] public bool CanApply => string.IsNullOrEmpty(Error) && !string.IsNullOrEmpty(SourceVersion) && Updates.Count > 0;
    [JsonIgnore] public string FileName => System.IO.Path.GetFileName(Path);
    public sealed record SkippedTag(string Field, string Reason);
    public List<SkippedTag> SkippedFields { get; set; } = [];
    [JsonIgnore] public string Display => string.IsNullOrEmpty(Error)
        ? string.Join("\n", Updates.Select(p => $"{p.Key} = {string.Join("; ", p.Value)}")
            .Concat(SkippedFields.Select(item => item.Field + " · " + L10n.Message(item.Reason)))) : "⚠ " + Error;
}

internal sealed class ByteArrayConverter : JsonConverter<byte[]>
{
    public override byte[] Read(ref Utf8JsonReader reader, Type typeToConvert, JsonSerializerOptions options)
    {
        if (reader.TokenType == JsonTokenType.String) return reader.GetBytesFromBase64();
        if (reader.TokenType != JsonTokenType.StartArray) throw new JsonException("图片数据格式不正确");
        var bytes = new List<byte>();
        while (reader.Read() && reader.TokenType != JsonTokenType.EndArray) bytes.Add(reader.GetByte());
        return bytes.ToArray();
    }
    public override void Write(Utf8JsonWriter writer, byte[] value, JsonSerializerOptions options)
    {
        writer.WriteBase64StringValue(value);
    }
}
