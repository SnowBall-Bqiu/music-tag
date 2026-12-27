using System.Text.Json;
using MusicTag.WinUI;

internal static class ConfirmedFixRegression
{
    public static (string Name, Func<Task> Run)[] Cases =>
    [
        ("failed rename preview cannot apply a previous batch", FailedRename),
        ("selection and rename pattern changes invalidate reviewed paths", ChangedRenameContext),
        ("failed and invalid tag previews discard previous transformations", FailedTags),
        ("late preview replies cannot revive invalidated actions", LatePreview),
        ("valid tag and filename previews still reach the core", ValidPreviews),
        ("organize applies only the reviewed destination and sidecar policy", OrganizePolicy),
        ("source composition preserves fill-empty fields and artwork until save", SourceFillPolicy),
        ("manual source-composition edits override only their own fill guards", SourceManualEdit),
        ("overwrite composition does not inherit earlier fill guards", SourceOverwrite),
        ("source composition keeps both-mode exports following editor content", SourceFollowingExports)
    ];

    private static Task<object> Reply(object result) => Task.FromResult(result);
    private static void Check(bool value, string message) { if (!value) throw new InvalidOperationException(message); }
    private static void NoError(Fixture f) => Check(!f.Vm.HasError, f.Vm.Error);
    private static Task Select(Fixture f, string path) => f.Vm.SelectAsync(f.Vm.Files.Where(item => CoreClient.SamePath(item.Path, path)).ToArray());
    private static object Success(string path) => new { succeeded = new[] { new { path, warnings = Array.Empty<string>() } }, failed = Array.Empty<object>(), uncertain = Array.Empty<object>(), cancelled = false };
    private static List<RenameItem> Rename(Fixture f, string path) => [new() { From = path, To = f.P("renamed.flac"), SourceVersion = "fixture", PlanId = "fixture-plan" }];
    private static List<TagChangePreview> Tags(string path) => [new() { Path = path, SourceVersion = "fixture", Updates = new() { ["TITLE"] = ["preview title"] } }];
    private static Task TagPreview(Fixture f) => f.Vm.PreviewTagTransformAsync(["TITLE"], "replace", "old", "new", false);
    private static void NoWrite(Fixture f) => Check(!f.Core.Calls.Any(c => c.Command is "rename_apply" or "tags_apply" or "organize_apply"), "Invalid preview reached a modifying core command");

