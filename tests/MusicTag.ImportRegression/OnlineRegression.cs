using System.Text.Json;
using System.Text.Json.Nodes;
using MusicTag.WinUI;

internal static class OnlineRegression
{
    public static (string Name, Func<Task> Run)[] Cases =>
    [
        ("online options share six lyric modes and clamp concurrency", OptionsSemantics),
        ("search and automatic match configurations persist independently", IndependentSettings),
        ("online actions remember durable options without persisting focused clones", ActionsPersistDurableOptions),
        ("online preview applies only enabled tag rows and preserves disabled editor data", EnabledRowsOnly),
        ("local filename identity reaches preview without manufacturing an existing title", LocalTitleIsSeparateFromExisting),
        ("file-only exports make the editor dirty and save without tag changes", FileOnlyExports),
        ("latest row modes replace queued exports while disabled rows preserve them", LatestRowModeOwnsExport),
        ("both lyrics exports follow edits while file-only exports stay independent", BothLyricsFollowEdits),
        ("both artwork exports follow resizing and cancel when that cover is removed", BothArtworkFollowsEdits),
        ("failed cancelled and uncertain saves retain pending exports", FailedSaveKeepsExports),
        ("partial export failure remains dirty and manual saves preserve legacy sidecar policy", PartialExportAndManualSave),
        ("mixed selection fill-empty guards survive online fill and clear after manual edits", MixedFillEmptyGuards),
        ("six lyric modes reach online preview without client-side conversion", SixModesReachCore),
        ("stale or cancelled online previews never fill a different selection", PreviewSelectionGuard),
        ("automatic matching sends the configured fields modes and concurrency", AutomaticMatchOptions)
    ];

    private static Task OptionsSemantics()
    {
        var options = new OnlineApplicationOptions();
        Equal(10, options.Fields.Count, "Ten independently selectable fields are required");
        Equal(4, options.NetworkConcurrency, "Default network concurrency");
        Check(options.SkipInstrumentalLyrics, "Instrumental lyric filtering defaults on");
        options.NetworkConcurrency = 30; Equal(12, options.NetworkConcurrency, "Maximum concurrency");
        options.NetworkConcurrency = 0; Equal(1, options.NetworkConcurrency, "Minimum concurrency");
        foreach (string mode in OnlineApplicationOptions.LyricModes) { options.LyricTranslationMode = mode; Equal(mode, options.LyricTranslationMode, "Supported lyric mode"); }
        Equal(6, OnlineApplicationOptions.LyricModes.Count, "Both entry points must share exactly six lyric modes");
        options.LyricTranslationMode = "invalid"; Equal("original", options.LyricTranslationMode, "Invalid lyric modes must be normalized");
        options.Field("TITLE").WriteMode = "both"; Equal("tag", options.Field("TITLE").WriteMode, "Text tags cannot become sidecar exports");
        options.Field("LYRICS").WriteMode = "file"; Check(options.Field("LYRICS").WritesFile && !options.Field("LYRICS").WritesTag, "File-only lyric mode");
        options.Field("COVER").WriteMode = "both"; Check(options.Field("COVER").WritesTag && options.Field("COVER").WritesFile, "Combined artwork mode");
        return Task.CompletedTask;
    }

