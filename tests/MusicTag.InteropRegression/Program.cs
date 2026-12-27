// Runs the actual WinUI model and CoreClient against an extracted core / native pair.
// Only XAML rendering is stubbed. Use scripts/test-interop.ps1 in an isolated apphost.
using System.Buffers.Binary;
using System.Diagnostics;
using System.IO.Compression;
using System.Text;
using System.Text.Json;
using MusicTag.WinUI;

string root = Path.TrimEndingDirectorySeparator(AppContext.BaseDirectory);
if (!OperatingSystem.IsWindows() || Environment.ProcessPath is null ||
    !string.Equals(Path.GetDirectoryName(Environment.ProcessPath), root, StringComparison.OrdinalIgnoreCase)
    || !File.Exists(Path.Combine(root, ".riffden-interop-test"))
    || Directory.EnumerateFiles(root, "MusicTag.db*").Any() || File.Exists(Path.Combine(root, "MusicTag.settings.json"))
    || !string.IsNullOrEmpty(Environment.GetEnvironmentVariable("MUSIC_TAG_NATIVE_PATH")))
    throw new InvalidOperationException("Run the dedicated test apphost from a fresh test directory.");
Environment.SetEnvironmentVariable("RIFFDEN_CREDENTIAL_DIR", Path.Combine(Path.GetDirectoryName(root)!, "credentials"));
var vm = new MainViewModel();
var core = vm.Core;
var scratch = Directory.CreateDirectory(Path.Combine(root, "中文 空格")).FullName;
int passed = 0;
void Require(bool ok, string message)
{
    if (!ok) throw new InvalidOperationException(message + " | " + vm.Status + " | " + vm.Error);
}
void Stage(string stage)
{
    Require(!vm.HasError && vm.IsIdle, stage);
    passed++;
    Console.WriteLine("PASS " + stage);
}
Task<AudioFile> Read(string path) => core.ExecuteAsync<AudioFile>("read", new { path });
AudioSummary Row(string path) => vm.Files.Single(i => i.Path.Equals(path, StringComparison.OrdinalIgnoreCase));
Task Select(params string[] paths) => vm.SelectAsync(paths.Select(Row).ToArray());
TagField Field(string name) => vm.Fields.Single(f => f.Key == name);
static string Wav(string directory, string stem, int seconds = 1)
{
    string path = Path.Combine(directory, stem + ".wav");
    using var file = new BinaryWriter(new FileStream(path, FileMode.CreateNew), Encoding.ASCII);
    int size = 16000 * seconds;
    file.Write("RIFF"u8); file.Write(36 + size); file.Write("WAVEfmt "u8);
    file.Write(16); file.Write((short)1); file.Write((short)1); file.Write(8000); file.Write(16000);
    file.Write((short)2); file.Write((short)16); file.Write("data"u8); file.Write(size); file.Write(new byte[size]);
    return path;
}
static OnlineApplicationOptions Policy(params string[] enabled)
{
    var options = new OnlineApplicationOptions();
    foreach (var field in options.Fields)
    {
        field.Enabled = enabled.Contains(field.Key);
        field.Overwrite = true;
    }
    return options;
}
var track = Wav(scratch, "review");
var first = Wav(scratch, "sidecar");
var second = Wav(scratch, "sidecar 2");
var vocal = Wav(scratch, "vocal");
var instrumental = Wav(scratch, "solo (伴奏)");
var replacement = Wav(scratch, "old");
await vm.InitializeAsync();
Require(string.Equals(vm.DataDirectory, root, StringComparison.OrdinalIgnoreCase) && vm.AudioExtensions.Length == 19, "Wrong core directory or formats");
await vm.ImportAsync([scratch], true);
Require(vm.Files.Count == 6, "Scan");
Stage("apphost isolation and scan");

vm.FilenameTagsExpression = @"^([^-]+) - (.+)$";
vm.FilenameTagsTemplate = "{album} - {title}";
vm.FilenameCustomPattern = "{track} {title}";
vm.FilenameWorkspace = "regex";
vm.FilenameTagsRegex = true;
vm.FilenameTagsPattern = vm.FilenameTagsExpression;
vm.SearchApplicationOptions.CombineSources = true;
vm.SaveSidecarLyrics = true;
await vm.SaveSettingsAsync();
Require(!vm.HasError, "Save preferences");
var fresh = new MainViewModel();
await fresh.InitializeAsync();
Require(!fresh.HasError && fresh.FilenameTagsTemplate == vm.FilenameTagsTemplate &&
    fresh.FilenameTagsExpression == vm.FilenameTagsExpression && fresh.FilenameWorkspace == vm.FilenameWorkspace &&
    fresh.FilenameCustomPattern == vm.FilenameCustomPattern && fresh.SearchApplicationOptions.CombineSources &&
    fresh.SaveSidecarLyrics, "Reopen settings " + fresh.Error);
