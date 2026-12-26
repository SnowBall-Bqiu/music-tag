namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    private sealed record ToolPreview(long Generation, int SelectionVersion, string[] Paths);
    private long _renamePreviewGeneration, _tagPreviewGeneration, _organizePreviewGeneration;
    private ToolPreview? _renamePreview, _tagPreview, _organizePreview;
    private string? _organizePreviewDestination;
    private bool _organizePreviewSidecars;

    public void InvalidateRenamePreview()
    {
        _renamePreviewGeneration++;
        _renamePreview = null;
        RenameItems.Clear();
    }

    public void InvalidateTagPreviews()
    {
        _tagPreviewGeneration++;
        _tagPreview = null;
        TagPreviews.Clear();
    }

    public void InvalidateOrganizePreview()
    {
        _organizePreviewGeneration++;
        _organizePreview = null;
        _organizePreviewDestination = null;
        OrganizeItems.Clear();
    }

    private ToolPreview CaptureToolPreview(long generation) => new(generation, _selectionVersion, _selection.Select(file => file.Path).ToArray());

    private bool IsToolPreviewCurrent(ToolPreview? preview, long generation) => preview is not null
        && !_cancelRequested && preview.Generation == generation && preview.SelectionVersion == _selectionVersion
        && preview.Paths.SequenceEqual(_selection.Select(file => file.Path), StringComparer.OrdinalIgnoreCase);

    private void RequireToolPreview(ToolPreview? preview, long generation, IEnumerable<string> paths)
    {
        if (!IsToolPreviewCurrent(preview, generation)
            || paths.Any(path => !preview!.Paths.Contains(path, StringComparer.OrdinalIgnoreCase)))
            throw new InvalidOperationException("预览已失效，请重新生成并核对后应用。");
    }

    private async Task PreviewTagsCoreAsync(string command, object args)
    {
        var preview = CaptureToolPreview(_tagPreviewGeneration);
        var items = await _core.ExecuteAsync<List<TagChangePreview>>(command, args);
        if (!IsToolPreviewCurrent(preview, _tagPreviewGeneration))
        {
            Status = "预览已失效，请重新生成并核对后应用。";
            return;
        }
        _tagPreview = preview;
        SetTagPreviews(items);
    }
}
