using System.Collections.ObjectModel;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    public ObservableCollection<TagChangePreview> TagPreviews { get; } = [];
    public ObservableCollection<RenameItem> OrganizeItems { get; } = [];
    public List<string> VisibleColumns { get; set; } = ["title", "artist", "album", "duration"];
    public Dictionary<string, int> ColumnWidths { get; set; } = [];
    public string SortKey => _sortKey;
    public bool SortDescending => _descending;
    public bool FileFilterIgnoreVideo { get; set; }
    public string RestrictExtensions { get; set; } = "";
    public double MinimumDurationSeconds { get; set; }
    public bool IgnoreInstrumentalLyrics { get; set; }
    public bool SearchKugou { get; set; }
    public bool SearchKuwo { get; set; }
    public bool SearchLastFm { get; set; }
    public bool SearchVgmdb { get; set; }
    public bool AlwaysShowTrayIcon { get; set; }
    public bool MinimizeToTray { get; set; }
    public string Language { get; set; } = "zh-CN";
    public string ItunesCountry { get; set; } = "US";
    public bool SearchUseFilename { get; set; }
    public bool SearchUseArtist { get; set; } = true;
    public bool SearchUseAlbum { get; set; } = true;
    public string LyricTranslationMode { get; set; } = "original";
    public string LyricTranslationConnector { get; set; } = " / ";
    public string UpdateUrl { get; private set; } = "";
    public string UpdateMessage { get; private set; } = "";

    public async Task CheckUpdateAsync()
    {
        UpdateUrl = UpdateMessage = "";
        await RunAsync("正在检查发布版本…", async () =>
        {
            var result = await _core.ExecuteAsync<System.Text.Json.JsonElement>("check_update");
            var message = result.TryGetProperty("message", out var text) ? L10n.Message(text.GetString() ?? "") : "";
            if (result.TryGetProperty("latest_version", out var latest) && latest.ValueKind == System.Text.Json.JsonValueKind.String)
                message += "\n" + latest.GetString();
            if (result.TryGetProperty("source", out var source) && source.GetString() == "github_releases_latest")
                message += "\n" + L10n.T("版本号来自 GitHub 官方发行页。");
            var link = result.TryGetProperty("url", out var url) ? url.GetString() ?? "" : "";
            UpdateMessage = message;
            UpdateUrl = link;
            Status = message;
        });
    }

    public void RefreshLanguage()
    {
        foreach (var field in Fields) field.RefreshLanguage();
        OnPropertyChanged(nameof(EditorState)); OnPropertyChanged(nameof(SelectionStatus));
        OnPropertyChanged(nameof(SelectionInfo)); OnPropertyChanged(nameof(LibraryInfo));
        OnPropertyChanged(nameof(Status)); OnPropertyChanged(nameof(Error));
        OnPropertyChanged(nameof(ProgressText)); OnPropertyChanged(nameof(RecoverySummary));
    }

    public async Task<List<Picture>> ReadAudioPicturesAsync(string path)
    {
        List<Picture> pictures = [];
        await RunAsync("正在读取音频封面…", async () =>
        {
            var audio = await _core.ExecuteAsync<AudioFile>("read", new { path });
            pictures = audio.Pictures;
            if (pictures.Count == 0) Status = "所选音频没有内嵌封面。";
            else SetStatus("已读取 {0} 张封面，请选择要加入编辑区的图片。", pictures.Count);
        });
        return pictures;
    }

    public async Task AddAudioPicturesAsync(IEnumerable<Picture> pictures)
    {
        var added = pictures.ToArray();
        if (added.Length == 0) return;
        PreparePictureAddition();
        foreach (var picture in added) Pictures.Add(picture);
        PicturesEdited = true;
        await PreviewCoverAsync(added[0]);
        SetStatus("已加入 {0} 张封面，保存标签后生效。", added.Length);
    }

    public async Task RecycleSelectionAsync() => await RunAsync("正在移到 Windows 回收站…", async () =>
    {
        var paths = _selection.Select(f => f.Path).ToArray();
        if (paths.Length == 0) throw new InvalidOperationException("请先选择音乐文件。");
        EnsureKnownFileState(paths);
        var receipt = await _core.ExecuteAsync("recycle", new { paths, edit_revisions = _editRevisions });
        var result = ReadAgentBatch("recycle", receipt);
        ReportBatch(result, "移到回收站");
        var succeeded = result.Succeeded.Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        if (succeeded.Count > 0)
        {
            InvalidateMatchesForPaths(succeeded);
            _library.RemoveAll(f => succeeded.Contains(f.Path));
            var remaining = _selection.Where(f => !succeeded.Contains(f.Path)).ToArray();
            ApplyFilter();
            if (remaining.Length == 0 || result.Uncertain.Count == 0 && !IsDirty) await SelectAsync(remaining);
            else
            {
                _selection = remaining.ToList();
                foreach (string removed in succeeded) { _editRevisions.Remove(removed); _completedEdits.Remove(removed); }
                SelectionInfo = _selection.Count == 1 ? _selection[0].Name + "\n" + _selection[0].Technical :
                    L10n.F("已选择 {0} 首音乐 · 各文件不同的值将保留", _selection.Count);
                OnPropertyChanged(nameof(MultiSelection));
                OnPropertyChanged(nameof(HasSelection)); OnPropertyChanged(nameof(SingleSelection));
                OnPropertyChanged(nameof(SelectionStatus)); OnPropertyChanged(nameof(IsEditorEnabled));
            }
        }
    });

    public async Task PreviewFilenameTagsAsync(string pattern, bool regex, Dictionary<string, string> groups) => await RunAsync("正在从文件名提取标签…", async () =>
    {
        InvalidateTagPreviews();
        if (!HasSelection) throw new InvalidOperationException("请先选择要提取标签的音乐。");
        await PreviewTagsCoreAsync("filename_tags_preview", new { paths = _selection.Select(f => f.Path).ToArray(), pattern, regex, groups, versioned_preview = true });
    });

    public async Task PreviewTagTransformAsync(string[] fields, string operation, string find, string replacement, bool regex) => await RunAsync("正在生成标签处理预览…", async () =>
    {
        InvalidateTagPreviews();
        if (!HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
        if (fields.Length == 0) throw new InvalidOperationException("请选择需要处理的标签字段。");
        await PreviewTagsCoreAsync("tags_transform_preview", new { paths = _selection.Select(f => f.Path).ToArray(), fields, operation, find, replacement, regex, versioned_preview = true });
    });

    private void SetTagPreviews(List<TagChangePreview> items)
    {
        TagPreviews.Clear();
        foreach (var item in items) { item.Selected = item.CanApply; TagPreviews.Add(item); }
        SetStatus("生成 {0} 项预览，{1} 项无法处理。检查后勾选应用。", items.Count, items.Count(i => !string.IsNullOrEmpty(i.Error)));
    }

    public async Task PreviewTagRedecodeAsync(string[] fields, string fromEncoding, string toEncoding, bool originalBytes = false) => await RunAsync("正在生成乱码修复预览…", async () =>
    {
        InvalidateTagPreviews();
        if (!HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
        await PreviewTagsCoreAsync("tags_redecode_preview", new { paths = _selection.Select(f => f.Path).ToArray(), fields, from_encoding = fromEncoding, to_encoding = toEncoding, original_bytes = originalBytes, versioned_preview = true });
    });

    public async Task PreviewFilenameTransformAsync(string operation) => await RunAsync("正在生成文件名转换预览…", async () =>
    {
        InvalidateRenamePreview();
        if (!HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
        var preview = CaptureToolPreview(_renamePreviewGeneration);
        var items = await _core.ExecuteAsync<List<RenameItem>>("filename_transform_preview", new { paths = preview.Paths, operation, sidecars = RenameSidecars, versioned_preview = true });
        if (!IsToolPreviewCurrent(preview, _renamePreviewGeneration)) { Status = "预览已失效，请重新生成并核对后应用。"; return; }
        _renamePreview = preview;
        foreach (var item in items) { item.Selected = item.CanApply; RenameItems.Add(item); }
        SetStatus("生成 {0} 项文件名转换预览，请核对后应用。", items.Count);
    });

    public async Task ApplyTagPreviewsAsync() => await RunAsync("正在备份并应用标签处理…", async () =>
    {
        var items = TagPreviews.Where(i => i.Selected && i.CanApply).ToArray();
        RequireToolPreview(_tagPreview, _tagPreviewGeneration, items.Select(item => item.Path));
        if (items.Length == 0) throw new InvalidOperationException("请先预览并选择需要应用的项。");
        EnsureKnownFileState(items.Select(i => i.Path));
        var payload = items.Select(i => new { path = i.Path, updates = i.Updates, source_version = i.SourceVersion }).ToArray();
        var result = await _core.ExecuteAsync<BatchResult>("tags_apply", new { items = payload, keep_modified_time = KeepModifiedTime, id3v2_version = Id3VersionIndex == 0 ? 3 : 4 });
        ReportBatch(result, "标签处理");
        var succeeded = result.Succeeded.Select(i => i.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        foreach (var item in TagPreviews.Where(i => succeeded.Contains(i.Path))) item.Selected = false;
        if (result.Uncertain.Count == 0) await ReloadSelectionCoreAsync(preserveEdits: result.Failed.Count > 0 || result.Cancelled);
    });

    public void ApplyTagPreviewToEditor(TagChangePreview preview)
    {
        foreach (var pair in preview.Updates)
        {
            var field = Fields.Append(LyricField).FirstOrDefault(f => f.Key.Equals(pair.Key, StringComparison.OrdinalIgnoreCase));
            if (field is null) continue;
            field.SetValues(pair.Value);
            field.Mode = 1;
        }
        OnPropertyChanged(nameof(Lyrics)); OnPropertyChanged(nameof(LyricsMode));
    }

    public async Task PreviewOrganizeAsync(string destination, string pattern, bool includeSidecars) => await RunAsync("正在生成目录归档预览…", async () =>
    {
        InvalidateOrganizePreview();
        if (!HasSelection) throw new InvalidOperationException("请选择需要归档的音乐。");
        if (string.IsNullOrWhiteSpace(destination)) throw new InvalidOperationException("请选择目标目录。");
        var preview = CaptureToolPreview(_organizePreviewGeneration);
        var items = await _core.ExecuteAsync<List<RenameItem>>("organize_preview", new { paths = preview.Paths, destination, pattern, include_sidecars = includeSidecars, versioned_preview = true });
        if (!IsToolPreviewCurrent(preview, _organizePreviewGeneration)) { Status = "预览已失效，请重新生成并核对后应用。"; return; }
        _organizePreview = preview;
        _organizePreviewDestination = destination;
        _organizePreviewSidecars = includeSidecars;
        foreach (var item in items) { item.Selected = item.CanApply; OrganizeItems.Add(item); }
        SetStatus("生成 {0} 项归档预览，请核对目标路径后应用。", items.Count);
    });

    public async Task ApplyOrganizeAsync(string destination, bool includeSidecars) => await RunAsync("正在移动音乐并同步目录…", async () =>
    {
        var items = OrganizeItems.Where(i => i.Selected && i.CanApply).ToArray();
        RequireToolPreview(_organizePreview, _organizePreviewGeneration, items.Select(item => item.From));
        if (!string.Equals(destination, _organizePreviewDestination, StringComparison.OrdinalIgnoreCase) || includeSidecars != _organizePreviewSidecars)
            throw new InvalidOperationException("预览已失效，请重新生成并核对后应用。");
        if (items.Length == 0) throw new InvalidOperationException("请先生成预览并勾选可应用的项。");
        EnsureKnownFileState(items.Select(i => i.From));
        var result = await _core.ExecuteAsync<BatchResult>("organize_apply", new { items, include_sidecars = includeSidecars });
        ReportBatch(result, "目录归档");
        var succeeded = result.Succeeded.Select(i => i.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        foreach (var item in items.Where(i => succeeded.Contains(i.From) || succeeded.Contains(i.To)))
        {
            InvalidateMatchesForPaths([item.From]);
            _library.RemoveAll(f => f.Path.Equals(item.From, StringComparison.OrdinalIgnoreCase));
            item.Selected = false;
            try { await AddMovedFileAsync(item.To); }
            catch (Exception ex) { OperationDetails.Add(item.To + "：" + L10n.ExceptionMessage(ex)); }
        }
        ApplyFilter(); if (result.Uncertain.Count == 0) await SelectAsync([]);
    });

}