await core.ExecuteAsync("settings_save", new { settings = new { online_search_limit = 17 } });
vm.KeepModifiedTime = true;
await vm.SaveSettingsAsync();
Require((await core.ExecuteAsync("settings_get")).GetProperty("online_search_limit").GetInt32() == 17, "Concurrent settings patch");
Stage("C14 S06 persistent workspaces and non-overlapping preference writes");

var sidecar = Path.ChangeExtension(first, "lrc");
await File.WriteAllTextAsync(sidecar, "local text");
await Select(first, second);
Field("TITLE").Value = "A; B";
Field("ARTIST").Value = @"A\;B; C";
Field("COMMENT").Value = "Keep;as text";
vm.Lyrics = "[00:01.00]line 1";
int prompts = 0;
vm.ConfirmSavePlan = text => { prompts++; return Task.FromResult(text.Contains(sidecar)); };
await vm.SaveAsync();
var written = await Read(first);
Require(prompts == 1 && vm.IsDirty && vm.HasPendingExports && vm.PendingExportCount == 1
    && written.Tags["TITLE"].SequenceEqual(["A; B"]) && written.Tags["COMMENT"].SequenceEqual(["Keep;as text"])
    && written.Tags["ARTIST"].SequenceEqual(["A;B", "C"]) && written.LyricsText.Contains("line 1")
    && await File.ReadAllTextAsync(sidecar) == "local text" && File.Exists(Path.ChangeExtension(second, "lrc")),
    "Literal values and protected automatic sidecar");
string prior = written.EditRevision!;
string sibling = (await Read(second)).EditRevision!;
File.Move(sidecar, sidecar + ".keep");
await vm.SaveAsync();
Require(!vm.IsDirty && !vm.HasPendingExports && prompts == 2 && (await File.ReadAllTextAsync(sidecar)).Contains("line 1")
    && (await Read(first)).EditRevision == prior && (await Read(second)).EditRevision == sibling,
    "Partial retry touched an already completed audio file");
vm.ConfirmSavePlan = _ => Task.FromResult(true);
vm.SaveSidecarLyrics = false;
await vm.SaveSettingsAsync();
Stage("F01 F10 U01 U03 two tracks, only one pending sidecar, revisions unchanged");

var candidate = new SearchResult { Provider = "itunes", Id = "offline", Title = "Approved title",
    Artists = ["Test artist"], Album = "Release", Lyrics = "[00:01.00]fixture text" };
var config = Policy("TITLE", "LYRICS");
var match = new BatchMatch { Path = track, Selected = true, Candidate = candidate };
vm.Matches.Add(match);
var session = await vm.PrepareMatchReviewAsync(match, config, false, true);
Require(session is not null && match.Reviewed is null && session.Prepared?.ReviewId is not null, "Preparing changed the match");
session!.CurrentLyrics = "[00:01.00]manual";
Require(vm.CommitMatchReview(session), "Initial confirm");
session.Close();
var frozen = match.Reviewed;
Require(frozen?.Updates["TITLE"].Single() == candidate.Title && frozen.FieldSources.Count > 0, "Missing review attribution");
var another = await vm.PrepareMatchReviewAsync(match, Policy("LYRICS"), false, true);
Require(another?.Prepared?.ReviewId is not null && another.Prepared.ReviewId != frozen!.ReviewId, "Changed policy not reflected");
another!.CurrentLyrics = "discard";
another.Close();
Require(ReferenceEquals(match.Reviewed, frozen) && match.ReviewedLyrics!.Contains("manual")
    && !(await Read(track)).Tags.ContainsKey("TITLE"), "Cancelling replaced an approved review or wrote to disk");
var applied = await vm.ApplyMatchesAsync(config);
var reviewed = await Read(track);
Require(applied?.GetProperty("succeeded").GetArrayLength() == 1 &&
    reviewed.Title == candidate.Title && reviewed.LyricsText.Contains("manual") && !match.Selected, "Exact reviewed data: " + applied);
Stage("U09 freeze, reopen under another policy, cancel, apply and reread");