    private static async Task IndependentSettings()
    {
        using var fixture = await Fixture.CreateAsync();
        fixture.Vm.SearchApplicationOptions.Field("TITLE").Enabled = false;
        fixture.Vm.SearchApplicationOptions.Field("LYRICS").WriteMode = "file";
        fixture.Vm.SearchApplicationOptions.LyricTranslationMode = "interleave";
        fixture.Vm.AutoMatchOptions.NetworkConcurrency = 9;
        fixture.Vm.AutoMatchOptions.Field("COVER").Overwrite = true;
        fixture.Vm.AutoMatchOptions.LyricTranslationMode = "delayed_translation";
        await fixture.Vm.SaveSettingsAsync();
        NoError(fixture.Vm);
        var reopened = new MainViewModel();
        reopened.Core.Settings = fixture.Core.Settings.DeepClone().AsObject();
        await reopened.InitializeAsync();
        NoError(reopened);
        Check(!reopened.SearchApplicationOptions.Field("TITLE").Enabled && reopened.AutoMatchOptions.Field("TITLE").Enabled, "Search and automatic rows must not alias each other");
        Equal("file", reopened.SearchApplicationOptions.Field("LYRICS").WriteMode, "Search export mode must persist");
        Equal("interleave", reopened.SearchApplicationOptions.LyricTranslationMode, "Search lyric mode must persist");
        Equal("delayed_translation", reopened.AutoMatchOptions.LyricTranslationMode, "Automatic lyric mode must persist independently");
        Equal(9, reopened.AutoMatchOptions.NetworkConcurrency, "Automatic concurrency must persist");
        Check(reopened.AutoMatchOptions.Field("COVER").Overwrite, "Per-field overwrite must persist");
        var sparse = new OnlineApplicationOptions();
        sparse.Load(JsonNode.Parse("""{"field_options":{"TITLE":{"enabled":true,"write_mode":"file","overwrite":true}}}"""));
        Equal(1, sparse.Fields.Count(f => f.Enabled), "An explicit sparse map disables missing rows");
        Equal("tag", sparse.Field("TITLE").WriteMode, "Invalid persisted text-file mode must normalize to tag");
    }

