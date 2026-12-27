using System.Text.Json;
using System.Text.Json.Nodes;
using MusicTag.WinUI;

if (!OperatingSystem.IsWindows())
{
    Console.Error.WriteLine("This regression checks Windows picker/canonical path behavior; run it on Windows.");
    return 2;
}

(string Name, Func<Task> Run)[] cases =
[
    ("startup is empty even when legacy settings contain sources", EmptyStartup),
    ("single file import scans only that file and preserves dirty editor", SingleFilePreservesEditor),
    ("reimport and equivalent Windows paths do not duplicate session rows", ReimportDeduplicates),
    ("folder import scans only the explicitly requested folder once", FolderImport),
    ("mixed file and directory import recurses only through the new directory", MixedImport),
    ("cancelled scan merges completed results without losing old rows or edits", CancelledImport),
    ("requested cancellation stops later import groups and retains completed results", RequestedCancellation),
    ("refresh rereads exact current files without discovering new siblings", RefreshCurrentFiles),
    ("cancelled refresh retains unvisited existing rows", CancelledRefresh),
    ("remove changes only the session and explicit reimport restores a canonical file", RemoveAndReaddCanonicalPath),
    ("organize updates session paths without subscribing destination directories", OrganizeSessionPaths),
    ("agent can park a human draft, save independent changes and return to it", AgentDraftLifecycle),
    ("agent file receipts follow moves and preserve uncertain rows", AgentFileReceipts),
    ("saved settings contain no workspaces or excluded paths", SettingsContainNoSources),
    ("saved window placement fits the current screen and preserves maximize state", DesktopPlacementFitsScreen),
    ("startup updates respect the setting, ignored versions and offline failures", StartupUpdatesRespectPreferences),
    ("manual update failure clears the last successful release link", ManualUpdatesClearOldResults),
    ("artwork retries can switch sources without changing the original candidate", OtherCoverSource),
    ("original pages are limited to provider-matched public HTTPS metadata", OriginalSourcePages),
    ("online credits follow accepted fields and pending exports without changing tags", AppliedOnlineCredits),
    ("window, update, naming and filter preferences survive reopening settings", DesktopPreferencesRoundtrip)
];

cases = [.. cases, .. OnlineRegression.Cases, .. MatchReviewRegression.Cases, .. ConfirmedFixRegression.Cases, .. AuditRegression.Cases];
int failed = 0;
foreach (var test in cases)
{
    try { await test.Run(); Console.WriteLine("PASS " + test.Name); }
    catch (Exception error) { failed++; Console.Error.WriteLine("FAIL " + test.Name + Environment.NewLine + error); }
}
Console.WriteLine($"Import call-layer regression: {cases.Length - failed}/{cases.Length} passed.");
return failed == 0 ? 0 : 1;

static async Task AgentDraftLifecycle()
{
    using var f = await Fixture.CreateAsync();
    await f.MakeDirtyAsync();
    f.Vm.ParkAgentDraft();
    await f.Vm.SelectAgentFilesAsync([f.Audio(f.OldNested)]);
    Check(!f.Vm.IsDirty, "A parked draft leaked into another track");
    await f.Vm.SelectAgentFilesAsync([f.Audio(f.OldTop)]);
    f.AssertDirty();

    f.Vm.ParkAgentDraft();
    await f.Vm.SelectAsync(f.Vm.Selection.ToArray());
    f.Vm.StageAgentFields(f.Vm.ParseAgentFields(new JsonObject { ["ARTIST"] = new JsonArray("A", "B"), ["ALBUM"] = null }));
    f.Core.Handlers["save"] = call =>
    {
        JsonElement changes = call.Args.GetProperty("updates");
        Check(!changes.TryGetProperty("TITLE", out _) && !changes.TryGetProperty("LYRICS", out _) &&
              !call.Args.TryGetProperty("pictures", out _), "An unrelated edit submitted the human draft");
        Check(changes.GetProperty("ALBUM").ValueKind == JsonValueKind.Null, "Explicit field clear was lost");
        Equal(2, changes.GetProperty("ARTIST").GetArrayLength(), "Multi-value artist count");
        f.Audio(f.OldTop).Tags["ARTIST"] = ["A", "B"];
        return Task.FromResult<object>(new { succeeded = new[] { new { path = f.OldTop, tag_saved = true } } });
    };
    var receipt = await f.Vm.SaveAgentEditorAsync();
    Check(receipt.GetProperty("succeeded")[0].GetProperty("tag_saved").GetBoolean(), "The CLI must see the core receipt");
    f.AssertDirty();
    Equal("A; B", f.Vm.Fields.Single(field => field.Key == "ARTIST").Value, "Restoring the draft must preserve newly saved fields");

    f.Vm.StageAgentFields(f.Vm.ParseAgentFields(new JsonObject { ["ALBUM"] = "共同编辑" }));
    f.AssertDirty();
    Equal("共同编辑", f.Vm.Fields.Single(field => field.Key == "ALBUM").Value, "Merging should keep new and existing edits");
    await f.Vm.SelectAgentFilesAsync(f.Vm.Selection.ToArray());
    Check(!f.Vm.IsDirty, "Discarding a merged draft restored earlier data twice");
}

