using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Markup;
using Microsoft.UI.Xaml.Media;
using System.Collections.ObjectModel;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private static readonly (string Key, string Title, string Property, int Width)[] FileColumns =
    [
        ("title", "标题 / 文件名", "Title", 235), ("name", "文件名", "Name", 220),
        ("artist", "艺术家", "Artist", 150), ("album", "专辑", "Album", 180),
        ("albumartist", "专辑艺术家", "AlbumArtist", 150), ("year", "年份", "Year", 80),
        ("track", "音轨", "Track", 70), ("disc", "碟号", "Disc", 70), ("genre", "流派", "Genre", 110),
        ("duration", "时长", "Duration", 75), ("format", "格式", "Format", 85),
        ("bitrate", "比特率", "BitrateText", 100), ("sample_rate", "采样率", "SampleRateText", 110),
        ("directory", "目录", "Directory", 300), ("tag_formats", "标签类型", "TagFormatsText", 130),
        ("composer", "作曲", "Composer", 140), ("lyricist", "作词", "Lyricist", 140),
        ("comment", "备注", "Comment", 175), ("has_picture", "有无封面", "PictureText", 96),
        ("lyrics", "歌词", "LyricsText", 220), ("bits_per_sample", "位深", "BitsText", 70),
        ("channels", "声道", "ChannelsText", 70), ("modified", "修改时间", "ModifiedText", 165)
    ];

    private void BuildFileColumns()
    {
        var columns = ViewModel.VisibleColumns.Select(key => FileColumns.FirstOrDefault(c => c.Key == key)).Where(c => c.Key is not null).Select(c => (c.Key, c.Title, c.Property, Width: Math.Clamp(ViewModel.ColumnWidths.GetValueOrDefault(c.Key, c.Width), 45, 1000))).ToArray();
        if (columns.Length == 0) columns = [FileColumns[0]];
        FileHeader.Children.Clear(); FileHeader.ColumnDefinitions.Clear();
        for (int i = 0; i < columns.Length; i++)
        {
            var column = columns[i];
            FileHeader.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(column.Width) });
            var button = new Button { Content = L10n.T(column.Title) + (ViewModel.SortKey == column.Key ? (ViewModel.SortDescending ? " ↓" : " ↑") : ""), Tag = column.Key, Style = (Style)Root.Resources["ColumnHeader"] };
            button.Click += OnSort;
            Grid.SetColumn(button, i); FileHeader.Children.Add(button);
        }
        string definitions = string.Concat(columns.Select(c => $"<ColumnDefinition Width='{c.Width}'/>"));
        string cells = string.Concat(columns.Select((c, i) => $"<TextBlock Grid.Column='{i}' Text='{{Binding {c.Property}}}' TextTrimming='CharacterEllipsis' VerticalAlignment='Center' Margin='6,0'/>"));
        string markup = "<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'><Grid Padding='4,8' MinHeight='42' ToolTipService.ToolTip='{Binding Path}'><Grid.ColumnDefinitions>" + definitions + "</Grid.ColumnDefinitions>" + cells + "</Grid></DataTemplate>";
        FileList.ItemTemplate = (DataTemplate)XamlReader.Load(markup);
    }

    private bool _renamingFile;

    private async Task<string?> EditFileNameAsync(AudioSummary file)
    {
        if (_renamingFile) return null;
        FileList.ScrollIntoView(file);
        FileList.UpdateLayout();
        if (FileList.ContainerFromItem(file) is not ListViewItem { ContentTemplateRoot: Grid row }) return null;
        _renamingFile = true;
        var edit = new TextBox
        {
            Text = System.IO.Path.GetFileNameWithoutExtension(file.Path),
            PlaceholderText = L10n.T("文件名"), IsSpellCheckEnabled = false,
            HorizontalAlignment = HorizontalAlignment.Left,
            Width = Math.Clamp(FileList.ActualWidth - 80, 120, 440)
        };
        Microsoft.UI.Xaml.Automation.AutomationProperties.SetName(edit, L10n.T("重命名文件"));
        Grid.SetColumnSpan(edit, Math.Max(row.ColumnDefinitions.Count, 1));
        var completion = new TaskCompletionSource<string?>(TaskCreationOptions.RunContinuationsAsynchronously);
        edit.KeyDown += (_, args) =>
        {
            if (args.Key is not (Windows.System.VirtualKey.Enter or Windows.System.VirtualKey.Escape)) return;
            args.Handled = true;
            completion.TrySetResult(args.Key == Windows.System.VirtualKey.Enter ? edit.Text.Trim() : null);
        };
        edit.LostFocus += (_, _) => completion.TrySetResult(null);
        edit.Unloaded += (_, _) => completion.TrySetResult(null);
        edit.DataContextChanged += (_, args) =>
        {
            if (args.NewValue != file) completion.TrySetResult(null);
        };
        try
        {
            row.Children.Add(edit);
            // A context flyout restores focus to the row as it closes.
            if (!DispatcherQueue.TryEnqueue(() =>
            {
                if (completion.Task.IsCompleted) return;
                if (!edit.Focus(FocusState.Programmatic)) completion.TrySetResult(null);
                else edit.SelectAll();
            })) return null;
            return await completion.Task;
        }
        finally
        {
            row.Children.Remove(edit);
            _renamingFile = false;
        }
    }

    private void OnFileListLoaded(object sender, RoutedEventArgs e)
    {
        BuildFileColumns();
        var scroll = FindScrollViewer(FileList);
        if (scroll is not null) scroll.ViewChanged += (_, _) => HeaderScroll.ChangeView(scroll.HorizontalOffset, null, null, true);
    }

    private static ScrollViewer? FindScrollViewer(DependencyObject element)
    {
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(element); i++)
        {
            var child = VisualTreeHelper.GetChild(element, i);
            if (child is ScrollViewer scroll) return scroll;
            var nested = FindScrollViewer(child);
            if (nested is not null) return nested;
        }
        return null;
    }

    private async void OnChooseColumns(object sender, RoutedEventArgs e)
    {
        var content = new StackPanel { Spacing = 8, MinWidth = 420 };
        var ordered = ViewModel.VisibleColumns.Where(key => FileColumns.Any(c => c.Key == key)).Concat(FileColumns.Select(c => c.Key)).Distinct().Select(key => FileColumns.First(c => c.Key == key));
        var choices = new ObservableCollection<FileColumnChoice>(ordered.Select(c => new FileColumnChoice { Key = c.Key, Title = L10n.T(c.Title), Enabled = ViewModel.VisibleColumns.Contains(c.Key), Width = ViewModel.ColumnWidths.GetValueOrDefault(c.Key, c.Width) }));
        var list = new ListView { ItemsSource = choices, CanDragItems = true, CanReorderItems = true, AllowDrop = true, Height = 450 };
        list.ItemTemplate = (DataTemplate)XamlReader.Load("<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'><Grid ColumnSpacing='12' Padding='2,4'><Grid.ColumnDefinitions><ColumnDefinition Width='*'/><ColumnDefinition Width='100'/></Grid.ColumnDefinitions><CheckBox Content='{Binding Title}' IsChecked='{Binding Enabled,Mode=TwoWay}'/><NumberBox Grid.Column='1' Value='{Binding Width,Mode=TwoWay}' Minimum='45' Maximum='1000'/></Grid></DataTemplate>");
        content.Children.Add(new TextBlock { Text = L10n.T("勾选显示列；拖动调整列顺序；右侧输入列宽（像素）。"), TextWrapping = TextWrapping.Wrap });
        content.Children.Add(list);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("自定义文件列表列"), Content = content, PrimaryButtonText = L10n.T("应用"), CloseButtonText = L10n.T("取消") };
        if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;
        ViewModel.VisibleColumns = choices.Where(c => c.Enabled).Select(c => c.Key).ToList();
        ViewModel.ColumnWidths = choices.ToDictionary(c => c.Key, c => double.IsFinite(c.Width) ? (int)Math.Clamp(c.Width, 45, 1000) : 150);
        if (ViewModel.VisibleColumns.Count == 0) ViewModel.VisibleColumns.Add("title");
        BuildFileColumns(); await ViewModel.SaveSettingsAsync();
    }
}

public sealed class FileColumnChoice
{
    public string Key { get; set; } = "";
    public string Title { get; set; } = "";
    public bool Enabled { get; set; }
    public double Width { get; set; }
}
