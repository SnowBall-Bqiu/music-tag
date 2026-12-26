using System.Text.Json;
using System.Text.Json.Nodes;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private async void OnOpenBatchHistory(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        if (!ViewModel.IsIdle || IsAgentActive) return;
        var receipt = await ViewModel.Core.ExecuteAsync("batch_operations");
        var operations = receipt.GetProperty("operations").EnumerateArray().Select(item => new BatchOperation(
            item.GetProperty("operation_id").GetString()!,
            item.GetProperty("kind").GetString()!,
            item.GetProperty("created_at").GetString()!,
            item.GetProperty("items").GetInt32(),
            item.GetProperty("restored").GetInt32(),
            item.GetProperty("remaining_candidates").GetInt32())).ToArray();
        var list = new ListView { ItemsSource = operations, DisplayMemberPath = nameof(BatchOperation.Display), Height = 320, MinWidth = 480 };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = L10n.T("批量操作历史"), Content = list,
            PrimaryButtonText = L10n.T("撤销所选操作"), CloseButtonText = L10n.T("关闭"),
            IsPrimaryButtonEnabled = false
        };
        list.SelectionChanged += (_, _) => dialog.IsPrimaryButtonEnabled = list.SelectedItem is BatchOperation operation && operation.RemainingCandidates > 0;
        if (await dialog.ShowAsync() != ContentDialogResult.Primary || list.SelectedItem is not BatchOperation selected) return;
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        await ViewModel.RunAsync("正在撤销批量操作…", async () =>
        {
            var data = await ViewModel.Core.ExecuteAsync("undo_batch", new { id = selected.OperationId });
            await ViewModel.SyncAgentFilesAsync("undo_batch", data);
        });
        RestoreSelection();
    });

    private async void OnOpenBatchMedia(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        if (!ViewModel.HasSelection || !ViewModel.IsIdle || IsAgentActive) return;
        string[] paths = ViewModel.Selection.Select(file => file.Path).ToArray();
        var operation = new ComboBox { Header = L10n.T("操作") };
        string[] names = ["lyrics_transform", "lyrics_import", "lyrics_export", "cover_export", "cover_resize"];
        foreach (string label in new[] { "清理各曲歌词", "导入配套 LRC", "导出内嵌歌词", "提取各曲封面", "调整各曲封面" })
            operation.Items.Add(L10n.T(label));
        operation.SelectedIndex = 0;
        var normalize = new CheckBox { Content = L10n.T("规范时间戳") };
        var untimed = new CheckBox { Content = L10n.T("移除时间戳") };
        var blank = new CheckBox { Content = L10n.T("删除空行"), IsChecked = true };
        var headers = new CheckBox { Content = L10n.T("删除头标签") };
        var cleaning = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var check in new[] { normalize, untimed, blank, headers }) cleaning.Children.Add(check);
        var directory = new TextBox { Header = L10n.T("旁挂目录"), PlaceholderText = L10n.T("留空使用各音频所在目录") };
        var encoding = new ComboBox { Header = L10n.T("歌词编码") };
        foreach (string name in new[] { "auto", "utf-8", "utf-16le", "utf-16be", "gb18030", "big5" }) encoding.Items.Add(name);
        encoding.SelectedIndex = 0;
        var dimension = new NumberBox { Header = L10n.T("封面最大边长"), Value = ViewModel.CoverMaxDimension, Minimum = 32, Maximum = 8192 };
        var format = new ComboBox { Header = L10n.T("封面格式") };
        foreach (string name in new[] { "auto", "jpeg", "png" }) format.Items.Add(name);
        format.SelectedIndex = 0;
        var quality = new NumberBox { Header = L10n.T("图片质量"), Value = 90, Minimum = 1, Maximum = 100 };
        var content = new StackPanel { Spacing = 8, MinWidth = 540 };
        foreach (UIElement control in new UIElement[] { operation, cleaning, directory, encoding, dimension, format, quality }) content.Children.Add(control);
        void UpdateControls()
        {
            cleaning.Visibility = operation.SelectedIndex == 0 ? Visibility.Visible : Visibility.Collapsed;
            directory.Visibility = operation.SelectedIndex is 1 or 2 or 3 ? Visibility.Visible : Visibility.Collapsed;
            encoding.Visibility = operation.SelectedIndex is 1 or 2 ? Visibility.Visible : Visibility.Collapsed;
            dimension.Visibility = format.Visibility = quality.Visibility = operation.SelectedIndex == 4 ? Visibility.Visible : Visibility.Collapsed;
        }
        operation.SelectionChanged += (_, _) => UpdateControls();
        UpdateControls();
        var setup = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("批量歌词和封面"), Content = content, PrimaryButtonText = L10n.T("预览"), CloseButtonText = L10n.T("取消") };
        if (await setup.ShowAsync() != ContentDialogResult.Primary) return;
        int selected = operation.SelectedIndex;
        if (selected < 0) return;
        if (selected is 0 or 1 or 4 && ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        var steps = new[] { (normalize, "normalize_timestamps"), (untimed, "remove_timestamps"), (blank, "remove_blank_lines"), (headers, "remove_headers") };
        var options = new JsonObject { ["operation"] = names[selected] };
        if (selected == 0) options["operations"] = JsonSerializer.SerializeToNode(steps.Where(step => step.Item1.IsChecked == true).Select(step => step.Item2));
        if (selected is 1 or 2 or 3 && directory.Text.Trim() is { Length: > 0 } path) options["directory"] = path;
        if (selected is 1 or 2 && encoding.SelectedItem is string value && value != "auto") options["encoding"] = value;
        if (selected == 4)
        {
            options["max_dimension"] = double.IsFinite(dimension.Value) ? (int)dimension.Value : 1600;
            options["quality"] = double.IsFinite(quality.Value) ? (int)quality.Value : 90;
            options["format"] = format.SelectedItem as string ?? "auto";
        }
        var request = options.DeepClone().AsObject();
        request["paths"] = JsonSerializer.SerializeToNode(paths);
        JsonElement receipt = default;
        if (!await ViewModel.RunAsync("正在生成批量预览…", async () => receipt = await ViewModel.Core.ExecuteAsync("media_batch_preview", request))
            || receipt.GetProperty("cancelled").GetBoolean()) return;
        var items = receipt.GetProperty("items");
        var failed = receipt.GetProperty("failed");
        var rows = items.EnumerateArray().Select(item => (Item: item, Choice: new CheckBox
        {
            IsChecked = true, Content = new TextBlock { Text = FormatMediaPreview(item), TextWrapping = TextWrapping.Wrap, MaxWidth = 600 }
        })).ToArray();
        var list = new ListView { Height = 320, MinWidth = 540, SelectionMode = ListViewSelectionMode.None };
        foreach (var row in rows) list.Items.Add(row.Choice);
        foreach (var err in failed.EnumerateArray())
            list.Items.Add(new TextBlock
            {
                Text = $"{err.GetProperty("path").GetString()}\n{L10n.Message(err.GetProperty("message").GetString() ?? "")}",
                TextWrapping = TextWrapping.Wrap, MaxWidth = 600
            });
        var preview = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = L10n.T("批量预览"),
            Content = list,
            PrimaryButtonText = L10n.T("应用"), CloseButtonText = L10n.T("取消"),
            IsPrimaryButtonEnabled = rows.Length > 0
        };
        foreach (var row in rows)
        {
            row.Choice.Checked += (_, _) => preview.IsPrimaryButtonEnabled = true;
            row.Choice.Unchecked += (_, _) => preview.IsPrimaryButtonEnabled = rows.Any(choice => choice.Choice.IsChecked == true);
        }
        if (await preview.ShowAsync() != ContentDialogResult.Primary) return;
        options["items"] = JsonSerializer.SerializeToNode(rows.Where(row => row.Choice.IsChecked == true).Select(row => row.Item));
        await ViewModel.RunAsync("正在执行批量歌词和封面操作…", async () =>
        {
            var data = await ViewModel.Core.ExecuteAsync("media_batch_apply", options);
            await ViewModel.SyncAgentFilesAsync("media_batch_apply", data);
        });
        RestoreSelection();
    });

    private static string FormatMediaPreview(JsonElement item)
    {
        var lines = new List<string> { item.GetProperty("path").GetString() ?? "" };
        if (item.TryGetProperty("sidecar", out var sidecar) && sidecar.ValueKind == JsonValueKind.String)
            lines.Add(L10n.F("读取旁挂：{0}", sidecar.GetString()));
        if (item.TryGetProperty("details", out var details) && details.ValueKind == JsonValueKind.Object)
        {
            if (details.TryGetProperty("changed", out var changed) && changed.ValueKind == JsonValueKind.False)
                lines.Add(L10n.T("歌词无需修改"));
            if (details.TryGetProperty("lyrics_preview", out var text) && text.GetString() is { Length: > 0 } lyrics)
                lines.Add(lyrics);
            if (details.TryGetProperty("changed_pictures", out var pictures))
                lines.Add(L10n.F("将调整 {0} 张封面", pictures.GetInt32()));
            if (details.TryGetProperty("encoding", out var encoding))
                lines.Add(L10n.F("导出编码：{0}", encoding.GetString()));
        }
        if (item.TryGetProperty("outputs", out var outputs))
            lines.AddRange(outputs.EnumerateArray().Select(output => L10n.F("输出：{0}", output.GetString())));
        return string.Join(Environment.NewLine, lines);
    }

    private sealed record BatchOperation(string OperationId, string Kind, string CreatedAt, int Items, int Restored, int RemainingCandidates)
    {
        public string Display => L10n.F("{0} · {1} · 已撤销 {2}/{3} · 可尝试 {4}", CreatedAt,
            Kind == "rename" ? L10n.T("重命名") : L10n.T("标签保存"), Restored, Items, RemainingCandidates);
    }
}