await Select(vocal, instrumental);
var lyricsPolicy = Policy("LYRICS");
lyricsPolicy.Field("LYRICS").WriteMode = "both";
await vm.ApplySearchAsync(candidate, lyricsPolicy);
Require(vm.IsDirty && vm.HasPendingExports, "Instrumental excluded the whole selection");
await vm.SaveAsync();
Require(!vm.IsDirty && (await Read(vocal)).LyricsText.Contains("fixture text")
    && (await Read(instrumental)).LyricsText.Length == 0
    && File.Exists(Path.ChangeExtension(vocal, "lrc")) && !File.Exists(Path.ChangeExtension(instrumental, "lrc")),
    "Instrumental policy not enforced per target");
await Select(vocal);
await vm.ApplySearchAsync(candidate, lyricsPolicy);
vm.Lyrics = "";
vm.Lyrics = "[00:02.00]retyped";
Require(vm.HasPendingExports, "Retyping lost the pending output");
await vm.SaveAsync();
Require(!vm.IsDirty && (await Read(vocal)).LyricsText.Contains("retyped")
    && (await File.ReadAllTextAsync(Path.ChangeExtension(vocal, "lrc"))).Contains("retyped"), "Editor / sidecar diverged");
Stage("U10 U12 online stage, instrumentals, retyped lyrics");

await Select(replacement);
Field("TITLE").Value = "stale editor";
File.Move(replacement, replacement + ".original");
var swapped = Wav(scratch, "old", 2);
await vm.SaveAsync();
Require(vm.IsDirty && !(await Read(swapped)).Tags.ContainsKey("TITLE"), "Stale editor overwrote replacement");
await vm.SelectAsync([]);
await vm.RefreshAsync();
Stage("U08 stale editor refused after a path is reused");

// Generate uncompressed true-colour PNGs. No images or audio are downloaded.
static byte[] PictureBytes(int seed, int width)
{
    using var png = new MemoryStream();
    png.Write(new byte[] { 137, 80, 78, 71, 13, 10, 26, 10 });
    void Word(uint number)
    {
        Span<byte> buffer = stackalloc byte[4];
        BinaryPrimitives.WriteUInt32BigEndian(buffer, number);
        png.Write(buffer);
    }
    void Chunk(string name, byte[] bytes)
    {
        Word((uint)bytes.Length);
        byte[] type = Encoding.ASCII.GetBytes(name);
        png.Write(type); png.Write(bytes);
        uint crc = uint.MaxValue;
        foreach (byte b in type.Concat(bytes))
        {
            crc ^= b;
            for (int n = 0; n < 8; n++) crc = (crc >> 1) ^ ((crc & 1) != 0 ? 0xEDB88320u : 0u);
        }
        Word(~crc);
    }
    byte[] header = new byte[13];
    BinaryPrimitives.WriteInt32BigEndian(header, width);
    BinaryPrimitives.WriteInt32BigEndian(header.AsSpan(4), width);
    header[8] = 8; header[9] = 2;
    Chunk("IHDR", header);
    using var pixels = new MemoryStream();
    using (var z = new ZLibStream(pixels, CompressionLevel.NoCompression, true))
    {
        var row = new byte[width * 3];
        new Random(seed).NextBytes(row);
        for (int i = 0; i < width; i++) { z.WriteByte(0); z.Write(row); }
    }
    Chunk("IDAT", pixels.ToArray());
    Chunk("IEND", []);
    return png.ToArray();
}
var oneMiB = new Picture { Data = Enumerable.Range(0, 1 << 20).Select(x => (byte)x).ToArray() };
var request = JsonSerializer.SerializeToUtf8Bytes(new { command = "save", args = new { paths = new[] { "test.wav" }, pictures = new[] { oneMiB } }, compact_pictures = true }, CoreClient.JsonOptions);
Require(request.Length < 1_400_000, "Numeric arrays or indented payload returned");
var images = new[] { PictureBytes(1, 768), PictureBytes(2, 800), PictureBytes(3, 832) };
var imageFiles = Enumerable.Range(0, 3).Select(i => Path.Combine(scratch, $"picture {i}.png")).ToArray();
for (int i = 0; i < 3; i++) File.WriteAllBytes(imageFiles[i], images[i]);
var sw = Stopwatch.StartNew();
foreach (var (target, index) in new[] { (first, 0), (second, 1) })
{
    await Select(target);
    await vm.AddCoverAsync(imageFiles[index]);
    Require(vm.Pictures.Single().Data.SequenceEqual(images[index]), "Cover import changed bytes");
    await vm.SaveAsync();
    Require(!vm.IsDirty, "Initial picture save");
}
await Select(first, second);
await vm.AddCoverAsync(imageFiles[2]);
Require(vm.PictureMode == "append", "Wrong multi-file mode");
await vm.SaveAsync();
Require(!vm.IsDirty, "Append failed");
long writeMs = sw.ElapsedMilliseconds;
sw.Restart();
foreach (var (target, index) in new[] { (first, 0), (second, 1) })
{
    var pictures = (await Read(target)).Pictures;
    Require(pictures.Count == 2 && pictures.Any(p => p.Data.SequenceEqual(images[index]))
        && pictures.Any(p => p.Data.SequenceEqual(images[2])), "Large multi-picture round trip");
}
long readMs = sw.ElapsedMilliseconds;
int count = 0;
vm.ConfirmPictureRemoval = removed => { count = removed; return Task.FromResult(false); };
await Select(first, second);
vm.PictureModeIndex = 2;
await vm.AddCoverAsync(imageFiles[1]);
await vm.SaveAsync();
Require(count == 4 && vm.IsDirty && (await Read(second)).Pictures.Count == 2, "Cancelled replacement removed metadata");
vm.ConfirmPictureRemoval = _ => Task.FromResult(true);
await vm.SaveAsync();
Require(!vm.IsDirty && (await Read(first)).Pictures.Single().Data.SequenceEqual(images[1]), "Confirmed replacement failed");
Console.WriteLine($"one_mib_request={request.Length} image_bytes={images.Sum(p => p.Length) + images[2].Length} save_with_previews_ms={writeMs} reread_ms={readMs}");
Stage("D05 U02 compact pictures, append to distinct originals, cancel and confirm replacement");

