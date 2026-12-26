using Microsoft.UI.Dispatching;

namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    private TaskProgress? _taskProgress;
    public bool HasProgress => _taskProgress is not null;
    public Microsoft.UI.Xaml.Visibility ProgressVisibility => HasProgress ? Microsoft.UI.Xaml.Visibility.Visible : Microsoft.UI.Xaml.Visibility.Collapsed;
    public bool IsProgressIndeterminate => _taskProgress?.IsIndeterminate ?? true;
    public string ProgressCurrent => _taskProgress?.Current ?? "";
    public double ProgressValue => _taskProgress?.Total is > 0 ? Math.Clamp(100d * _taskProgress.Completed / _taskProgress.Total.Value, 0, 100) : 0;
    public string ProgressText
    {
        get
        {
            if (_taskProgress is not { } progress) return "";
            string phase = L10n.T(progress.Phase switch
            {
                "scan" => "扫描文件", "save" or "tags_apply" => "保存标签", "batch_match" => "匹配资料", "batch_apply" => "应用资料", "rename" or "rename_apply" => "重命名文件",
                "organize" or "organize_apply" => "整理目录", "recycle" => "移到回收站",
                "preview" or "rename_preview" or "organize_preview" or "filename_tags_preview" or "tags_transform_preview" or "tags_redecode_preview" or "filename_transform_preview" => "生成预览",
                "source_merge_preview" => "多来源字段组合", "search" => "搜索", "fetch_details" => "读取资料", "cover_download" => "下载封面", "migration_import" => "导入旧版资料", _ => "处理任务"
            });
            string text = progress.Total is > 0 ? L10n.F("{0} · 已处理 {1:N0} / {2:N0} 项", phase, progress.Completed, progress.Total.Value)
                : L10n.F("{0} · 已处理 {1:N0} 项", phase, progress.Completed);
            string? filename = System.IO.Path.GetFileName(progress.Current);
            return string.IsNullOrWhiteSpace(filename) ? text : text + " · " + filename;
        }
    }
    private void InitializeProgress()
    {
        var dispatcher = DispatcherQueue.GetForCurrentThread();
        _core.TaskProgressChanged += progress => dispatcher.TryEnqueue(() =>
        {
            _taskProgress = progress;
            OnPropertyChanged(nameof(HasProgress)); OnPropertyChanged(nameof(IsProgressIndeterminate));
            OnPropertyChanged(nameof(ProgressVisibility));
            OnPropertyChanged(nameof(ProgressValue)); OnPropertyChanged(nameof(ProgressText));
            OnPropertyChanged(nameof(ProgressCurrent));
        });
    }
}
