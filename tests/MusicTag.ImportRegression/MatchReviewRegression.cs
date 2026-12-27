using MusicTag.WinUI;

internal static class MatchReviewRegression
{
    public static (string Name, Func<Task> Run)[] Cases =>
    [
        ("review reads every original tag and picture without switching the dirty editor", DetachedFullSnapshot),
        ("review applies the actual configured field policies including file-only outputs", PreparedPolicies),
        ("review credits follow file-only lyrics, edits, undo and matching provider IDs", ActualFieldCredits),
        ("review sources include local lyrics and load online alternatives lazily", LazySources),
        ("supplied review candidates use inline comparison lyrics without a detail request", SuppliedLyricsSources),
        ("review replacement delegates stable indices and supports undo without writes", ReplacementAndUndo),
        ("cancelled and stale review preparation does not create a usable session", PrepareGuards),
        ("closed source and replacement requests cannot mutate a review", ClosedRequestGuards),
        ("committed lyrics remain per song and candidate changes clear overrides", PerSongOverrides),
        ("cancelled or failed regeneration preserves the previous matches and reviewed lyrics", RegenerationPreservesReview),
        ("successful regeneration clears the previous reviews only when replacing matches", RegenerationReplacesReview),
        ("candidate changes during settings persistence block a stale batch apply", ApplySnapshotGuard),
        ("agent batch apply returns partial file details and preserves an existing editor draft", AgentApplyPreservesDraftAndResult),
        ("viewing review does not override lyrics and disabled lyrics cannot commit edits", ExplicitCommitOnly),
        ("review tracks the exact caller options and rejects changed field policies", OptionsSnapshotGuard),
        ("review preview and eventual batch apply share the explicit composition switch", CompositionPreviewContract)
    ];