    private static async Task FailedRename()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        f.Core.Handlers["rename_preview"] = _ => Reply(Rename(f, f.OldTop));
        await f.Vm.PreviewRenameAsync(); NoError(f);
        f.Core.Handlers["rename_preview"] = _ => throw new InvalidOperationException("invalid new pattern");
        await f.Vm.PreviewRenameAsync();
        Check(f.Vm.HasError && f.Vm.RenameItems.Count == 0, "A failed preview must remove the previous batch");
        await f.Vm.ApplyRenameAsync(); NoWrite(f);
    }

    private static async Task ChangedRenameContext()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        f.Core.Handlers["rename_preview"] = call => Reply(Rename(f, call.Paths.Single()));
        await f.Vm.PreviewRenameAsync();
        await Select(f, f.OldNested);
        await f.Vm.ApplyRenameAsync(); NoWrite(f);
        await f.Vm.PreviewRenameAsync(); NoError(f);
        f.Vm.RenamePattern = "{album} - {title}";
        await f.Vm.ApplyRenameAsync(); NoWrite(f);
    }

    private static async Task FailedTags()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        f.Core.Handlers["tags_transform_preview"] = _ => Reply(Tags(f.OldTop));
        await TagPreview(f); NoError(f);
        await f.Vm.PreviewTagTransformAsync([], "replace", "x", "y", false);
        Check(f.Vm.HasError && f.Vm.TagPreviews.Count == 0, "Validation failure retained old rules");
        await f.Vm.ApplyTagPreviewsAsync(); NoWrite(f);
        await TagPreview(f); NoError(f);
        f.Core.Handlers["filename_tags_preview"] = _ => throw new InvalidOperationException("invalid regex");
        await f.Vm.PreviewFilenameTagsAsync("[", true, []);
        await f.Vm.ApplyTagPreviewsAsync(); NoWrite(f);
        Check(f.Vm.TagPreviews.Count == 0, "Related tag tools must share invalidation");
    }

    private static async Task LatePreview()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        var entered = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        var release = new TaskCompletionSource<object>(TaskCreationOptions.RunContinuationsAsynchronously);
        f.Core.Handlers["tags_transform_preview"] = _ => { entered.SetResult(); return release.Task; };
        Task pending = TagPreview(f);
        await entered.Task.WaitAsync(TimeSpan.FromSeconds(5));
        f.Vm.InvalidateTagPreviews();
        release.SetResult(Tags(f.OldTop));
        await pending.WaitAsync(TimeSpan.FromSeconds(5));
        Check(f.Vm.TagPreviews.Count == 0, "An invalidated in-flight result reappeared");
        await f.Vm.ApplyTagPreviewsAsync(); NoWrite(f);
    }

    private static async Task ValidPreviews()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        f.Core.Handlers["tags_redecode_preview"] = _ => Reply(Tags(f.OldTop));
        f.Core.Handlers["tags_apply"] = _ => Reply(Success(f.OldTop));
        await f.Vm.PreviewTagRedecodeAsync(["TITLE"], "latin1", "utf-8");
        await f.Vm.ApplyTagPreviewsAsync(); NoError(f);
        Check(f.Core.Calls.Count(c => c.Command == "tags_apply") == 1, "Valid tags did not apply");
        f.Core.Handlers["filename_transform_preview"] = _ => Reply(Rename(f, f.OldTop));
        // A failed write still proves the reviewed paths reached the command; it
        // avoids inventing physical rename behavior in this call-layer harness.
        f.Core.Handlers["rename_apply"] = _ => Reply(new { failed = new[] { new { path = f.OldTop, code = "busy", message = "fixture busy" } } });
        await f.Vm.PreviewFilenameTransformAsync("lowercase"); NoError(f);
        await f.Vm.ApplyRenameAsync();
        Check(f.Core.Calls.Count(c => c.Command == "rename_apply") == 1, "Valid filename transform did not apply");
    }

    private static async Task OrganizePolicy()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        f.Core.Handlers["organize_preview"] = _ => Reply(Rename(f, f.OldTop));
        await f.Vm.PreviewOrganizeAsync(f.OrganizedDirectory, "{title}", true); NoError(f);
        await f.Vm.ApplyOrganizeAsync(f.OrganizedDirectory, false); NoWrite(f);
        await f.Vm.ApplyOrganizeAsync(f.P("different"), true); NoWrite(f);
        f.Vm.InvalidateOrganizePreview();
        await f.Vm.ApplyOrganizeAsync(f.OrganizedDirectory, true); NoWrite(f);
    }

    private static async Task Compose(Fixture f, string mode)
    {
        f.Core.Handlers["source_merge_preview"] = _ => Reply(new SourceMergeResponse
        {
            Updates = new() { ["GENRE"] = ["Jazz"], ["COMMENT"] = ["unselected"], ["LYRICS"] = ["[00:01.00]merged lyrics"] },
            Pictures = [new() { Data = [1, 2, 3], MimeType = "image/png" }]
        });
        await f.Vm.PreviewSourceMergeAsync("fixture", mode, null, true, true); NoError(f);
        f.Vm.SourceMergeRows.Single(row => row.Key == "COMMENT").Selected = false;
        await f.Vm.ApplySourceMergeAsync(); NoError(f);
    }

    private static async Task<JsonElement> CaptureSave(Fixture f)
    {
        f.Core.Handlers["save"] = _ => Reply(Success(f.OldTop));
        await f.Vm.SaveAsync(); NoError(f);
        return f.Core.Calls.Last(call => call.Command == "save").Args;
    }
    private static string[] Guards(JsonElement args) => args.GetProperty("fill_empty_fields").Deserialize<string[]>()!;

    private static async Task SourceFillPolicy()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop); await Compose(f, "fill_empty");
        // Disk state changes after the preview. The request must retain guards so
        // the Rust core can protect these fresh values under its file lock.
        f.Audio(f.OldTop).Tags["GENRE"] = ["external edit"];
        f.Audio(f.OldTop).Pictures = [new() { Data = [9] }];
        var args = await CaptureSave(f);
        Check(Guards(args).ToHashSet().SetEquals(["GENRE", "LYRICS"]), "Selected source fields lost their fill guards");
        Check(args.GetProperty("fill_empty_cover").GetBoolean(), "Source artwork lost its fill guard");
        Check(!args.GetProperty("updates").TryGetProperty("COMMENT", out _), "An unchecked row became writable");
        Check(!args.TryGetProperty("online_exports", out _), "Composition changed the normal sidecar-save policy");
    }

    private static async Task SourceManualEdit()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop); await Compose(f, "fill_empty");
        f.Vm.Fields.Single(field => field.Key == "GENRE").Value = "manual genre";
        f.Vm.UpdateCoverMetadata(f.Vm.Pictures[0], 4, "manual cover");
        var args = await CaptureSave(f);
        Check(Guards(args).SequenceEqual(["LYRICS"]), "Manual edit cleared unrelated fill guards or retained its own");
        Check(!args.GetProperty("fill_empty_cover").GetBoolean(), "Explicit cover edit must override fill-only mode");
    }

    private static async Task SourceOverwrite()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop); await Compose(f, "fill_empty"); await Compose(f, "overwrite");
        var args = await CaptureSave(f);
        Check(Guards(args).Length == 0 && !args.GetProperty("fill_empty_cover").GetBoolean(), "Overwrite retained old fill guards");
    }

    private static async Task SourceFollowingExports()
    {
        using var f = await Fixture.CreateAsync();
        await Select(f, f.OldTop);
        var options = new OnlineApplicationOptions();
        foreach (var field in options.Fields) field.Enabled = field.Key is "LYRICS" or "COVER";
        foreach (var field in options.Fields.Where(field => field.Enabled)) { field.WriteMode = "both"; field.Overwrite = true; }
        f.Core.Handlers["online_preview"] = _ => Reply(new OnlinePreviewResponse
        {
            Updates = new() { ["LYRICS"] = ["old online lyrics"] }, Pictures = [new() { Data = [7] }],
            Exports = [new() { Field = "LYRICS", Text = "old online lyrics" }, new() { Field = "COVER", Picture = new() { Data = [7] } }]
        });
        await f.Vm.ApplySearchAsync(new() { Provider = "netease", Id = "fixture", Title = "fixture" }, options); NoError(f);
        await Compose(f, "overwrite");
        var args = await CaptureSave(f);
        var exports = args.GetProperty("online_exports").EnumerateArray().ToArray();
        Check(exports.Single(e => e.GetProperty("field").GetString() == "LYRICS").GetProperty("text").GetString() == "[00:01.00]merged lyrics", "Lyrics export no longer follows source composition");
        Check(exports.Single(e => e.GetProperty("field").GetString() == "COVER").GetProperty("picture").GetProperty("data").GetBytesFromBase64().Length == 3, "Cover export no longer follows source composition");
    }
}
