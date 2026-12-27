using System.ComponentModel;
using System.Collections.Specialized;
using System.Text.Json;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    private static T ReviewClone<T>(T value) => JsonSerializer.Deserialize<T>(JsonSerializer.Serialize(value, CoreClient.JsonOptions), CoreClient.JsonOptions)!;
    private static Picture ReviewClone(Picture picture) => new() { MimeType = picture.MimeType, PictureType = picture.PictureType, Description = picture.Description, Data = [.. picture.Data] };
    private static List<Picture> ReviewClone(List<Picture> pictures) => pictures.Select(ReviewClone).ToList();
    private static List<OnlineExport> ReviewClone(List<OnlineExport> exports) => exports.Select(export => new OnlineExport
        { Field = export.Field, Text = export.Text, Overwrite = export.Overwrite, Picture = export.Picture is null ? null : ReviewClone(export.Picture) }).ToList();
    private static AudioFile ReviewClone(AudioFile file) => new()
    {
        Path = file.Path, SourceVersion = file.SourceVersion, Name = file.Name, Format = file.Format, DurationMs = file.DurationMs, Bitrate = file.Bitrate,
        SampleRate = file.SampleRate, Channels = file.Channels, BitsPerSample = file.BitsPerSample, IsVideo = file.IsVideo,
        HasPicture = file.HasPicture, PictureCount = file.PictureCount,
        Tags = file.Tags.ToDictionary(pair => pair.Key, pair => pair.Value.ToArray(), StringComparer.OrdinalIgnoreCase),
        Pictures = ReviewClone(file.Pictures), Warnings = [.. file.Warnings]
    };
    private static string ReviewCandidateKey(SearchResult? candidate) => JsonSerializer.Serialize(candidate, CoreClient.JsonOptions);
    private static string ReviewOptionsKey(OnlineApplicationOptions options) => options.ToSettings().ToJsonString();
    private static string ReviewLyrics(Dictionary<string, string[]> tags) => string.Join(Environment.NewLine,
        tags.FirstOrDefault(p => p.Key.Equals("LYRICS", StringComparison.OrdinalIgnoreCase)).Value ?? []);

    private bool ReviewIsCurrent(MatchReviewSession session) => !session.IsClosed && Matches.Contains(session.Match)
        && session.Match.ReviewRevision == session.MatchRevision
        && string.Equals(session.Match.Path, session.LocalPath, StringComparison.OrdinalIgnoreCase)
        && ReviewCandidateKey(session.Match.Candidate) == session.CandidateSnapshot
        && ReviewOptionsKey(session.SourceOptions) == session.OptionsSnapshot;

    public async Task<MatchReviewSession?> PrepareMatchReviewAsync(BatchMatch match, OnlineApplicationOptions options, bool combineSources = false, bool useSuppliedLyrics = false)
    {
        MatchReviewSession? prepared = null;
        await RunAsync("正在准备逐曲复核资料…", async () =>
        {
            if (!Matches.Contains(match) || match.Candidate is null) throw new InvalidOperationException("所选匹配项已变化，请重新选择。");
            if (match.Retry is not null) throw new InvalidOperationException("此曲还有旁挂文件待重试。请先重试保存或重新匹配，再开始新的复核。");
            string path = match.Path;
            long revision = match.ReviewRevision;
            string candidateKey = ReviewCandidateKey(match.Candidate);
            string optionsKey = ReviewOptionsKey(options);
            var candidate = ReviewClone(match.Candidate);
            var configuration = options.Clone();
            bool Current() => !_cancelRequested && Matches.Contains(match) && match.ReviewRevision == revision
                && match.Path.Equals(path, StringComparison.OrdinalIgnoreCase) && ReviewCandidateKey(match.Candidate) == candidateKey
                && ReviewOptionsKey(options) == optionsKey;
            var original = await _core.ExecuteAsync<AudioFile>("read", new { path, versioned_preview = true });
            if (!Current()) return;
            if (match.SourceVersion is not null && original.SourceVersion != match.SourceVersion)
                throw new CoreException("stale_preview", "本地文件已变化，请重新匹配。");
            original = ReviewClone(original);
            var existing = new Dictionary<string, string[]>(original.Tags, StringComparer.OrdinalIgnoreCase);
            string localTitle = System.IO.Path.GetFileNameWithoutExtension(path);
            var preview = await _core.ExecuteAsync<OnlinePreviewResponse>("online_preview", new
            {
                path, source_version = original.SourceVersion, candidate, existing, local_title = localTitle, has_cover = original.Pictures.Count > 0,
                field_options = configuration.FieldOptions(), lyric_translation_mode = configuration.LyricTranslationMode,
                lyric_cleanup = configuration.LyricCleanup(),
                network_concurrency = configuration.NetworkConcurrency, skip_instrumental_lyrics = configuration.SkipInstrumentalLyrics,
                combine_sources = combineSources
            });
            if (!Current() || preview.Cancelled) return;
            var records = new[] { candidate }.Concat(match.Alternatives.Select(item => item.Candidate))
                .DistinctBy(item => (item.Provider, item.Id)).ToArray();
            FieldCredit Origin(string key) => preview.FieldSources is { } origins
                && origins.TryGetValue(key.ToUpperInvariant(), out var entry)
                ? FieldCredit.ForField(entry, records, key == "COVER") : FieldCredit.Unknown;
            var tagCredits = new Dictionary<string, FieldCredit>(StringComparer.OrdinalIgnoreCase);
            var finalTags = new Dictionary<string, string[]>(original.Tags, StringComparer.OrdinalIgnoreCase);
            foreach (var pair in preview.Updates)
            {
                var option = configuration.Fields.FirstOrDefault(field => field.Key.Equals(pair.Key, StringComparison.OrdinalIgnoreCase));
                if (option?.WritesTag != true || (!option.Overwrite && existing.TryGetValue(pair.Key, out var old) && old.Any(v => !string.IsNullOrWhiteSpace(v)))) continue;
                finalTags[pair.Key] = [.. pair.Value];
                tagCredits[pair.Key] = Origin(pair.Key);
            }
            var cover = configuration.Field("COVER");
            var finalPictures = ReviewClone(original.Pictures);
            bool embedsCover = cover.WritesTag && preview.Pictures is { Count: > 0 } && (cover.Overwrite || original.Pictures.Count == 0);
            if (embedsCover)
            {
                int front = finalPictures.FindIndex(p => p.PictureType == 3);
                if (front < 0 && finalPictures.Count > 0 && original.Format.ToUpperInvariant() is "MP4" or "M4A") front = 0;
                if (front >= 0) finalPictures.RemoveAt(front);
                finalPictures.InsertRange(0, ReviewClone(preview.Pictures!));
            }
            var exports = ReviewClone(preview.Exports.Where(export => configuration.Fields.Any(field => field.Key == export.Field && field.WritesFile)).ToList());
            var preparedPictures = embedsCover ? ReviewClone(preview.Pictures!)
                : exports.Where(item => item.Field == "COVER" && item.Picture is not null).Select(item => ReviewClone(item.Picture!)).ToList();
            string? exportedLyrics = exports.FirstOrDefault(export => export.Field == "LYRICS")?.Text;
            string finalLyrics = exportedLyrics ?? ReviewLyrics(finalTags);
            var comparisons = original.Tags.Keys.Union(finalTags.Keys, StringComparer.OrdinalIgnoreCase).Union(["LYRICS"], StringComparer.OrdinalIgnoreCase).OrderBy(key => key, StringComparer.OrdinalIgnoreCase)
                .Select(key => new MatchReviewTag
                {
                    Key = key, OriginalValue = string.Join(key.Equals("LYRICS", StringComparison.OrdinalIgnoreCase) ? Environment.NewLine : "; ", original.Tags.GetValueOrDefault(key) ?? []),
                    FinalValue = string.Join(key.Equals("LYRICS", StringComparison.OrdinalIgnoreCase) ? Environment.NewLine : "; ", finalTags.GetValueOrDefault(key) ?? []),
                    Changed = !(original.Tags.GetValueOrDefault(key) ?? []).SequenceEqual(finalTags.GetValueOrDefault(key) ?? []),
                    Credit = tagCredits.TryGetValue(key, out var credit) ? credit : FieldCredit.Local(original.Tags.ContainsKey(key)),
                    WriteMode = configuration.Fields.FirstOrDefault(field => field.Key.Equals(key, StringComparison.OrdinalIgnoreCase))?.WriteMode ?? "tag"
                }).ToList();
            var session = new MatchReviewSession
            {
                Prepared = preview.ReviewId is not null ? preview : null,
                Match = match, MatchRevision = revision, CandidateSnapshot = candidateKey, Candidate = candidate,
                SourceOptions = options, OptionsSnapshot = optionsKey,
                CombineSources = combineSources,
                Original = original, Options = configuration, FinalTags = finalTags, TagComparisons = comparisons,
                FinalPictures = finalPictures, PreparedPictures = preparedPictures, EmbedsCover = embedsCover,
                CoverCredit = preparedPictures.Count > 0 ? Origin("COVER") : FieldCredit.Local(finalPictures.Count > 0),
                Exports = exports, FinalLyrics = finalLyrics
            };
            session.IsCurrent = () => ReviewIsCurrent(session);
            // The core chooses a complete rendition (including any translation)
            // before recording the field's actual origin. Do not infer it from
            // the selected song or the independent comparison lyric selector.
            session.InitializeLyrics(match.ReviewedLyrics ?? finalLyrics, exportedLyrics is not null
                ? Origin("LYRICS") : comparisons.Single(row => row.Key.Equals("LYRICS", StringComparison.OrdinalIgnoreCase)).Credit);
            foreach (string warning in original.Warnings.Concat(preview.Warnings).Distinct()) session.Warnings.Add(warning);
            string localLyrics = ReviewLyrics(original.Tags);
            session.Sources.Add(new MatchReviewSource { Label = L10n.T("本地原歌词"), IsLocal = true, IsLoaded = true,
                Credit = FieldCredit.Local(localLyrics.Length > 0), Text = localLyrics });
            foreach (var source in records)
            {
                bool hasSuppliedLyrics = useSuppliedLyrics && !string.IsNullOrWhiteSpace(source.Lyrics);
                session.Sources.Add(new MatchReviewSource { Label = $"{source.Title} · {source.Subtitle}", Candidate = ReviewClone(source),
                    Credit = FieldCredit.ForRecord(source), IsLoaded = hasSuppliedLyrics, Text = hasSuppliedLyrics ? source.Lyrics! : "" });
            }
            session.SelectedSource = session.Sources[0];
            await FillReviewTimelineAsync(session, source: false);
            await FillReviewTimelineAsync(session, source: true);
            if (!Current()) { session.Close(); return; }
            PropertyChangedEventHandler changed = (_, _) => session.RefreshValidity();
            NotifyCollectionChangedEventHandler changedMatches = (_, _) => session.RefreshValidity();
            match.PropertyChanged += changed;
            Matches.CollectionChanged += changedMatches;
            options.PropertyChanged += changed;
            var observedFields = new List<OnlineFieldOption>();
            void ObserveFields()
            {
                foreach (var field in observedFields) field.PropertyChanged -= changed;
                observedFields.Clear(); observedFields.AddRange(options.Fields);
                foreach (var field in observedFields) field.PropertyChanged += changed;
            }
            NotifyCollectionChangedEventHandler fieldsChanged = (_, _) => { ObserveFields(); session.RefreshValidity(); };
            ObserveFields(); options.Fields.CollectionChanged += fieldsChanged;
            session.Detach = () =>
            {
                match.PropertyChanged -= changed; Matches.CollectionChanged -= changedMatches;
                options.PropertyChanged -= changed; options.Fields.CollectionChanged -= fieldsChanged;
                foreach (var field in observedFields) field.PropertyChanged -= changed;
                observedFields.Clear();
            };
            prepared = session;
            Status = "复核资料已准备。确认后将暂存本次所见的标签、歌词和封面，应用匹配时才写入。";
        });
        return prepared;
    }

    private async Task FillReviewTimelineAsync(MatchReviewSession session, bool source, bool honorCancellation = true)
    {
        int revision = source ? session.SourceRevision : session.TextRevision;
        string text = source ? session.SourceLyrics : session.CurrentLyrics;
        var timeline = await _core.ExecuteAsync<MatchReviewTimeline>("lyrics_timeline", new { text });
        if (honorCancellation && _cancelRequested || !ReviewIsCurrent(session) || revision != (source ? session.SourceRevision : session.TextRevision)) return;
        var rows = source ? session.SourceRows : session.Rows;
        rows.ReplaceRows(timeline.Lines);
        foreach (string warning in timeline.Warnings) if (!session.Warnings.Contains(warning)) session.Warnings.Add(warning);
    }

    public async Task<bool> RefreshReviewTimelineAsync(MatchReviewSession session)
    {
        // Parsing may be requested again while an older parse owns CoreClient's
        // gate. Queue the latest revision instead of dropping it because IsBusy.
        try
        {
            if (!ReviewIsCurrent(session)) return false;
            int revision = session.TextRevision;
            await FillReviewTimelineAsync(session, source: false, honorCancellation: false);
            return ReviewIsCurrent(session) && session.TextRevision == revision;
        }
        catch (CoreException ex) when (ex.Code == "cancelled") { return false; }
        catch (Exception ex) { if (!session.IsClosed) ShowError(ex); return false; }
    }

    public Task<bool> LoadReviewSourceAsync(MatchReviewSession session, SearchResult source)
    {
        var item = session.Sources.FirstOrDefault(item => item.Candidate?.Provider == source.Provider && item.Candidate.Id == source.Id);
        if (item is null) { Error = "所选歌词来源不属于当前复核项。"; return Task.FromResult(false); }
        return LoadReviewSourceAsync(session, item);
    }

    public async Task<bool> LoadReviewSourceAsync(MatchReviewSession session, MatchReviewSource source)
    {
        bool loaded = false;
        await RunAsync("正在读取对照歌词…", async () =>
        {
            if (!ReviewIsCurrent(session) || !session.Sources.Contains(source)) return;
            session.SelectedSource = source;
            int revision = session.SourceRevision;
            if (!source.IsLoaded && source.Candidate is SearchResult candidate)
            {
                var detail = await _core.ExecuteAsync<SearchResult>("fetch_details", new { provider = candidate.Provider, id = candidate.Id, include_lyrics = true });
                if (_cancelRequested || !ReviewIsCurrent(session) || session.SourceRevision != revision || session.SelectedSource != source) return;
                if ((!string.IsNullOrEmpty(detail.Provider) && detail.Provider != candidate.Provider)
                    || (!string.IsNullOrEmpty(detail.Id) && detail.Id != candidate.Id))
                    throw new InvalidOperationException(L10n.T("返回的歌词与所选记录不匹配。"));
                if (detail.Lyrics is not null && detail.Provider == candidate.Provider && detail.Id == candidate.Id
                    && !string.IsNullOrWhiteSpace(detail.Url))
                    source.Credit = FieldCredit.ForRecord(detail);
                source.Text = detail.Lyrics ?? candidate.Lyrics ?? "";
                source.Warnings = detail.Warnings;
                source.IsLoaded = true;
                foreach (string warning in detail.Warnings) if (!session.Warnings.Contains(warning)) session.Warnings.Add(warning);
            }
            if (_cancelRequested || !ReviewIsCurrent(session) || session.SelectedSource != source) return;
            session.SourceLoaded();
            await FillReviewTimelineAsync(session, source: true);
            loaded = !_cancelRequested && ReviewIsCurrent(session) && session.SelectedSource == source;
        });
        return loaded;
    }

    public async Task<bool> ReplaceReviewLyricsAsync(MatchReviewSession session, IReadOnlyList<int> selectedIndices, string sourceText)
    {
        bool replaced = false;
        await RunAsync("正在替换选中歌词段落…", async () =>
        {
            if (!ReviewIsCurrent(session)) throw new InvalidOperationException("所选匹配项已变化，请重新打开复核。");
            if (selectedIndices.Count == 0) throw new InvalidOperationException("请先选择要替换的歌词行。");
            int revision = session.TextRevision;
            var excerpt = session.SelectedSource is { IsLoaded: true } source && source.Text == sourceText ? source.Credit : null;
            var result = await _core.ExecuteAsync<MatchReviewReplacement>("lyrics_replace_lines", new { target = session.CurrentLyrics, source = sourceText, selected_indices = selectedIndices.Distinct().ToArray() });
            if (_cancelRequested || !ReviewIsCurrent(session) || session.TextRevision != revision) return;
            if (result.ReplacedCount == 0) return;
            session.EditLyrics(result.Text, excerpt);
            foreach (string warning in result.Warnings) if (!session.Warnings.Contains(warning)) session.Warnings.Add(warning);
            await FillReviewTimelineAsync(session, source: false);
            replaced = !_cancelRequested && ReviewIsCurrent(session);
        });
        return replaced;
    }

    public bool CommitMatchReview(MatchReviewSession session)
    {
        if (IsBusy || !ReviewIsCurrent(session)) { Error = "所选匹配项已变化，请重新打开复核。"; return false; }
        if (session.LyricsChanged)
        {
            if (!session.Options.Field("LYRICS").Enabled) { Error = "请先在自动匹配配置中启用歌词，再确认复核修改。"; return false; }
            if (session.CurrentLyrics.Contains('\0') || System.Text.Encoding.UTF8.GetByteCount(session.CurrentLyrics) > 2_097_152)
            { Error = "复核歌词不能包含空字符或超过 2 MB。"; return false; }
            session.Match.ReviewedLyrics = session.CurrentLyrics;
        }
        // A cancelled or rejected second review must leave the last approved response intact.
        session.Match.SourceVersion = session.Original.SourceVersion;
        session.Match.Reviewed = session.Prepared;
        Status = session.LyricsChanged ? "复核歌词已暂存到当前歌曲；应用匹配后才会写入文件。" : "已暂存本次复核的内容，未改动的歌词仍按原写入策略处理。";
        return true;
    }
}