    private static SearchResult Candidate(string id = "one", string provider = "netease") => new()
    { Provider = provider, Id = id, Title = "Fixture song " + id, Artists = ["Fixture artist"], Album = "Fixture album" };
    private static OnlineApplicationOptions Options()
    {
        var options = new OnlineApplicationOptions { SkipInstrumentalLyrics = false, LyricTranslationMode = "translation_first", NetworkConcurrency = 7 };
        foreach (var field in options.Fields) { field.Enabled = field.Key is "TITLE" or "LYRICS" or "COVER"; field.Overwrite = true; }
        return options;
    }
    private static BatchMatch AddMatch(Fixture fixture, string? path = null, string id = "one")
    {
        var match = new BatchMatch { Path = path ?? fixture.OldTop, Candidate = Candidate(id), Selected = true,
            Alternatives = [new BatchAlternative { Candidate = Candidate("alternative", "qq"), Score = .92 }] };
        fixture.Vm.Matches.Add(match);
        fixture.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse
        {
            Updates = new() { ["TITLE"] = ["prepared title"], ["LYRICS"] = ["[00:01]prepared line"] },
            Pictures = [new Picture { Description = "prepared", Data = [8] }]
        });
        fixture.Core.Handlers["lyrics_timeline"] = call => Reply(new { lines = new[] { new { index = 3, time_ms = 1000, end_ms = (long?)null, text = call.Args.GetProperty("text").GetString() } }, synchronized = true, warnings = Array.Empty<string>() });
        return match;
    }
    private static async Task<MatchReviewSession> Prepare(Fixture fixture, BatchMatch match, OnlineApplicationOptions? options = null)
    {
        var session = await fixture.Vm.PrepareMatchReviewAsync(match, options ?? Options());
        NoError(fixture.Vm);
        return session ?? throw new InvalidOperationException("Expected a detached review session");
    }

    private static async Task DetachedFullSnapshot()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.MakeDirtyAsync();
        var audio = fixture.Audio(fixture.OldTop);
        audio.Tags["CUSTOM:UNRECOGNIZED"] = ["one", "two"];
        audio.Tags["LYRICS"] = ["[00:01]original"];
        audio.Pictures = [new Picture { Data = [1], Description = "front" }, new Picture { Data = [2], Description = "back", PictureType = 4 }];
        var match = AddMatch(fixture);
        fixture.Core.Calls.Clear();
        var session = await Prepare(fixture, match);
        Equal(2, session.Original.Tags["CUSTOM:UNRECOGNIZED"].Length, "Every real tag must survive, including unknown multivalues");
        Equal(2, session.Original.Pictures.Count, "All real artwork must be read");
        Equal("prepared title", session.FinalTags["TITLE"][0], "Prepared title must be shown");
        Check(session.TagComparisons.Any(row => row.Key == "CUSTOM:UNRECOGNIZED" && !row.Changed), "Unchanged custom tags need an original/final row");
        session.Original.Pictures[0].Data[0] = 9;
        Equal((byte)1, audio.Pictures[0].Data[0], "Session snapshots must not alias catalog data");
        fixture.AssertDirty();
        Check(fixture.Core.Calls.All(call => call.Command is "read" or "online_preview" or "lyrics_timeline"), "Preparing review must be read-only and must not persist settings or save tags");
        session.Close();
    }

    private static async Task PreparedPolicies()
    {
        using var fixture = await Fixture.CreateAsync();
        var audio = fixture.Audio(fixture.OldTop);
        audio.Tags["LYRICS"] = ["original lyrics"];
        audio.Pictures = [new Picture { Description = "original", Data = [1] }];
        var match = AddMatch(fixture);
        var options = Options();
        options.Field("TITLE").Enabled = false;
        options.Field("LYRICS").WriteMode = "file";
        options.Field("COVER").WriteMode = "file";
        fixture.Core.Handlers["online_preview"] = call =>
        {
            Equal(7, call.Args.GetProperty("network_concurrency").GetInt32(), "Review must use the batch concurrency setting");
            Equal("translation_first", call.Args.GetProperty("lyric_translation_mode").GetString()!, "Rust owns final lyric form");
            Equal("original lyrics", call.Args.GetProperty("existing").GetProperty("LYRICS")[0].GetString()!, "Preview must use file tags rather than editor values");
            return Reply(new OnlinePreviewResponse { Updates = new() { ["TITLE"] = ["stale extra"], ["LYRICS"] = ["stale extra"] }, Pictures = [new Picture { Data = [9] }],
                Exports = [new OnlineExport { Field = "LYRICS", Text = "file lyrics" }, new OnlineExport { Field = "COVER", Picture = new Picture { Data = [8] } }] });
        };
        var session = await Prepare(fixture, match, options);
        Equal(audio.Tags["TITLE"][0], session.FinalTags["TITLE"][0], "Disabled tags must remain original even if a response contains them");
        Equal("original lyrics", session.FinalTags["LYRICS"][0], "File-only lyrics must not change the embedded final tags");
        Equal("file lyrics", session.CurrentLyrics, "Review must edit the intended file output for a file-only row");
        Equal("original", session.FinalPictures[0].Description, "File-only cover must retain embedded artwork");
        Equal(2, session.Exports.Count, "File-only intentions must be visible separately");
        session.Close();
    }

    private static async Task ActualFieldCredits()
    {
        using var fixture = await Fixture.CreateAsync();
        var match = AddMatch(fixture);
        fixture.Audio(fixture.OldTop).Tags["LYRICS"] = ["local fixture"];
        var options = Options();
        options.Field("LYRICS").WriteMode = "both";
        options.Field("LYRICS").Overwrite = false;
        const string page = "https://y.qq.com/n/ryqq/songDetail/alternative";
        fixture.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse
        {
            Updates = new() { ["TITLE"] = ["test title"] },
            Exports = [new OnlineExport { Field = "LYRICS", Text = "export fixture" }],
            FieldSources = new()
            {
                ["LYRICS"] = System.Text.Json.JsonSerializer.SerializeToElement(new { provider = "qq", id = "alternative", url = page }),
                ["TITLE"] = System.Text.Json.JsonSerializer.SerializeToElement(new { provider = "netease", id = "one" })
            }
        });
        var session = await Prepare(fixture, match, options);
        var lyrics = session.TagComparisons.Single(row => row.Key == "LYRICS");
        Equal("local fixture", lyrics.FinalValue, "Export text must not replace a preserved embedded lyric");
        Check(lyrics.Credit.Page is null && session.CurrentLyricsCredit.Page?.OriginalString == page,
            "An exported lyric must have its own source");
        session.CurrentLyrics = "hand edit";
        Check(lyrics.Credit.Page is null && session.CurrentLyricsCredit.Page is null, "An edit inherited the old source page");
        session.UndoLyrics();
        Equal("local fixture", session.FinalTags["LYRICS"].Single(), "Undo changed a preserved lyric");
        Check(!lyrics.Credit.CanOpen && session.CurrentLyricsCredit.Page?.OriginalString == page, "Undo lost the output credit");
        session.Close();

        var correct = new SearchResult { Provider = "qq", Id = "alternative", Url = page };
        var origin = new SourceFieldOrigin { Provider = "qq", Id = "alternative" };
        var other = new SearchResult { Provider = "qq", Id = "another", Url = "https://y.qq.com/n/ryqq/songDetail/another" };
        Check(!FieldCredit.ForField(origin, [other]).CanOpen, "Credit matched another item from the same provider");
        Check(FieldCredit.ForField(origin, [other, correct]).Page?.OriginalString == page, "Credit did not match its own ID");
        origin.Url = "https://invalid.example/track";
        Check(!FieldCredit.ForField(origin, [correct]).CanOpen, "An invalid explicit URL was silently replaced");
    }

    private static async Task LazySources()
    {
        using var fixture = await Fixture.CreateAsync();
        fixture.Audio(fixture.OldTop).Tags["LYRICS"] = ["local original"];
        var session = await Prepare(fixture, AddMatch(fixture));
        Equal(3, session.Sources.Count, "Local, anchor, and alternative lyric sources must exist");
        Check(session.Sources[0].IsLocal && session.SourceLyrics == "local original", "Original lyrics must remain a selectable source");
        Check(!fixture.Core.Calls.Any(call => call.Command == "fetch_details"), "Unselected alternatives must not trigger detail requests");
        fixture.Core.Handlers["fetch_details"] = call => { Equal("qq", call.Args.GetProperty("provider").GetString()!, "Selected provider detail"); return Reply(new SearchResult { Lyrics = "online alternative" }); };
        string unchanged = session.CurrentLyrics;
        Check(await fixture.Vm.LoadReviewSourceAsync(session, session.Sources[2]), "Alternative should load");
        Equal("online alternative", session.SourceLyrics, "Selected source must become the comparison lyric");
        Equal(unchanged, session.CurrentLyrics, "Loading a source must never blindly replace the target");
        await fixture.Vm.LoadReviewSourceAsync(session, session.Sources[0]);
        await fixture.Vm.LoadReviewSourceAsync(session, session.Sources[2]);
        Equal(1, fixture.Core.Calls.Count(call => call.Command == "fetch_details"), "Repeated source selection should reuse its completed detail");
        Check(!await fixture.Vm.LoadReviewSourceAsync(session, Candidate("foreign")), "Foreign candidates must be rejected");
        session.Close();
    }

    private static async Task ReplacementAndUndo()
    {
        using var fixture = await Fixture.CreateAsync();
        var match = AddMatch(fixture);
        var session = await Prepare(fixture, match);
        string before = session.CurrentLyrics;
        fixture.Core.Handlers["lyrics_replace_lines"] = call =>
        {
            Check(call.Args.GetProperty("selected_indices").EnumerateArray().Select(value => value.GetInt32()).SequenceEqual([3, 9]), "Rust must receive stable selected IDs without duplicates");
            Equal(before, call.Args.GetProperty("target").GetString()!, "Replacement targets the detached lyric, never editor text");
            return Reply(new { text = "[00:01]replacement", replaced_count = 1, warnings = new[] { "one section preserved" } });
        };
        Check(await fixture.Vm.ReplaceReviewLyricsAsync(session, [3, 9, 3], "source lyrics"), "Selected sections should replace");
        Check(session.Dirty && session.CanUndo && match.ReviewedLyrics is null, "Editing review must remain uncommitted and undoable");
        Equal(session.CurrentLyrics, session.TagComparisons.Single(row => row.Key == "LYRICS").FinalValue, "The final embedded lyric row must follow replaced text");
        session.UndoLyrics(); await fixture.Vm.RefreshReviewTimelineAsync(session);
        Equal(before, session.CurrentLyrics, "Undo must restore the exact lyric");
        Equal(before, session.TagComparisons.Single(row => row.Key == "LYRICS").FinalValue, "The final embedded lyric row must follow undo");
        Check(!session.Dirty && !session.CanUndo && session.Rows.Count > 0, "Undo must restore clean state and rebuild stable rows");
        Check(fixture.Core.Calls.All(call => call.Command is not ("save" or "batch_apply")), "Review replacement and undo must not write files");
        session.Close();
    }

    private static async Task SuppliedLyricsSources()
    {
        using var fixture = await Fixture.CreateAsync();
        var match = AddMatch(fixture);
        match.Alternatives[0].Candidate.Lyrics = "[00:01]supplied line";
        var session = await fixture.Vm.PrepareMatchReviewAsync(match, Options(), useSuppliedLyrics: true)
            ?? throw new InvalidOperationException("Could not prepare supplied candidate");
        Check(await fixture.Vm.LoadReviewSourceAsync(session, session.Sources[2]), "Supplied comparison lyrics must load");
        Equal("[00:01]supplied line", session.SourceLyrics, "Use the actual inline text");
        Check(!fixture.Core.Calls.Any(call => call.Command == "fetch_details"), "Inline lyrics must not issue a network detail request");
        session.Close();
    }

    private static async Task PrepareGuards()
    {
        foreach (bool cancel in new[] { false, true })
        {
            using var fixture = await Fixture.CreateAsync();
            var match = AddMatch(fixture);
            var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
            fixture.Core.Handlers["online_preview"] = async _ => { entered.SetResult(); await release.Task; return new OnlinePreviewResponse { Updates = new() { ["LYRICS"] = ["late lyrics"] } }; };
            var preparing = fixture.Vm.PrepareMatchReviewAsync(match, Options());
            await entered.Task.WaitAsync(TimeSpan.FromSeconds(5));
            if (cancel) await fixture.Vm.CancelAsync(); else match.Candidate = Candidate("new");
            release.SetResult();
            Check(await preparing is null, "Cancelled or changed candidates must not produce an old session");
            Check(match.ReviewedLyrics is null, "Late preparation must not stage lyrics");
        }
    }

    private static async Task ClosedRequestGuards()
    {
        using var fixture = await Fixture.CreateAsync();
        var session = await Prepare(fixture, AddMatch(fixture));
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        fixture.Core.Handlers["fetch_details"] = async _ => { entered.SetResult(); await release.Task; return new SearchResult { Lyrics = "late source" }; };
        var source = session.Sources[2];
        Task<bool> loading = fixture.Vm.LoadReviewSourceAsync(session, source);
        await entered.Task.WaitAsync(TimeSpan.FromSeconds(5)); session.Close(); release.SetResult();
        Check(!await loading && !source.IsLoaded && !session.CanCommit, "A closed window must discard a late source result");
        var second = await Prepare(fixture, fixture.Vm.Matches[0]);
        string before = second.CurrentLyrics;
        entered = new(TaskCreationOptions.RunContinuationsAsynchronously); release = new(TaskCreationOptions.RunContinuationsAsynchronously);
        fixture.Core.Handlers["lyrics_replace_lines"] = async _ => { entered.SetResult(); await release.Task; return new { text = "late replacement", replaced_count = 1, warnings = Array.Empty<string>() }; };
        Task<bool> replacing = fixture.Vm.ReplaceReviewLyricsAsync(second, [3], "source");
        await entered.Task.WaitAsync(TimeSpan.FromSeconds(5)); second.Close(); release.SetResult();
        Check(!await replacing && second.CurrentLyrics == before, "A closed window must discard a late replacement result");
    }

    private static async Task PerSongOverrides()
    {
        using var fixture = await Fixture.CreateAsync();
        var first = AddMatch(fixture);
        var second = AddMatch(fixture, fixture.OldNested, "two");
        var session = await Prepare(fixture, first);
        session.CurrentLyrics = "reviewed song one";
        Check(fixture.Vm.CommitMatchReview(session), "Commit must stage this song"); session.Close();
        Equal("reviewed song one", first.ReviewedLyrics!, "First song stores its own override");
        Check(second.ReviewedLyrics is null && !fixture.Core.Calls.Any(call => call.Command == "batch_apply"), "Commit must not write or affect another song");
        fixture.Core.Handlers["batch_apply"] = call =>
        {
            var requests = call.Args.GetProperty("matches").EnumerateArray().ToArray();
            Equal("reviewed song one", requests[0].GetProperty("reviewed_lyrics").GetString()!, "Reviewed lyrics must attach to the exact first match");
            Check(requests[1].GetProperty("reviewed_lyrics").ValueKind == System.Text.Json.JsonValueKind.Null, "Unreviewed songs must retain a null override");
            return Reply(new { succeeded = Array.Empty<object>(), failed = new[] { new { path = first.Path, message = "test preserves selection" } }, uncertain = Array.Empty<object>(), cancelled = false });
        };
        await fixture.Vm.ApplyMatchesAsync(Options()); NoError(fixture.Vm);
        var invalidated = await Prepare(fixture, first);
        first.Candidate = Candidate("new");
        Check(first.ReviewedLyrics is null && !invalidated.CanCommit && !fixture.Vm.CommitMatchReview(invalidated), "Switching candidate clears overrides and invalidates open sessions");
        invalidated.Close();
    }

    private static async Task RegenerationPreservesReview()
    {
        foreach (string outcome in new[] { "settings_error", "request_error", "requested_cancel", "cancelled_response", "all_failed_response" })
        {
            using var fixture = await Fixture.CreateAsync();
            var match = AddMatch(fixture);
            var session = await Prepare(fixture, match);
            session.CurrentLyrics = "actually reviewed before regeneration";
            Check(fixture.Vm.CommitMatchReview(session), "Initial review commit");
            await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
            if (outcome == "settings_error") fixture.Core.Handlers["settings_save"] = _ => throw new CoreException("fixture_settings", "fixture settings failure");
            fixture.Core.Handlers["batch_match"] = async _ =>
            {
                if (outcome == "request_error") throw new CoreException("fixture_request", "fixture request failure");
                if (outcome == "requested_cancel") await fixture.Vm.CancelAsync();
                return new { matches = Array.Empty<object>(), errors = outcome == "all_failed_response" ? new[] { new { path = match.Path, message = "fixture file failure" } } : Array.Empty<object>(), cancelled = outcome == "cancelled_response" };
            };
            await fixture.Vm.PreviewMatchesAsync();
            Check(fixture.Vm.Matches.Count == 1 && ReferenceEquals(fixture.Vm.Matches[0], match), "Failed or cancelled regeneration must retain the previous candidate objects: " + outcome);
            Equal("actually reviewed before regeneration", match.ReviewedLyrics!, "Failed or cancelled regeneration must preserve manual lyrics: " + outcome);
            Check(session.CanCommit, "Previous review session stays current when a new preview was not adopted: " + outcome);
            session.Close();
        }
    }

    private static async Task RegenerationReplacesReview()
    {
        using var fixture = await Fixture.CreateAsync();
        var match = AddMatch(fixture);
        var session = await Prepare(fixture, match);
        session.CurrentLyrics = "review before successful regeneration";
        Check(fixture.Vm.CommitMatchReview(session), "Initial review commit");
        await fixture.Vm.SelectAsync([fixture.Vm.Files.First()]);
        fixture.Core.Handlers["batch_match"] = _ => Reply(new { matches = new[] { new { path = match.Path, candidate = Candidate("fresh"), score = .95 } }, errors = Array.Empty<object>(), cancelled = false });
        await fixture.Vm.PreviewMatchesAsync(); NoError(fixture.Vm);
        Check(fixture.Vm.Matches.Count == 1 && !ReferenceEquals(fixture.Vm.Matches[0], match), "A successful response must replace the candidate list");
        Check(match.ReviewedLyrics is null && !session.CanCommit && fixture.Vm.Matches[0].ReviewedLyrics is null, "Reviews from the previous accepted preview must not leak into new candidates");
        session.Close();
    }

    private static async Task ApplySnapshotGuard()
    {
        using var fixture = await Fixture.CreateAsync();
        var match = AddMatch(fixture);
        fixture.Core.Handlers["settings_save"] = call => { match.Candidate = Candidate("changed while awaiting settings"); return Reply(new { saved = true }); };
        await fixture.Vm.ApplyMatchesAsync(Options());
        Check(!fixture.Core.Calls.Any(call => call.Command == "batch_apply"), "An old candidate and its reviewed lyrics must not be applied after an await changed the match");
    }

    private static async Task AgentApplyPreservesDraftAndResult()
    {
        using var fixture = await Fixture.CreateAsync();
        await fixture.MakeDirtyAsync();
        var match = AddMatch(fixture);
        fixture.Core.Handlers["batch_apply"] = _ => Reply(new
        {
            succeeded = new[] { new { path = match.Path, partial = true, tag_saved = true,
                exports = new[] { new { field = "LYRICS", status = "failed", message = "fixture export error" } } } },
            failed = Array.Empty<object>(), uncertain = Array.Empty<object>(), cancelled = false
        });
        var result = await fixture.Vm.ApplyMatchesAsync(Options(), preserveSelection: true);
        NoError(fixture.Vm);
        fixture.AssertDirty();
        var saved = result?.GetProperty("succeeded")[0] ?? throw new InvalidOperationException("Batch result was lost");
        Check(saved.GetProperty("tag_saved").GetBoolean() && saved.GetProperty("partial").GetBoolean(), "Agent must see the actual partial save");
        Equal("fixture export error", saved.GetProperty("exports")[0].GetProperty("message").GetString()!, "Agent must see the failed sidecar detail");
    }

    private static async Task ExplicitCommitOnly()
    {
        using var fixture = await Fixture.CreateAsync();
        var match = AddMatch(fixture);
        var session = await Prepare(fixture, match);
        Check(!session.LyricsChanged && fixture.Vm.CommitMatchReview(session) && match.ReviewedLyrics is null,
            "Viewing and confirming unchanged lyrics must not turn fill-only into overwrite");
        session.CurrentLyrics = "manual reviewed value";
        Check(session.LyricsChanged && fixture.Vm.CommitMatchReview(session), "A real manual edit may be staged");
        session.Close();
        var reopened = await Prepare(fixture, match);
        Equal("manual reviewed value", reopened.CurrentLyrics, "Reopening review must retain its staged manual text");
        Equal(reopened.CurrentLyrics, reopened.TagComparisons.Single(row => row.Key == "LYRICS").FinalValue, "Reopened review tag comparison must reflect its already staged lyric");
        Check(!reopened.LyricsChanged && fixture.Vm.CommitMatchReview(reopened) && match.ReviewedLyrics == "manual reviewed value",
            "Viewing an already committed review must preserve the existing per-song override");
        reopened.Close();
        var options = Options(); options.Field("LYRICS").Enabled = false;
        var disabled = await Prepare(fixture, match, options);
        Check(disabled.CanCommit && fixture.Vm.CommitMatchReview(disabled), "Cover-only review may be viewed and confirmed without enabling lyrics");
        disabled.CurrentLyrics = "must not stage";
        Check(!disabled.CanCommit && !fixture.Vm.CommitMatchReview(disabled) && fixture.Vm.HasError,
            "Disabled lyrics must reject confirmation with a visible error");
        Equal("manual reviewed value", match.ReviewedLyrics!, "A rejected commit must preserve the prior valid override");
        disabled.Close();
        var clear = await Prepare(fixture, match);
        clear.CurrentLyrics = "";
        Check(clear.LyricsChanged && fixture.Vm.CommitMatchReview(clear) && match.ReviewedLyrics == "", "An explicitly edited empty lyric must remain distinct from no override");
        clear.Close();
    }

    private static async Task OptionsSnapshotGuard()
    {
        Action<OnlineApplicationOptions>[] mutations =
        [
            options => options.Field("LYRICS").Enabled = false,
            options => options.Field("LYRICS").WriteMode = "file",
            options => options.Field("TITLE").Overwrite = !options.Field("TITLE").Overwrite,
            options => options.LyricTranslationMode = "translation",
            options => options.SkipInstrumentalLyrics = !options.SkipInstrumentalLyrics,
            options => options.NetworkConcurrency = 2
        ];
        foreach (var mutate in mutations)
        {
            using var fixture = await Fixture.CreateAsync();
            var match = AddMatch(fixture);
            var focused = Options();
            var session = await Prepare(fixture, match, focused);
            fixture.Vm.AutoMatchOptions.Field("LYRICS").Enabled = false;
            Check(session.CanCommit, "A focused caller configuration must not be compared with unrelated default options");
            session.CurrentLyrics = "review under original policy";
            int notifications = 0;
            session.PropertyChanged += (_, e) => { if (e.PropertyName == nameof(MatchReviewSession.CanCommit)) notifications++; };
            mutate(focused);
            Check(notifications > 0 && !session.CanCommit, "Changes to the actual caller options must notify and invalidate review");
            Check(!fixture.Vm.CommitMatchReview(session) && match.ReviewedLyrics is null, "Stale policy must reject staging manual lyrics");
            session.Close();
        }
        using var pendingFixture = await Fixture.CreateAsync();
        var pendingMatch = AddMatch(pendingFixture);
        var pendingOptions = Options();
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        pendingFixture.Core.Handlers["online_preview"] = async _ => { entered.SetResult(); await release.Task; return new OnlinePreviewResponse(); };
        var preparing = pendingFixture.Vm.PrepareMatchReviewAsync(pendingMatch, pendingOptions);
        await entered.Task.WaitAsync(TimeSpan.FromSeconds(5)); pendingOptions.Field("LYRICS").WriteMode = "file"; release.SetResult();
        Check(await preparing is null, "A policy changed during preparation must discard the old prepared result");
    }

    private static async Task CompositionPreviewContract()
    {
        foreach (bool combine in new[] { false, true })
        {
            using var fixture = await Fixture.CreateAsync();
            var match = AddMatch(fixture);
            var options = Options();
            fixture.Core.Handlers["online_preview"] = call =>
            {
                Equal(combine, call.Args.GetProperty("combine_sources").GetBoolean(), "Review must send the same explicit composition setting as final apply");
                return Reply(new OnlinePreviewResponse { Updates = new() { ["TITLE"] = [combine ? "composed title" : "single title"] } });
            };
            var session = await fixture.Vm.PrepareMatchReviewAsync(match, options, combine);
            NoError(fixture.Vm);
            Check(session is not null && session.CombineSources == combine, "Review must retain whether the displayed preview combined sources");
            Equal(combine ? "composed title" : "single title", session!.FinalTags["TITLE"][0], "Review must display the actual selected preparation result");
            fixture.Core.Handlers["batch_apply"] = call =>
            {
                Equal(session.CombineSources, call.Args.GetProperty("combine_sources").GetBoolean(), "Accepted review and apply composition flags must agree");
                return Reply(new { succeeded = Array.Empty<object>(), failed = new[] { new { path = match.Path, message = "fixture retain" } }, uncertain = Array.Empty<object>(), cancelled = false });
            };
            await fixture.Vm.ApplyMatchesAsync(options, session.CombineSources); NoError(fixture.Vm);
            session.Close();
        }
    }

    private static Task<object> Reply(object value) => Task.FromResult(value);
    private static void NoError(MainViewModel vm) => Check(!vm.HasError, "Unexpected call-layer error: " + vm.Error);
    private static void Check(bool condition, string message) { if (!condition) throw new InvalidOperationException(message); }
    private static void Equal<T>(T expected, T actual, string message) where T : notnull => Check(EqualityComparer<T>.Default.Equals(expected, actual), $"{message}. Expected {expected}, got {actual}.");
}
