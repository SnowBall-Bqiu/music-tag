using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Markup;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private static ListView MovePreviewList(object rows)
    {
        return new ListView {
            ItemsSource = rows, Height = 300, SelectionMode = ListViewSelectionMode.None,
            ItemTemplate = (DataTemplate)XamlReader.Load("""
                <DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'>
                    <Grid ColumnSpacing='8' Padding='2,6'>
                        <Grid.ColumnDefinitions><ColumnDefinition Width='Auto'/><ColumnDefinition Width='*'/></Grid.ColumnDefinitions>
                        <CheckBox IsChecked='{Binding Selected,Mode=TwoWay}' IsEnabled='{Binding CanApply}' AutomationProperties.Name='{Binding From}'/>
                        <StackPanel Grid.Column='1'>
                            <TextBlock Text='{Binding From}' TextWrapping='Wrap' FontSize='12'/>
                            <TextBlock Text='{Binding To}' TextWrapping='Wrap' FontWeight='SemiBold'/>
                            <TextBlock Text='{Binding SidecarDisplay}' FontSize='12' TextWrapping='Wrap'/>
                            <TextBlock Text='{Binding Error}' TextWrapping='Wrap'/>
                        </StackPanel>
                    </Grid>
                </DataTemplate>
                """)
        };
    }

    private Action ObserveRenameItems(ContentDialog dialog)
    {
        void Update() => dialog.IsPrimaryButtonEnabled = ViewModel.IsIdle && !ViewModel.HasError
            && ViewModel.RenameItems.Any(i => i.Selected && i.CanApply);
        return ObserveDialogItems(ViewModel.RenameItems, (_, _) => Update(), Update);
    }

    private async void OnOrganizeFiles(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection) { ViewModel.Error = "请选择需要归档的音乐。"; return; }
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        ViewModel.InvalidateOrganizePreview();
        var destination = new TextBox { Header = L10n.T("目标目录"), IsReadOnly = true, PlaceholderText = L10n.T("请选择现有文件夹") };
        var choose = new Button { Content = L10n.T("选择目标目录…") };
        var pattern = new TextBox { Header = L10n.T("目录与文件名模板"), Text = "{albumartist}/{album}/{track} - {title}" };
        var sidecars = new CheckBox { Content = L10n.T("同步移动同名歌词与图片"), IsChecked = true };
        var preview = new Button { Content = L10n.T("生成归档预览") };
        var list = MovePreviewList(ViewModel.OrganizeItems);
        var notice = new TextBlock { Text = L10n.T("目录归档不支持批量撤销。请核对音频和旁挂文件的全部目标路径。"), TextWrapping = TextWrapping.Wrap };
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 680 };
        var content = new StackPanel { Spacing = 10, MinWidth = 0 };
        foreach (UIElement item in new UIElement[] { destination, choose, pattern, sidecars, notice, preview, list, message }) content.Children.Add(item);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("按标签整理到目录"), Content = scroll, PrimaryButtonText = L10n.T("移动勾选文件"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false };
        var detachLayout = ConfigureScrollableDialogLayout(dialog, scroll);
        bool previewReady = false;
        void UpdateSelection() => dialog.IsPrimaryButtonEnabled = previewReady && ViewModel.IsIdle && !ViewModel.HasError && ViewModel.OrganizeItems.Any(i => i.Selected && i.CanApply);
        void Invalidate() { previewReady = false; ViewModel.InvalidateOrganizePreview(); UpdateSelection(); }
        var detachItems = ObserveDialogItems(ViewModel.OrganizeItems,
            (_, property) => { if (property is nameof(RenameItem.Selected) or nameof(RenameItem.CanApply)) UpdateSelection(); }, UpdateSelection);
        choose.Click += async (_, _) => await SafeAsync(async () => { var path = await PickFolderAsync(); if (path is not null) destination.Text = path; });
        destination.TextChanged += (_, _) => Invalidate();
        pattern.TextChanged += (_, _) => Invalidate();
        sidecars.Checked += (_, _) => Invalidate(); sidecars.Unchecked += (_, _) => Invalidate();
        preview.Click += async (_, _) =>
        {
            previewReady = false; UpdateSelection();
            preview.IsEnabled = choose.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = false;
            await ViewModel.PreviewOrganizeAsync(destination.Text, pattern.Text, sidecars.IsChecked == true);
            previewReady = !ViewModel.HasError && ViewModel.IsIdle;
            UpdateSelection();
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            preview.IsEnabled = choose.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = true;
        };
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            previewReady = false; UpdateSelection();
            preview.IsEnabled = choose.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = false;
            await ViewModel.ApplyOrganizeAsync(destination.Text, sidecars.IsChecked == true); RestoreSelection();
            args.Cancel = true; message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            preview.IsEnabled = choose.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = true;
            deferral.Complete();
        };
        dialog.Closing += async (_, args) => { if (ViewModel.IsBusy) { args.Cancel = true; await ViewModel.CancelAsync(); } };
        try { await dialog.ShowAsync(); }
        finally { detachItems(); detachLayout(); ViewModel.InvalidateOrganizePreview(); }
    }

    private void OnResumeNaming(object sender, RoutedEventArgs e)
    {
        if (ViewModel.FilenameWorkspace == "rename") OnOpenRename(sender, e);
        else OnFilenameTags(sender, e);
    }

    private async void OnFilenameTags(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection) { ViewModel.Error = "请选择音乐文件。"; return; }
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        var template = new TextBox { Header = L10n.T("文件名模板"), Text = ViewModel.FilenameTagsTemplate };
        var expression = new TextBox { Header = L10n.T("正则表达式"), Text = ViewModel.FilenameTagsExpression };
        var regex = new CheckBox { Content = L10n.T("使用正则表达式"), IsChecked = ViewModel.FilenameTagsRegex };
        var groups = new TextBox { Header = L10n.T("正则捕获组映射（每行一项，如 1=TRACKNUMBER）"), Text = ViewModel.FilenameTagsGroups, AcceptsReturn = true, Height = 90 };
        var help = new TextBlock { Text = L10n.T("模板支持 {title} {artist} {album} {track} {disc} {year} {genre} {albumartist} {comment}，匹配不包含扩展名的完整文件名。正则可用编号或命名捕获组。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 660, Opacity = 0.7 };
        void RefreshPage()
        {
            bool useRegex = regex.IsChecked == true;
            template.Visibility = useRegex ? Visibility.Collapsed : Visibility.Visible;
            expression.Visibility = groups.Visibility = useRegex ? Visibility.Visible : Visibility.Collapsed;
        }
        regex.Checked += (_, _) => RefreshPage();
        regex.Unchecked += (_, _) => RefreshPage();
        RefreshPage();
        void Capture()
        {
            ViewModel.FilenameTagsRegex = regex.IsChecked == true;
            ViewModel.FilenameWorkspace = ViewModel.FilenameTagsRegex ? "regex" : "template";
            ViewModel.FilenameTagsTemplate = template.Text;
            ViewModel.FilenameTagsExpression = expression.Text;
            ViewModel.FilenameTagsPattern = ViewModel.FilenameTagsRegex ? expression.Text : template.Text;
            ViewModel.FilenameTagsGroups = groups.Text;
        }
        await ShowTagPreviewDialogAsync("从文件名提取标签", [regex, template, expression, groups, help], async () =>
        {
            var map = new Dictionary<string, string>();
            foreach (string line in groups.Text.Split('\n', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            {
                string[] pair = line.Split('=', 2, StringSplitOptions.TrimEntries);
                if (pair.Length == 2) map[pair[0]] = pair[1].ToUpperInvariant();
            }
            Capture();
            await ViewModel.PreviewFilenameTagsAsync(ViewModel.FilenameTagsPattern, ViewModel.FilenameTagsRegex, map);
        });
        Capture();
        await ViewModel.RememberNamingToolAsync();
    }

    private async void OnTagTextTools(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection) { ViewModel.Error = "请选择音乐文件。"; return; }
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        var operation = new ComboBox { Header = L10n.T("处理方式"), HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string text in new[] { "查找替换", "全部大写", "全部小写", "单词首字母大写", "删除首尾空白", "繁体转简体", "简体转繁体" }) operation.Items.Add(L10n.T(text));
        operation.SelectedIndex = 0;
        var fieldControls = new List<FrameworkElement>();
        var choices = new List<(CheckBox Box, string Key)>();
        foreach (var (key, label) in new[] { ("TITLE", "标题"), ("ARTIST", "艺术家"), ("ALBUM", "专辑"), ("COMMENT", "备注"), ("LYRICS", "歌词") })
        {
            var box = new CheckBox { Content = L10n.T(label), IsChecked = key is "TITLE" or "ARTIST" or "ALBUM" };
            choices.Add((box, key)); fieldControls.Add(box);
        }
        var fieldChoices = CreateWrappingDialogOptions(fieldControls, 128);
        var custom = new TextBox { Header = L10n.T("其它字段（以分号分隔，可选）"), PlaceholderText = "ALBUMARTIST; COMPOSER; LYRICIST; GENRE" };
        var find = new TextBox { Header = L10n.T("查找") };
        var replacement = new TextBox { Header = L10n.T("替换为") };
        var regex = new CheckBox { Content = L10n.T("按正则表达式替换") };
        await ShowTagPreviewDialogAsync("标签文本批处理", [operation, fieldChoices, custom, find, replacement, regex], async () =>
        {
            string[] fields = choices.Where(c => c.Box.IsChecked == true).Select(c => c.Key).Concat(custom.Text.Split(';', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries).Select(k => k.ToUpperInvariant())).Distinct().ToArray();
            string kind = operation.SelectedIndex switch { 1 => "upper", 2 => "lower", 3 => "title", 4 => "trim", 5 => "simplified", 6 => "traditional", _ => "replace" };
            await ViewModel.PreviewTagTransformAsync(fields, kind, find.Text, replacement.Text, regex.IsChecked == true);
        });
    }

    private async void OnTagRedecode(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection) { ViewModel.Error = "请选择音乐文件。"; return; }
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        var from = new ComboBox { Header = L10n.T("当前文本所用的错误解码字符集"), IsEditable = true, HorizontalAlignment = HorizontalAlignment.Stretch };
        var to = new ComboBox { Header = L10n.T("应重新解释成的字符集"), IsEditable = true, HorizontalAlignment = HorizontalAlignment.Stretch };
        var original = new CheckBox { Content = L10n.T("从 MP3 的原始 ID3 字节读取"), IsChecked = ViewModel.Selection.All(file => System.IO.Path.GetExtension(file.Path).Equals(".mp3", StringComparison.OrdinalIgnoreCase)) };
        from.IsEnabled = original.IsChecked != true;
        original.Checked += (_, _) => from.IsEnabled = false;
        original.Unchecked += (_, _) => from.IsEnabled = true;
        foreach (string encoding in new[] { "iso-8859-1", "windows-1252", "utf-8", "gbk", "big5", "shift_jis" }) { from.Items.Add(encoding); to.Items.Add(encoding); }
        from.SelectedItem = "iso-8859-1"; to.SelectedItem = "gbk";
        var fields = new TextBox { Header = L10n.T("字段（分号分隔）"), Text = "TITLE; ARTIST; ALBUM; ALBUMARTIST; COMPOSER; LYRICIST; COMMENT" };
        var help = new TextBlock { Text = L10n.T("选择目标字符集并检查预览。MP3 可以直接读取受支持的 ID3 原始文本字段。其他格式可以按字符集重新解释当前文本。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 650, Opacity = 0.7 };
        await ShowTagPreviewDialogAsync("元数据乱码修复预览", [original, from, to, fields, help], () => ViewModel.PreviewTagRedecodeAsync(fields.Text.Split(';', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries).Select(f => f.ToUpperInvariant()).ToArray(), from.Text, to.Text, original.IsChecked == true));
    }

    private async void OnFilenameConvert(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection) { ViewModel.Error = "请选择音乐文件。"; return; }
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        ViewModel.InvalidateRenamePreview();
        var operation = new ComboBox { Header = L10n.T("文件名转换方向"), HorizontalAlignment = HorizontalAlignment.Stretch };
        operation.Items.Add(L10n.T("繁体转简体")); operation.Items.Add(L10n.T("简体转繁体")); operation.SelectedIndex = 0;
        var preview = new Button { Content = L10n.T("生成预览") };
        var list = MovePreviewList(ViewModel.RenameItems);
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var content = new StackPanel { Spacing = 12, MinWidth = 0 }; content.Children.Add(operation); content.Children.Add(preview); content.Children.Add(list); content.Children.Add(message);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("文件名简繁转换"), Content = scroll, PrimaryButtonText = L10n.T("应用重命名"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false };
        var detachLayout = ConfigureScrollableDialogLayout(dialog, scroll);
        var detachItems = ObserveRenameItems(dialog);
        operation.SelectionChanged += (_, _) => { ViewModel.InvalidateRenamePreview(); dialog.IsPrimaryButtonEnabled = false; };
        preview.Click += async (_, _) =>
        {
            preview.IsEnabled = operation.IsEnabled = false;
            dialog.IsPrimaryButtonEnabled = false;
            await ViewModel.PreviewFilenameTransformAsync(operation.SelectedIndex == 0 ? "simplified" : "traditional");
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            dialog.IsPrimaryButtonEnabled = !ViewModel.HasError && ViewModel.IsIdle && ViewModel.RenameItems.Any(i => i.Selected && i.CanApply);
            preview.IsEnabled = operation.IsEnabled = true;
        };
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            preview.IsEnabled = operation.IsEnabled = false;
            await ViewModel.ApplyRenameAsync(); RestoreSelection();
            args.Cancel = ViewModel.HasError; message.Text = ViewModel.Error;
            dialog.IsPrimaryButtonEnabled = false;
            preview.IsEnabled = operation.IsEnabled = true;
            deferral.Complete();
        };
        dialog.Closing += async (_, args) => { if (ViewModel.IsBusy) { args.Cancel = true; await ViewModel.CancelAsync(); } };
        try { await dialog.ShowAsync(); }
        finally { detachItems(); detachLayout(); ViewModel.InvalidateRenamePreview(); }
    }

    private async Task ShowTagPreviewDialogAsync(string title, UIElement[] options, Func<Task> previewAction)
    {
        ViewModel.InvalidateTagPreviews();
        var preview = new Button { Content = L10n.T("生成预览") };
        var cancel = new Button { Content = L10n.T("取消任务"), IsEnabled = false };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 }; buttons.Children.Add(preview); buttons.Children.Add(cancel);
        var list = new ListView { ItemsSource = ViewModel.TagPreviews, Height = 250 };
        list.ItemTemplate = (DataTemplate)XamlReader.Load("<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'><Grid Padding='2,5' ColumnSpacing='8'><Grid.ColumnDefinitions><ColumnDefinition Width='Auto'/><ColumnDefinition Width='*'/></Grid.ColumnDefinitions><CheckBox IsChecked='{Binding Selected,Mode=TwoWay}' IsEnabled='{Binding CanApply}'/><StackPanel Grid.Column='1'><TextBlock Text='{Binding FileName}' FontWeight='SemiBold'/><TextBlock Text='{Binding Display}' TextWrapping='Wrap' FontSize='12' Opacity='0.8'/></StackPanel></Grid></DataTemplate>");
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 680 };
        var content = new StackPanel { Spacing = 10, MinWidth = 0 };
        foreach (var option in options) content.Children.Add(option);
        content.Children.Add(buttons); content.Children.Add(list); content.Children.Add(message);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T(title), Content = scroll, PrimaryButtonText = L10n.T("应用勾选的修改"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false };
        var detachLayout = ConfigureScrollableDialogLayout(dialog, scroll);
        bool previewReady = false;
        void UpdateSelection() => dialog.IsPrimaryButtonEnabled = previewReady && ViewModel.IsIdle && !ViewModel.HasError && ViewModel.TagPreviews.Any(i => i.Selected && i.CanApply);
        void Invalidate() { previewReady = false; ViewModel.InvalidateTagPreviews(); UpdateSelection(); }
        var detachItems = ObserveDialogItems(ViewModel.TagPreviews,
            (_, property) => { if (property is nameof(TagChangePreview.Selected) or nameof(TagChangePreview.CanApply)) UpdateSelection(); }, UpdateSelection);
        foreach (var option in options)
            foreach (var control in OptionControls(option))
            {
                if (control is TextBox text) text.TextChanged += (_, _) => Invalidate();
                if (control is ComboBox combo) combo.SelectionChanged += (_, _) => Invalidate();
                if (control is CheckBox check) { check.Checked += (_, _) => Invalidate(); check.Unchecked += (_, _) => Invalidate(); }
            }
        preview.Click += async (_, _) =>
        {
            preview.IsEnabled = false; cancel.IsEnabled = true;
            previewReady = false; UpdateSelection();
            foreach (var control in options.SelectMany(OptionControls)) control.IsEnabled = false;
            await previewAction();
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            previewReady = !ViewModel.HasError && ViewModel.IsIdle;
            UpdateSelection();
            preview.IsEnabled = true; cancel.IsEnabled = false;
            foreach (var control in options.SelectMany(OptionControls)) control.IsEnabled = true;
        };
        cancel.Click += async (_, _) => await ViewModel.CancelAsync();
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            preview.IsEnabled = false; cancel.IsEnabled = true;
            previewReady = false; UpdateSelection();
            foreach (var control in options.SelectMany(OptionControls)) control.IsEnabled = false;
            await ViewModel.ApplyTagPreviewsAsync(); RestoreSelection();
            args.Cancel = true; message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            preview.IsEnabled = true; cancel.IsEnabled = false;
            foreach (var control in options.SelectMany(OptionControls)) control.IsEnabled = true;
            deferral.Complete();
        };
        dialog.Closing += async (_, args) => { if (ViewModel.IsBusy) { args.Cancel = true; await ViewModel.CancelAsync(); message.Text = L10n.T("正在取消，完成后可关闭。"); } };
        try { await dialog.ShowAsync(); }
        finally { detachItems(); detachLayout(); ViewModel.InvalidateTagPreviews(); }
    }

    private static IEnumerable<Control> OptionControls(UIElement element)
    {
        if (element is Control control) yield return control;
        if (element is Panel panel)
            foreach (var child in panel.Children)
                foreach (var nested in OptionControls(child)) yield return nested;
    }
}
