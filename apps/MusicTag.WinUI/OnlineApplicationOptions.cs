using System.Collections.ObjectModel;
using System.Text.Json;
using System.Text.Json.Nodes;
using CommunityToolkit.Mvvm.ComponentModel;

namespace MusicTag.WinUI;

public sealed class OnlineFieldOption(string key, string label) : ObservableObject
{
    private bool _enabled = true;
    private bool _overwrite;
    private int _writeModeIndex;
    public string Key { get; } = key;
    public string Label => L10n.T(label);
    public bool SupportsFile => Key is "LYRICS" or "COVER";
    public bool Enabled { get => _enabled; set => SetProperty(ref _enabled, value); }
    public bool Overwrite { get => _overwrite; set => SetProperty(ref _overwrite, value); }
    public int WriteModeIndex
    {
        get => _writeModeIndex;
        set { if (SetProperty(ref _writeModeIndex, SupportsFile ? Math.Clamp(value, 0, 2) : 0)) OnPropertyChanged(nameof(WriteMode)); }
    }
    public string WriteMode { get => WriteModeIndex switch { 1 => "file", 2 => "both", _ => "tag" }; set => WriteModeIndex = value switch { "file" => 1, "both" => 2, _ => 0 }; }
    public bool WritesTag => Enabled && WriteMode is "tag" or "both";
    public bool WritesFile => Enabled && SupportsFile && WriteMode is "file" or "both";
    public void RefreshLanguage() => OnPropertyChanged(nameof(Label));
}