static async Task AgentFileReceipts()
{
    using var f = await Fixture.CreateAsync();
    await f.MakeDirtyAsync();
    string moved = f.P("Organized", "renamed.mp3");
    f.Core.Catalog.Add(Fixture.MakeAudio(moved));
    await f.Vm.SyncAgentFilesAsync("rename_apply", JsonSerializer.SerializeToElement(new
    {
        succeeded = new[] { new { from = f.OldTop, path = moved } }
    }));
    Equal(moved, f.Vm.Selection.Single().Path, "Selection should follow a successful rename");
    Check(f.Vm.IsDirty && f.Vm.Lyrics == "[00:01.00]UNSAVED; lyrics", "Rename lost a preserved lyric edit");
    Check(!Paths(f.Vm).Contains(f.OldTop), "The old path survived the move");

    await f.Vm.SyncAgentFilesAsync("recycle", JsonSerializer.SerializeToElement(new
    {
        succeeded = new[] { moved },
        uncertain = new[] { new { path = f.LegacyFile, code = "uncertain", message = "fixture" } }
    }));
    Check(!f.Vm.HasSelection && !Paths(f.Vm).Contains(moved), "Confirmed recycle still appeared in the session");
    Check(Paths(f.Vm).Contains(f.LegacyFile), "Uncertain item must remain visible");
    try { f.Vm.AgentEnsureKnownState([@"\\?\" + f.LegacyFile]); }
    catch (CoreException ex) when (ex.Code == "uncertain") { return; }
    throw new InvalidOperationException("A canonical path alias bypassed the uncertain state check");
}

static async Task SingleFilePreservesEditor()
{
    using var fixture = await Fixture.CreateAsync();
    await fixture.MakeDirtyAsync();
    string[] before = Paths(fixture.Vm);
    int updated = 0;
    fixture.Vm.Files.CollectionChanged += (_, _) => Check(fixture.Vm.IsUpdatingFiles, "Collection changes must be protected from transient UI selection events");
    fixture.Vm.FilesUpdated += () => { updated++; Check(!fixture.Vm.IsUpdatingFiles, "FilesUpdated must run after the guarded rebuild"); };
    fixture.Vm.FileFilterIgnoreVideo = true;
    fixture.Core.Calls.Clear();

    await fixture.Vm.ImportAsync([fixture.Dropped]);

    NoError(fixture.Vm);
    var scans = Scans(fixture.Core);
    Equal(1, scans.Length, "A file drop must make one scan request");
    SameSet([fixture.Dropped], scans[0].Paths, "Scan must contain only the explicitly dropped file");
    Check(!scans[0].Recursive, "File-only import must not recurse");
    Check(scans[0].Args.GetProperty("ignore_video").GetBoolean(), "The filter option must reach the core");
    SameSet(before.Append(fixture.Dropped), Paths(fixture.Vm), "Old library rows must survive incremental import");
    fixture.AssertDirty();
    Equal(1, updated, "Import must publish one completed list update");
    Check(!fixture.Core.Calls.Any(c => c.Command == "read"), "Import must not reread selection and reset edits");
}

static async Task EmptyStartup()
{
    using var fixture = await Fixture.CreateAsync(seedSession: false);
    Equal(0, fixture.Vm.Files.Count, "Startup must open an empty session despite legacy source settings");
    Check(!fixture.Vm.HasSelection && !fixture.Vm.IsDirty, "New sessions must have an empty editor");
    Check(!fixture.Core.Calls.Any(c => c.Command is "scan" or "read"), "Legacy directories and files must not cause startup audio I/O");
}

static async Task FolderImport()
{
    using var fixture = await Fixture.CreateAsync();
    string[] before = Paths(fixture.Vm);
    fixture.Core.Calls.Clear();
    await fixture.Vm.ImportAsync([fixture.NewDirectory], directories: true);
    NoError(fixture.Vm);
    CoreCall scan = Scans(fixture.Core).Single();
    SameSet([fixture.NewDirectory], scan.Paths, "Folder import must scan only the explicitly requested folder");
    Check(scan.Recursive, "Explicit folder import must use the recursive option");
    SameSet(before.Concat([fixture.NewTop, fixture.NewNested]), Paths(fixture.Vm), "Folder import must merge with the session");
    fixture.Vm.Recursive = false;
    fixture.Core.Calls.Clear();
    await fixture.Vm.ImportAsync([fixture.NewDirectory], directories: true);
    Check(!Scans(fixture.Core).Single().Recursive, "Each explicit folder import must use the current recursion option");
}

static async Task ReimportDeduplicates()
{
    using var fixture = await Fixture.CreateAsync();
    await fixture.Vm.ImportAsync([fixture.Dropped]);
    int rowCount = fixture.Vm.Files.Count;
    fixture.Core.Calls.Clear();

    await fixture.Vm.ImportAsync([fixture.Dropped, fixture.Dropped.ToUpperInvariant(), Extended(fixture.Dropped)]);

    NoError(fixture.Vm);
    SameSet([fixture.Dropped], Scans(fixture.Core).Single().Paths, "Case and canonical aliases must be one request path");
    Equal(rowCount, fixture.Vm.Files.Count, "Reimport must not duplicate rows");
}

static async Task MixedImport()
{
    using var fixture = await Fixture.CreateAsync();
    string[] oldPaths = Paths(fixture.Vm);
    fixture.Vm.Recursive = true;
    fixture.Core.Calls.Clear();

    await fixture.Vm.ImportAsync([fixture.Dropped, fixture.NewDirectory]);

    NoError(fixture.Vm);
    var scans = Scans(fixture.Core);
    Equal(2, scans.Length, "Mixed import must separate recursive directory and nonrecursive file requests");
    SameSet([fixture.Dropped], scans.Single(s => !s.Recursive).Paths, "Nonrecursive request must contain only this import's file");
    SameSet([fixture.NewDirectory], scans.Single(s => s.Recursive).Paths, "Recursive request must contain only this import's directory");
    SameSet(oldPaths.Concat([fixture.Dropped, fixture.NewTop, fixture.NewNested]), Paths(fixture.Vm), "Mixed import must merge only requested results");
    Check(!Paths(fixture.Vm).Contains(fixture.Unrelated, StringComparer.OrdinalIgnoreCase), "Other directories must remain untouched");

    fixture.Vm.Recursive = false;
    fixture.Core.Calls.Clear();
    await fixture.Vm.ImportAsync([fixture.NewDirectory]);
    Check(!Scans(fixture.Core).Single().Recursive, "The current recursive option must apply to this request, not a prior folder import's old option");
}

static async Task CancelledImport()
{
    using var fixture = await Fixture.CreateAsync();
    await fixture.MakeDirtyAsync();
    string[] before = Paths(fixture.Vm);
    fixture.Core.ScanOverride = _ => Task.FromResult(CoreClient.ScanResult([fixture.Audio(fixture.Dropped)], cancelled: true));
    fixture.Core.Calls.Clear();

    await fixture.Vm.ImportAsync([fixture.Dropped, fixture.NewDirectory]);

    NoError(fixture.Vm);
    Equal(1, Scans(fixture.Core).Length, "Core cancellation must stop remaining groups");
    SameSet(before.Append(fixture.Dropped), Paths(fixture.Vm), "Completed cancelled results must merge with the old library");
    fixture.AssertDirty();
    Check(fixture.Vm.Status.Contains("已取消扫描", StringComparison.Ordinal), "Cancelled import must be visible in status");
}

static async Task RequestedCancellation()
{
    using var fixture = await Fixture.CreateAsync();
    await fixture.MakeDirtyAsync();
    string[] before = Paths(fixture.Vm);
    var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    var release = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
    fixture.Core.ScanOverride = async _ => { entered.SetResult(); await release.Task; return CoreClient.ScanResult([fixture.Audio(fixture.Dropped)]); };
    fixture.Core.OnCancel = () => release.TrySetResult();
    fixture.Core.Calls.Clear();

    Task import = fixture.Vm.ImportAsync([fixture.Dropped, fixture.NewDirectory]);
    await entered.Task.WaitAsync(TimeSpan.FromSeconds(5));
    await fixture.Vm.CancelAsync();
    await import.WaitAsync(TimeSpan.FromSeconds(5));

    NoError(fixture.Vm);
    Equal(1, Scans(fixture.Core).Length, "Requested cancellation must stop the next scan group");
    Check(fixture.Core.Calls.Any(c => c.Command == "cancel"), "Cancellation must reach the transport");
    SameSet(before.Append(fixture.Dropped), Paths(fixture.Vm), "In-flight completed result and existing library must survive cancellation");
    fixture.AssertDirty();
}

static async Task RefreshCurrentFiles()
{
    using var fixture = await Fixture.CreateAsync();
    await fixture.Vm.ImportAsync([fixture.NewDirectory], directories: true);
    string[] before = Paths(fixture.Vm);
    string laterSibling = fixture.P("NewMusic", "added-after-import.mp3");
    fixture.Core.Catalog.Add(Fixture.MakeAudio(laterSibling));
    fixture.Core.Catalog.RemoveAll(f => CoreClient.SamePath(f.Path, fixture.OldNested));
    fixture.Core.Calls.Clear();
    await fixture.Vm.RefreshAsync();
    NoError(fixture.Vm);
    CoreCall scan = Scans(fixture.Core).Single();
    SameSet(before, scan.Paths, "Refresh must request the exact current session paths");
    Check(!scan.Recursive, "Refresh must not recurse through parents");
    Check(!scan.Paths.Contains(fixture.OldDirectory) && !scan.Paths.Contains(fixture.NewDirectory), "Refresh must not retain imported folder subscriptions");
    SameSet(before.Where(p => !CoreClient.SamePath(p, fixture.OldNested)), Paths(fixture.Vm), "Refresh must remove missing rows and preserve present rows");
    Check(!Paths(fixture.Vm).Contains(laterSibling), "Refresh must not discover new files in a previously imported folder");
}

static async Task CancelledRefresh()
{
    using var fixture = await Fixture.CreateAsync();
    string[] before = Paths(fixture.Vm);
    fixture.Core.ScanOverride = _ => Task.FromResult(CoreClient.ScanResult([fixture.Audio(fixture.OldTop)], cancelled: true));
    fixture.Core.Calls.Clear();

    await fixture.Vm.RefreshAsync();

    NoError(fixture.Vm);
    SameSet(before, Paths(fixture.Vm), "Cancelled full refresh must retain unvisited old rows");
    Equal(1, Scans(fixture.Core).Length, "Cancelled refresh must stop later source groups");
}

static async Task RemoveAndReaddCanonicalPath()
{
    using var fixture = await Fixture.CreateAsync();
    string canonical = Extended(fixture.Dropped);
    AudioFile audio = Fixture.MakeAudio(canonical);
    fixture.Core.Catalog.Add(audio);
    fixture.Core.ScanOverride = _ => Task.FromResult(CoreClient.ScanResult([audio]));
    await fixture.Vm.ImportAsync([fixture.Dropped]);
    await fixture.Vm.SelectAsync(fixture.Vm.Files.Where(f => CoreClient.SamePath(f.Path, canonical)));
    fixture.Core.Calls.Clear();
    await fixture.Vm.RemoveFromLibraryAsync();
    NoError(fixture.Vm);
    Check(!Paths(fixture.Vm).Contains(canonical), "Remove must remove the selected session row");
    Check(!fixture.Core.Calls.Any(c => c.Command is "recycle" or "save" or "organize_apply" or "rename_apply"), "Remove from list must never modify or delete audio");
    Check(fixture.Core.Catalog.Contains(audio), "The simulated disk file must remain available");
    fixture.Core.ScanOverride = null;
    fixture.Core.Calls.Clear();
    await fixture.Vm.RefreshAsync();
    NoError(fixture.Vm);
    Check(!Scans(fixture.Core).SelectMany(c => c.Paths).Any(p => Key(p) == Key(fixture.Dropped)), "Refresh must not request removed session files");
    Check(!Paths(fixture.Vm).Any(p => Key(p) == Key(fixture.Dropped)), "Refresh must not restore removed files implicitly");
    fixture.Core.ScanOverride = _ => Task.FromResult(CoreClient.ScanResult([audio]));
    fixture.Core.Calls.Clear();
    await fixture.Vm.ImportAsync([fixture.Dropped]);
    await fixture.Vm.ImportAsync([canonical]);
    NoError(fixture.Vm);
    Equal(1, fixture.Vm.Files.Count(f => Key(f.Path) == Key(fixture.Dropped)), "Explicit reimport must restore exactly one canonical row with no permanent exclusion");
    Check(Scans(fixture.Core).All(c => c.Paths.Length == 1 && !c.Recursive), "Reimport must remain file-only");
    await fixture.Vm.SaveSettingsAsync();
    AssertNoSavedSources(fixture.Core);
}

static async Task OrganizeSessionPaths()
{
    using var fixture = await Fixture.CreateAsync();
    string target = fixture.P("Organized", "new-album", "moved.mp3");
    string failedTarget = fixture.P("Organized", "failed.mp3");
    string uncertainTarget = fixture.P("Organized", "uncertain.mp3");
    string unrelatedTarget = fixture.P("Organized", "do-not-discover.mp3");
    fixture.Core.Catalog.Add(Fixture.MakeAudio(target));
    fixture.Core.Catalog.Add(Fixture.MakeAudio(unrelatedTarget));
    await fixture.Vm.SelectAsync(fixture.Vm.Files.Where(f => f.Path != fixture.LegacyLinked));
    fixture.Core.Handlers["organize_preview"] = _ => Task.FromResult<object>(new List<RenameItem>
    {
        new() { From = fixture.OldTop, To = target, SourceVersion = "version-0", PlanId = "plan-0", IncludeSidecars = true },
        new() { From = fixture.OldNested, To = failedTarget, SourceVersion = "version-1", PlanId = "plan-1", IncludeSidecars = true },
        new() { From = fixture.LegacyFile, To = uncertainTarget, SourceVersion = "version-2", PlanId = "plan-2", IncludeSidecars = true }
    });
    await fixture.Vm.PreviewOrganizeAsync(fixture.OrganizedDirectory, "{title}", includeSidecars: true);
    Equal(3, fixture.Vm.OrganizeItems.Count(i => i.Selected && i.CanApply), "Versioned preview should select the three eligible rows");
    fixture.Core.OrganizeOverride = _ => Task.FromResult<object>(new
    {
        succeeded = new[] { new { path = target, warnings = Array.Empty<string>() } },
        failed = new[] { new { path = fixture.OldNested, code = "copy", message = "simulated failure" } },
        uncertain = new[] { new { path = fixture.LegacyFile, code = "rename_partial", message = "simulated recovery warning" } }, cancelled = false
    });
    await fixture.Vm.ApplyOrganizeAsync(fixture.OrganizedDirectory, includeSidecars: true);
    Check(Paths(fixture.Vm).Contains(target) && !Paths(fixture.Vm).Contains(fixture.OldTop), "Successful organize must replace only its old session path");
    Check(Paths(fixture.Vm).Contains(fixture.OldNested) && Paths(fixture.Vm).Contains(fixture.LegacyFile), "Failed/uncertain rows must remain");
    Check(!Paths(fixture.Vm).Contains(failedTarget) && !Paths(fixture.Vm).Contains(uncertainTarget), "Failed/uncertain targets must not become successful session rows");
    Check(fixture.Vm.RecoveryDetails.Count > 0, "Uncertain results must retain visible recovery warnings");
    string[] currentPaths = Paths(fixture.Vm);
    fixture.Core.Calls.Clear();
    await fixture.Vm.RefreshAsync();
    NoError(fixture.Vm);
    CoreCall scan = Scans(fixture.Core).Single();
    SameSet(currentPaths, scan.Paths, "Refresh after organize must still request exact session file paths");
    Check(!scan.Recursive && !scan.Paths.Contains(fixture.OrganizedDirectory), "Organize must not subscribe the destination directory");
    Check(!Paths(fixture.Vm).Contains(unrelatedTarget), "Refresh must not discover unrelated destination files");
    await fixture.Vm.SaveSettingsAsync();
    AssertNoSavedSources(fixture.Core);
}

static async Task SettingsContainNoSources()
{
    using var fixture = await Fixture.CreateAsync(seedSession: false);
    await fixture.Vm.ImportAsync([fixture.Dropped, fixture.NewDirectory]);
    await fixture.Vm.SaveSettingsAsync();
    NoError(fixture.Vm);
    AssertNoSavedSources(fixture.Core);
    Equal("preserve-unrelated-setting", fixture.Core.Settings["test_extension"]!.GetValue<string>(), "Source removal must preserve unrelated settings");
}

static Task DesktopPlacementFitsScreen()
{
    var secondary = new DesktopWindowPlacement(-1720, 80, 900, 700, false);
    Equal(secondary, secondary.FitToWorkArea(-1920, 0, 1920, 1040)!, "An on-screen window should retain its placement on a negative-coordinate display");

    var oversized = new DesktopWindowPlacement(int.MaxValue, int.MinValue, 2400, 1400, true);
    Equal(new DesktopWindowPlacement(0, 40, 1920, 1040, true), oversized.FitToWorkArea(0, 40, 1920, 1040)!,
        "An oversized maximized window should keep its maximize state and fit the available work area");

    var offScreen = new DesktopWindowPlacement(3600, 1700, 800, 600, false);
    Equal(new DesktopWindowPlacement(900, 350, 800, 600, false), offScreen.FitToWorkArea(100, 50, 1600, 900)!,
        "Right and bottom edges should move onto the screen without shrinking an already fitting window");
    Equal(new DesktopWindowPlacement(100, 50, 800, 600, false),
        (offScreen with { X = -2000, Y = -2000 }).FitToWorkArea(100, 50, 1600, 900)!,
        "Left and top edges should stay inside the screen work area");
    Check((offScreen with { Width = 299 }).FitToWorkArea(0, 0, 1920, 1040) is null &&
          (offScreen with { Height = 239 }).FitToWorkArea(0, 0, 1920, 1040) is null &&
          offScreen.FitToWorkArea(0, 0, 0, 1040) is null,
        "An invalid saved size or work area should leave the startup placement alone");
    return Task.CompletedTask;
}

static async Task StartupUpdatesRespectPreferences()
{
    int checks = 0;
    Task<JsonElement> Available()
    {
        checks++;
        return Task.FromResult(JsonSerializer.SerializeToElement(new { available = true, latest_version = "v2.5.0" }));
    }

    var disabled = await StartupUpdateNotice.CheckAsync(false, Available);
    Equal(0, checks, "Startup should make no update request with the preference disabled");
    Check(StartupUpdateNotice.VersionToShow(disabled, "") is null, "A disabled update check should not display a notice");

    var release = await StartupUpdateNotice.CheckAsync(true, Available);
    Equal(1, checks, "Startup should check exactly once with the preference enabled");
    Check(StartupUpdateNotice.VersionToShow(release, "2.5.0") is null &&
          StartupUpdateNotice.VersionToShow(release, " V2.5.0 ") is null,
        "The ignored release should match with or without a version prefix");
    Equal("v2.5.0", StartupUpdateNotice.VersionToShow(release, "v2.4.9")!, "A newer release than the ignored one should be displayed");

    var current = JsonSerializer.SerializeToElement(new { available = false, latest_version = "v2.5.0" });
    var missingVersion = JsonSerializer.SerializeToElement(new { available = true });
    Check(StartupUpdateNotice.VersionToShow(current, "") is null &&
          StartupUpdateNotice.VersionToShow(missingVersion, "") is null,
        "The notice requires an available release with a version from the core");

    var offline = await StartupUpdateNotice.CheckAsync(true,
        () => Task.FromException<JsonElement>(new HttpRequestException("Offline fixture")));
    Check(StartupUpdateNotice.VersionToShow(offline, "v2.4.9") is null, "An offline update check should let startup continue without a notice");
}

static async Task ManualUpdatesClearOldResults()
{
    var vm = new MainViewModel();
    const string page = "https://github.com/SnowBall-Bqiu/music-tag/releases/tag/v2.1.0";
    vm.Core.Handlers["check_update"] = _ => Task.FromResult<object>(new
    {
        latest_version = "v2.1.0", message = "New release", url = page, source = "github_releases_latest"
    });
    await vm.CheckUpdateAsync();
    NoError(vm);
    Equal(page, vm.UpdateUrl, "Confirmed release URL");
    Check(vm.UpdateMessage.Contains("v2.1.0") && vm.UpdateMessage.Contains("GitHub"), "Missing version or page source");
    vm.Core.Handlers["check_update"] = _ => Task.FromException<object>(new CoreException("update", "Offline fixture"));
    await vm.CheckUpdateAsync();
    Check(vm.HasError && vm.UpdateUrl.Length == 0 && vm.UpdateMessage.Length == 0, "A failed check retained a stale release link");
}

static Task OtherCoverSource()
{
    SearchResult[] candidates = [
        new() { Provider = "musicbrainz", CoverUrl = "first" },
        new() { Provider = "musicbrainz", CoverUrl = "second" },
        new() { Provider = "itunes", CoverUrl = null },
        new() { Provider = "itunes", CoverUrl = "first" },
        new() { Provider = "kuwo", CoverUrl = "third" }
    ];
    Check(ReferenceEquals(candidates[4], SearchResult.OtherCoverSource(candidates, 0)), "Skipped an alternative source or used the same image");
    Check(ReferenceEquals(candidates[0], SearchResult.OtherCoverSource(candidates, 4)), "Cannot wrap to the first source");
    Check(SearchResult.OtherCoverSource(candidates[..2], 0) is null && SearchResult.OtherCoverSource(candidates, -1) is null
        && SearchResult.OtherCoverSource([], 0) is null, "Cannot retry without a different source and active selection");
    Equal("first", candidates[0].CoverUrl!, "Selecting an alternative overwrote the original");
    return Task.CompletedTask;
}

static Task OriginalSourcePages()
{
    const string store = "https://music.apple.com/us/album/example/123?i=456&uo=4";
    foreach (var (provider, url) in new[]
    {
        ("itunes", store),
        ("itunes", "https://itunes.apple.com/jp/album/%E4%BE%8B/id123?mt=1"),
        ("musicbrainz", "https://musicbrainz.org/recording/11111111-2222-4333-8444-555555555555"),
        ("netease", "https://music.163.com/song?id=42"),
        ("qq", "https://y.qq.com/n/ryqq/songDetail/Track123"),
        ("kugou", "https://www.kugou.com/song/#hash=00112233445566778899aabbccddeeff"),
        ("kugou", "https://www.kugou.com/yy/album/single/123.html"),
        ("kuwo", "https://www.kuwo.cn/play_detail/123"),
        ("lastfm", "https://www.last.fm/music/Artist+One/_/Fixture+Song"),
        ("vgmdb", "https://vgmdb.net/album/42")
    })
        Equal(url, SourceAttribution.Link(provider, url)?.OriginalString ?? "", "Original metadata link changed");

    var credential = new UriBuilder(store) { UserName = "fixture" };
    foreach (var (provider, url) in new[]
    {
        ("unknown", store), ("qq", store), ("itunes", credential.Uri.AbsoluteUri),
        ("itunes", "http://music.apple.com/us/album/example/123"),
        ("itunes", "https://music.apple.com.external.invalid/us/album/example/123"),
        ("itunes", "https://music.apple.com:444/us/album/example/123"),
        ("itunes", "https://music.apple.com/us/album/example/123?redirect=x"),
        ("itunes", "https://music.apple.com/us/album/%2e%2e/123"),
        ("itunes", "https://music.apple.com/us/album/title%2fpart/123"),
        ("musicbrainz", "https://coverartarchive.org/release/11111111-2222-4333-8444-555555555555/front"),
        ("netease", "https://music.163.com/song/media/outer/url?id=42"),
        ("qq", "https://y.qq.com/n/ryqq/songDetail/item.mp3"),
        ("qq", "https://y.gtimg.cn/music/photo_new/example.jpg"),
        ("kugou", "file:///tmp/test.html"),
        ("kuwo", "https://www.kuwo.cn/play_detail/1#redirect"),
        ("lastfm", "https://www.last.fm/music/Artist/_/test%2Emp3"),
        ("lastfm", "https://www.last.fm/music/Artist/+images"),
        ("vgmdb", "https://vgmdb.net/album/42/download")
    })
        Check(SourceAttribution.Link(provider, url) is null, $"Unexpected {provider} source page");

    var candidate = new SearchResult { Provider = "lastfm", Title = "Fixture", Url = "https://www.last.fm/music/Artist/_/Fixture" };
    const string credit = "Music data provided by Last.fm.";
    Check(candidate.Subtitle.Contains(credit) && new BatchMatch { Candidate = candidate }.MatchInfo.Contains(credit),
        "Last.fm credit missing from search or matching");
    var encoded = JsonSerializer.SerializeToElement(candidate);
    Check(!encoded.TryGetProperty(nameof(SearchResult.SourcePage), out _) && !encoded.GetRawText().Contains(credit),
        "UI-only links or credits were added to the candidate protocol");
    return Task.CompletedTask;
}

static async Task AppliedOnlineCredits()
{
    using var f = await Fixture.CreateAsync();
    await f.Vm.SelectAsync([f.Vm.Files.First()]);
    var candidate = new SearchResult
    {
        Provider = "itunes", Id = "42", Title = "Fixture",
        Url = "https://music.apple.com/us/album/example/123?i=42&uo=4"
    };
    var options = new OnlineApplicationOptions();
    foreach (var option in options.Fields) option.Enabled = option.Key is "GENRE" or "COVER";
    options.Field("GENRE").Overwrite = true;
    options.Field("COVER").WriteMode = "file";
    f.Vm.SearchResults.Add(new SearchResult { Provider = "qq", Id = "Other", Url = "https://y.qq.com/n/ryqq/songDetail/Other" });
    var preview = new OnlinePreviewResponse
    {
        Updates = new() { ["TITLE"] = ["Skipped title"], ["GENRE"] = ["Fixture genre"] },
        Exports = [new OnlineExport { Field = "COVER", Picture = new Picture { Data = [1] } }],
        FieldSources = new()
        {
            ["TITLE"] = JsonSerializer.SerializeToElement(new { provider = "lastfm", id = "ignored" }),
            ["GENRE"] = JsonSerializer.SerializeToElement(new { provider = "itunes", id = "42" }),
            ["COVER"] = JsonSerializer.SerializeToElement(new { provider = "qq", id = "CoverTrack" })
        }
    };
    f.Core.Handlers["online_preview"] = _ => Task.FromResult<object>(preview);
    IReadOnlyList<SourceAttribution.AppliedField> credits = [];
    await f.Vm.ApplySearchAsync(candidate, options, true, fields => credits = fields);
    NoError(f.Vm);
    Equal(2, credits.Count, "Skipped fields must not receive credit");
    var tag = credits.Single(row => row.Key == "GENRE");
    var export = credits.Single(row => row.Key == "COVER");
    Check(tag.Provider == "itunes" && tag.Page?.OriginalString == candidate.Url, "Apple store page lost");
    Check(export.Provider == "qq" && export.Page is null && export.Destination != tag.Destination,
        "File-only cover inherited the selected provider, a mismatched ID, or the tag action");
    Equal(1, f.Vm.PendingExportCount, "The source display altered the export plan");
    Equal("Fixture genre", f.Vm.Fields.Single(field => field.Key == "GENRE").Value, "Credit text leaked into the tag");
    Check(!f.Vm.OperationDetails.Any(line => line.Contains("Last.fm")), "Skipped source attributed");
    preview.Cancelled = true;
    bool reported = false;
    await f.Vm.ApplySearchAsync(candidate, options, true, _ => reported = true);
    Check(!reported, "Cancelled preview presented applied fields");
}

static async Task DesktopPreferencesRoundtrip()
{
    var initial = new MainViewModel();
    await initial.InitializeAsync();
    NoError(initial);
    Check(initial.WindowPlacement is null && !initial.CheckUpdatesOnStartup, "Fresh settings should use the default startup behavior");

    var placement = new DesktopWindowPlacement(-1120, 54, 1100, 720, true);
    initial.WindowPlacement = placement;
    initial.CheckUpdatesOnStartup = true;
    initial.IgnoredUpdateVersion = "v2.4.9";
    initial.RenamePattern = "{track:02}. {title}";
    initial.RenameSidecars = false;
    initial.RenameNumberConflicts = true;
    initial.FilenameTagsPattern = @"^(\d+) - (.+)$";
    initial.FilenameTagsRegex = true;
    initial.FilenameTagsGroups = "1=TRACKNUMBER\n2=TITLE";
    initial.FilterField = "composer";
    initial.Filter = "live session";
    await initial.SaveSettingsAsync();
    NoError(initial);

    var saved = initial.Core.Calls.Single(call => call.Command == "settings_save").Args.GetProperty("settings");
    var reopened = new MainViewModel();
    reopened.Core.Settings = JsonNode.Parse(saved.GetRawText())!.AsObject();
    await reopened.InitializeAsync();
    NoError(reopened);

    Equal(placement, reopened.WindowPlacement!, "Restored placement should preserve the normal rectangle and maximize state");
    Check(reopened.CheckUpdatesOnStartup, "The startup update preference should survive reopening");
    Equal(initial.IgnoredUpdateVersion, reopened.IgnoredUpdateVersion, "Ignored update version should survive reopening");
    Equal(initial.RenamePattern, reopened.RenamePattern, "Rename pattern should survive reopening");
    Check(!reopened.RenameSidecars && reopened.RenameNumberConflicts, "Rename options should survive reopening");
    Equal(initial.FilenameTagsPattern, reopened.FilenameTagsPattern, "Filename tag extraction pattern should survive reopening");
    Check(reopened.FilenameTagsRegex, "Filename regex mode should survive reopening");
    Equal(initial.FilenameTagsGroups, reopened.FilenameTagsGroups, "Filename regex group mapping should survive reopening");
    Equal(initial.FilterField, reopened.FilterField, "The filter field should survive reopening");
    Equal(initial.Filter, reopened.Filter, "The filter query should survive reopening");
}

static void AssertNoSavedSources(CoreClient core)
{
    CoreCall[] saves = core.Calls.Where(c => c.Command == "settings_save").ToArray();
    Check(saves.Length > 0, "The test must inspect a real settings_save request");
    foreach (CoreCall call in saves)
    {
        var settings = call.Args.GetProperty("settings");
        Check(!settings.TryGetProperty("workspaces", out _) && !settings.TryGetProperty("excluded_paths", out _), "settings_save must not persist removed source-management data");
    }
}

static CoreCall[] Scans(CoreClient core) => core.Calls.Where(c => c.Command == "scan").ToArray();
static string[] Paths(MainViewModel vm) => vm.Files.Select(f => f.Path).ToArray();
static string Extended(string path) => path.StartsWith(@"\\", StringComparison.Ordinal) ? @"\\?\UNC\" + path[2..] : @"\\?\" + path;
static string Key(string path) => Path.TrimEndingDirectorySeparator(path.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase) ? @"\\" + path[8..] : path.StartsWith(@"\\?\", StringComparison.Ordinal) ? path[4..] : path).ToUpperInvariant();
static void NoError(MainViewModel vm) => Check(!vm.HasError, "Production view model swallowed an error: " + vm.Error);
static void Check(bool condition, string message) { if (!condition) throw new InvalidOperationException(message); }
static void Equal<T>(T expected, T actual, string message) where T : notnull => Check(EqualityComparer<T>.Default.Equals(expected, actual), $"{message}. Expected {expected}, got {actual}.");
static void SameSet(IEnumerable<string> expected, IEnumerable<string> actual, string message)
{
    string[] left = expected.ToArray(), right = actual.ToArray();
    Check(left.Length == right.Length && left.ToHashSet(StringComparer.OrdinalIgnoreCase).SetEquals(right), message + Environment.NewLine + "Expected: " + string.Join(" | ", left) + Environment.NewLine + "Actual: " + string.Join(" | ", right));
}

sealed class Fixture : IDisposable
{
    private readonly string _root = Directory.CreateTempSubdirectory("MusicTag.ImportRegression-").FullName;
    public MainViewModel Vm { get; } = new();
    public CoreClient Core => Vm.Core;
    public string OldDirectory => P("OldMusic");
    public string OldTop => P("OldMusic", "old.mp3");
    public string OldNested => P("OldMusic", "album", "nested.flac");
    public string LegacyLinked => P("Legacy", "linked.wav");
    public string LegacyFile => P("Legacy", "old.ogg");
    public string Dropped => P("Drop", "single.flac");
    public string NewDirectory => P("NewMusic");
    public string NewTop => P("NewMusic", "new.mp3");
    public string NewNested => P("NewMusic", "album", "nested-new.flac");
    public string DisabledDirectory => P("DisabledMusic");
    public string Unrelated => P("Unrelated", "must-not-scan.mp3");
    public string OrganizedDirectory => P("Organized");
    public string P(params string[] segments) => Path.Combine([_root, .. segments]);

    public static async Task<Fixture> CreateAsync(bool seedSession = true)
    {
        var fixture = new Fixture();
        try
        {
            foreach (string directory in new[] { fixture.OldDirectory, fixture.P("OldMusic", "album"), fixture.P("Legacy"), fixture.P("Drop"), fixture.NewDirectory, fixture.P("NewMusic", "album"), fixture.DisabledDirectory, fixture.P("Unrelated"), fixture.OrganizedDirectory }) Directory.CreateDirectory(directory);
            foreach (string path in new[] { fixture.OldTop, fixture.OldNested, fixture.LegacyLinked, fixture.LegacyFile, fixture.Dropped, fixture.NewTop, fixture.NewNested, fixture.Unrelated, fixture.P("DisabledMusic", "disabled.mp3") }) fixture.Core.Catalog.Add(MakeAudio(path));
            // Raw JSON verifies old installations cannot restore source lists.
            fixture.Core.Settings = new JsonObject
            {
                ["recursive"] = true,
                ["test_extension"] = "preserve-unrelated-setting",
                ["excluded_paths"] = JsonSerializer.SerializeToNode(new[] { fixture.Dropped }),
                ["workspaces"] = JsonSerializer.SerializeToNode(new object[]
                {
                    new { path = fixture.OldDirectory, kind = "directory", recursive = true, files = new[] { fixture.LegacyLinked } },
                    new { path = "(Any files)", files = new[] { fixture.LegacyFile } },
                    fixture.NewDirectory
                })
            };
            await fixture.Vm.InitializeAsync();
            if (fixture.Vm.HasError) throw new InvalidOperationException("Startup failed: " + fixture.Vm.Error);
            if (fixture.Vm.Files.Count != 0 || fixture.Core.Calls.Any(c => c.Command is "scan" or "read")) throw new InvalidOperationException("Startup must ignore legacy source settings and open an empty session");
            if (seedSession)
            {
                await fixture.Vm.ImportAsync([fixture.OldTop, fixture.OldNested, fixture.LegacyLinked, fixture.LegacyFile]);
                if (fixture.Vm.HasError || fixture.Vm.Files.Count != 4) throw new InvalidOperationException("Explicit fixture import must load exactly four session files: " + fixture.Vm.Error);
                fixture.Core.Calls.Clear();
            }
            return fixture;
        }
        catch { fixture.Dispose(); throw; }
    }

    public AudioFile Audio(string path) => Core.Catalog.Single(f => CoreClient.SamePath(f.Path, path));
    public static AudioFile MakeAudio(string path) => new() { Path = path, Format = "flac", DurationMs = 180000, Tags = new() { ["TITLE"] = [Path.GetFileNameWithoutExtension(path)], ["ARTIST"] = ["Fixture artist"] } };
    public async Task MakeDirtyAsync()
    {
        await Vm.SelectAsync(Vm.Files.Where(f => CoreClient.SamePath(f.Path, OldTop)));
        Vm.Fields.Single(f => f.Key == "TITLE").Value = "UNSAVED title";
        Vm.Lyrics = "[00:01.00]UNSAVED; lyrics";
        Vm.Pictures.Add(new Picture { Description = "UNSAVED picture", Data = [1, 2, 3] });
        Vm.UpdateCoverMetadata(Vm.Pictures[0], 4, "UNSAVED picture");
        AssertDirty();
    }
    public void AssertDirty()
    {
        if (!Vm.IsDirty || Vm.Fields.Single(f => f.Key == "TITLE").Value != "UNSAVED title" || Vm.Lyrics != "[00:01.00]UNSAVED; lyrics" || Vm.Pictures.Single().Description != "UNSAVED picture" || Vm.Selection.Count != 1 || !CoreClient.SamePath(Vm.Selection[0].Path, OldTop))
            throw new InvalidOperationException("Incremental import changed the selected file or discarded unsaved title, lyrics, or artwork");
    }
    public void Dispose()
    {
        // This harness creates only its own unique empty directory tree. Audio,
        // settings, and metadata are all in memory; never touch testfile/ or user music.
        string expectedParent = Path.TrimEndingDirectorySeparator(Path.GetTempPath());
        if (Path.GetDirectoryName(_root) != expectedParent || !Path.GetFileName(_root).StartsWith("MusicTag.ImportRegression-", StringComparison.Ordinal))
            throw new InvalidOperationException("Refusing cleanup outside the test-owned temporary directory");
        if (Directory.Exists(_root)) Directory.Delete(_root, recursive: true);
    }
}
