namespace MusicTag.WinUI;

public static partial class L10n
{
    public static string ExceptionMessage(Exception exception) => exception is CoreException core
        ? core.Message : Message(exception.Message);

    /// <summary>Translate known application messages, keeping paths, tag values and technical details intact.</summary>
    public static string Message(string message)
    {
        if (string.IsNullOrEmpty(message)) return message;
        if (English.ContainsKey(message)) return T(message);
        if (message.Contains("技术详情：") || message.Contains("技術詳情：") || message.Contains("Technical details:")) return message;
        if (Language == "zh-CN") return message;
        if (!message.Any(c => c is >= '\u4e00' and <= '\u9fff')) return message;
        return F("操作未完成，请查看以下技术详情。\n{0}", message);
    }

    public static string CoreError(string? code, string message)
    {
        if (string.IsNullOrEmpty(message)) return T("操作未完成。");
        if (English.ContainsKey(message)) return T(message);
        string key = code switch
        {
            "local_only" => "当前仅使用本地功能，请在“关于与隐私”中开启在线功能。",
            "cancelled" => "任务已取消，编辑内容已保留。",
            "replace_partial" or "rename_partial" => "文件状态无法确认。请保留编辑内容，按下方恢复路径检查原文件和备份，确认前不要重试。",
            "readonly" => "文件为只读。请检查文件属性及写入权限后重试。",
            "file_changed" => "文件已被其它程序修改。请保留当前编辑，重新读取文件并核对后再保存。",
            "file_busy" => "文件正在被其它程序占用。请关闭占用程序后重试。",
            "backup_changed" => "备份已被外部修改，已停止恢复以保护文件。",
            "exists" or "duplicate" => "目标路径存在冲突。请修改模板或移走冲突文件后重新预览。",
            "path" => "文件路径不可用。请检查原文件、目标目录和磁盘权限。",
            "taglib" => "无法读取或写入此音频。请检查文件格式和文件是否损坏。",
            "unsupported" or "format" => "此文件格式尚不支持。",
            "pattern" or "regex" or "field" or "find" => "模板、表达式或字段设置无效。请检查输入后重新预览。",
            "source_priority" or "composition" => "来源优先级或候选选择无效。请检查字段来源顺序，并确保每个来源只选择一条候选。",
            "copy" or "rename" => "文件整理未完成。请检查原路径、目标目录和恢复记录，保留全部恢复副本后再继续。",
            "cleanup" or "stream" or "pending_move" => "文件处理或清理未完成。请查看恢复记录，确认文件完整前不要删除临时或恢复副本。",
            "encoding" or "conversion" => "字符集转换无法无损完成。请检查转换方向和字符集。",
            "history" or "undo" => "历史记录或恢复备份不可用。请查看下方详情。",
            "settings" or "data_directory" => "无法保存程序数据。请检查程序目录的写入权限与磁盘空间。",
            "migration" or "xml" => "旧版数据无法完整导入。原文件保持不变，请查看详情。",
            "image" or "cover" => "封面处理未完成。请检查图像格式、尺寸或下载地址。",
            "recycle" => "回收站操作未完成。请查看具体原因；程序不会改用永久删除。",
            "provider" or "network" or "download" or "update" => NetworkError(message),
            "lyrics" => "歌词处理未完成。请检查文本或时间戳格式。",
            "argument" => "操作参数无效。请检查输入后重试。",
            "lock" => "另一个操作正在使用程序数据。请等待完成后重试。",
            _ => "操作未完成。请查看技术详情并检查网络、文件权限或服务状态。"
        };
        return T(key) + "\n" + F("技术详情：{0}", message);
    }

    private static string NetworkError(string message)
    {
        if (message.Contains("503") || message.Contains("502") || message.Contains("504")) return "在线服务暂时不可用。可以稍后重试或选择其它来源，已有资料和编辑内容会保留。";
        if (message.Contains("429")) return "在线服务请求过于频繁。请稍后重试或减少所选来源。";
        if (message.Contains("401") || message.Contains("403") || message.Contains("API Key", StringComparison.OrdinalIgnoreCase)) return "在线服务拒绝了请求。请检查 API Key、来源设置或网络限制。";
        if (message.Contains("timeout", StringComparison.OrdinalIgnoreCase) || message.Contains("timed out", StringComparison.OrdinalIgnoreCase) || message.Contains("超时")) return "在线请求超时。请检查网络或选择其它来源，已有资料和编辑内容会保留。";
        return "操作未完成。请查看技术详情并检查网络、文件权限或服务状态。";
    }
}
