using System.Collections.ObjectModel;
using System.Text.Json;
using System.Text.Json.Nodes;
using CommunityToolkit.Mvvm.ComponentModel;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Storage.Streams;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel : ObservableObject
{
    private readonly CoreClient _core = new();
    public CoreClient Core => _core;
    private readonly List<AudioSummary> _library = [];
    private JsonObject _settings = new();
    private List<AudioSummary> _selection = [];
    private int _selectionVersion;
    private bool _busy;
    private string _status = "添加音乐文件或文件夹，开始整理标签。";
    private string _error = "";
    private string _selectionInfo = "未选择文件";
    private bool _picturesEdited;
    private int _pictureModeIndex;
    public bool MultiSelection => _selection.Count > 1;
    public int PictureModeIndex
    {
        get => _pictureModeIndex;
        set { if (value is >= 0 and <= 2 && SetProperty(ref _pictureModeIndex, value) && !_applyingOnline) ChangedSinceSave("COVER"); }
    }
    public string PictureMode => !MultiSelection ? "replace_all" :
        PictureModeIndex switch { 1 => "replace_front", 2 => "replace_all", _ => "append" };
    internal Func<int, Task<bool>>? ConfirmPictureRemoval { get; set; }
    private sealed record PicturePlan(int Removed, Dictionary<string,string> Versions);
    private void StageFrontPictures(IEnumerable<Picture> pictures)
    {
        if (MultiSelection)
        {
            Pictures.Clear();
            PictureModeIndex = 1;
        }
        else
        {
            var front = Pictures.FirstOrDefault(p => p.PictureType == 3);
            if (front is null && _selection.FirstOrDefault()?.Format.ToUpperInvariant() is "MP4" or "M4A") front = Pictures.FirstOrDefault();
            if (front is not null) Pictures.Remove(front);
        }
        int index = 0;
        foreach (var picture in pictures) Pictures.Insert(index++, picture);
        PicturesEdited = true;
    }
    private bool PicturesEdited
    {
        get => _picturesEdited;
        set
        {
            _picturesEdited = value;
            if (!_applyingOnline) { if (value) ChangedSinceSave("COVER", _onlineExportsFollowingEditor.Contains("COVER")); _fillEmptyCover = false; SyncFollowingCoverExport(); }
            NotifyEditorState();
        }
    }
    private BitmapImage? _coverImage;
    private string _filter = "";
    private string _filterField = "any";
    private static readonly (string Key, string Label)[] FilterFieldDefinitions =
    [
        ("any", "任意字段"), ("name", "文件名"),
        .. FileColumnSchema.Searchable.Select(column => (column.Key, column.Key == "title" ? "标题" : column.Title)),
        ("path", "完整路径")
    ];
    private bool _loadingSelection;
    private string _sortKey = "name";
    private bool _descending;
    private int _coverVersion;
    private string _coreDataDirectory = "";
    private bool _cancelRequested;
    private readonly HashSet<string> _uncertainPaths = new(StringComparer.OrdinalIgnoreCase);
    private CancellationTokenSource? _selectionReadCancellation;
    private bool _applyingOnline;
    private readonly HashSet<string> _fillEmptyFields = new(StringComparer.OrdinalIgnoreCase);
    private bool _fillEmptyCover;
    private readonly List<OnlineExport> _pendingOnlineExports = [];
    private readonly HashSet<string> _onlineExportsFollowingEditor = new(StringComparer.OrdinalIgnoreCase);
    private bool _onlineApplicationPending, _protectInstrumentalLyrics;
    public OnlineApplicationOptions SearchApplicationOptions { get; } = new();
    public OnlineApplicationOptions AutoMatchOptions { get; } = new();
    public int PendingExportCount => _pendingOnlineExports.Count(e => _selection.Any(file => !_completedEdits.TryGetValue(file.Path, out var done) || !done.Exports.Contains(e.Field))) + _completedEdits.Values.Count(done => done.AutomaticPath is not null);
    public bool HasPendingExports => PendingExportCount > 0;

    public FileRows Files { get; } = [];
    public ObservableCollection<TagField> Fields { get; } = [];
    public IEnumerable<TagField> PrimaryFields => Fields.Take(3);
    public IEnumerable<TagFieldPair> CompactFieldRows => new[] { new TagFieldPair(Fields[3], Fields[6]), new TagFieldPair(Fields[4], Fields[5]), new TagFieldPair(Fields[7], Fields[8]), new TagFieldPair(Fields[9], Fields[10]) };
    public ObservableCollection<Picture> Pictures { get; } = [];
    public ObservableCollection<SearchResult> SearchResults { get; } = [];
    public ObservableCollection<RenameItem> RenameItems { get; } = [];
    public ObservableCollection<HistoryItem> History { get; } = [];
    public ObservableCollection<BatchMatch> Matches { get; } = [];
    public ObservableCollection<string> OperationDetails { get; } = [];
    public ObservableCollection<string> RecoveryDetails { get; } = [];
    public bool IsUpdatingFiles { get; private set; }
    public event Action? FilesUpdated;
    public bool IsBusy { get => _busy; private set { if (SetProperty(ref _busy, value)) { OnPropertyChanged(nameof(IsIdle)); OnPropertyChanged(nameof(IsEditorEnabled)); } } }
    public bool IsIdle => !IsBusy;
    public bool IsEditorEnabled => HasSelection && IsIdle && !_loadingSelection;
    public string Status { get => RenderStatus(); set { _statusArguments = []; _statusSuffixes.Clear(); _status = value; OnPropertyChanged(); } }
    public string Error { get => RenderError(); set { _errorCode = null; _errorTemplate = null; if (SetProperty(ref _error, value)) OnPropertyChanged(nameof(HasError)); } }
    public bool HasError => !string.IsNullOrEmpty(Error);
    public string SelectionInfo { get => _selection.Count > 1 ? L10n.F("已选择 {0} 首音乐 · 各文件不同的值将保留", _selection.Count) : L10n.T(_selectionInfo); private set => SetProperty(ref _selectionInfo, value); }
    public string LibraryInfo => L10n.F("{0:N0} / {1:N0} 首 · {2}", Files.Count, _library.Count, FormatFileTotals(_library));
    public string SelectionStatus => _selection.Count == 0 ? L10n.T("未选择") : L10n.F("选中 {0} 首 · {1}", _selection.Count, FormatFileTotals(_selection)) + (!string.IsNullOrWhiteSpace(Filter) ? L10n.T(" · 筛选时保留所选文件") : "");
    public string DataDirectory => _coreDataDirectory;
    public string[] AudioExtensions { get; private set; } = [];
    public bool HasSelection => _selection.Count > 0;
    public bool SingleSelection => _selection.Count == 1;
    public string Filter { get => _filter; set { if (SetProperty(ref _filter, value)) ApplyFilter(queryOnly: true); } }
    public string FilterField
    {
        get => _filterField;
        set
        {
            if (FilterFieldDefinitions.Any(choice => choice.Key == value) && SetProperty(ref _filterField, value))
                ApplyFilter(queryOnly: true);
        }
    }
    public IReadOnlyList<(string Key, string Label)> FilterFields => FilterFieldDefinitions;
    public BitmapImage? CoverImage { get => _coverImage; private set => SetProperty(ref _coverImage, value); }
    public string Lyrics { get => LyricField.Value; set { LyricField.Value = value; OnPropertyChanged(); } }
    public int LyricsMode { get => LyricField.Mode; set { LyricField.Mode = value; OnPropertyChanged(); } }
    private TagField LyricField { get; } = new("LYRICS", "歌词");
    public bool IsDirty => _picturesEdited || Fields.Any(f => f.Mode != 0) || LyricField.Mode != 0 || HasPendingExports;
    public string EditorState => L10n.T(IsDirty ? "● 有未保存修改" : "标签编辑");
    public IReadOnlyList<AudioSummary> Selection => _selection;
    public string SearchQuery { get; set; } = "";
    public bool SearchNetease { get; set; } = true;
    public bool SearchQq { get; set; } = true;
    public bool SearchMusicBrainz { get; set; } = true;
    public bool SearchItunes { get; set; } = true;
    private string _renamePattern = "{artist} - {title}";
    public string RenamePattern { get => _renamePattern; set { if (SetProperty(ref _renamePattern, value)) InvalidateRenamePreview(); } }
    public bool RenameSidecars { get; set; } = true;
    public bool RenameNumberConflicts { get; set; }
    public string FilenameTagsPattern { get; set; } = "{artist} - {title}";
    public bool FilenameTagsRegex { get; set; }
    public string FilenameTagsTemplate { get; set; } = "{artist} - {title}";
    public string FilenameTagsExpression { get; set; } = @"^(\d+) - (.+?) - (.+)$";
    internal string FilenameWorkspace { get; set; } = "template";
    internal string FilenameCustomPattern { get; set; } = "";
    internal bool ReplacePicturesOnAdd { get; private set; }
    internal async Task RememberNamingToolAsync()
    {
        try { await PersistSettingsCoreAsync(); }
        catch (Exception ex) { ShowError(ex); }
    }
    public string FilenameTagsGroups { get; set; } = "1=TRACKNUMBER\n2=ARTIST\n3=TITLE";
    internal DesktopWindowPlacement? WindowPlacement { get; set; }
    public bool CheckUpdatesOnStartup { get; set; }
    public string IgnoredUpdateVersion { get; set; } = "";
    public string ArtistConnector { get; private set; } = "; ";
    public Dictionary<string, int> OnlineProviderSearchLimits { get; set; } = [];
    public int OnlineSearchLimit { get; set; } = 15;

    public void SetArtistConnector(string value)
    {
        ArtistConnector = value;
        foreach (var file in _library) file.ArtistSeparator = value;
        ApplyFilter();
    }
    public int LyricOffset { get; set; }

    private bool _recursive = true;
    private int _id3VersionIndex;
    public int Mp3LayerIndex { get; set; }
    private bool _keepModified;
    private bool _backupEnabled = true;
    private double _historyLimit = 20;
    private int _themeIndex;
    public bool Recursive { get => _recursive; set => SetProperty(ref _recursive, value); }
    public int Id3VersionIndex { get => _id3VersionIndex; set => SetProperty(ref _id3VersionIndex, value); }
    public bool KeepModifiedTime { get => _keepModified; set => SetProperty(ref _keepModified, value); }
    public bool BackupEnabled { get => _backupEnabled; set => SetProperty(ref _backupEnabled, value); }
    public double HistoryLimit { get => _historyLimit; set => SetProperty(ref _historyLimit, value); }
    public int ThemeIndex { get => _themeIndex; set => SetProperty(ref _themeIndex, value); }
    public bool SaveSidecarLyrics { get; set; }
    public string LyricsEncoding { get; set; } = "utf-8";
    public string LyricsDirectory { get; set; } = "";
    public string LyricsFilenamePattern { get; set; } = "{filename}";
    public double CoverMaxDimension { get; set; } = 1600;
    public double MaxCoverBytes { get; set; } = 20971520;
    public string CoverWriteFormat { get; set; } = "auto";
    public double CoverWriteQuality { get; set; } = 90;

    public MainViewModel()
    {
        InitializeProgress();
        RecoveryDetails.CollectionChanged += (_, _) => { OnPropertyChanged(nameof(HasPendingRecovery)); OnPropertyChanged(nameof(RecoverySummary)); };
        foreach (var (key, label) in new[]
        {
            ("TITLE", "标题"), ("ARTIST", "艺术家"), ("ALBUM", "专辑"),
            ("DATE", "年份 / 日期"), ("TRACKNUMBER", "音轨"), ("DISCNUMBER", "碟号"),
            ("GENRE", "流派"), ("ALBUMARTIST", "专辑艺术家"),
            ("COMPOSER", "作曲"), ("LYRICIST", "作词"), ("COMMENT", "备注")
        })
        {
            var field = new TagField(key, label);
            field.PropertyChanged += (_, args) => OnEditorFieldChanged(field, args.PropertyName);
            Fields.Add(field);
        }
        LyricField.PropertyChanged += (_, args) => OnEditorFieldChanged(LyricField, args.PropertyName);
    }

    private void NotifyEditorState() { OnPropertyChanged(nameof(IsDirty)); OnPropertyChanged(nameof(EditorState)); }
    private void OnEditorFieldChanged(TagField field, string? property)
    {
        if (!_applyingOnline && property is nameof(TagField.Value) or nameof(TagField.Mode))
        {
            ChangedSinceSave(field.Key, _onlineExportsFollowingEditor.Contains(field.Key));
            _fillEmptyFields.Remove(field.Key);
            if (field.Key == "LYRICS") _protectInstrumentalLyrics = false;
            if (field.Key == "LYRICS" && _onlineExportsFollowingEditor.Contains("LYRICS"))
            {
                // Value is raised before TagField.Value sets Mode=1. Only an
                // explicit mode change to preserve/remove cancels the intention.
                if (property == nameof(TagField.Mode) && field.Mode != 1) CancelFollowingExport("LYRICS");
                else foreach (var export in _pendingOnlineExports.Where(item => item.Field == "LYRICS")) export.Text = field.Value;
            }
        }
        NotifyEditorState();
    }
    private void CancelFollowingExport(string field)
    {
        if (!_onlineExportsFollowingEditor.Remove(field)) return;
        _pendingOnlineExports.RemoveAll(item => item.Field == field);
        OnPropertyChanged(nameof(PendingExportCount)); OnPropertyChanged(nameof(HasPendingExports)); NotifyEditorState();
    }
    private void SyncFollowingCoverExport()
    {
        if (!_onlineExportsFollowingEditor.Contains("COVER")) return;
        if (Pictures.FirstOrDefault() is not Picture picture) { CancelFollowingExport("COVER"); return; }
        foreach (var export in _pendingOnlineExports.Where(item => item.Field == "COVER")) export.Picture = picture;
    }
    private void ClearPendingOnlineApplication()
    {
        _fillEmptyFields.Clear(); _fillEmptyCover = false; _pendingOnlineExports.Clear(); _onlineExportsFollowingEditor.Clear(); _onlineApplicationPending = false; _protectInstrumentalLyrics = false;
        OnPropertyChanged(nameof(PendingExportCount)); OnPropertyChanged(nameof(HasPendingExports)); NotifyEditorState();
    }

    public async Task InitializeAsync()
    {
        await RunAsync("正在连接音乐核心…", async () =>
        {
            var info = await _core.ExecuteAsync("info");
            _coreDataDirectory = info.TryGetProperty("data_directory", out var directory) ? directory.GetString() ?? "" : "";
            OnPropertyChanged(nameof(DataDirectory));
            if (info.TryGetProperty("supported_extensions", out var extensions))
                AudioExtensions = extensions.EnumerateArray().Select(ext => "." + ext.GetString()).ToArray();
            await LoadSettingsCoreAsync();
            if (info.TryGetProperty("pending_moves", out var pendingMoves)) LoadPendingMoves(pendingMoves);
            if (info.TryGetProperty("pending_writes", out var writes)) LoadPendingWrites(writes);
            Status = "准备就绪。添加文件或文件夹，开始整理标签。";
            if (HasPendingRecovery) SetStatus("发现 {0} 条需要检查的文件恢复记录。请先打开操作记录，检查原路径、目标文件及恢复副本；程序不会自动回滚或删除副本。", RecoveryDetails.Count);
        });
    }

    public async Task<bool> RunAsync(string status, Func<Task> action)
    {
        if (IsBusy) return false;
        IsBusy = true;
        _cancelRequested = false;
        Error = "";
        Status = status;
        try { await action(); return true; }
        catch (CoreException ex) when (ex.Code == "cancelled") { Status = "任务已取消，编辑内容已保留。"; return false; }
        catch (CoreException ex) when (ex.Code is "replace_partial" or "rename_partial")
        {
            foreach (var file in _selection)
            {
                _uncertainPaths.Add(file.Path);
                string detail = L10n.F("⚠ 文件状态需检查：{0}", file.Path) + "\n" + L10n.ExceptionMessage(ex);
                _uncertainMessages[file.Path] = detail;
                RecoveryDetails.Add(detail);
            }
            if (_selection.Count == 0) RecoveryDetails.Add(L10n.ExceptionMessage(ex));
            ShowError(ex); Status = "文件状态需要检查；编辑内容已保留，请按提示恢复后再重新读取。"; return false;
        }
        catch (Exception ex) { ShowError(ex); Status = "操作未完成。"; return false; }
        finally { IsBusy = false; }
    }

    public async Task CancelAsync()
    {
        _cancelRequested = true;
        try { await _core.CancelAsync(); Status = "已请求取消，正在完成当前文件…"; }
        catch (Exception ex) { ShowError(ex); }
    }

    public async Task ImportAsync(string[] paths, bool directories = false) => await RunAsync("正在扫描音乐文件…", async () =>
    {
        // Folders are expanded only for this explicit import. Keep no sources
        // to restore or rescan later: the library is a session-only file list.
        var imported = paths.Where(p => !string.IsNullOrWhiteSpace(p)).Select(AudioPathKey)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .GroupBy(path => Recursive && (directories || System.IO.Directory.Exists(path)))
            .Select(group => (Paths: group.ToArray(), Recursive: group.Key))
            .ToArray();
        await ScanPathsCoreAsync(imported, merge: true);
    });

    // Rust canonical paths use the Windows extended prefix; picker/drop paths
    // usually do not. Treat both as the same explicitly imported path.
    private static string AudioPathKey(string path)
    {
        path = System.IO.Path.GetFullPath(path);
        if (path.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase)) path = @"\\" + path[8..];
        else if (path.StartsWith(@"\\?\", StringComparison.Ordinal)) path = path[4..];
        return System.IO.Path.TrimEndingDirectorySeparator(path);
    }

    private async Task<ScanResponse> ScanPathsCoreAsync(IEnumerable<(string[] Paths, bool Recursive)> batches, bool merge)
    {
        var indexed = new Dictionary<string, AudioSummary>(StringComparer.OrdinalIgnoreCase);
        var errors = new List<JsonElement>();
        bool cancelled = false;
        int filteredVideo = 0, filteredExtensions = 0, filteredDuration = 0;
        foreach (var batch in batches)
        {
            if (_cancelRequested) { cancelled = true; break; }
            var result = await _core.ExecuteAsync<ScanResponse>("scan", new { paths = batch.Paths, recursive = batch.Recursive, ignore_video = FileFilterIgnoreVideo,
                restrict_extensions = RestrictExtensions, minimum_duration_seconds = MinimumDurationSeconds, use_preferences = true });
            foreach (var file in result.Files) indexed[AudioPathKey(file.Path)] = file;
            filteredDuration += result.FilteredDuration;
            filteredExtensions += result.FilteredExtension;
            errors.AddRange(result.Errors);
            filteredVideo += result.FilteredVideo;
            if (result.Cancelled) { cancelled = true; break; }
        }
        var scan = new ScanResponse { Files = indexed.Values.ToList(), Errors = errors, FilteredVideo = filteredVideo, FilteredExtension = filteredExtensions, FilteredDuration = filteredDuration, Cancelled = cancelled };
        ApplyScanResults(indexed, merge || cancelled);
        OperationDetails.Clear();
        if (filteredExtensions > 0 || filteredDuration > 0) OperationDetails.Add(L10n.F("后缀过滤 {0} 首，时长过滤 {1} 首。", filteredExtensions, filteredDuration));
        if (filteredVideo > 0) OperationDetails.Add(L10n.F("已过滤 {0} 个包含视频轨的 MP4/M4A 文件。", filteredVideo));
        foreach (var error in errors) OperationDetails.Add(ReadableError(error));
        if (merge) SetStatus("本次读取 {0:N0} 首音乐；列表共 {1:N0} 首；{2:N0} 项错误。", scan.Files.Count, _library.Count, errors.Count);
        else SetStatus("已载入 {0:N0} 首音乐；本次扫描 {1:N0} 项错误。", _library.Count, errors.Count);
        if (cancelled) AppendStatus("已取消扫描。");
        return scan;
    }

    private void ApplyScanResults(Dictionary<string, AudioSummary> indexed, bool merge)
    {
        // Explicit refresh replaces the list. Import (or a cancelled refresh)
        // retains unrelated results and updates only successfully scanned paths.
        if (merge) foreach (var file in _library) indexed.TryAdd(AudioPathKey(file.Path), file);
        else InvalidateMatchesForPaths(_library.Where(f => !indexed.ContainsKey(AudioPathKey(f.Path))).Select(f => f.Path));
        _library.Clear();
        _library.AddRange(indexed.Values);
        foreach (var file in _library) file.ArtistSeparator = ArtistConnector;
        _selection = _selection.Select(old => indexed.GetValueOrDefault(AudioPathKey(old.Path))).OfType<AudioSummary>().ToList();
        ApplyFilter();
    }

    public async Task RefreshAsync() => await RunAsync("正在重新读取音乐…", async () =>
    {
        if (_library.Count == 0) { Status = "列表中没有需要重新读取的音乐。"; return; }
        var paths = _selection.Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        // Refresh exact loaded files only, without discovering sibling files.
        await ScanPathsCoreAsync([(_library.Select(f => f.Path).ToArray(), false)], merge: false);
        await SelectAsync(_library.Where(f => paths.Contains(f.Path)));
    });

    public async Task RefreshSelectedAsync() => await RunAsync("正在重新读取所选音乐…", async () =>
    {
        if (_selection.Count == 0) return;
        await ScanPathsCoreAsync([(_selection.Select(f => f.Path).ToArray(), false)], merge: true);
        await SelectAsync(_selection);
    });

    public async Task SelectAsync(IEnumerable<AudioSummary> files)
    {
        InvalidateRenamePreview();
        InvalidateTagPreviews();
        InvalidateOrganizePreview();
        _completedEdits = new(StringComparer.OrdinalIgnoreCase);
        ClearPendingOnlineApplication();
        _selectionReadCancellation?.Cancel();
        _selectionReadCancellation?.Dispose();
        _selectionReadCancellation = new CancellationTokenSource();
        CancellationToken readToken = _selectionReadCancellation.Token;
        _selection = files.ToList();
        _editRevisions = new(StringComparer.OrdinalIgnoreCase);
        foreach (var item in _selection)
            if (!string.IsNullOrEmpty(item.EditRevision)) _editRevisions[item.Path] = item.EditRevision;
        if (!string.IsNullOrWhiteSpace(Filter)) ApplyFilter(queryOnly: true);
        int version = ++_selectionVersion;
        _loadingSelection = _selection.Count == 1;
        OnPropertyChanged(nameof(HasSelection));
        OnPropertyChanged(nameof(SingleSelection));
        OnPropertyChanged(nameof(SelectionStatus));
        OnPropertyChanged(nameof(IsEditorEnabled));
        OnPropertyChanged(nameof(MultiSelection));
        PictureModeIndex = 0;
        Pictures.Clear();
        ++_coverVersion;
        CoverImage = null;
        PicturesEdited = false;
        History.Clear();
        if (_selection.Count == 0)
        {
            foreach (var field in Fields) field.Load("");
            LyricField.Load("");
            OnPropertyChanged(nameof(Lyrics));
            OnPropertyChanged(nameof(LyricsMode));
            SelectionInfo = "未选择文件";
            return;
        }
        SelectionInfo = _selection.Count == 1 ? _selection[0].Name + "\n" + _selection[0].Technical : L10n.F("已选择 {0} 首音乐 · 各文件不同的值将保留", _selection.Count);
        foreach (var field in Fields.Append(LyricField))
        {
            field.LoadArrays(_selection.Select(f => f.Tags.GetValueOrDefault(field.Key) ?? []));
        }
        OnPropertyChanged(nameof(Lyrics));
        OnPropertyChanged(nameof(LyricsMode));
        var first = _selection[0];
        SearchQuery = SearchUseFilename ? System.IO.Path.GetFileNameWithoutExtension(first.Path)
            : string.Join(" ", new[] { first.Title, SearchUseArtist ? first.Artist : "", SearchUseAlbum ? first.Album : "" }.Where(s => !string.IsNullOrWhiteSpace(s)));
        OnPropertyChanged(nameof(SearchQuery));
        if (_selection.Count != 1) return;
        string path = _selection[0].Path;
        try
        {
            AudioFile file = await _core.ExecuteAsync<AudioFile>("read", new { path }, readToken);
            if (version != _selectionVersion) return;
            if (!string.IsNullOrEmpty(file.EditRevision)) _editRevisions[path] = file.EditRevision;
            foreach (var field in Fields.Append(LyricField)) field.LoadArrays([file.Tags.GetValueOrDefault(field.Key) ?? []]);
            OnPropertyChanged(nameof(Lyrics));
            OnPropertyChanged(nameof(LyricsMode));
            foreach (var picture in file.Pictures) Pictures.Add(picture);
            await PreviewCoverAsync(Pictures.FirstOrDefault());
        }
        catch (OperationCanceledException) { }
        catch (Exception ex) { if (version == _selectionVersion) ShowError(ex); }
        finally { if (version == _selectionVersion) { _loadingSelection = false; OnPropertyChanged(nameof(IsEditorEnabled)); } }
    }

    public async Task SaveAsync() => await RunAsync("正在备份并写入标签…", async () => await SaveEditorCoreAsync());

    private async Task<Dictionary<string, string[]>> EditorValuesAsync()
    {
        var result = new Dictionary<string, string[]>(StringComparer.OrdinalIgnoreCase);
        var typed = new Dictionary<string, string>();
        foreach (var field in Fields.Append(LyricField))
        {
            if (field.StoredValues is { } values) result[field.Key] = values;
            else if (field.Key is not ("LYRICS" or "TITLE" or "COMMENT") && (field.Value.Contains(';') || field.Value.Contains('\\'))) typed[field.Key] = field.Value;
            else result[field.Key] = field.Value.Length == 0 ? [] : [field.Value];
        }
        if (typed.Count != 0)
        {
            var parsed = await _core.ExecuteAsync<Dictionary<string, string[]>>("editor_values", new { fields = typed });
            foreach (var (key, values) in parsed) result[key] = values;
        }
        return result;
    }

    private async Task<JsonElement> SaveEditorCoreAsync()
    {
        if (!HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
        if (_selection.Any(f => _uncertainPaths.Contains(f.Path))) throw new InvalidOperationException("所选文件存在尚未确认的替换状态。请先按操作记录检查并恢复文件，再重新读取；本次不会自动重试保存。");
        var values = await EditorValuesAsync();
        var updates = new Dictionary<string, string[]?>();
        foreach (var field in Fields.Append(LyricField))
        {
            if (field.Mode == 2) updates[field.Key] = null;
            else if (field.Mode == 1) updates[field.Key] = values[field.Key];
        }
        var fields = updates.Keys.Concat(_picturesEdited ? new[] { "COVER" } : []).ToArray();
        var requested = _pendingOnlineExports.Where(e => e.Field != "LYRICS" || !string.IsNullOrWhiteSpace(e.Text)).ToArray();
        var paths = _selection.Select(f => f.Path).Where(path => !_completedEdits.TryGetValue(path, out var done) || done.NeedsAction(fields, requested)).ToArray();
        bool Pending(string field, bool export = false) => paths.Any(path => !_completedEdits.TryGetValue(path, out var done) || !(export ? done.Exports : done.Fields).Contains(field));
        foreach (var key in updates.Keys.Where(key => !Pending(key)).ToArray()) updates.Remove(key);
        var exports = requested.Where(e => Pending(e.Field, true)).ToArray();
        var args = new Dictionary<string, object?>
        {
            ["paths"] = paths, ["updates"] = updates,
            ["id3v2_version"] = Id3VersionIndex == 0 ? 3 : 4, ["keep_modified_time"] = KeepModifiedTime,
            ["fill_empty_fields"] = _fillEmptyFields.Where(updates.ContainsKey).ToArray(), ["fill_empty_cover"] = _fillEmptyCover
        };
        if (_editRevisions.Count > 0) args["edit_revisions"] = _editRevisions;
        if (_completedEdits.Count > 0) args["resume"] = _completedEdits;
        if (_onlineApplicationPending)
        {
            args["online_exports"] = exports;
            args["protect_instrumental"] = _protectInstrumentalLyrics;
        }
        if (_picturesEdited && Pending("COVER"))
        {
            args["pictures"] = Pictures.ToArray();
            args["picture_mode"] = PictureMode;
            if ((MultiSelection ? PictureModeIndex != 0 : ReplacePicturesOnAdd) && !_fillEmptyCover && ConfirmPictureRemoval is not null)
            {
                var plan = await _core.ExecuteAsync<PicturePlan>("picture_plan",
                    new { paths = paths.Where(path => !_completedEdits.TryGetValue(path, out var done) || !done.Fields.Contains("COVER")), picture_mode = PictureMode });
                if (plan.Removed > 0 && !await ConfirmPictureRemoval(plan.Removed))
                {
                    Status = "已取消替换，编辑内容已保留。";
                    return JsonSerializer.SerializeToElement(new { cancelled = true });
                }
                args["source_versions"] = plan.Versions;
            }
        }
        if (paths.Length == 0 || (updates.Count == 0 && !args.ContainsKey("pictures") && !HasPendingExports))
        {
            Status = "没有需要保存的修改。";
            return JsonSerializer.SerializeToElement(new { unchanged = true });
        }
        bool preview = args.ContainsKey("source_versions") || exports.Length > 0 ||
            _selection.Any(f => f.Format.Equals("mp3", StringComparison.OrdinalIgnoreCase)
                && f.TagFormats.Any(format => format is "ID3v1" or "APEv2")) || (SaveSidecarLyrics && (updates.ContainsKey("LYRICS") || HasPendingExports)) ||
            _selection.Any(f => f.Format.ToUpperInvariant() is "M4A" or "MP4" or "APE" or "WV" or "MPC" or "TAK") &&
            (args.ContainsKey("pictures") || updates.ContainsKey("TRACKNUMBER") || updates.ContainsKey("DISCNUMBER"));
        if (preview && !await ConfirmSavePlanAsync(args, paths))
        {
            Status = "已取消保存，编辑内容已保留。";
            return JsonSerializer.SerializeToElement(new { cancelled = true });
        }
        var receipt = await _core.ExecuteAsync("save", args);
        var result = receipt.Deserialize<BatchResult>(CoreClient.JsonOptions)!;
        RecordProgress(result, fields, exports);
        ReportBatch(result, "标签保存");
        bool partial = result.Succeeded.Any(item => item.Partial);
        if (result.Uncertain.Count == 0) await ReloadSelectionCoreAsync(preserveEdits: result.Failed.Count > 0 || result.Cancelled || partial);
        if (result.Failed.Count > 0 || result.Cancelled || result.Uncertain.Count > 0 || partial) AppendStatus(" 编辑内容已保留。");
        return receipt;
    }

    public async Task RemoveTagsAsync() => await RunAsync("正在备份并移除标签…", async () =>
    {
        if (!HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
        EnsureKnownFileState(_selection.Select(f => f.Path));
        var result = await _core.ExecuteAsync<BatchResult>("save", new { paths = _selection.Select(f => f.Path).ToArray(), clear = true, edit_revisions = _editRevisions, keep_modified_time = KeepModifiedTime });
        ReportBatch(result, "移除标签");
        if (result.Uncertain.Count == 0) await ReloadSelectionCoreAsync(preserveEdits: result.Failed.Count > 0 || result.Cancelled);
    });

    public async Task UndoAsync() => await RunAsync("正在从备份恢复文件…", async () =>
    {
        if (!SingleSelection) throw new InvalidOperationException("请选择一首音乐以撤销。");
        EnsureKnownFileState(_selection.Select(f => f.Path));
        string path = _selection[0].Path;
        AudioFile file;
        string? warning = null;
        try { file = await _core.ExecuteAsync<AudioFile>("undo", new { path }); }
        catch (CoreException ex) when (ex.Code == "restored_with_warning") { warning = L10n.ExceptionMessage(ex); file = await _core.ExecuteAsync<AudioFile>("read", new { path }); }
        ReplaceFile(file);
        ApplyFilter();
        await SelectAsync([file]);
        Status = warning ?? "已恢复最近一次保存前的文件。";
        if (warning is not null) OperationDetails.Add(warning);
        foreach (var item in file.Warnings) OperationDetails.Add(L10n.Message(item));
        if (file.Warnings.Count > 0) AppendStatus(" 详细提醒见操作记录。");
    });

    public async Task LoadHistoryAsync() => await RunAsync("正在读取标签历史…", async () =>
    {
        if (!SingleSelection) throw new InvalidOperationException("请选择一首音乐以查看历史。");
        var history = await _core.ExecuteAsync<List<HistoryItem>>("history", new { path = _selection[0].Path });
        History.Clear();
        foreach (var item in history) { item.ArtistSeparator = ArtistConnector; History.Add(item); }
        SetStatus("共 {0} 条标签历史。", History.Count);
    });

    public void ApplyHistory(HistoryItem item)
    {
        foreach (var field in Fields.Append(LyricField))
        {
            var snapshot = item.Tags.FirstOrDefault(p => p.Key.Equals(field.Key, StringComparison.OrdinalIgnoreCase));
            if (snapshot.Key is null) continue;
            field.SetValues(snapshot.Value);
            field.Mode = 1;
        }
        OnPropertyChanged(nameof(Lyrics));
        OnPropertyChanged(nameof(LyricsMode));
        Status = "已将历史标签填入编辑区，保存后生效。";
    }

    private void PreparePictureAddition()
    {
        if (!ReplacePicturesOnAdd) return;
        Pictures.Clear();
        if (MultiSelection) PictureModeIndex = 2;
    }

    public async Task AddCoverAsync(string path) => await RunAsync("正在载入封面…", async () =>
    {
        Picture picture = await _core.ExecuteAsync<Picture>("cover_import", new { path });
        PreparePictureAddition();
        Pictures.Add(picture);
        PicturesEdited = true;
        await PreviewCoverAsync(picture);
        Status = "已添加封面，保存标签后写入音乐。";
    });

    public async Task RemoveCoverAsync(Picture picture)
    {
        if (_pendingOnlineExports.Any(export => export.Field == "COVER" && ReferenceEquals(export.Picture, picture))) CancelFollowingExport("COVER");
        Pictures.Remove(picture);
        PicturesEdited = !MultiSelection || Pictures.Count > 0;
        await PreviewCoverAsync(Pictures.FirstOrDefault());
        Status = "已从编辑区移除封面，保存标签后生效。";
    }

    public async Task ExportCoverAsync(Picture picture, string path, bool overwrite = false) => await RunAsync("正在导出封面…", async () =>
    {
        await _core.ExecuteAsync("cover_export", new { picture, path, overwrite });
        Status = "封面已导出。";
    });

    public async Task ResizeCoverAsync(Picture picture, int maxDimension, string format, int quality, long maxBytes = 0) => await RunAsync("正在调整封面…", async () =>
    {
        var resized = await _core.ExecuteAsync<Picture>("cover_resize", new { picture, max_dimension = maxDimension, format, quality, max_bytes = maxBytes });
        int index = Pictures.IndexOf(picture);
        if (index >= 0) Pictures[index] = resized;
        PicturesEdited = true;
        await PreviewCoverAsync(resized);
        Status = "封面已调整，保存标签后生效。";
    });

    public async Task PreviewCoverAsync(Picture? picture)
    {
        int version = ++_coverVersion;
        if (picture is null || picture.Data.Length == 0) { CoverImage = null; return; }
        try
        {
            using var stream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(stream.GetOutputStreamAt(0))) { writer.WriteBytes(picture.Data); await writer.StoreAsync(); }
            stream.Seek(0);
            var image = new BitmapImage();
            await image.SetSourceAsync(stream);
            if (version == _coverVersion) CoverImage = image;
        }
        catch { if (version == _coverVersion) CoverImage = null; }
    }

    public void UpdateCoverMetadata(Picture picture, uint type, string description)
    {
        int index = Pictures.IndexOf(picture);
        if (index < 0) return;
        Pictures[index] = new Picture { MimeType = picture.MimeType, PictureType = (int)type, Description = description, Data = picture.Data };
        PicturesEdited = true;
        Status = "封面类型与描述已修改，保存标签后生效。";
    }

    public async Task TransformLyricsAsync(string operation) => await RunAsync("正在处理歌词…", async () =>
    {
        var result = await _core.ExecuteAsync<LyricResponse>("lyrics_transform", new { text = Lyrics, operation, offset_ms = LyricOffset });
        Lyrics = result.Text;
        LyricsMode = 1;
        Status = "歌词已更新，保存标签后生效。";
    });

    public Task<LyricSearchResponse> FindLyricsAsync(string text, string find, bool regex, bool caseSensitive, int startIndex = 0) =>
        _core.ExecuteAsync<LyricSearchResponse>("lyrics_find", new { text, find, regex, case_sensitive = caseSensitive, start_index = startIndex });

    public async Task ReplaceLyricsAsync(string find, string replacement, bool regex, bool caseSensitive = true, int? matchIndex = null) => await RunAsync("正在替换歌词…", async () =>
    {
        if (string.IsNullOrEmpty(find)) throw new InvalidOperationException("请输入要查找的文本。");
        var result = await _core.ExecuteAsync<LyricResponse>("lyrics_transform", new { text = Lyrics, operation = "replace", find, replacement, regex, case_sensitive = caseSensitive, match_index = matchIndex });
        Lyrics = result.Text; LyricsMode = 1;
        Status = "歌词替换完成，保存标签后生效。";
    });

    public async Task ImportLyricsAsync(string path, string encoding = "auto") => await RunAsync("正在导入歌词…", async () =>
    {
        var result = await _core.ExecuteAsync<LyricResponse>("lyrics_import", new { path, encoding });
        if (result.RequiresConfirmation)
            throw new CoreException("encoding", L10n.T("请核对预览并手动选择编码。") + "\n" + string.Join(" / ", result.Candidates)
                + "\n" + result.Text[..Math.Min(result.Text.Length, 180)]);
        if (string.IsNullOrWhiteSpace(result.Text)) throw new CoreException("empty_lyrics", L10n.T("歌词文件为空，编辑内容已保留。"));
        Lyrics = result.Text; LyricsMode = 1;
        Status = L10n.T("歌词已导入编辑区。") + " " + result.Encoding;
    });

    public async Task ExportLyricsAsync(string path) => await RunAsync("正在导出歌词…", async () =>
    {
        await _core.ExecuteAsync("lyrics_export", new { path, text = Lyrics, encoding = LyricsEncoding, overwrite = true });
        Status = "歌词已导出。";
    });

    public Task SearchAsync() => SearchAsync(null);
    internal async Task<JsonElement?> SearchAsync(string[]? requestedProviders)
    {
        JsonElement? payload = null;
        await RunAsync("正在搜索在线音乐资料…", async () =>
        {
            if (string.IsNullOrWhiteSpace(SearchQuery)) throw new InvalidOperationException("请输入歌曲名或艺术家。");
            var providers = requestedProviders ?? EnabledProviders();
            if (providers.Length == 0) throw new InvalidOperationException("请至少选择一个搜索来源。");
            payload = await _core.ExecuteAsync("search", new { query = SearchQuery, providers });
            var result = payload.Value.Deserialize<SearchResponse>(CoreClient.JsonOptions) ?? new SearchResponse();
            SearchResults.Clear();
            foreach (var item in result.Results) SearchResults.Add(item);
            OperationDetails.Clear();
            foreach (var error in result.Errors) OperationDetails.Add(ReadableError(error));
            SetStatus("找到 {0} 条资料；{1} 个来源返回错误。", SearchResults.Count, result.Errors.Count);
        });
        return payload;
    }

    public Task ApplySearchAsync(SearchResult result, bool withCover, bool withLyrics, bool withTags = true, string lyricsMode = "original")
        => ApplySearchAsync(result, LegacyApplicationOptions(withCover, withLyrics, withTags, true, lyricsMode));

    public Task ApplySearchAsync(SearchResult result, OnlineApplicationOptions options, bool combineSources = false)
        => ApplySearchAsync(result, options, combineSources, null);

    internal async Task ApplySearchAsync(SearchResult result, OnlineApplicationOptions options, bool combineSources,
        Action<IReadOnlyList<SourceAttribution.AppliedField>>? reportSources) => await RunAsync("正在读取所选资料…", async () =>
    {
        if (!HasSelection) throw new InvalidOperationException("请先选择要编辑的本地音乐。");
        var configuration = new OnlineApplicationOptions();
        configuration.Load(options.ToSettings());
        if (!configuration.Fields.Any(f => f.Enabled)) throw new InvalidOperationException("请选择要填入的标签、歌词或封面。");
        int selectionVersion = _selectionVersion;
        string[] selectionPaths = _selection.Select(f => f.Path).ToArray();
        var existing = await BuildOnlineExistingAsync();
        // Identity hints must not manufacture an existing TITLE: an empty tag
        // remains fillable while filename markers can still protect lyrics.
        string localTitle = SingleSelection ? System.IO.Path.GetFileNameWithoutExtension(_selection[0].Path) : "";
        bool hasCover = (_picturesEdited || SingleSelection) ? Pictures.Count > 0
            : _selection.All(f => f.HasPicture || f is AudioFile audio && audio.Pictures.Count > 0);
        // Capture the local target before the first await. Persist the durable
        // instances, never a focused cover/lyrics clone used for this action.
        await PersistSettingsCoreAsync();
        if (_cancelRequested) { Status = "已取消填入资料，编辑内容保留。"; return; }
        var preview = await _core.ExecuteAsync<OnlinePreviewResponse>("online_preview", new
        {
            candidate = result, existing, local_title = localTitle, has_cover = hasCover, field_options = configuration.FieldOptions(),
            lyric_translation_mode = configuration.LyricTranslationMode, lyric_cleanup = configuration.LyricCleanup(), network_concurrency = configuration.NetworkConcurrency,
            skip_instrumental_lyrics = configuration.SkipInstrumentalLyrics, combine_sources = combineSources
        });
        if (preview.Cancelled || _cancelRequested) { Status = "已取消填入资料，编辑内容保留。"; return; }
        if (selectionVersion != _selectionVersion || !_selection.Select(f => f.Path).SequenceEqual(selectionPaths, StringComparer.OrdinalIgnoreCase))
        { Status = "所选文件已变化，请重新生成组合预览。"; return; }
        var appliedFields = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var queuedFields = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        _applyingOnline = true;
        try
        {
            // The latest enabled row owns its export destination. Switching a
            // row from file/both to tag-only must cancel its older queued export;
            // disabled rows keep their existing editor and pending state.
            foreach (var option in configuration.Fields.Where(field => field.Enabled))
            {
                ChangedSinceSave(option.Key);
                _pendingOnlineExports.RemoveAll(export => export.Field == option.Key);
                _onlineExportsFollowingEditor.Remove(option.Key);
            }
            foreach (var pair in preview.Updates)
            {
                var option = configuration.Fields.FirstOrDefault(f => f.Key == pair.Key);
                var field = Fields.Append(LyricField).FirstOrDefault(f => f.Key == pair.Key);
                if (option is null || !option.WritesTag || field is null || pair.Value.Length == 0 || pair.Value.All(string.IsNullOrWhiteSpace)) continue;
                // The core also enforces this policy. Preserve disabled/existing
                // editor values even when a stale transport returns extra data.
                if (!option.Overwrite && existing.TryGetValue(pair.Key, out var old) && old.Any(v => !string.IsNullOrWhiteSpace(v))) continue;
                field.SetValues(pair.Value);
                appliedFields.Add(pair.Key);
                if (pair.Key == "LYRICS") _protectInstrumentalLyrics = configuration.SkipInstrumentalLyrics;
                _onlineApplicationPending = true;
                if (option.Overwrite) _fillEmptyFields.Remove(pair.Key); else _fillEmptyFields.Add(pair.Key);
            }
            var cover = configuration.Field("COVER");
            if (cover.WritesTag && preview.Pictures is { Count: > 0 } pictures && (cover.Overwrite || !hasCover))
            {
                StageFrontPictures(pictures);
                _fillEmptyCover = !cover.Overwrite;
                appliedFields.Add("COVER");
                _onlineApplicationPending = true;
            }
            foreach (var export in preview.Exports)
            {
                var option = configuration.Fields.FirstOrDefault(f => f.Key == export.Field);
                if (option is null || !option.WritesFile) continue;
                if (export.Field == "LYRICS" && string.IsNullOrWhiteSpace(export.Text) || export.Field == "COVER" && export.Picture is null) continue;
                _pendingOnlineExports.RemoveAll(old => old.Field == export.Field);
                var pending = new OnlineExport { Field = export.Field, Text = export.Text, Picture = export.Picture, Overwrite = option.Overwrite };
                if (option.WriteMode == "both" && appliedFields.Contains(export.Field))
                {
                    _onlineExportsFollowingEditor.Add(export.Field);
                    if (export.Field == "LYRICS") pending.Text = Lyrics;
                    else if (export.Field == "COVER") pending.Picture = Pictures.FirstOrDefault();
                }
                _pendingOnlineExports.Add(pending);
                queuedFields.Add(pending.Field);
                if (pending.Field == "LYRICS") _protectInstrumentalLyrics = configuration.SkipInstrumentalLyrics;
                _onlineApplicationPending = true;
            }
        }
        finally { _applyingOnline = false; }
        OnPropertyChanged(nameof(Lyrics)); OnPropertyChanged(nameof(LyricsMode));
        OnPropertyChanged(nameof(PendingExportCount)); OnPropertyChanged(nameof(HasPendingExports)); NotifyEditorState();
        if (configuration.Field("COVER").WritesTag && preview.Pictures is { Count: > 0 } && (configuration.Field("COVER").Overwrite || !hasCover)) await PreviewCoverAsync(Pictures.FirstOrDefault());
        var sources = SourceAttribution.Applied(preview, configuration, appliedFields, queuedFields, SearchResults.Prepend(result));
        OperationDetails.Clear();
        foreach (var warning in preview.Warnings) OperationDetails.Add(L10n.Message(warning));
        foreach (var source in sources) OperationDetails.Add(source.Display);
        reportSources?.Invoke(sources);
        Status = "所选在线资料已填入编辑区，检查后保存。";
        if (HasPendingExports) AppendStatus(" 保存时将导出 {0} 项歌词或封面文件。", PendingExportCount);
        if (preview.Warnings.Count > 0) AppendStatus(" 详细提醒见操作记录。");
    });

    private async Task<Dictionary<string, string[]>> BuildOnlineExistingAsync()
    {
        var editor = await EditorValuesAsync();
        var existing = new Dictionary<string, string[]>(StringComparer.OrdinalIgnoreCase);
        foreach (var field in Fields.Append(LyricField))
        {
            if (field.Mode == 2) continue;
            if (field.Mode == 1 || SingleSelection)
            {
                var values = editor[field.Key];
                if (values.Any(v => !string.IsNullOrWhiteSpace(v))) existing[field.Key] = values;
            }
            else
            {
                // A missing or mixed field must remain available for preview.
                // Save rechecks each file under its read guard using fill_empty_fields.
                var values = _selection.Select(f => f.Tags.GetValueOrDefault(field.Key) ?? []).ToArray();
                if (values.Length > 0 && values.All(v => v.Any(s => !string.IsNullOrWhiteSpace(s))) && values.All(v => v.SequenceEqual(values[0]))) existing[field.Key] = values[0];
            }
        }
        return existing;
    }

    private OnlineApplicationOptions LegacyApplicationOptions(bool cover, bool lyrics, bool tags, bool overwrite, string lyricMode)
    {
        var options = new OnlineApplicationOptions { LyricTranslationMode = lyricMode, NetworkConcurrency = AutoMatchOptions.NetworkConcurrency };
        foreach (var field in options.Fields)
        {
            field.Enabled = field.Key switch { "COVER" => cover, "LYRICS" => lyrics, _ => tags };
            field.Overwrite = overwrite;
        }
        return options;
    }

    private void SetTag(string key, string value) { var field = Fields.First(f => f.Key == key); field.Value = value; field.Mode = 1; }

    public Task PreviewMatchesAsync() => PreviewMatchesAsync(null, null);
    internal async Task<JsonElement?> PreviewMatchesAsync(string[]? requestedProviders, int? requestedConcurrency)
    {
        JsonElement? payload = null;
        await RunAsync("正在匹配所选歌曲…", async () =>
        {
            if (!HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
            var providers = requestedProviders ?? EnabledProviders();
            if (providers.Length == 0) throw new InvalidOperationException("请先在线上搜索中选择至少一个资料来源。");
            string[] paths = _selection.Select(f => f.Path).ToArray();
            int concurrency = requestedConcurrency ?? AutoMatchOptions.NetworkConcurrency;
            await PersistSettingsCoreAsync();
            if (_cancelRequested) { Status = "任务已取消，编辑内容已保留。"; return; }
            payload = await _core.ExecuteAsync("batch_match", new { paths, providers, network_concurrency = concurrency });
            var response = payload.Value.Deserialize<MatchResponse>(CoreClient.JsonOptions) ?? new MatchResponse();
            if (_cancelRequested || response.Cancelled) { Status = "任务已取消，原匹配与人工复核内容已保留。"; return; }
            var fresh = response.Matches.Where(item => item.Candidate is not null).ToArray();
            OperationDetails.Clear();
            foreach (var error in response.Errors) OperationDetails.Add(ReadableError(error));
            foreach (var miss in response.Matches.Where(m => m.Candidate is null)) OperationDetails.Add(miss.Path + " · " + L10n.T("未找到候选资料"));
            if (fresh.Length == 0)
            {
                Status = response.Errors.Count > 0 ? "重新匹配未完成，原匹配与人工复核内容已保留。" : "没有找到候选，原匹配与人工复核内容已保留。";
                return;
            }
            var replaced = fresh.Select(m => AudioPathKey(m.Path)).ToHashSet(StringComparer.OrdinalIgnoreCase);
            var retained = Matches.Where(m => !replaced.Contains(AudioPathKey(m.Path)) &&
                (m.HasReviewedLyrics || paths.Any(p => AudioPathKey(p) == AudioPathKey(m.Path)))).ToArray();
            foreach (var match in Matches.Except(retained)) match.ClearReview();
            Matches.Clear();
            foreach (var item in fresh)
            {
                item.Selected = item.AutoSelect ?? item.Score >= 0.9;
                Matches.Add(item);
            }
            // Old reviews are visible but never silently included in a new run.
            foreach (var previous in retained) { previous.Selected = false; Matches.Add(previous); }
            SetStatus("匹配成功 {0} 首，预选 {1} 首，保留原复核 {2} 首。请核对预览。", fresh.Length, fresh.Count(m => m.Selected), retained.Length);
        });
        return payload;
    }

    public Task EditMatchAsync(BatchMatch match) => EditMatchAsync(match, AutoMatchOptions);
    public async Task EditMatchAsync(BatchMatch match, OnlineApplicationOptions options)
    {
        var file = _library.FirstOrDefault(f => f.Path.Equals(match.Path, StringComparison.OrdinalIgnoreCase));
        if (file is null || match.Candidate is null) { Error = "所选项没有可用资料。"; return; }
        await SelectAsync([file]);
        await ApplySearchAsync(match.Candidate, options);
    }

    public Task ApplyMatchesAsync(bool withCover, bool withLyrics, bool overwrite = false, bool combineSources = false)
        => ApplyMatchesAsync(LegacyApplicationOptions(withCover, withLyrics, true, overwrite, AutoMatchOptions.LyricTranslationMode), combineSources);

    public async Task<JsonElement?> ApplyMatchesAsync(OnlineApplicationOptions options, bool combineSources = false, bool preserveSelection = false)
    {
        JsonElement? payload = null;
        await RunAsync("正在逐首保存匹配资料…", async () =>
        {
            var matches = Matches.Where(m => m.Selected && m.CanApply).ToArray();
            if (matches.Length == 0) throw new InvalidOperationException("请先核对并勾选要应用的候选资料。");
            var configuration = options.Clone();
            if (!configuration.Fields.Any(f => f.Enabled)) throw new InvalidOperationException("请选择要填入的标签、歌词或封面。");
            var revisions = matches.Select(m => m.ReviewRevision).ToArray();
            var candidateKeys = matches.Select(m => ReviewCandidateKey(m.Candidate)).ToArray();
            var libraryPaths = _library.Select(f => AudioPathKey(f.Path)).ToHashSet(StringComparer.OrdinalIgnoreCase);
            if (matches.Any(m => !libraryPaths.Contains(AudioPathKey(m.Path))))
                throw new CoreException("stale_preview", "匹配文件已从列表移除，请重新匹配。");
            var requests = matches.Select(m => new { path = m.Path, source_version = m.SourceVersion,
                candidate = ReviewClone(m.Candidate), reviewed_lyrics = m.ReviewedLyrics, reviewed = m.Reviewed, retry = m.Retry }).ToArray();
            EnsureKnownFileState(matches.Select(m => m.Path));
            await PersistSettingsCoreAsync();
            if (_cancelRequested) { Status = "任务已取消，编辑内容已保留。"; return; }
            if (matches.Where((match, index) => !Matches.Contains(match) || match.ReviewRevision != revisions[index]
                || !match.Path.Equals(requests[index].path, StringComparison.OrdinalIgnoreCase) || ReviewCandidateKey(match.Candidate) != candidateKeys[index]).Any())
            { Status = "所选匹配项已变化，请重新核对后应用。"; return; }
            payload = await _core.ExecuteAsync("batch_apply", new
            {
                matches = requests,
                field_options = configuration.FieldOptions(), lyric_translation_mode = configuration.LyricTranslationMode,
                lyric_cleanup = configuration.LyricCleanup(),
                network_concurrency = configuration.NetworkConcurrency, skip_instrumental_lyrics = configuration.SkipInstrumentalLyrics,
                combine_sources = combineSources
            });
            var result = payload.Value.Deserialize<BatchResult>(CoreClient.JsonOptions) ?? new BatchResult();
            ReportBatch(result, "自动匹配保存");
            var succeeded = result.Succeeded.Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
            foreach (var match in matches.Where(m => succeeded.Contains(m.Path)))
            {
                var saved = result.Succeeded.First(item => item.Path.Equals(match.Path, StringComparison.OrdinalIgnoreCase));
                match.Retry = saved.Retry;
                match.Selected = saved.Partial && match.Retry is not null;
                if (!saved.Partial) match.ClearReview();
                try { ReplaceFile(await _core.ExecuteAsync<AudioFile>("read", new { path = match.Path })); }
                catch (Exception ex) { OperationDetails.Add(match.Path + "：" + L10n.ExceptionMessage(ex)); }
            }
            foreach (var failure in result.Failed.Where(row => row.Retry is not null))
                foreach (var match in matches.Where(m => m.Path.Equals(failure.Path, StringComparison.OrdinalIgnoreCase))) match.Retry = failure.Retry;
            if (preserveSelection && succeeded.Count > 0)
            {
                ParkAgentDraft();
                await SelectAgentFilesAsync(_selection.Select(file => _library.FirstOrDefault(item => AudioPathKey(item.Path) == AudioPathKey(file.Path)) ?? file).ToArray());
            }
            else
            {
                ApplyFilter();
                if (!preserveSelection && result.Uncertain.Count == 0 && result.Failed.Count == 0 && !result.Cancelled && !result.Succeeded.Any(item => item.Partial)) await SelectAsync([]);
            }
        });
        return payload;
    }

    private string[] _providerOrder = [];
    internal string[] OrderProviders(IEnumerable<string> providers)
    {
        var ids = providers.Distinct(StringComparer.Ordinal).ToArray();
        return _providerOrder.Where(ids.Contains).Concat(ids.Except(_providerOrder)).ToArray();
    }
    private string[] EnabledProviders()
    {
        var providers = new List<string>();
        if (SearchNetease) providers.Add("netease"); if (SearchQq) providers.Add("qq");
        if (SearchMusicBrainz) providers.Add("musicbrainz"); if (SearchItunes) providers.Add("itunes");
        if (SearchKugou) providers.Add("kugou"); if (SearchKuwo) providers.Add("kuwo");
        if (SearchLastFm) providers.Add("lastfm"); if (SearchVgmdb) providers.Add("vgmdb");
        return OrderProviders(providers);
    }

    public async Task PreviewRenameAsync() => await RunAsync("正在生成重命名预览…", async () =>
    {
        InvalidateRenamePreview();
        if (!HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
        var preview = CaptureToolPreview(_renamePreviewGeneration);
        var items = await _core.ExecuteAsync<List<RenameItem>>("rename_preview", new { paths = preview.Paths, pattern = RenamePattern, sidecars = RenameSidecars, number_conflicts = RenameNumberConflicts, versioned_preview = true });
        if (!IsToolPreviewCurrent(preview, _renamePreviewGeneration)) { Status = "预览已失效，请重新生成并核对后应用。"; return; }
        _renamePreview = preview;
        foreach (var item in items) { item.Selected = item.CanApply; RenameItems.Add(item); }
        SetStatus("已生成 {0} 项预览。确认后应用。", items.Count);
    });

    public async Task ApplyRenameAsync() => await RunAsync("正在重命名文件…", async () =>
    {
        var items = RenameItems.Where(i => i.Selected && i.CanApply).ToArray();
        RequireToolPreview(_renamePreview, _renamePreviewGeneration, items.Select(item => item.From));
        if (items.Length == 0) throw new InvalidOperationException("没有可应用的重命名项，请先生成预览。");
        EnsureKnownFileState(items.Select(i => i.From));
        var result = await _core.ExecuteAsync<BatchResult>("rename_apply", new { items, sidecars = RenameSidecars });
        ReportBatch(result, "重命名");
        var succeeded = result.Succeeded.Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        foreach (var item in items.Where(i => succeeded.Contains(i.From) || succeeded.Contains(i.To)))
        {
            InvalidateMatchesForPaths([item.From]);
            _library.RemoveAll(f => f.Path.Equals(item.From, StringComparison.OrdinalIgnoreCase));
            try { await AddMovedFileAsync(item.To); }
            catch (Exception ex) { OperationDetails.Add(item.To + "：" + L10n.ExceptionMessage(ex)); }
        }
        if (result.Uncertain.Count == 0) InvalidateRenamePreview();
        ApplyFilter(); if (result.Uncertain.Count == 0) await SelectAsync([]);
    });

    private readonly List<(string Path, string Text, string? Version)> _orphanReviewLyrics = [];
    private void InvalidateMatchesForPaths(IEnumerable<string> paths)
    {
        var removed = paths.Select(AudioPathKey).ToHashSet(StringComparer.OrdinalIgnoreCase);
        foreach (var match in Matches.Where(m => removed.Contains(AudioPathKey(m.Path))).ToArray())
        {
            if (match.ReviewedLyrics is { } lyrics) _orphanReviewLyrics.Add((match.Path, lyrics, match.SourceVersion));
            match.ClearReview();
            Matches.Remove(match);
        }
    }

    public async Task RemoveFromLibraryAsync()
    {
        var paths = _selection.Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        InvalidateMatchesForPaths(paths);
        _library.RemoveAll(f => paths.Contains(f.Path));
        ApplyFilter(); await SelectAsync([]);
        SetStatus("已从列表移除 {0} 首音乐。", paths.Count);
    }

    public void Sort(string key)
    {
        _descending = _sortKey == key && !_descending; _sortKey = key; ApplyFilter();
    }

    private AudioSummary[] _sortedFiles = [];
    private readonly Dictionary<string, AudioSummary> _visibleByPath = new(StringComparer.OrdinalIgnoreCase);
    internal AudioSummary? VisibleFile(string path) => _visibleByPath.GetValueOrDefault(path);

    private static (int Kind, long Number, long Total) TrackOrder(string value)
    {
        var text = value.AsSpan().Trim();
        int slash = text.IndexOf('/');
        if (text.IsEmpty) return (2, 0, 0);
        if (!long.TryParse(slash < 0 ? text : text[..slash].Trim(), out long number) || number < 0) return (1, 0, 0);
        long total = 0;
        if (slash >= 0 && (!long.TryParse(text[(slash + 1)..].Trim(), out total) || total < 0)) return (1, 0, 0);
        return (0, number, total);
    }

    private AudioSummary[] SortLibrary()
    {
        IOrderedEnumerable<AudioSummary> SortBy<T>(Func<AudioSummary, T> key, IComparer<T>? comparer = null) =>
            _descending ? _library.OrderByDescending(key, comparer) : _library.OrderBy(key, comparer);
        IOrderedEnumerable<AudioSummary> SortTracks(Func<AudioSummary, string> key) =>
            _library.OrderBy(file =>
            {
                var (kind, number, total) = TrackOrder(key(file));
                return (kind, _descending ? -number : number, _descending ? -total : total);
            });
        var sorted = _sortKey switch
        {
            "duration" => SortBy(f => f.DurationMs),
            "track" => SortTracks(f => f.Track),
            "disc" => SortTracks(f => f.Disc),
            "bitrate" => SortBy(f => f.Bitrate),
            "sample_rate" => SortBy(f => f.SampleRate),
            "bits_per_sample" => SortBy(f => f.BitsPerSample),
            "channels" => SortBy(f => f.Channels),
            "modified" => SortBy(f => f.ModifiedUnixSeconds),
            _ => SortBy(f => FileField(f, _sortKey), StringComparer.CurrentCultureIgnoreCase)
        };
        return sorted.ThenBy(f => f.Name, StringComparer.OrdinalIgnoreCase).ThenBy(f => f.Path, StringComparer.Ordinal).ToArray();
    }

    private void ApplyFilter(bool queryOnly = false)
    {
        if (!queryOnly || _sortedFiles.Length != _library.Count) _sortedFiles = SortLibrary();
        string query = Filter.Trim();
        IReadOnlyList<AudioSummary> rows = _sortedFiles;
        if (query.Length != 0)
        {
            var selectedPaths = _selection.Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
            rows = _sortedFiles.Where(file => selectedPaths.Contains(file.Path) || file.Matches(FilterField, query)).ToArray();
        }
        bool changed;
        IsUpdatingFiles = true;
        try { changed = Files.ReplaceRows(rows); }
        finally { IsUpdatingFiles = false; }
        if (changed)
        {
            _visibleByPath.Clear();
            foreach (var file in rows) _visibleByPath[file.Path] = file;
        }
        OnPropertyChanged(nameof(LibraryInfo));
        OnPropertyChanged(nameof(SelectionStatus));
        if (changed || !queryOnly) FilesUpdated?.Invoke();
    }

    private static string FileField(AudioSummary file, string key) => key switch
    {
        "title" => file.Title,
        "artist" => file.Artist,
        "album" => file.Album,
        "albumartist" => file.AlbumArtist,
        "year" => file.Year,
        "track" => file.Track,
        "disc" => file.Disc,
        "genre" => file.Genre,
        "composer" => file.Composer,
        "lyricist" => file.Lyricist,
        "comment" => file.Comment,
        "lyrics" => file.LyricsText,
        "tag_formats" => file.TagFormatsText,
        "has_picture" => file.PictureText,
        "directory" => file.Directory,
        "format" => file.Format,
        "path" => file.Path,
        _ => file.Name
    };

    private static string FormatFileTotals(IEnumerable<AudioSummary> files)
    {
        double milliseconds = 0;
        double bytes = 0;
        foreach (var file in files)
        {
            milliseconds += Math.Max(0, file.DurationMs);
            bytes += Math.Max(0, file.FileSizeBytes.GetValueOrDefault());
        }
        var time = TimeSpan.FromMilliseconds(milliseconds);
        var duration = $"{(long)time.TotalHours:D2}:{time.Minutes:D2}:{time.Seconds:D2}";
        return L10n.F("{0} · {1:N1} MiB", duration, bytes / (1024 * 1024));
    }

    private async Task AddMovedFileAsync(string path)
    {
        var file = await _core.ExecuteAsync<AudioFile>("read", new { path });
        file.ArtistSeparator = ArtistConnector;
        _library.Add(file);
    }

    private void ReplaceFile(AudioSummary file)
    {
        file.ArtistSeparator = ArtistConnector;
        int index = _library.FindIndex(f => f.Path.Equals(file.Path, StringComparison.OrdinalIgnoreCase));
        if (index >= 0) _library[index] = file;
    }

    private async Task ReloadSelectionCoreAsync(bool preserveEdits = false)
    {
        var updated = new List<AudioSummary>();
        foreach (string path in _selection.Select(f => f.Path).ToArray())
        {
            try { var file = await _core.ExecuteAsync<AudioFile>("read", new { path }); ReplaceFile(file); updated.Add(file); }
            catch (Exception ex) { OperationDetails.Add(path + "：" + L10n.ExceptionMessage(ex)); }
        }
        // Selection is restored by the view when its items are regenerated.
        ApplyFilter();
        if (!preserveEdits) await SelectAsync(updated);
    }

    private void ReportBatch(BatchResult result, string verb)
    {
        OperationDetails.Clear();
        foreach (var success in result.Succeeded) foreach (var warning in success.Warnings) OperationDetails.Add(success.Path + "\n" + L10n.Message(warning));
        foreach (var success in result.Succeeded)
            foreach (var export in success.Exports.Where(item => item.Status is "failed" or "uncertain"))
                OperationDetails.Add(success.Path + "\n" + export.Field + " · " + (export.Path ?? "") + "\n" + L10n.Message(export.Message ?? "旁挂导出失败。"));
        foreach (var error in result.Failed) OperationDetails.Add(error.Path + "\n" + L10n.CoreError(error.Code, error.Message));
        foreach (var uncertain in result.Uncertain)
        {
            _uncertainPaths.Add(uncertain.Path);
            string detail = L10n.F("⚠ 文件状态需检查：{0}", uncertain.Path) + "\n" + L10n.CoreError(uncertain.Code, uncertain.Message);
            OperationDetails.Add(detail);
            _uncertainMessages[uncertain.Path] = detail;
            RecoveryDetails.Add(detail);
        }
        foreach (var row in result.Skipped.Concat(result.Interrupted)) OperationDetails.Add(row.Path + " · " + L10n.CoreError(row.Code, row.Message));
        int warnings = result.Succeeded.Sum(s => s.Warnings.Count);
        SetStatus("{0}：成功 {1}，失败 {2}。", L10n.Key(verb), result.Succeeded.Count(s => !s.Partial && s.Status is not ("duplicate" or "unchanged")), result.Failed.Count);
        if (result.Skipped.Count > 0) AppendStatus(" 已跳过 {0} 项。", result.Skipped.Count);
        if (result.Succeeded.Any(s => s.Status == "unchanged")) AppendStatus(" 无变化 {0} 项。", result.Succeeded.Count(s => s.Status == "unchanged"));
        if (result.Succeeded.Any(item => item.Partial)) AppendStatus(" 部分完成，旁挂导出失败；请查看操作记录。");
        if (result.Succeeded.Any(item => item.Partial && item.TagSaved == true)) AppendStatus(" 音频标签已保存，再次保存仅重试未完成项。");
        if (warnings > 0) AppendStatus(" {0} 条提醒见操作记录。", warnings);
        if (result.Cancelled) AppendStatus("任务已取消。");
        if (result.Uncertain.Count > 0)
        {
            SetError("{0} 个文件的替换状态无法确认，编辑内容已保留。请先查看操作记录中的备份与恢复路径，检查文件后再继续；不要直接重试。", result.Uncertain.Count);
            AppendStatus(" {0} 个文件需人工检查。", result.Uncertain.Count);
        }
    }

    private void EnsureKnownFileState(IEnumerable<string> paths)
    {
        if (paths.Any(_uncertainPaths.Contains)) throw new InvalidOperationException("文件存在尚未确认的替换状态。请先按操作记录检查并恢复文件，再点击重新读取；不会直接重试写入。");
    }

    public async Task SaveSettingsAsync() => await RunAsync("正在保存设置…", async () => { await PersistSettingsCoreAsync(); Status = "设置已保存到程序目录。"; });
    public async Task ImportMigrationAsync(string directory, string? previewId = null) => await RunAsync("正在导入旧版配置与历史…", async () =>
    {
        var result = await _core.ExecuteAsync("migration_import", new { directory, preview_id = previewId });
        OperationDetails.Clear();
        if (result.TryGetProperty("settings_imported", out var settingsImported)) OperationDetails.Add(L10n.F("配置导入：{0}", settingsImported));
        if (result.TryGetProperty("history_imported", out var historyImported)) OperationDetails.Add(L10n.F("历史导入：{0}", historyImported));
        if (result.TryGetProperty("warnings", out var warnings) && warnings.ValueKind == JsonValueKind.Array)
            foreach (var warning in warnings.EnumerateArray()) OperationDetails.Add(L10n.Message(warning.ToString()));
        await LoadSettingsCoreAsync();
        string? status = result.TryGetProperty("migration_status", out var outcome) ? outcome.GetString() : null;
        Status = status switch
        {
            "unchanged" => "没有新的设置或历史可导入。",
            "partial" => "旧版数据仅部分导入，请查看操作记录。",
            "no_source" => "未找到可识别的旧版数据。",
            "failed" => "导入失败，请查看操作记录。",
            _ => "旧版数据导入完成。详细结果见操作记录。"
        };
        if (status is "failed" or "no_source") Error = Status;
    });

    private async Task LoadSettingsCoreAsync()
    {
        _settings = await _core.ExecuteAsync<JsonObject>("settings_get");
        _settings.Remove("workspaces");
        _settings.Remove("excluded_paths");
        Recursive = Setting("recursive", true);
        Id3VersionIndex = Setting("id3v2_version", 3) == 4 ? 1 : 0;
        Mp3LayerIndex = Setting("mp3_layers","sync") == "primary" ? 1 : 0;
        KeepModifiedTime = Setting("keep_modified_time", false);
        BackupEnabled = Setting("backup_enabled", true);
        HistoryLimit = Setting("history_limit", 20);
        ThemeIndex = Setting("theme", "system") switch { "light" => 1, "dark" => 2, _ => 0 };
        SaveSidecarLyrics = Setting("save_sidecar_lyrics", false);
        LyricsEncoding = Setting("lyrics_encoding", "utf-8");
        LyricsDirectory = Setting("lyrics_directory", "");
        LyricsFilenamePattern = Setting("lyrics_filename_pattern", "{filename}");
        CoverMaxDimension = Setting("cover_max_dimension", 1600);
        MaxCoverBytes = Setting("max_cover_bytes", 20971520);
        CoverWriteFormat = Setting("cover_write_format", "auto");
        CoverWriteQuality = Setting("cover_write_quality", 90);
        if (_settings["_settings_warnings"] is JsonArray warnings)
            foreach (var warning in warnings) OperationDetails.Add(L10n.Message(warning?.ToString() ?? ""));
        AlwaysShowTrayIcon = Setting("always_show_tray_icon", false);
        MinimizeToTray = Setting("minimize_to_tray", false);
        Language = Setting("language", "zh-CN");
        L10n.SetLanguage(Language);
        ItunesCountry = Setting("itunes_country", "US");
        SearchUseFilename = Setting("search_use_filename", false);
        SearchUseArtist = Setting("search_use_artist", true);
        SearchUseAlbum = Setting("search_use_album", true);
        LyricTranslationMode = Setting("lyric_translation_mode", "original");
        LyricTranslationConnector = Setting("lyric_translation_connector", " / ");
        SearchApplicationOptions.Load(_settings["online_application_options"], LyricTranslationMode);
        AutoMatchOptions.Load(_settings["auto_match_options"], LyricTranslationMode);
        bool Inherits(string key) => _settings["_explicit_settings"] is JsonArray keys
            ? !keys.Any(node => node?.ToString() == key + ".lyric_translation_mode")
            : _settings[key]?["lyric_translation_mode"] is null;
        SearchApplicationOptions.InheritLyricMode = Inherits("online_application_options");
        AutoMatchOptions.InheritLyricMode = Inherits("auto_match_options");
        FileFilterIgnoreVideo = Setting("file_filter_ignore_video", false);
        RestrictExtensions = Setting("restrict_extensions", "");
        MinimumDurationSeconds = Setting("minimum_duration_seconds", 0);
        VisibleColumns = (_settings["visible_columns"] as JsonArray)?.Select(v => v?.GetValue<string>()).OfType<string>().ToList() ?? ["title", "artist", "album", "duration"];
        ColumnWidths = _settings["column_widths"]?.Deserialize<Dictionary<string, int>>() ?? [];
        _sortKey = Setting("file_sort_key", "name"); _descending = Setting("file_sort_descending", false);
        FilterField = Setting("file_filter_field", "any");
        Filter = Setting("file_filter_text", "");
        RenamePattern = Setting("rename_pattern", "{artist} - {title}");
        RenameSidecars = Setting("rename_sidecars", true);
        RenameNumberConflicts = Setting("rename_number_conflicts", false);
        FilenameTagsPattern = Setting("filename_tags_pattern", "{artist} - {title}");
        FilenameTagsRegex = Setting("filename_tags_regex", false);
        FilenameTagsTemplate = Setting("filename_tags_template", FilenameTagsRegex ? "{artist} - {title}" : FilenameTagsPattern);
        FilenameTagsExpression = Setting("filename_tags_expression", FilenameTagsRegex ? FilenameTagsPattern : @"^(\d+) - (.+?) - (.+)$");
        FilenameWorkspace = Setting("filename_workspace", FilenameTagsRegex ? "regex" : "template");
        FilenameCustomPattern = Setting("filename_custom_pattern", "");
        ReplacePicturesOnAdd = Setting("picture_add_mode", "append") == "replace_all";
        FilenameTagsGroups = Setting("filename_tags_groups", "1=TRACKNUMBER\n2=ARTIST\n3=TITLE");
        CheckUpdatesOnStartup = Setting("check_updates_on_startup", false);
        IgnoredUpdateVersion = Setting("ignored_update_version", "");
        SetArtistConnector(Setting("artist_connector", "; "));
        OnlineSearchLimit = Setting("online_search_limit", 15);
        OnlineProviderSearchLimits = _settings["online_provider_search_limits"]?.Deserialize<Dictionary<string, int>>() ?? [];
        try { WindowPlacement = _settings["window_placement"]?.Deserialize<DesktopWindowPlacement>(); }
        catch (JsonException) { WindowPlacement = null; }
        _providerOrder = (_settings["providers"] as JsonArray)?.Select(p => p!.GetValue<string>()).ToArray() ?? ["netease", "qq", "musicbrainz", "itunes"];
        var providers = _providerOrder.ToHashSet(StringComparer.Ordinal);
        SearchNetease = providers.Contains("netease"); SearchQq = providers.Contains("qq");
        SearchMusicBrainz = providers.Contains("musicbrainz"); SearchItunes = providers.Contains("itunes");
        SearchKugou = providers.Contains("kugou"); SearchKuwo = providers.Contains("kuwo"); SearchLastFm = providers.Contains("lastfm"); SearchVgmdb = providers.Contains("vgmdb");
        SourceFieldPriority = _settings["source_field_priority"]?.Deserialize<Dictionary<string, string[]>>() ?? [];
        OnPropertyChanged(nameof(SearchNetease)); OnPropertyChanged(nameof(SearchQq));
        OnPropertyChanged(nameof(SearchMusicBrainz)); OnPropertyChanged(nameof(SearchItunes));
        _editorBaseline = CaptureSettings();
    }

    private T Setting<T>(string key, T fallback)
    {
        try { return _settings[key] is JsonValue value ? value.GetValue<T>() : fallback; }
        catch { return fallback; }
    }

    private JsonObject _editorBaseline = new();
    internal bool LastFmConfigured => Setting("lastfm_key_configured", false);

    private JsonObject CaptureSettings()
    {
        var draft = new JsonObject();
        draft["recursive"] = Recursive;
        draft["id3v2_version"] = Id3VersionIndex == 0 ? 3 : 4;
        draft["mp3_layers"] = Mp3LayerIndex == 1 ? "primary" : "sync";
        draft["keep_modified_time"] = KeepModifiedTime;
        draft["backup_enabled"] = BackupEnabled;
        draft["history_limit"] = (int)Math.Clamp(HistoryLimit, 1, 1000);
        draft["theme"] = ThemeIndex switch { 1 => "light", 2 => "dark", _ => "system" };
        draft["save_sidecar_lyrics"] = SaveSidecarLyrics;
        draft["lyrics_encoding"] = LyricsEncoding;
        draft["lyrics_directory"] = LyricsDirectory;
        draft["lyrics_filename_pattern"] = LyricsFilenamePattern;
        draft["cover_max_dimension"] = (int)Math.Clamp(CoverMaxDimension, 32, 8192);
        draft["max_cover_bytes"] = MaxCoverBytes <= 0 ? 0 : (long)Math.Clamp(MaxCoverBytes, 1024, 104857600);
        draft["cover_write_format"] = CoverWriteFormat;
        draft["cover_write_quality"] = (int)Math.Clamp(CoverWriteQuality, 1, 100);
        draft["always_show_tray_icon"] = AlwaysShowTrayIcon;
        draft["minimize_to_tray"] = MinimizeToTray;
        draft["language"] = Language;
        draft["itunes_country"] = ItunesCountry.Trim().ToUpperInvariant();
        draft["search_use_filename"] = SearchUseFilename;
        draft["search_use_artist"] = SearchUseArtist;
        draft["search_use_album"] = SearchUseAlbum;
        draft["lyric_translation_mode"] = LyricTranslationMode;
        draft["lyric_translation_connector"] = LyricTranslationConnector;
        draft["online_application_options"] = SearchApplicationOptions.ToSettings();
        draft["auto_match_options"] = AutoMatchOptions.ToSettings();
        draft["file_filter_ignore_video"] = FileFilterIgnoreVideo;
        draft["restrict_extensions"] = RestrictExtensions;
        draft["minimum_duration_seconds"] = (int)MinimumDurationSeconds;
        draft["visible_columns"] = JsonSerializer.SerializeToNode(VisibleColumns);
        draft["column_widths"] = JsonSerializer.SerializeToNode(ColumnWidths);
        draft["file_sort_key"] = _sortKey; draft["file_sort_descending"] = _descending;
        draft["file_filter_field"] = FilterField;
        draft["file_filter_text"] = Filter;
        draft["rename_pattern"] = RenamePattern;
        draft["rename_sidecars"] = RenameSidecars;
        draft["rename_number_conflicts"] = RenameNumberConflicts;
        draft["filename_tags_pattern"] = FilenameTagsPattern;
        draft["filename_tags_regex"] = FilenameTagsRegex;
        draft["filename_tags_template"] = FilenameTagsTemplate;
        draft["filename_tags_expression"] = FilenameTagsExpression;
        draft["filename_workspace"] = FilenameWorkspace;
        draft["filename_custom_pattern"] = FilenameCustomPattern;
        draft["picture_add_mode"] = ReplacePicturesOnAdd ? "replace_all" : "append";
        draft["filename_tags_groups"] = FilenameTagsGroups;
        draft["check_updates_on_startup"] = CheckUpdatesOnStartup;
        draft["ignored_update_version"] = IgnoredUpdateVersion;
        draft["artist_connector"] = ArtistConnector;
        draft["online_search_limit"] = OnlineSearchLimit;
        draft["online_provider_search_limits"] = JsonSerializer.SerializeToNode(OnlineProviderSearchLimits);
        if (WindowPlacement is not null) draft["window_placement"] = JsonSerializer.SerializeToNode(WindowPlacement);
        draft["providers"] = JsonSerializer.SerializeToNode(EnabledProviders());
        draft["source_field_priority"] = JsonSerializer.SerializeToNode(SourceFieldPriority);
        if (SearchApplicationOptions.InheritLyricMode) draft["online_application_options"]!["lyric_translation_mode"] = "inherit";
        if (AutoMatchOptions.InheritLyricMode) draft["auto_match_options"]!["lyric_translation_mode"] = "inherit";
        return draft;
    }

    // The view only publishes a new snapshot after Rust validates and
    // atomically writes the changed fields. Never submit cached unrelated keys.
    internal Task<bool> CommitPreferencesAsync(JsonObject draft) => RunAsync("正在保存设置…", async () =>
    {
        await PersistSettingsCoreAsync(draft);
        await LoadSettingsCoreAsync();
        Status = "设置已保存到程序目录。";
    });

    private async Task PersistSettingsCoreAsync(JsonObject? edits = null)
    {
        var draft = CaptureSettings();
        if (edits is not null)
            foreach (var (key, value) in edits) draft[key] = value?.DeepClone();
        var patch = new JsonObject();
        var expected = new JsonObject();
        foreach (var (key, value) in draft)
        {
            if (JsonNode.DeepEquals(value, _editorBaseline[key])) continue;
            if (key is "online_application_options" or "auto_match_options" && value is JsonObject options)
            {
                var partial = new JsonObject();
                foreach (var (field, next) in options)
                {
                    if (JsonNode.DeepEquals(next, _editorBaseline[key]?[field])) continue;
                    if (field == "lyric_cleanup" && next is JsonObject cleanup)
                    {
                        var changed = new JsonObject();
                        foreach (var (name, flag) in cleanup)
                            if (!JsonNode.DeepEquals(flag, _editorBaseline[key]?[field]?[name])) changed[name] = flag?.DeepClone();
                        partial[field] = changed;
                    }
                    else partial[field] = next?.DeepClone();
                }
                patch[key] = partial;
            }
            else patch[key] = value?.DeepClone();
            string compare = key == "lastfm_api_key" ? "lastfm_revision" : key;
            expected[compare] = _settings[compare]?.DeepClone();
        }
        var receipt = await _core.ExecuteAsync("settings_save", new { settings = patch, expected });
        foreach (string key in patch.Select(item => item.Key).Where(key => key != "lastfm_api_key"))
        {
            _settings[key] = receipt.TryGetProperty(key, out var actual) ? JsonNode.Parse(actual.GetRawText()) : draft[key]?.DeepClone();
            _editorBaseline[key] = draft[key]?.DeepClone();
        }
    }

    private static string ReadableError(JsonElement error)
    {
        if (error.ValueKind != JsonValueKind.Object) return L10n.Message(error.ToString());
        string context = string.Join(" · ", new[] { "path", "provider" }.Where(name => error.TryGetProperty(name, out _)).Select(name => error.GetProperty(name).ToString()));
        string code = error.TryGetProperty("code", out var codeValue) ? codeValue.GetString() ?? "" : "";
        string message = error.TryGetProperty("message", out var messageValue) ? messageValue.ToString() : error.ToString();
        return context + (context.Length > 0 ? "\n" : "") + L10n.CoreError(code, message);
    }
    private sealed class ScanResponse { public List<AudioSummary> Files { get; set; } = []; public List<JsonElement> Errors { get; set; } = []; public bool Cancelled { get; set; } public int FilteredVideo { get; set; } public int FilteredExtension { get; set; } public int FilteredDuration { get; set; } }
    private sealed class SearchResponse { public List<SearchResult> Results { get; set; } = []; public List<JsonElement> Errors { get; set; } = []; }
    private sealed class MatchResponse { public List<BatchMatch> Matches { get; set; } = []; public List<JsonElement> Errors { get; set; } = []; public bool Cancelled { get; set; } }
    private sealed class LyricResponse { public string[] Candidates { get; set; } = []; public string? Encoding { get; set; } public bool RequiresConfirmation { get; set; } public string Text { get; set; } = ""; }
    public sealed record LyricMatch(int Index, int StartUtf16, int LengthUtf16);
    public sealed record LyricSearchResponse(LyricMatch[] Matches, bool Truncated, int Total = 0, int StartIndex = 0, int? NextIndex = null);
    private sealed class BatchResult { public List<BatchFailure> Skipped { get; set; } = []; public List<BatchFailure> Interrupted { get; set; } = []; public List<BatchSuccess> Succeeded { get; set; } = []; public List<BatchFailure> Failed { get; set; } = []; public List<BatchUncertain> Uncertain { get; set; } = []; public bool Cancelled { get; set; } }
    private sealed class BatchSuccess { public string? EditRevision { get; set; } public string? Status { get; set; } public JsonElement? Retry { get; set; } public string Path { get; set; } = ""; public List<string> Warnings { get; set; } = []; public bool Partial { get; set; } public bool? TagSaved { get; set; } public List<ExportOutcome> Exports { get; set; } = []; }
    private sealed class ExportOutcome { public bool Automatic { get; set; } public string Field { get; set; } = ""; public string? Path { get; set; } public string Status { get; set; } = ""; public string? Message { get; set; } }
    private sealed class BatchFailure { public JsonElement? Retry { get; set; } public List<ExportOutcome> Exports { get; set; } = []; public string Path { get; set; } = ""; public string Code { get; set; } = ""; public string Message { get; set; } = ""; }
    private sealed class BatchUncertain { public string Path { get; set; } = ""; public string Code { get; set; } = ""; public string Message { get; set; } = ""; }
}