// Validate what the XAML viewer hands to the OS, without hijacking or closing
// any existing user application. The actual shell viewer is machine-specific.
var viewer = Path.Combine(scratch, "view");
var originalCover = (await Read(first)).Pictures.Single();
string? handoff = null;
await ViewedCoverCache.OpenAsync(viewer, core, originalCover, path =>
{
    Require(Path.GetExtension(path) == ".png" && File.ReadAllBytes(path).SequenceEqual(images[1]),
        "Viewer received a thumbnail, changed bytes or wrong extension");
    handoff = path;
    return Task.FromResult(true);
});
Require(File.Exists(handoff), "Viewer's file removed too early");
foreach (bool throws in new[] { false, true })
{
    string? rejected = null;
    try
    {
        await ViewedCoverCache.OpenAsync(viewer, core, originalCover, path =>
        {
            rejected = path;
            if (throws) throw new IOException("simulated launch failure");
            return Task.FromResult(false);
        });
        throw new Exception("Failed launch was reported as success");
    }
    catch (Exception e) when (e is InvalidOperationException or IOException)
    {
        Require(rejected is not null && !File.Exists(rejected) && File.Exists(handoff), "Incorrect cleanup after launch failure");
    }
}
Require(!Directory.EnumerateFiles(viewer).Except([handoff!]).Any(), "Unexpected viewer cache files");
Stage("C12 M08 original picture handoff, false and throwing launchers clean up only their own file");

var busyDirectory = Directory.CreateDirectory(Path.Combine(root, "queue")).FullName;
for (int i = 0; i < 384; i++) Wav(busyDirectory, "row" + i);
var arguments = new { paths = new[] { busyDirectory }, recursive = true };
sw.Restart();
var fullScan = await core.ExecuteAsync("scan", arguments);
Require(fullScan.GetProperty("files").GetArrayLength() == 384, "Incomplete full scan");
long fullMs = sw.ElapsedMilliseconds;
for (int i = 0; i < 20; i++) await Read(track);
using (var process = Process.GetCurrentProcess())
{
    Require(process.Modules.Cast<ProcessModule>().Count(m => string.Equals(m.ModuleName, "music_tag_native.dll", StringComparison.OrdinalIgnoreCase)) == 1,
        "Bridge not retained");
    Console.WriteLine($"scan_files=384 scan_ms={fullMs} peak_working_set_bytes={process.PeakWorkingSet64}");
}
var scan = core.ExecuteAsync("scan", arguments);
sw.Restart();
await core.CancelAsync();
try
{
    var cancelled = await scan.WaitAsync(TimeSpan.FromSeconds(10));
    Require(cancelled.GetProperty("cancelled").GetBoolean(), "Cancellation not reflected by Rust");
}
catch (CoreException ex) when (ex.Code == "cancelled") { }
Console.WriteLine($"cancellation_ms={sw.ElapsedMilliseconds}");
Require((await Read(track)).Title == candidate.Title, "Cancellation leaked into the next call");
Stage("D05 D12 retained module and cancellation with immediate reuse");
Console.WriteLine($"PASS {passed} interop scenarios");