/// <summary>Independent configurations share the same field and lyric semantics.</summary>
public sealed class OnlineApplicationOptions : ObservableObject
{
    public static IReadOnlyList<string> LyricModes { get; } = ["original", "translation", "interleave", "same_line", "translation_first", "delayed_translation"];
    public static IReadOnlyList<string> TranslationScripts { get; } = ["keep", "simplified", "traditional"];
    public ObservableCollection<OnlineFieldOption> Fields { get; } =
    [
        new("COVER", "封面"), new("LYRICS", "歌词"), new("TITLE", "标题"), new("ARTIST", "艺术家"), new("ALBUM", "专辑"),
        new("DATE", "年份 / 日期"), new("TRACKNUMBER", "音轨"), new("DISCNUMBER", "碟号"), new("GENRE", "流派"), new("COMMENT", "备注")
    ];
    private string _lyricTranslationMode = "original";
    private int _networkConcurrency = 4;
    private bool _skipInstrumentalLyrics = true;
    private bool _normalizeLyricTimestamps;
    private bool _removeLyricTimestamps;
    private bool _removeLyricBlankLines;
    private bool _removeLyricHeaders;
    private string _translationScript = "keep";
    public bool InheritLyricMode { get; set; }
    public bool CombineSources { get; set; }
    public string LyricTranslationMode
    {
        get => _lyricTranslationMode;
        set { InheritLyricMode = false; SetProperty(ref _lyricTranslationMode, LyricModes.Contains(value) ? value : "original"); }
    }
    public int NetworkConcurrency { get => _networkConcurrency; set => SetProperty(ref _networkConcurrency, Math.Clamp(value, 1, 12)); }
    public bool SkipInstrumentalLyrics { get => _skipInstrumentalLyrics; set => SetProperty(ref _skipInstrumentalLyrics, value); }
    public bool NormalizeLyricTimestamps { get => _normalizeLyricTimestamps; set => SetProperty(ref _normalizeLyricTimestamps, value); }
    public bool RemoveLyricTimestamps { get => _removeLyricTimestamps; set => SetProperty(ref _removeLyricTimestamps, value); }
    public bool RemoveLyricBlankLines { get => _removeLyricBlankLines; set => SetProperty(ref _removeLyricBlankLines, value); }
    public bool RemoveLyricHeaders { get => _removeLyricHeaders; set => SetProperty(ref _removeLyricHeaders, value); }
    public string TranslationScript { get => _translationScript; set => SetProperty(ref _translationScript, TranslationScripts.Contains(value) ? value : "keep"); }
    public OnlineFieldOption Field(string key) => Fields.Single(f => f.Key == key);
    public void RefreshLanguage() { foreach (var field in Fields) field.RefreshLanguage(); }
    public OnlineApplicationOptions Clone() { var copy = new OnlineApplicationOptions(); copy.Load(ToSettings()); copy.InheritLyricMode = InheritLyricMode; return copy; }
    public Dictionary<string, object> FieldOptions() => Fields.ToDictionary(f => f.Key, f => (object)new { enabled = f.Enabled, write_mode = f.WriteMode, overwrite = f.Overwrite });
    public object LyricCleanup() => new
    {
        normalize_timestamps = NormalizeLyricTimestamps,
        remove_timestamps = RemoveLyricTimestamps,
        remove_blank_lines = RemoveLyricBlankLines,
        remove_headers = RemoveLyricHeaders,
        translation_script = TranslationScript
    };
    public JsonObject ToSettings() => new()
    {
        ["field_options"] = JsonSerializer.SerializeToNode(FieldOptions(), CoreClient.JsonOptions),
        ["lyric_translation_mode"] = LyricTranslationMode,
        ["lyric_cleanup"] = JsonSerializer.SerializeToNode(LyricCleanup(), CoreClient.JsonOptions),
        ["network_concurrency"] = NetworkConcurrency,
        ["combine_sources"] = CombineSources,
        ["skip_instrumental_lyrics"] = SkipInstrumentalLyrics
    };
    public void Load(JsonNode? node, string legacyLyricMode = "original")
    {
        foreach (var field in Fields) { field.Enabled = true; field.Overwrite = false; field.WriteMode = "tag"; }
        NetworkConcurrency = 4; SkipInstrumentalLyrics = true; CombineSources = false;
        LyricTranslationMode = legacyLyricMode;
        NormalizeLyricTimestamps = false; RemoveLyricTimestamps = false;
        RemoveLyricBlankLines = false; RemoveLyricHeaders = false; TranslationScript = "keep";
        if (node is not JsonObject settings) return;
        if (settings["field_options"] is JsonObject fields)
            foreach (var field in Fields)
            {
                // An explicit field map disables absent rows. An absent map uses defaults.
                field.Enabled = fields[field.Key] is JsonObject row && Read(row, "enabled", true);
                if (fields[field.Key] is not JsonObject item) continue;
                field.WriteMode = Read(item, "write_mode", "tag");
                field.Overwrite = Read(item, "overwrite", false);
            }
        LyricTranslationMode = Read(settings, "lyric_translation_mode", LyricTranslationMode);
        if (settings["lyric_cleanup"] is JsonObject cleanup)
        {
            NormalizeLyricTimestamps = Read(cleanup, "normalize_timestamps", false);
            RemoveLyricTimestamps = Read(cleanup, "remove_timestamps", false);
            RemoveLyricBlankLines = Read(cleanup, "remove_blank_lines", false);
            RemoveLyricHeaders = Read(cleanup, "remove_headers", false);
            TranslationScript = Read(cleanup, "translation_script", "keep");
        }
        NetworkConcurrency = Read(settings, "network_concurrency", 4);
        CombineSources = Read(settings, "combine_sources", false);
        SkipInstrumentalLyrics = Read(settings, "skip_instrumental_lyrics", true);
    }
    private static T Read<T>(JsonObject settings, string key, T fallback)
    {
        try { return settings[key] is JsonValue value ? value.GetValue<T>() : fallback; }
        catch (InvalidOperationException) { return fallback; }
        catch (FormatException) { return fallback; }
    }
}

public sealed class OnlineExport
{
    public string Field { get; set; } = "";
    public string? Text { get; set; }
    public Picture? Picture { get; set; }
    public bool Overwrite { get; set; }
}

public sealed class OnlinePreviewResponse
{
    public string? ReviewId { get; set; }
    public Dictionary<string, System.Text.Json.JsonElement> FieldSources { get; set; } = [];
    public Dictionary<string, string[]> Updates { get; set; } = [];
    public List<Picture>? Pictures { get; set; }
    public List<OnlineExport> Exports { get; set; } = [];
    public List<string> Warnings { get; set; } = [];
    public bool Cancelled { get; set; }
}
