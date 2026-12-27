using System.Diagnostics;
using System.Text.Json;
using System.Text.Json.Nodes;
using MusicTag.WinUI;

internal static class AuditRegression
{
    public static (string Name, Func<Task> Run)[] Cases =>
    [
        ("raw arrays, literal separators and multi-file history choices survive staging", RawTags),
        ("picture modes require confirmation and bind the same file versions", PictureModes),
        ("retry skips completed files and keeps the exact failed sidecar", PartialRetry),
        ("editing again reopens only the explicit fields of a completed file", ChangedRetry),
        ("a read, cancellation or stale confirmation cannot lift uncertainty", Recovery),
        ("inactive editor and lyric drafts can be restored independently", Drafts),
        ("re-matching failures keep reviewed items without silently selecting them", Rematch),
        ("removing a track invalidates its match and keeps the review text", Orphan),
        ("editor text remains linked to sidecar through delete and paste", EditingLyrics),
        ("manual rename subset stays explicit and a case-only change can apply", RenameSubset),
        ("invalid and failed preferences never publish a partial state", Preferences),
        ("filter selection follows the current selection and raw joined terms", FilterSelection),
        ("track and disc pairs use stable numeric order in both directions", NumericOrder),
        ("filter ten thousand rows using one collection reset per changed view", LargeLibrary),
        ("language changes translate templates but never data arguments", Languages),
        ("base64 and legacy array picture inputs yield identical bytes", PictureTransport),
        ("viewed image cleanup is restricted to expired application files", ViewedCovers),
        ("the request ledger keeps old IDs across bucket collisions", RequestIds)
    ];

    private static Task<object> Reply(object value) => Task.FromResult(value);
    private static void Require(bool ok, string message)
    {
        if (!ok) throw new InvalidOperationException(message);
    }
    private static Task Select(Fixture f, params string[] paths) =>
        f.Vm.SelectAsync(paths.Select(f.Audio).ToArray());
    private static JsonElement Element(object value) => JsonSerializer.SerializeToElement(value, CoreClient.JsonOptions);
    private static object Done(params string[] paths) => new { succeeded = paths.Select(path => new { path, tag_saved = true }) };
    private static JsonElement Updates(CoreCall call) => call.Args.GetProperty("updates");