    private static async Task EnabledRowsOnly()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var cover = new Picture { Description = "existing", Data = [1] };
        fixture.Vm.Pictures.Add(cover);
        string title = Tag(fixture.Vm, "TITLE").Value;
        var options = Only("GENRE");
        options.Field("GENRE").Overwrite = true;
        fixture.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse
        {
            Updates = new() { ["TITLE"] = ["must not fill"], ["GENRE"] = ["Jazz"], ["LYRICS"] = ["must not fill lyrics"] },
            Pictures = [new Picture { Data = [2] }],
            Exports = [new OnlineExport { Field = "COVER", Picture = new Picture { Data = [3] } }],
            Warnings = ["fixture warning"]
        });
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        NoError(fixture.Vm);
        Equal(title, Tag(fixture.Vm, "TITLE").Value, "Disabled title must remain untouched even if transport returns it");
        Equal(0, Tag(fixture.Vm, "TITLE").Mode, "Disabled title must remain keep mode");
        Equal("Jazz", Tag(fixture.Vm, "GENRE").Value, "Enabled genre must fill");
        Equal("", fixture.Vm.Lyrics, "Disabled lyrics must remain untouched");
        Check(ReferenceEquals(cover, fixture.Vm.Pictures.Single()), "Disabled cover must preserve the existing editor object");
        Equal(0, fixture.Vm.PendingExportCount, "Disabled export rows must be rejected");
        Check(fixture.Vm.OperationDetails.Contains("fixture warning"), "Warnings must remain visible");
        var call = Last(fixture.Core, "online_preview");
        Equal(10, call.Args.GetProperty("field_options").EnumerateObject().Count(), "All enabled and disabled rows must be sent explicitly");
        Check(!call.Args.GetProperty("field_options").GetProperty("TITLE").GetProperty("enabled").GetBoolean(), "Disabled row must reach the core");
    }

    private static async Task ActionsPersistDurableOptions()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        fixture.Vm.SearchApplicationOptions.Field("TITLE").Overwrite = true;
        fixture.Vm.SearchApplicationOptions.LyricTranslationMode = "same_line";
        var focused = fixture.Vm.SearchApplicationOptions.Clone();
        foreach (var row in focused.Fields) row.Enabled = row.Key == "COVER";
        fixture.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse());
        await fixture.Vm.ApplySearchAsync(Candidate(), focused);
        NoError(fixture.Vm);
        JsonObject savedSearch = fixture.Core.Settings["online_application_options"]!.AsObject();
        Check(savedSearch["field_options"]!["TITLE"]!["enabled"]!.GetValue<bool>(), "Focused cover application must not replace the durable search field selection");
        Check(savedSearch["field_options"]!["TITLE"]!["overwrite"]!.GetValue<bool>(), "Search option changes must persist on application without an extra settings action");
        Equal("same_line", savedSearch["lyric_translation_mode"]!.GetValue<string>(), "Search lyric mode must persist on application");
        fixture.Vm.AutoMatchOptions.NetworkConcurrency = 11;
        fixture.Core.Handlers["batch_match"] = _ => Reply(new { matches = Array.Empty<object>(), errors = Array.Empty<object>() });
        await fixture.Vm.PreviewMatchesAsync();
        NoError(fixture.Vm);
        Equal(11, fixture.Core.Settings["auto_match_options"]!["network_concurrency"]!.GetValue<int>(), "Automatic options must persist when preview starts");
    }

    private static async Task FileOnlyExports()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var options = Only("LYRICS", "COVER");
        options.Field("LYRICS").WriteMode = "file"; options.Field("COVER").WriteMode = "file";
        fixture.Core.Handlers["online_preview"] = _ => Reply(ExportPreview());
        fixture.Core.Handlers["save"] = call => Reply(Success(call.Paths));
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        NoError(fixture.Vm);
        Check(fixture.Vm.IsDirty && fixture.Vm.HasPendingExports, "File-only changes must enable saving");
        Equal(2, fixture.Vm.PendingExportCount, "Both sidecar intentions must be retained");
        Check(fixture.Vm.Fields.All(f => f.Mode == 0) && fixture.Vm.LyricsMode == 0 && fixture.Vm.Pictures.Count == 0, "File-only mode must not change tags or embedded pictures");
        await fixture.Vm.SaveAsync();
        NoError(fixture.Vm);
        var saved = Last(fixture.Core, "save").Args;
        Equal(0, saved.GetProperty("updates").EnumerateObject().Count(), "File-only save must not manufacture tag writes");
        Check(!saved.TryGetProperty("pictures", out _), "File-only save must not replace embedded artwork");
        Equal(2, saved.GetProperty("online_exports").GetArrayLength(), "Pending sidecars must enter the actual save request");
        Check(!saved.GetProperty("online_exports")[0].GetProperty("overwrite").GetBoolean(), "Export overwrite policy must come from its row");
        Check(!fixture.Vm.IsDirty && fixture.Vm.PendingExportCount == 0, "Successful save must clear pending exports");
    }

    private static async Task LocalTitleIsSeparateFromExisting()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.ImportAsync([fixture.Dropped]);
        fixture.Audio(fixture.Dropped).Tags.Remove("TITLE");
        AudioSummary file = fixture.Vm.Files.Single(f => CoreClient.SamePath(f.Path, fixture.Dropped));
        file.Tags.Remove("TITLE");
        await fixture.Vm.SelectAsync([file]);
        var options = Only("TITLE", "LYRICS");
        fixture.Core.Handlers["online_preview"] = call =>
        {
            Equal(Path.GetFileNameWithoutExtension(fixture.Dropped), call.Args.GetProperty("local_title").GetString()!, "Missing local TITLE must supply its filename as an identity hint");
            Check(!call.Args.GetProperty("existing").TryGetProperty("TITLE", out _), "A filename identity hint must not masquerade as an existing TITLE tag");
            return Reply(new OnlinePreviewResponse { Updates = new() { ["TITLE"] = ["online title"] } });
        };
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        NoError(fixture.Vm);
        Equal("online title", Tag(fixture.Vm, "TITLE").Value, "Filename identity must not block a non-overwrite title fill into an empty tag");
        fixture.Vm.SearchUseFilename = true;
        fixture.Audio(fixture.Dropped).Tags["TITLE"] = ["existing tag title"];
        await fixture.Vm.SelectAsync([file]);
        fixture.Core.Handlers["online_preview"] = call =>
        {
            Equal(Path.GetFileNameWithoutExtension(fixture.Dropped), call.Args.GetProperty("local_title").GetString()!, "Filename-search preference must use the filename even when TITLE exists");
            Equal("existing tag title", call.Args.GetProperty("existing").GetProperty("TITLE")[0].GetString()!, "Actual existing tag must remain separate from filename identity");
            return Reply(new OnlinePreviewResponse());
        };
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        NoError(fixture.Vm);
    }

    private static async Task FailedSaveKeepsExports()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var options = Only("LYRICS"); options.Field("LYRICS").WriteMode = "file";
        fixture.Core.Handlers["online_preview"] = _ => Reply(ExportPreview());
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        string path = fixture.Vm.Selection.Single().Path;
        object[] outcomes =
        [
            new { succeeded = Array.Empty<object>(), failed = new[] { new { path, code = "file_busy", message = "fixture save failure" } }, uncertain = Array.Empty<object>(), cancelled = false },
            new { succeeded = Array.Empty<object>(), failed = Array.Empty<object>(), uncertain = Array.Empty<object>(), cancelled = true },
            new { succeeded = Array.Empty<object>(), failed = Array.Empty<object>(), uncertain = new[] { new { path, code = "replace_partial", message = "fixture recovery path" } }, cancelled = false }
        ];
        foreach (object outcome in outcomes)
        {
            fixture.Core.Handlers["save"] = _ => Reply(outcome);
            await fixture.Vm.SaveAsync();
            Check(fixture.Vm.IsDirty && fixture.Vm.PendingExportCount == 1, "Failed/cancelled/uncertain save must preserve pending exports");
        }
        await fixture.Vm.SelectAsync([]);
        Check(!fixture.Vm.IsDirty && fixture.Vm.PendingExportCount == 0, "Explicit selection change must clear previous file's export intentions");
    }

    private static async Task BothLyricsFollowEdits()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var options = Only("LYRICS");
        options.Field("LYRICS").WriteMode = "both"; options.Field("LYRICS").Overwrite = true;
        fixture.Core.Handlers["online_preview"] = _ => Reply(ExportPreview());
        fixture.Core.Handlers["save"] = _ => Reply(new { succeeded = Array.Empty<object>(), failed = new[] { new { path = fixture.Vm.Selection.Single().Path, message = "retain edits" } }, uncertain = Array.Empty<object>(), cancelled = false });
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        fixture.Vm.Lyrics = "[00:02]manually revised; B";
        await fixture.Vm.SaveAsync();
        NoError(fixture.Vm);
        JsonElement saved = Last(fixture.Core, "save").Args;
        Equal(fixture.Vm.Lyrics, saved.GetProperty("updates").GetProperty("LYRICS")[0].GetString()!, "Both tag must contain the edited lyric");
        Equal(fixture.Vm.Lyrics, saved.GetProperty("online_exports")[0].GetProperty("text").GetString()!, "Both sidecar must match the edited tag, not the stale preview");
        options.Field("LYRICS").WriteMode = "file";
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        fixture.Vm.Lyrics = "[00:03]manual embedded-only change";
        await fixture.Vm.SaveAsync();
        Equal("[00:01]file lyrics", Last(fixture.Core, "save").Args.GetProperty("online_exports")[0].GetProperty("text").GetString()!, "File-only export must stay independent from embedded lyric edits");
        options.Field("LYRICS").WriteMode = "both";
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        fixture.Vm.LyricsMode = 2;
        Equal(0, fixture.Vm.PendingExportCount, "Explicitly clearing the embedded lyric must cancel its linked old sidecar request");
    }

    private static async Task BothArtworkFollowsEdits()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var options = Only("COVER");
        options.Field("COVER").WriteMode = "both"; options.Field("COVER").Overwrite = true;
        fixture.Core.Handlers["online_preview"] = _ => Reply(ExportPreview());
        fixture.Core.Handlers["cover_resize"] = _ => Reply(new Picture { Description = "resized", Data = [7, 8] });
        fixture.Core.Handlers["cover_import"] = _ => Reply(new Picture { Description = "manual", Data = [3] });
        fixture.Core.Handlers["save"] = _ => Reply(new { succeeded = Array.Empty<object>(), failed = new[] { new { path = fixture.Vm.Selection.Single().Path, message = "retain edits" } }, uncertain = Array.Empty<object>(), cancelled = false });
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        await fixture.Vm.ResizeCoverAsync(fixture.Vm.Pictures[0], 800, "jpeg", 90);
        await fixture.Vm.SaveAsync();
        NoError(fixture.Vm);
        JsonElement saved = Last(fixture.Core, "save").Args;
        Equal("[7,8]", saved.GetProperty("pictures")[0].GetProperty("data").GetRawText(), "Embedded artwork must use the resized image");
        Equal("[7,8]", saved.GetProperty("online_exports")[0].GetProperty("picture").GetProperty("data").GetRawText(), "Both file output must use the same resized image");
        await fixture.Vm.RemoveCoverAsync(fixture.Vm.Pictures[0]);
        Equal(0, fixture.Vm.PendingExportCount, "Removing the linked cover must cancel its stale queued export");
        await fixture.Vm.SaveAsync();
        Equal(0, Last(fixture.Core, "save").Args.GetProperty("online_exports").GetArrayLength(), "Deleted artwork must not reappear through sidecar save");
        options.Field("COVER").WriteMode = "file";
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        await fixture.Vm.AddCoverAsync("in-memory-artwork");
        await fixture.Vm.SaveAsync();
        Equal("[9]", Last(fixture.Core, "save").Args.GetProperty("online_exports")[0].GetProperty("picture").GetProperty("data").GetRawText(), "File-only artwork must stay independent from manual embedded artwork");
    }

    private static async Task LatestRowModeOwnsExport()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var options = Only("LYRICS", "COVER");
        options.Field("LYRICS").WriteMode = "file"; options.Field("COVER").WriteMode = "file";
        fixture.Core.Handlers["online_preview"] = _ => Reply(ExportPreview());
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        Equal(2, fixture.Vm.PendingExportCount, "Initial file intentions");
        options = Only("LYRICS"); options.Field("LYRICS").WriteMode = "tag"; options.Field("LYRICS").Overwrite = true;
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        NoError(fixture.Vm);
        Equal(1, fixture.Vm.PendingExportCount, "Tag-only lyrics must replace its old queued file export while disabled artwork remains pending");
        fixture.Core.Handlers["save"] = call => Reply(Success(call.Paths));
        await fixture.Vm.SaveAsync();
        JsonElement exports = Last(fixture.Core, "save").Args.GetProperty("online_exports");
        Equal("COVER", exports[0].GetProperty("field").GetString()!, "Only the unchanged disabled artwork intention should remain");
    }

    private static async Task MixedFillEmptyGuards()
    {
        using var fixture = await Fixture.CreateAsync();
        AudioSummary[] files = fixture.Vm.Files.Take(2).ToArray();
        files[0].Tags["TITLE"] = ["existing title"]; files[0].HasPicture = true;
        files[1].Tags.Remove("TITLE"); files[1].HasPicture = false;
        await fixture.Vm.SelectAsync(files);
        var options = Only("TITLE", "COVER");
        fixture.Core.Handlers["online_preview"] = call =>
        {
            Check(!call.Args.GetProperty("existing").TryGetProperty("TITLE", out _), "A partially empty selection must allow candidate preview");
            Check(!call.Args.GetProperty("has_cover").GetBoolean(), "A partially uncovered selection must allow artwork preview");
            return Reply(new OnlinePreviewResponse { Updates = new() { ["TITLE"] = ["candidate"] }, Pictures = [new Picture { Data = [4] }] });
        };
        fixture.Core.Handlers["save"] = _ => Reply(new { succeeded = Array.Empty<object>(), failed = new[] { new { path = files[0].Path, message = "retain edits" } }, uncertain = Array.Empty<object>(), cancelled = false });
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        await fixture.Vm.SaveAsync();
        NoError(fixture.Vm);
        JsonElement first = Last(fixture.Core, "save").Args;
        Check(first.GetProperty("fill_empty_fields").EnumerateArray().Any(v => v.GetString() == "TITLE"), "Online fill must retain per-file non-overwrite guard");
        Check(first.GetProperty("fill_empty_cover").GetBoolean(), "Non-overwrite artwork must be rechecked per file on save");
        Tag(fixture.Vm, "TITLE").Value = "manually changed";
        fixture.Vm.UpdateCoverMetadata(fixture.Vm.Pictures[0], 3, "manual artwork");
        await fixture.Vm.SaveAsync();
        NoError(fixture.Vm);
        JsonElement manual = Last(fixture.Core, "save").Args;
        Equal(0, manual.GetProperty("fill_empty_fields").GetArrayLength(), "Manual tag edits must release the online fill-only restriction");
        Check(!manual.GetProperty("fill_empty_cover").GetBoolean(), "Manual artwork edits must release the online fill-only restriction");
    }

    private static async Task PartialExportAndManualSave()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        Tag(fixture.Vm, "TITLE").Value = "manual first";
        fixture.Core.Handlers["save"] = call => Reply(Success(call.Paths));
        await fixture.Vm.SaveAsync();
        NoError(fixture.Vm);
        Check(!Last(fixture.Core, "save").Args.TryGetProperty("online_exports", out _), "Ordinary manual save must retain the legacy global sidecar policy by omitting online_exports");
        var options = Only("TITLE", "LYRICS");
        options.Field("TITLE").Overwrite = true; options.Field("LYRICS").WriteMode = "both";
        fixture.Core.Handlers["online_preview"] = _ => Reply(ExportPreview());
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        string path = fixture.Vm.Selection.Single().Path;
        fixture.Core.Handlers["save"] = _ => Reply(new
        {
            succeeded = new[] { new { path, partial = true, tag_saved = true, warnings = Array.Empty<string>(), exports = new[] { new { field = "LYRICS", status = "failed", message = "fixture export failed" } } } },
            failed = Array.Empty<object>(), uncertain = Array.Empty<object>(), cancelled = false
        });
        await fixture.Vm.SaveAsync();
        NoError(fixture.Vm);
        Check(fixture.Vm.IsDirty && fixture.Vm.PendingExportCount == 1, "An export failure after successful tag writing must remain pending");
        Check(fixture.Vm.OperationDetails.Any(item => item.Contains("fixture export failed", StringComparison.Ordinal)), "Structured export failure must be visible even without duplicate warnings");
        Check(fixture.Vm.Status.Contains("部分完成", StringComparison.Ordinal), "Partial save must not be reported as fully complete");
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        options = Only("TITLE"); options.Field("TITLE").Overwrite = true;
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        fixture.Core.Handlers["save"] = call => Reply(Success(call.Paths));
        await fixture.Vm.SaveAsync();
        Equal(0, Last(fixture.Core, "save").Args.GetProperty("online_exports").GetArrayLength(), "Online tag-only save must explicitly suppress automatic legacy sidecar exports");
    }

    private static async Task SixModesReachCore()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var options = Only("LYRICS"); options.Field("LYRICS").WriteMode = "file";
        fixture.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse());
        foreach (string mode in OnlineApplicationOptions.LyricModes)
        {
            options.LyricTranslationMode = mode;
            await fixture.Vm.ApplySearchAsync(Candidate(), options);
            NoError(fixture.Vm);
            Equal(mode, Last(fixture.Core, "online_preview").Args.GetProperty("lyric_translation_mode").GetString()!, "The selected lyric mode must reach the core exactly");
        }
        Check(fixture.Core.Calls.All(c => c.Command != "lyrics_merge"), "The core owns the shared lyric transformation policy");
    }

    private static async Task PreviewSelectionGuard()
    {
        using var fixture = await Fixture.CreateAsync();
        AudioSummary[] files = fixture.Vm.Files.Take(2).ToArray();
        await fixture.Vm.SelectAsync([files[0]]);
        var options = Only("TITLE", "LYRICS"); options.Field("TITLE").Overwrite = true; options.Field("LYRICS").WriteMode = "file";
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        fixture.Core.Handlers["online_preview"] = async _ => { entered.SetResult(); await release.Task; return ExportPreview(); };
        Task filling = fixture.Vm.ApplySearchAsync(Candidate(), options);
        await entered.Task.WaitAsync(TimeSpan.FromSeconds(5));
        await fixture.Vm.SelectAsync([files[1]]);
        release.SetResult(); await filling;
        Check(!fixture.Vm.IsDirty && fixture.Vm.PendingExportCount == 0, "A stale preview must not change a newer selection");
        fixture.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse { Cancelled = true, Updates = new() { ["TITLE"] = ["must not fill"] }, Exports = ExportPreview().Exports });
        await fixture.Vm.ApplySearchAsync(Candidate(), options);
        Check(!fixture.Vm.IsDirty && fixture.Vm.PendingExportCount == 0, "A cancelled preview must not apply any partial export or tag");
    }

    private static async Task AutomaticMatchOptions()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        var options = fixture.Vm.AutoMatchOptions;
        foreach (var field in options.Fields) field.Enabled = field.Key is "DISCNUMBER" or "LYRICS";
        options.Field("LYRICS").WriteMode = "both"; options.Field("LYRICS").Overwrite = true;
        options.LyricTranslationMode = "translation_first"; options.NetworkConcurrency = 7; options.SkipInstrumentalLyrics = false;
        string path = fixture.Vm.Selection.Single().Path;
        fixture.Core.Handlers["batch_match"] = _ => Reply(new { matches = new[] { new { path, query = "fixture", candidate = Candidate(), score = 0.95 } }, errors = Array.Empty<object>() });
        await fixture.Vm.PreviewMatchesAsync();
        Equal(7, Last(fixture.Core, "batch_match").Args.GetProperty("network_concurrency").GetInt32(), "Preview must use the automatic concurrency setting");
        fixture.Core.Handlers["batch_apply"] = _ => Reply(Success([path]));
        await fixture.Vm.ApplyMatchesAsync(options, combineSources: true);
        NoError(fixture.Vm);
        var args = Last(fixture.Core, "batch_apply").Args;
        Equal(7, args.GetProperty("network_concurrency").GetInt32(), "Batch apply concurrency");
        Equal("translation_first", args.GetProperty("lyric_translation_mode").GetString()!, "Batch lyric mode");
        Check(!args.GetProperty("skip_instrumental_lyrics").GetBoolean() && args.GetProperty("combine_sources").GetBoolean(), "Batch flags must be explicit");
        var lyric = args.GetProperty("field_options").GetProperty("LYRICS");
        Check(lyric.GetProperty("enabled").GetBoolean() && lyric.GetProperty("overwrite").GetBoolean(), "Batch per-field enabled and overwrite");
        Equal("both", lyric.GetProperty("write_mode").GetString()!, "Batch must support combined embedded and sidecar lyrics");
        Check(!args.GetProperty("field_options").GetProperty("TITLE").GetProperty("enabled").GetBoolean(), "Unselected batch fields must not be implied enabled");
    }

    private static OnlineApplicationOptions Only(params string[] fields)
    {
        var options = new OnlineApplicationOptions();
        foreach (var row in options.Fields) row.Enabled = fields.Contains(row.Key);
        return options;
    }
    private static SearchResult Candidate() => new() { Provider = "fixture", Id = "one", Title = "candidate", Artists = ["artist"], Disc = "2", Genre = "Jazz", Comment = "comment" };
    private static OnlinePreviewResponse ExportPreview() => new()
    {
        Updates = new() { ["TITLE"] = ["candidate"], ["LYRICS"] = ["candidate lyrics"] },
        Pictures = [new Picture { Data = [9] }],
        Exports = [new OnlineExport { Field = "LYRICS", Text = "[00:01]file lyrics" }, new OnlineExport { Field = "COVER", Picture = new Picture { Data = [9] } }]
    };
    private static object Success(string[] paths) => new { succeeded = paths.Select(path => new { path, warnings = Array.Empty<string>() }).ToArray(), failed = Array.Empty<object>(), uncertain = Array.Empty<object>(), cancelled = false };
    private static Task<object> Reply(object result) => Task.FromResult(result);
    private static TagField Tag(MainViewModel vm, string key) => vm.Fields.Single(f => f.Key == key);
    private static CoreCall Last(CoreClient core, string command) => core.Calls.Last(c => c.Command == command);
    private static void NoError(MainViewModel vm) => Check(!vm.HasError, "Production view model swallowed an error: " + vm.Error);
    private static void Check(bool condition, string message) { if (!condition) throw new InvalidOperationException(message); }
    private static void Equal<T>(T expected, T actual, string message) where T : notnull => Check(EqualityComparer<T>.Default.Equals(expected, actual), $"{message}. Expected {expected}, got {actual}.");
}
