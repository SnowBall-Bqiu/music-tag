using System.Collections.ObjectModel;
using System.Text.Json.Serialization;
using CommunityToolkit.Mvvm.ComponentModel;

namespace MusicTag.WinUI;

public sealed class MatchReviewTag : ObservableObject
{
    public string Key { get; init; } = "";
    public string OriginalValue { get; init; } = "";
    private string _finalValue = "";
    public string FinalValue { get => _finalValue; internal set => SetProperty(ref _finalValue, value); }
    private bool _changed;
    public bool Changed { get => _changed; internal set => SetProperty(ref _changed, value); }
    public string WriteMode { get; init; } = "tag";
    [JsonIgnore] public FieldCredit Credit { get; internal set; } = FieldCredit.Unknown;
}

public sealed class MatchReviewLyricLine
{
    public int Index { get; set; }
    public long? TimeMs { get; set; }
    public long? EndMs { get; set; }
    public string Text { get; set; } = "";
    [JsonIgnore] public long? TimestampMs => TimeMs;
    [JsonIgnore] public string Display => TimeMs is long ms
        ? $"[{(ms < 0 ? "-" : "")}{Math.Abs(ms) / 60000:00}:{Math.Abs(ms) % 60000 / 1000:00}.{Math.Abs(ms) % 1000:000}] {Text}" : Text;
}

public sealed class MatchReviewSource : ObservableObject
{
    public string Label { get; init; } = "";
    public bool IsLocal { get; init; }
    public SearchResult? Candidate { get; init; }
    [JsonIgnore] public FieldCredit Credit { get; internal set; } = FieldCredit.Unknown;
    private string _text = "";
    public string Text { get => _text; internal set => SetProperty(ref _text, value); }
    private bool _isLoaded;
    public bool IsLoaded { get => _isLoaded; internal set => SetProperty(ref _isLoaded, value); }
    public List<string> Warnings { get; internal set; } = [];
}

/// <summary>A detached, read-only-file review. Only CommitMatchReview can stage its contents.</summary>
public sealed class MatchReviewSession : ObservableObject
{
    internal BatchMatch Match { get; init; } = null!;
    internal OnlinePreviewResponse? Prepared { get; init; }
    internal long MatchRevision { get; init; }
    internal string CandidateSnapshot { get; init; } = "";
    internal OnlineApplicationOptions SourceOptions { get; init; } = new();
    internal string OptionsSnapshot { get; init; } = "";
    internal Func<bool> IsCurrent { get; set; } = () => false;
    internal Action? Detach { get; set; }
    internal int TextRevision { get; private set; }
    internal int SourceRevision { get; private set; }
    public AudioFile Original { get; init; } = new();
    public SearchResult Candidate { get; init; } = new();
    public OnlineApplicationOptions Options { get; init; } = new();
    public bool CombineSources { get; init; }
    public string LocalPath => Original.Path;
    public string DisplayTitle => Original.Title;
    public Dictionary<string, string[]> FinalTags { get; init; } = [];
    public List<MatchReviewTag> TagComparisons { get; init; } = [];
    public List<Picture> FinalPictures { get; init; } = [];
    public List<Picture> PreparedPictures { get; init; } = [];
    public List<OnlineExport> Exports { get; init; } = [];
    [JsonIgnore] public FieldCredit CoverCredit { get; init; } = FieldCredit.Unknown;
    [JsonIgnore] public bool EmbedsCover { get; init; }
    [JsonIgnore] public FieldCredit CurrentLyricsCredit { get; private set; } = FieldCredit.Unknown;
    public ObservableCollection<string> Warnings { get; } = [];
    public ResettableRows<MatchReviewLyricLine> Rows { get; } = [];
    public ResettableRows<MatchReviewLyricLine> SourceRows { get; } = [];
    public ObservableCollection<MatchReviewSource> Sources { get; } = [];
    public string FinalLyrics { get; init; } = "";
    private string _initialLyrics = "";
    private string _currentLyrics = "";
    private string[]? _preparedLyricValues;
    private FieldCredit _initialCredit = FieldCredit.Unknown;
    private (string Text, FieldCredit Credit, bool Changed) _preparedTag = ("", FieldCredit.Unknown, false);
    private bool _hadReviewedLyrics;
    private readonly List<(string Text, FieldCredit Credit)> _undo = [];
    public string CurrentLyrics
    {
        get => _currentLyrics;
        set => EditLyrics(value, null);
    }
    internal void EditLyrics(string value, FieldCredit? excerpt)
    {
        value ??= "";
        if (_currentLyrics == value) return;
        _undo.Add((_currentLyrics, CurrentLyricsCredit));
        // Bound snapshots even when a large lyric is edited on every keystroke.
        while (_undo.Count > 32 || _undo.Sum(item => (long)item.Text.Length) > 4_194_304) _undo.RemoveAt(0);
        SetLyrics(value, FieldCredit.Edited(excerpt));
    }
    public bool Dirty => CurrentLyrics != _initialLyrics;
    public bool LyricsChanged => Dirty;
    public bool CanUndo => _undo.Count > 0;
    public bool CanCommit => !IsClosed && IsCurrent() && (!LyricsChanged || Options.Field("LYRICS").Enabled);
    private MatchReviewSource? _selectedSource;
    public MatchReviewSource? SelectedSource
    {
        get => _selectedSource;
        set
        {
            if (!SetProperty(ref _selectedSource, value)) return;
            SourceRevision++;
            if (SourceRows.Count != 0) SourceRows.Clear();
            OnPropertyChanged(nameof(SourceLyrics));
        }
    }
    public string SourceLyrics => SelectedSource?.Text ?? "";
    public bool IsClosed { get; private set; }
    private MatchReviewTag? LyricTag => TagComparisons.FirstOrDefault(item =>
        item.Key.Equals("LYRICS", StringComparison.OrdinalIgnoreCase));