    private static async Task RawTags()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop, f.OldNested);
        string[] artists = ["A; B", @"C\D"];
        var history = new HistoryItem
        {
            Tags = new() { ["TITLE"] = ["Part 1; part 2"], ["COMMENT"] = ["Notes; 1; 2"],
                           ["ARTIST"] = artists, ["LYRICS"] = ["[00:01]A;B"] }
        };
        f.Vm.ApplyHistory(history);
        var artist = f.Vm.Fields.Single(field => field.Key == "ARTIST");
        Require(artist.Value == @"A\; B; C\\D", "Literal delimiters must be escaped in the multi-value editor");
        f.Vm.ParkAgentDraft();
        await Select(f, f.OldTop, f.OldNested);
        await f.Vm.RestoreAgentDraftAsync();
        f.Core.Handlers["save"] = call => Reply(Done(call.Paths));
        await f.Vm.SaveAgentEditorAsync();
        var updates = Updates(f.Core.Calls.Single(c => c.Command == "save"));
        foreach (var (key, values) in history.Tags)
            Require(updates.GetProperty(key).Deserialize<string[]>()!.SequenceEqual(values), $"Saved array changed for {key}");
        var choice = new TagField("TITLE", "标题");
        choice.LoadArrays([["A; B"], ["A", "B"]]);
        Require(choice.ExistingValues.Count == 2, "An identical display must not collapse different stored arrays");
        choice.Choose(choice.ExistingValues.Last());
        Require(choice.StoredValues!.SequenceEqual(["A", "B"]), "The chosen array changed");
        await Select(f, f.OldTop);
        f.Vm.Fields.Single(x => x.Key == "TITLE").Value = "manual; value";
        f.Vm.Fields.Single(x => x.Key == "COMMENT").Value = "manual ; comment";
        await f.Vm.SaveAgentEditorAsync();
        var manual = Updates(f.Core.Calls.Last(c => c.Command == "save"));
        Require(manual.GetProperty("TITLE")[0].GetString() == "manual; value" &&
            manual.GetProperty("COMMENT")[0].GetString() == "manual ; comment", "Typed single values were split");
    }

    private static async Task PictureModes()
    {
        using var f = await Fixture.CreateAsync();
        f.Core.Handlers["cover_import"] = _ => Reply(new Picture { Data = [1, 2, 3] });
        f.Core.Handlers["picture_plan"] = call => Reply(new
        {
            removed = 2, versions = call.Paths.ToDictionary(path => path, _ => "first")
        });
        f.Core.Handlers["save"] = call => Reply(Done(call.Paths));
        string current = "later";
        f.Core.Handlers["save_preview"] = call => Reply(new
        {
            items = call.Paths.Select(path => new { path, source_version = current, warnings = Array.Empty<string>(), exports = Array.Empty<object>() }),
            preview_id = "snapshot", cancelled = false
        });
        f.Vm.ConfirmSavePlan = _ => Task.FromResult(true);
        int confirmed = 0;
        f.Vm.ConfirmPictureRemoval = count => { confirmed = count; return Task.FromResult(false); };
        await Select(f, f.OldTop, f.OldNested);
        await f.Vm.AddCoverAsync("fixture.png");
        Require(f.Vm.PictureMode == "append" && f.Vm.IsDirty, "Multi-file default must preserve other artwork");
        f.Vm.PictureModeIndex = 1;
        await f.Vm.SaveAsync();
        Require(confirmed == 2 && !f.Core.Calls.Any(c => c.Command == "save") && f.Vm.IsDirty, "Cancellation changed the draft");
        f.Vm.ConfirmPictureRemoval = _ => Task.FromResult(true);
        await f.Vm.SaveAsync();
        Require(f.Vm.HasError && !f.Core.Calls.Any(c => c.Command == "save") && f.Vm.IsDirty, "A revised source passed the old confirmation");
        current = "first";
        await f.Vm.SaveAsync();
        var args = f.Core.Calls.Single(c => c.Command == "save").Args;
        Require(args.GetProperty("picture_mode").GetString() == "replace_front" && args.GetProperty("preview_id").GetString() == "snapshot",
            "The confirmed plan was not forwarded");
        Require(args.GetProperty("source_versions").EnumerateObject().Count() == 2, "Both source version checks are required");
        await Select(f, f.OldTop, f.OldNested);
        await f.Vm.AddCoverAsync("fixture.png");
        f.Vm.PictureModeIndex = 2;
        Require(f.Vm.PictureMode == "replace_all", "Explicit replace-all not available");
    }

    private static async Task PartialRetry()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop, f.OldNested);
        f.Vm.SaveSidecarLyrics = true;
        f.Vm.Lyrics = "update";
        string output = Path.ChangeExtension(f.OldNested, ".lrc");
        f.Core.Handlers["save"] = _ => Reply(new
        {
            succeeded = new object[] {
                new { path = f.OldTop, tag_saved = true, status = "written" },
                new { path = f.OldNested, tag_saved = true, status = "partial", partial = true,
                    exports = new[] { new { automatic = true, field = "LYRICS", status = "failed", path = output } },
                    retry = new { path = f.OldNested, source_version = "after", automatic_path = output } }
            }
        });
        await f.Vm.SaveAgentEditorAsync();
        Require(f.Vm.IsDirty && f.Vm.PendingExportCount == 1, "Failed sidecar was lost");
        f.Core.Handlers["save"] = call =>
        {
            Require(call.Paths.SequenceEqual([f.OldNested]) && !Updates(call).EnumerateObject().Any(), "Retry would rewrite audio");
            var retry = call.Args.GetProperty("resume").GetProperty(f.OldNested);
            Require(retry.GetProperty("automatic_path").GetString() == output &&
                retry.GetProperty("source_version").GetString() == "after", "Retry was redirected or dropped its binding");
            return Reply(new { succeeded = new[] { new { path = f.OldNested, tag_saved = false } } });
        };
        await f.Vm.SaveAgentEditorAsync();
        Require(!f.Vm.IsDirty && f.Core.Calls.Count(c => c.Command == "save") == 2, "Retry never completed");
    }

    private static async Task ChangedRetry()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop, f.OldNested);
        var title = f.Vm.Fields.Single(field => field.Key == "TITLE");
        title.Value = "A";
        f.Vm.Lyrics = "First lyrics";
        f.Core.Handlers["save"] = _ => Reply(new
        {
            succeeded = new[] { new { path = f.OldTop, edit_revision = "after", tag_saved = true } },
            failed = new[] { new { path = f.OldNested, code = "readonly", message = "locked" } }
        });
        await f.Vm.SaveAgentEditorAsync();
        title.Value = "B";
        f.Core.Handlers["save"] = call =>
        {
            var fields = call.Args.GetProperty("resume").GetProperty(f.OldTop).GetProperty("fields").Deserialize<string[]>();
            Require(fields!.SequenceEqual(["LYRICS"]) && call.Paths.Length == 2, "Completed fields were resent or new edits ignored");
            Require(call.Args.GetProperty("edit_revisions").GetProperty(f.OldTop).GetString() == "after", "Lost latest local revision");
            return Reply(Done(call.Paths));
        };
        await f.Vm.SaveAgentEditorAsync();
        Require(!f.Vm.IsDirty, "Editor remained dirty after a complete retry");
    }

    private static async Task Recovery()
    {
        using var f = await Fixture.CreateAsync();
        string[] paths = [f.OldTop, f.OldNested];
        await Select(f, paths);
        await f.Vm.SyncAgentFilesAsync("save", Element(new
        {
            succeeded = Array.Empty<object>(),
            uncertain = paths.Select(path => new { path, code = "uncertain", message = "check" })
        }));
        void Protected(string path)
        {
            try { f.Vm.AgentEnsureKnownState([path]); }
            catch (CoreException ex) when (ex.Code == "uncertain") { return; }
            throw new InvalidOperationException("Protection was lifted for " + path);
        }
        f.Core.ScanOverride = call => Reply(CoreClient.ScanResult([f.Audio(f.OldTop)], cancelled: true));
        await f.Vm.RefreshSelectedAsync();
        foreach (var path in paths) Protected(path);
        f.Audio(f.OldTop).SourceVersion = "verified";
        f.Core.Handlers["pending_moves"] = _ => Reply(Array.Empty<object>());
        try { await f.Vm.AcknowledgeVerifiedFileAsync(f.OldTop, "older"); }
        catch (CoreException ex) when (ex.Code == "stale_preview") { }
        Protected(f.OldTop);
        await f.Vm.AcknowledgeVerifiedFileAsync(f.OldTop, "verified");
        f.Vm.AgentEnsureKnownState([f.OldTop]);
        Protected(f.OldNested);
        Require(f.Vm.UnconfirmedPaths.SequenceEqual([f.OldNested]) && f.Vm.HasPendingRecovery,
            "The other pending item should stay visible after one acknowledgement");
        f.Audio(f.OldNested).SourceVersion = "unresolved";
        f.Core.Handlers["pending_moves"] = _ => Reply(new[] { new { kind = "write", path = f.OldNested, history_id = 1, backup = "temp" } });
        try { await f.Vm.AcknowledgeVerifiedFileAsync(f.OldNested, "unresolved"); }
        catch (CoreException ex) when (ex.Code == "recovery_pending") { }
        Protected(f.OldNested);
        f.Core.Handlers["pending_moves"] = _ => Reply(Array.Empty<object>());
        await f.Vm.AcknowledgeVerifiedFileAsync(f.OldNested, "unresolved");
        Require(!f.Vm.HasPendingRecovery && !f.Vm.UnconfirmedPaths.Any(), "Recovery did not finish");
    }

    private static async Task Drafts()
    {
        using var f = await Fixture.CreateAsync();
        await f.MakeDirtyAsync();
        f.Vm.ParkAgentDraft();
        await Select(f, f.OldNested);
        var draft = f.Vm.InactiveDrafts().Single();
        Require(draft.Paths.Single() == f.OldTop && draft.Text.Contains("UNSAVED title"), "Inactive editor is missing");
        await draft.Restore();
        f.AssertDirty();
        f.Vm.Matches.Add(Reviewed(f.OldNested));
        f.Audio(f.OldNested).SourceVersion = "different";
        var lyrics = f.Vm.InactiveDrafts().Single();
        try { await lyrics.Restore(); }
        catch (CoreException ex) when (ex.Code == "file_changed") { }
        f.AssertDirty();
        Require(f.Vm.InactiveDrafts().Single().Text == "manual", "Refusing a changed file destroyed reviewed text");
        f.Audio(f.OldNested).SourceVersion = "reviewed";
        await lyrics.Restore();
        Require(f.Vm.Lyrics == "manual" && f.Vm.IsDirty && f.Vm.Selection.Single().Path == f.OldNested, "Reviewed text lost");
        f.Vm.InactiveDrafts().Single().Discard();
        Require(f.Vm.InactiveDrafts().Count == 0 && f.Vm.IsDirty, "Discard changed an unrelated draft");
    }

    private static BatchMatch Reviewed(string path) => new()
    {
        Path = path, SourceVersion = "reviewed", Candidate = new() { Title = "old", Provider = "itunes", Id = "1" },
        Selected = true, ReviewedLyrics = "manual"
    };

    private static async Task Rematch()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop, f.OldNested, f.LegacyFile);
        var reviewed = Reviewed(f.OldTop);
        f.Vm.Matches.Add(reviewed);
        var errors = new[] { new { path = f.OldTop, code = "offline", message = "offline" } };
        f.Core.Handlers["batch_match"] = _ => Reply(new { matches = Array.Empty<object>(), errors });
        await f.Vm.PreviewMatchesAsync(["itunes"], 1);
        Require(f.Vm.Matches.Single() == reviewed && reviewed.ReviewedLyrics == "manual", "All-failed search erased review");
        f.Core.Handlers["batch_match"] = _ => Reply(new
        {
            matches = new object[] {
                new { path = f.OldNested, score = 0.99, auto_select = false, candidate = new { title = "new", provider = "itunes", id = "2" } },
                new { path = f.LegacyFile, score = 0.0, candidate = (object?)null }
            }, errors
        });
        await f.Vm.PreviewMatchesAsync(["itunes"], 1);
        Require(f.Vm.Matches.Count == 2 && f.Vm.Matches.Contains(reviewed) && reviewed.HasReviewedLyrics &&
            !f.Vm.Matches.Any(m => m.Selected) && f.Vm.OperationDetails.Count >= 2, "Miss, conflict or manual review classified incorrectly");
        Require(f.Vm.Matches.All(m => m.Candidate is not null), "An empty result counted as a match");
    }

    private static async Task Orphan()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        f.Vm.Matches.Add(Reviewed(f.OldTop));
        f.Vm.Matches.Add(Reviewed(f.OldNested));
        await f.Vm.RemoveFromLibraryAsync();
        Require(f.Vm.Matches.Single().Path == f.OldNested, "Removed track remained selectable for writing");
        var removed = f.Vm.InactiveDrafts().Single(d => d.Paths.Contains(f.OldTop));
        Require(removed.Text == "manual", "Lost reviewed lyrics on removal");
        removed.Discard();
        Require(f.Vm.Matches.Single().HasReviewedLyrics && f.Vm.InactiveDrafts().Count == 1, "Removing one item discarded other reviews");
    }

    private static async Task EditingLyrics()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        var options = new OnlineApplicationOptions();
        foreach (var field in options.Fields) field.Enabled = field.Key == "LYRICS";
        options.Field("LYRICS").WriteMode = "both";
        options.Field("LYRICS").Overwrite = true;
        f.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse
        {
            Updates = new() { ["LYRICS"] = ["before"] },
            Exports = [new() { Field = "LYRICS", Text = "before" }]
        });
        await f.Vm.ApplySearchAsync(new() { Title = "fixture", Id = "7", Provider = "itunes" }, options);
        Require(f.Vm.HasPendingExports && f.Vm.Lyrics == "before", "Both-mode setup failed");
        f.Vm.Lyrics = "";
        f.Vm.Lyrics = "paste";
        f.Vm.Lyrics = "before";
        f.Vm.Lyrics = "modified";
        Require(f.Vm.HasPendingExports && f.Vm.PendingExportCount == 1, "A transient empty string cancelled export");
        f.Core.Handlers["save"] = call =>
        {
            Require(call.Args.GetProperty("online_exports")[0].GetProperty("text").GetString() == "modified",
                "The queued text stopped following edits");
            return Reply(Done(call.Paths));
        };
        await f.Vm.SaveAgentEditorAsync();
        Require(!f.Vm.HasPendingExports, "Completed export stayed queued");
        await f.Vm.ApplySearchAsync(new() { Title = "fixture", Id = "7", Provider = "itunes" }, options);
        f.Vm.LyricsMode = 0;
        Require(!f.Vm.HasPendingExports, "Explicit preserve must cancel a linked export");
    }

    private static async Task RenameSubset()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop, f.OldNested);
        string target = f.P("OldMusic", "OLD.mp3");
        f.Core.Handlers["rename_preview"] = _ => Reply(new RenameItem[]
        {
            new() { From = f.OldTop, To = target, PlanId = "first", SourceVersion = "first" },
            new() { From = f.OldNested, To = f.P("OldMusic", "album", "next.flac"), PlanId = "second", SourceVersion = "second" }
        });
        await f.Vm.PreviewRenameAsync();
        Require(f.Vm.RenameItems.All(row => row.Selected && row.CanApply), "Case-only rename not available");
        f.Vm.RenameItems[1].Selected = false;
        f.Core.Handlers["rename_apply"] = call =>
        {
            var rows = call.Args.GetProperty("items");
            Require(rows.GetArrayLength() == 1 && rows[0].GetProperty("plan_id").GetString() == "first", "Unchecked rename applied");
            return Reply(new { succeeded = new[] { new { from = f.OldTop, path = target } } });
        };
        await f.Vm.ApplyRenameAsync();
        Require(!f.Vm.HasError && f.Core.Calls.Any(c => c.Command == "rename_apply"), "Subset could not apply: " + f.Vm.Error);
    }

    private static async Task Preferences()
    {
        using var f = await Fixture.CreateAsync();
        Require(f.Vm.BackupEnabled, "Expected backup default");
        f.Core.Handlers["settings_save"] = _ => throw new CoreException("settings", "Invalid country");
        bool ok = await f.Vm.CommitPreferencesAsync(new() { ["backup_enabled"] = false, ["itunes_country"] = "XXX" });
        Require(!ok && f.Vm.BackupEnabled && f.Vm.HasError, "Validation failure modified live preferences");
        f.Core.Handlers.Remove("settings_save");
        f.Core.Settings["auto_match_options"] = new JsonObject { ["future"] = 7, ["combine_sources"] = true };
        ok = await f.Vm.CommitPreferencesAsync(new() { ["itunes_country"] = "DE" });
        var call = f.Core.Calls.Last(c => c.Command == "settings_save");
        Require(ok && f.Vm.BackupEnabled && f.Vm.ItunesCountry == "DE", "New valid preferences not published");
        Require(call.Args.GetProperty("settings").EnumerateObject().Select(p => p.Name).SequenceEqual(["itunes_country"]),
            "An unrelated cached preference overwrote fresh settings");
        Require(f.Core.Settings["auto_match_options"]?["future"]?.GetValue<int>() == 7, "Unrecognized nested settings lost");
    }

    private static async Task FilterSelection()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        f.Vm.FilterField = "title";
        f.Vm.Filter = "nested";
        Require(f.Vm.Files.Count == 2, "Current selection not pinned");
        await Select(f, f.OldNested);
        Require(f.Vm.Files.Single().Path == f.OldNested && f.Vm.VisibleFile(f.OldTop) is null,
            "Old selection remained visible after replacement");
        await Select(f);
        Require(f.Vm.Files.Single().Path == f.OldNested, "Clearing selection changed unrelated matches");
        await Select(f, f.OldNested);
        await f.Vm.RemoveFromLibraryAsync();
        Require(f.Vm.Files.Count == 0, "Removed file returned under a filter");
        var item = new AudioSummary
        {
            Path = f.P("Fallback.flac"), ArtistSeparator = " & ",
            Tags = new() { ["ARTIST"] = ["First", "Second"], ["DATE"] = ["2026-02-06"] }
        };
        Require(item.Matches("artist", "second") && item.Matches("artist", "first & Second") &&
            item.Matches("artist", "First; Second") && item.Matches("title", "fallback") &&
            item.Matches("year", "2026-02"), "Missing joined, date or fallback matches");
        item.ArtistSeparator = " + ";
        Require(!item.Matches("artist", "First & Second") && item.Matches("artist", "First + Second"),
            "Connector did not invalidate search terms");
    }

    private static Task ViewedCovers()
    {
        var root = Directory.CreateTempSubdirectory("riffden-images-");
        try
        {
            var now = DateTime.UtcNow;
            string Create(string name, int age)
            {
                var path = Path.Combine(root.FullName, name);
                File.WriteAllBytes(path, [1, 2, 3]);
                File.SetLastWriteTimeUtc(path, now.AddDays(-age));
                return path;
            }
            var expired = new[] { ".png", ".jpg", ".webp", ".bmp", ".gif" }
                .Select(ext => Create($"cover-{Guid.NewGuid():N}{ext}", 3)).ToArray();
            string recent = Create($"cover-{Guid.NewGuid():N}.png", 1);
            string personal = Create("cover-front.jpg", 8);
            string other = Create($"cover-{Guid.NewGuid():N}.txt", 9);
            var nested = root.CreateSubdirectory("nested");
            string hidden = Create(Path.Combine(nested.Name, $"cover-{Guid.NewGuid():N}.jpg"), 10);
            string inUse = Create($"cover-{Guid.NewGuid():N}.png", 6);
            using (var guard = new FileStream(inUse, FileMode.Open, FileAccess.Read, FileShare.Read))
            {
                ViewedCoverCache.Cleanup(root.FullName, now);
                Require(!expired.Any(File.Exists) && File.Exists(recent) && File.Exists(personal) &&
                    File.Exists(hidden) && File.Exists(other), "Image cleanup outside its scope");
                if (OperatingSystem.IsWindows()) Require(File.Exists(inUse), "Deleted a cover still in use");
            }
            ViewedCoverCache.Cleanup(root.FullName, now);
            Require(!File.Exists(inUse), "No retry after viewer release");
        }
        finally { root.Delete(true); }
        return Task.CompletedTask;
    }

    private static async Task NumericOrder()
    {
        using var f = await Fixture.CreateAsync(false);
        string[] numbers = ["10/12", "3/12", "03/9", "?", "", "1"];
        var tracks = numbers.Select((number, i) => new AudioSummary
        {
            Path = f.P($"{i}.wav"), Tags = new() { ["TRACKNUMBER"] = [number], ["DISCNUMBER"] = [number] }
        });
        f.Vm.MergeAgentScan(Element(CoreClient.ScanResult(tracks)));
        foreach (string key in new[] { "track", "disc" })
        {
            f.Vm.Sort(key);
            Require(f.Vm.Files.Select(t => t.Track).SequenceEqual(["1", "03/9", "3/12", "10/12", "?", ""]), "Ascending " + key);
            f.Vm.Sort(key);
            Require(f.Vm.Files.Select(t => t.Track).SequenceEqual(["10/12", "3/12", "03/9", "1", "?", ""]), "Descending " + key);
        }
    }

    private static async Task LargeLibrary()
    {
        using var f = await Fixture.CreateAsync(false);
        var files = Enumerable.Range(0, 10_000).Select(i => new AudioSummary
        {
            Path = f.P($"track-{i:D5}.wav"), DurationMs = i * 12,
            Tags = new() { ["TITLE"] = [$"Song {i:D5}"], ["ARTIST"] = ["First", $"Artist {i % 100}"] }
        });
        f.Vm.MergeAgentScan(Element(CoreClient.ScanResult(files)));
        Require(f.Vm.Files.Count == 10_000, "Library setup failed");
        f.Vm.FilterField = "title";
        int resets = 0;
        f.Vm.Files.CollectionChanged += (_, args) =>
        {
            Require(f.Vm.IsUpdatingFiles && args.Action == System.Collections.Specialized.NotifyCollectionChangedAction.Reset,
                "Large views should be applied in one guarded reset");
            resets++;
        };
        var initial = Stopwatch.StartNew();
        f.Vm.Filter = "Song 09";
        initial.Stop();
        Require(f.Vm.Files.Count == 1000 && resets == 1 && f.Vm.VisibleFile(f.P("track-09000.wav")) is not null, "Unexpected result count");
        f.Vm.Filter = "song 09";
        Require(resets == 1, "Unchanged result set invalidated 1000 rows");
        var elapsed = new List<double>();
        long start = GC.GetAllocatedBytesForCurrentThread();
        for (int i = 0; i < 80; i++)
        {
            long tick = Stopwatch.GetTimestamp();
            f.Vm.Filter = $"Song 0{i % 10}";
            elapsed.Add(Stopwatch.GetElapsedTime(tick).TotalMilliseconds);
        }
        long bytes = GC.GetAllocatedBytesForCurrentThread() - start;
        elapsed.Sort();
        Require(resets == 81 && f.Vm.Files.Count == 1000, "A replacement emitted extra row notifications");
        Console.WriteLine($"10k rows: cold {initial.Elapsed.TotalMilliseconds:F1}ms, p50 {elapsed[39]:F2}ms, p95 {elapsed[75]:F2}ms, {bytes/80:N0} bytes/query");
    }

    private static Task Languages()
    {
        string old = L10n.Language;
        try
        {
            var label = new HistoryItem { BackupStatus = "verified", Tags = new() { ["TITLE"] = ["音乐文件"] } };
            L10n.SetLanguage("en-US");
            Require(label.Display.Contains("Verified and ready to undo") && label.Display.Contains("音乐文件"),
                "English did not preserve tag text");
            Require(L10n.F("⚠ 文件状态需检查：{0}", "音乐文件").Contains("Check the file state: 音乐文件"),
                "Dynamic English text corrupts values");
            L10n.SetLanguage("zh-TW");
            Require(label.Display.Contains("已校驗") && label.Display.Contains("音乐文件"), "Traditional Chinese changed the user's data");
            Require(L10n.F("⚠ 文件状态需检查：{0}", "音乐文件").Contains("狀態需檢查：音乐文件"),
                "Traditional conversion not applied to template");
            L10n.SetLanguage("zh-CN");
            Require(label.Display.Contains("已校验") && label.Display.Contains("音乐文件"), "Switching back did not update the label");
        }
        finally { L10n.SetLanguage(old); }
        return Task.CompletedTask;
    }

    private static Task PictureTransport()
    {
        byte[] bytes = Enumerable.Range(0, 256).Select(i => (byte)i).ToArray();
        var numeric = Element(new { data = bytes.Select(i => (int)i) }).Deserialize<Picture>(CoreClient.JsonOptions)!;
        Require(numeric.Data.SequenceEqual(bytes), "Legacy array was not read");
        var compact = Element(numeric);
        Require(compact.GetProperty("data").GetBytesFromBase64().SequenceEqual(bytes), "Compact transport changed bytes");
        Require(compact.Deserialize<Picture>(CoreClient.JsonOptions)!.Data.SequenceEqual(bytes), "Base64 was not read");
        return Task.CompletedTask;
    }

    private static Task RequestIds()
    {
        using var ledger = new AgentRequestLedger();
        for (int i = 0; i < 25_000; i++) ledger.Add("session-" + i);
        for (int i = 0; i < 25_000; i += 23)
            Require(ledger.Contains("session-" + i) && !ledger.Contains("other-" + i), "Lost request or unexpected replay block");
        return Task.CompletedTask;
    }
}
