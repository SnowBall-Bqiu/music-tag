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
    [JsonIgnore] public string ArtistSeparator { get; set; } = "; ";
    public bool? IsVideo { get; set; }
    public bool HasPicture { get; set; }
    public int? PictureCount { get; set; }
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
    private string OpenTag(string key, string separator) => string.Join(separator, Tags.FirstOrDefault(p => p.Key.Equals(key, StringComparison.OrdinalIgnoreCase)).Value ?? []);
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
    [JsonIgnore] public string Subtitle => $"{string.Join(" / ", Artists)} · {Album} · {Provider switch { "netease" => "网易云", "qq" => "QQ 音乐", "musicbrainz" => "MusicBrainz", "itunes" => "iTunes", _ => Provider }}";
}

public sealed class RenameItem : ObservableObject
{
    public string From { get; set; } = "";
    public string To { get; set; } = "";
    [JsonIgnore(Condition = JsonIgnoreCondition.WhenWritingNull)] public string? SourceVersion { get; set; }
    private string? _error;
    public string? Error { get => _error is null ? null : L10n.Message(_error); set => _error = value; }
    private bool _selected = true;
    public bool Selected { get => _selected; set => SetProperty(ref _selected, value); }
    [JsonIgnore] public bool CanApply => string.IsNullOrEmpty(Error) && !From.Equals(To, StringComparison.OrdinalIgnoreCase);
    [JsonIgnore] public string Display => $"{System.IO.Path.GetFileName(From)}  →  {System.IO.Path.GetFileName(To)}{(string.IsNullOrEmpty(Error) ? "" : "  ⚠ " + Error)}";
}

public sealed class HistoryItem
{
    public long Id { get; set; }
    public string Path { get; set; } = "";
    public string CreatedAt { get; set; } = "";
    public Dictionary<string, string[]> Tags { get; set; } = [];
    public string Tag(string key) => string.Join("; ", Tags.GetValueOrDefault(key) ?? []);
    [JsonIgnore] public string Display => $"{CreatedAt} · {Tag("TITLE")} · {Tag("ARTIST")} · {Tag("ALBUM")}";
}

public sealed class BatchMatch : ObservableObject
{
    public string Path { get; set; } = "";
    public string Query { get; set; } = "";
    private SearchResult? _candidate;
    public SearchResult? Candidate { get => _candidate; set { if (SetProperty(ref _candidate, value)) { ClearReview(); OnPropertyChanged(nameof(CanApply)); OnPropertyChanged(nameof(MatchInfo)); } } }
    private string? _reviewedLyrics;
    [JsonIgnore] public string? ReviewedLyrics { get => _reviewedLyrics; internal set { if (SetProperty(ref _reviewedLyrics, value)) { OnPropertyChanged(nameof(HasReviewedLyrics)); OnPropertyChanged(nameof(ScoreInfo)); } } }
    [JsonIgnore] public bool HasReviewedLyrics => ReviewedLyrics is not null;
    [JsonIgnore] internal long ReviewRevision { get; private set; }
    internal void ClearReview() { ReviewRevision++; ReviewedLyrics = null; }
    private double _score;
    public double Score { get => _score; set { if (SetProperty(ref _score, value)) OnPropertyChanged(nameof(ScoreInfo)); } }
    public List<BatchAlternative> Alternatives { get; set; } = [];
    private bool _selected;
    public bool Selected { get => _selected; set => SetProperty(ref _selected, value); }
    [JsonIgnore] public bool CanApply => Candidate is not null;
    [JsonIgnore] public string FileName => System.IO.Path.GetFileName(Path);
    [JsonIgnore] public string MatchInfo => Candidate is null ? L10n.T("未找到候选资料") : $"{Candidate.Title} · {string.Join(" / ", Candidate.Artists)} · {Candidate.Album}";
    [JsonIgnore] public string ScoreInfo => string.Format(L10n.T("匹配度 {0:P0} · {1}"), Score, L10n.T(HasReviewedLyrics ? "人工歌词修改已暂存" : Score >= 0.9 ? "已按高匹配度预选，请复核" : "请人工核对后勾选"));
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
    public string Value { get => _value; set { if (SetProperty(ref _value, value)) Mode = 1; } }
    // 0 preserves each file's own value, 1 writes a value, 2 explicitly removes the field.
    public int Mode { get => _mode; set => SetProperty(ref _mode, value); }
    public TagField(string key, string label) { Key = key; _label = label; }
    public void RefreshLanguage() => OnPropertyChanged(nameof(Label));
    public void Load(string value, IReadOnlyList<string>? existingValues = null)
    {
        SetProperty(ref _value, value, nameof(Value));
        ExistingValues = existingValues ?? [];
        Mode = 0;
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
    [JsonIgnore] public bool CanApply => string.IsNullOrEmpty(Error) && Updates.Count > 0;
    [JsonIgnore] public string FileName => System.IO.Path.GetFileName(Path);
    [JsonIgnore] public string Display => string.IsNullOrEmpty(Error) ? string.Join(" · ", Updates.Select(p => $"{p.Key} = {string.Join("; ", p.Value)}")) : "⚠ " + Error;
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
        writer.WriteStartArray();
        foreach (byte item in value) writer.WriteNumberValue(item);
        writer.WriteEndArray();
    }
}