    internal void InitializeLyrics(string text, FieldCredit credit)
    {
        _preparedLyricValues = FinalTags.TryGetValue("LYRICS", out var values) ? [.. values] : null;
        if (LyricTag is { } row) _preparedTag = (row.FinalValue, row.Credit, row.Changed);
        _hadReviewedLyrics = Match.ReviewedLyrics is not null;
        _initialCredit = CurrentLyricsCredit = _hadReviewedLyrics ? FieldCredit.Edited() : credit;
        _initialLyrics = text; _currentLyrics = text; RefreshLyricComparison();
    }
    private void RefreshLyricComparison()
    {
        // A sidecar can receive new lyrics while a nonempty tag is preserved,
        // even in "both" mode. Only a manual override supersedes that policy.
        if (!Options.Field("LYRICS").WritesTag) return;
        bool edited = LyricsChanged || _hadReviewedLyrics;
        if (LyricTag is { } row)
        {
            row.FinalValue = edited ? CurrentLyrics : _preparedTag.Text;
            row.Changed = edited ? row.OriginalValue != CurrentLyrics : _preparedTag.Changed;
            row.Credit = edited ? CurrentLyricsCredit : _preparedTag.Credit;
        }
        if (!edited)
        {
            if (_preparedLyricValues is null) FinalTags.Remove("LYRICS"); else FinalTags["LYRICS"] = [.. _preparedLyricValues];
        }
        else if (CurrentLyrics.Length == 0) FinalTags.Remove("LYRICS");
        else FinalTags["LYRICS"] = [CurrentLyrics];
    }
    private void SetLyrics(string text, FieldCredit credit)
    {
        _currentLyrics = text;
        CurrentLyricsCredit = Dirty ? credit : _initialCredit;
        TextRevision++;
        RefreshLyricComparison();
        // A previous timeline must never identify rows in newly edited text.
        if (Rows.Count != 0) Rows.Clear();
        OnPropertyChanged(nameof(CurrentLyrics)); OnPropertyChanged(nameof(Dirty)); OnPropertyChanged(nameof(LyricsChanged));
        OnPropertyChanged(nameof(CanUndo)); OnPropertyChanged(nameof(CanCommit));
    }
    public void UndoLyrics()
    {
        if (_undo.Count == 0) return;
        var previous = _undo[^1]; _undo.RemoveAt(_undo.Count - 1); SetLyrics(previous.Text, previous.Credit);
    }
    internal void SourceLoaded() => OnPropertyChanged(nameof(SourceLyrics));
    internal void RefreshValidity() => OnPropertyChanged(nameof(CanCommit));
    public void Close()
    {
        if (IsClosed) return;
        IsClosed = true;
        TextRevision++; SourceRevision++;
        Detach?.Invoke(); Detach = null;
        OnPropertyChanged(nameof(IsClosed)); RefreshValidity();
    }
}

internal sealed class MatchReviewTimeline
{
    public List<MatchReviewLyricLine> Lines { get; set; } = [];
    public bool Synchronized { get; set; }
    public List<string> Warnings { get; set; } = [];
}

internal sealed class MatchReviewReplacement
{
    public string Text { get; set; } = "";
    public int ReplacedCount { get; set; }
    public List<string> Warnings { get; set; } = [];
}
