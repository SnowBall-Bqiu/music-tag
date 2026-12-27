using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Data;
using Microsoft.UI.Xaml.Markup;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private static void BindOption(FrameworkElement control, DependencyProperty property, object source, string path) =>
        control.SetBinding(property, new Binding { Source = source, Path = new PropertyPath(path), Mode = BindingMode.TwoWay });

    private static TextBlock WrappedOptionText(string text) => new() { Text = text, TextWrapping = TextWrapping.Wrap };

    private static CheckBox WrappedOptionCheckBox(string text) => new()
    {
        Content = WrappedOptionText(text), MinWidth = 0,
        HorizontalAlignment = HorizontalAlignment.Stretch,
        HorizontalContentAlignment = HorizontalAlignment.Stretch,
        VerticalAlignment = VerticalAlignment.Center
    };

    private static DataTemplate WrappedOptionTemplate() => (DataTemplate)XamlReader.Load(
        "<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'><TextBlock Text='{Binding}' TextWrapping='Wrap'/></DataTemplate>");

    // Both workflows use the same field table and lyric form controls.
    private UIElement CreateApplicationOptionsEditor(OnlineApplicationOptions options, bool showNetwork)
    {
        var content = new StackPanel { Spacing = 10 };
        content.Children.Add(new TextBlock { Text = L10n.T("逐项选择要更新的内容；未勾选的字段保持不变。不覆盖时只填空值，存到文件时保留已有同名文件。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 640, Opacity = 0.7 });
        var table = new Grid { ColumnSpacing = 8, RowSpacing = 4, MinWidth = 0 };
        table.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        table.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(176) });
        table.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var all = WrappedOptionCheckBox(L10n.T("全选字段"));
        all.IsThreeState = true;
        all.Click += (_, _) => { bool enable = !options.Fields.All(f => f.Enabled); foreach (var field in options.Fields) field.Enabled = enable; };
        var overwriteAll = WrappedOptionCheckBox(L10n.T("全部覆盖"));
        overwriteAll.IsThreeState = true;
        overwriteAll.Click += (_, _) => { bool overwrite = !options.Fields.All(f => f.Overwrite); foreach (var field in options.Fields) field.Overwrite = overwrite; };
        void UpdateAggregateChecks()
        {
            all.IsChecked = options.Fields.All(f => f.Enabled) ? true : options.Fields.Any(f => f.Enabled) ? null : false;
            overwriteAll.IsChecked = options.Fields.All(f => f.Overwrite) ? true : options.Fields.Any(f => f.Overwrite) ? null : false;
        }
        void OnFieldChanged(object? sender, System.ComponentModel.PropertyChangedEventArgs args)
        {
            if (args.PropertyName is nameof(OnlineFieldOption.Enabled) or nameof(OnlineFieldOption.Overwrite)) UpdateAggregateChecks();
        }
        bool observingFields = false;
        content.Loaded += (_, _) =>
        {
            if (observingFields) return;
            observingFields = true;
            foreach (var field in options.Fields) field.PropertyChanged += OnFieldChanged;
            UpdateAggregateChecks();
        };
        content.Unloaded += (_, _) =>
        {
            if (!observingFields) return;
            observingFields = false;
            foreach (var field in options.Fields) field.PropertyChanged -= OnFieldChanged;
        };
        UpdateAggregateChecks();
        var methodLabel = new TextBlock { Text = L10n.T("写入方式"), TextWrapping = TextWrapping.Wrap, VerticalAlignment = VerticalAlignment.Center };
        table.Children.Add(all); table.Children.Add(methodLabel); table.Children.Add(overwriteAll);
        var rows = new List<(CheckBox Selected, ComboBox Method, CheckBox Overwrite)>();
        var optionTemplate = WrappedOptionTemplate();
        foreach (var field in options.Fields)
        {
            var selected = WrappedOptionCheckBox(field.Label);
            BindOption(selected, CheckBox.IsCheckedProperty, field, nameof(OnlineFieldOption.Enabled));
            var method = new ComboBox { MinWidth = 0, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, ItemTemplate = optionTemplate };
            method.Items.Add(L10n.T("存到标签"));
            if (field.SupportsFile) { method.Items.Add(L10n.T("存到文件")); method.Items.Add(L10n.T("存到标签和文件")); }
            BindOption(method, ComboBox.SelectedIndexProperty, field, nameof(OnlineFieldOption.WriteModeIndex));
            BindOption(method, Control.IsEnabledProperty, field, nameof(OnlineFieldOption.Enabled));
            var overwrite = WrappedOptionCheckBox(L10n.T("覆盖"));
            BindOption(overwrite, CheckBox.IsCheckedProperty, field, nameof(OnlineFieldOption.Overwrite));
            BindOption(overwrite, Control.IsEnabledProperty, field, nameof(OnlineFieldOption.Enabled));
            rows.Add((selected, method, overwrite));
            table.Children.Add(selected); table.Children.Add(method); table.Children.Add(overwrite);
        }
        bool? compactTable = null;
        void LayoutTable(double width)
        {
            // Use the actual dialog content width, not the window or screen.
            // Below 390 DIPs, put each field label above its method/overwrite.
            bool compact = width < 390;
            table.ColumnDefinitions[1].Width = new GridLength(Math.Clamp(width * 0.36, 160, 180));
            if (compactTable == compact) return;
            compactTable = compact;
            table.RowDefinitions.Clear();
            int headerRows = compact ? 2 : 1;
            for (int i = 0; i < headerRows + rows.Count * (compact ? 2 : 1); i++) table.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            Grid.SetRow(all, 0); Grid.SetColumn(all, 0); Grid.SetColumnSpan(all, compact ? 3 : 1);
            Grid.SetRow(methodLabel, compact ? 1 : 0); Grid.SetColumn(methodLabel, compact ? 0 : 1); Grid.SetColumnSpan(methodLabel, compact ? 2 : 1);
            Grid.SetRow(overwriteAll, compact ? 1 : 0); Grid.SetColumn(overwriteAll, 2);
            for (int i = 0; i < rows.Count; i++)
            {
                var row = rows[i];
                int first = headerRows + i * (compact ? 2 : 1);
                Grid.SetRow(row.Selected, first); Grid.SetColumn(row.Selected, 0); Grid.SetColumnSpan(row.Selected, compact ? 3 : 1);
                Grid.SetRow(row.Method, compact ? first + 1 : first); Grid.SetColumn(row.Method, compact ? 0 : 1); Grid.SetColumnSpan(row.Method, compact ? 2 : 1);
                Grid.SetRow(row.Overwrite, compact ? first + 1 : first); Grid.SetColumn(row.Overwrite, 2);
            }
        }
        LayoutTable(540);
        table.SizeChanged += (_, args) => { if (args.NewSize.Width > 0) LayoutTable(args.NewSize.Width); };
        content.Children.Add(table);
        var lyricMode = new ComboBox { Header = L10n.T("在线歌词形式"), MinWidth = 0, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch, ItemTemplate = optionTemplate };
        foreach (string label in new[] { "原文", "译文", "原文与译文分行", "原文与译文同一行", "译文在前、原文在后", "译文错开到下一句前" }) lyricMode.Items.Add(L10n.T(label));
        lyricMode.Items.Add(L10n.T("使用全局歌词形式"));
        lyricMode.SelectedIndex = options.InheritLyricMode ? OnlineApplicationOptions.LyricModes.Count : Math.Max(0, OnlineApplicationOptions.LyricModes.ToList().IndexOf(options.LyricTranslationMode));
        lyricMode.SelectionChanged += (_, _) =>
        {
            if (lyricMode.SelectedIndex < 0) return;
            bool inherit = lyricMode.SelectedIndex == OnlineApplicationOptions.LyricModes.Count;
            options.LyricTranslationMode = inherit ? ViewModel.LyricTranslationMode : OnlineApplicationOptions.LyricModes[lyricMode.SelectedIndex];
            options.InheritLyricMode = inherit;
        };
        if (!showNetwork)
        {
            var combine = WrappedOptionCheckBox(L10n.T("按字段优先级组合多个来源"));
            combine.IsChecked = options.CombineSources;
            combine.Checked += (_, _) => options.CombineSources = true;
            combine.Unchecked += (_, _) => options.CombineSources = false;
            content.Children.Add(combine);
        }
        content.Children.Add(lyricMode);
        var cleanup = new StackPanel { Spacing = 4 };
        foreach (var (label, property) in new[]
        {
            ("规范时间标签", nameof(OnlineApplicationOptions.NormalizeLyricTimestamps)),
            ("删除时间标签", nameof(OnlineApplicationOptions.RemoveLyricTimestamps)),
            ("删除空行", nameof(OnlineApplicationOptions.RemoveLyricBlankLines)),
            ("删除头部标签", nameof(OnlineApplicationOptions.RemoveLyricHeaders))
        })
        {
            var check = WrappedOptionCheckBox(L10n.T(label));
            BindOption(check, CheckBox.IsCheckedProperty, options, property);
            cleanup.Children.Add(check);
        }
        var script = new ComboBox { Header = L10n.T("译文简繁转换"), HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string label in new[] { "保留译文原样", "转为简体", "转为繁体" }) script.Items.Add(L10n.T(label));
        script.SelectedIndex = Math.Max(0, OnlineApplicationOptions.TranslationScripts.ToList().IndexOf(options.TranslationScript));
        script.SelectionChanged += (_, _) =>
        {
            if (script.SelectedIndex >= 0)
                options.TranslationScript = OnlineApplicationOptions.TranslationScripts[script.SelectedIndex];
        };
        cleanup.Children.Add(script);
        content.Children.Add(new Expander { Header = L10n.T("下载后处理歌词"), Content = cleanup, HorizontalAlignment = HorizontalAlignment.Stretch });
        var skip = WrappedOptionCheckBox(L10n.T("跳过标题含 instrumental、off vocal、伴奏、纯音乐等关键词的歌词"));
        BindOption(skip, CheckBox.IsCheckedProperty, options, nameof(OnlineApplicationOptions.SkipInstrumentalLyrics));
        content.Children.Add(skip);
        if (showNetwork)
        {
            var network = new NumberBox { Header = L10n.T("网络并发数（1–12）"), Minimum = 1, Maximum = 12, SmallChange = 1, LargeChange = 1, Value = options.NetworkConcurrency, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
            network.ValueChanged += (_, _) => { if (double.IsFinite(network.Value)) options.NetworkConcurrency = (int)Math.Clamp(Math.Round(network.Value), 1, 12); };
            network.LostFocus += (_, _) => network.Value = options.NetworkConcurrency;
            content.Children.Add(network);
            content.Children.Add(new TextBlock { Text = L10n.T("控制同时进行的网络请求数，默认 4；各平台自身的限速仍然生效。"), TextWrapping = TextWrapping.Wrap, Opacity = 0.7, MaxWidth = 640 });
        }
        return content;
    }

    private UIElement CreateOnlineProviderSelector(out Action apply)
    {
        var grid = new Grid { ColumnSpacing = 12, RowSpacing = 2, MinWidth = 0 };
        string[] labels = ["网易云", "QQ 音乐", "MusicBrainz", "iTunes", "酷狗", "酷我", "Last.fm", "VGMdb"];
        bool[] enabled = [ViewModel.SearchNetease, ViewModel.SearchQq, ViewModel.SearchMusicBrainz, ViewModel.SearchItunes, ViewModel.SearchKugou, ViewModel.SearchKuwo, ViewModel.SearchLastFm, ViewModel.SearchVgmdb];
        var boxes = labels.Select((label, i) => { var box = WrappedOptionCheckBox(L10n.T(label)); box.IsChecked = enabled[i]; return box; }).ToArray();
        foreach (var box in boxes) grid.Children.Add(box);
        int currentColumns = 0;
        void LayoutProviders(double width)
        {
            // At the expected 400–740 DIP widths this yields 2/3/4 columns.
            // Wrapping text also keeps translated provider labels complete.
            int columns = Math.Clamp((int)Math.Floor((width + grid.ColumnSpacing) / 152), 1, 4);
            if (columns == currentColumns) return;
            currentColumns = columns;
            grid.ColumnDefinitions.Clear(); grid.RowDefinitions.Clear();
            for (int i = 0; i < columns; i++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (int i = 0; i < (boxes.Length + columns - 1) / columns; i++) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            for (int i = 0; i < boxes.Length; i++) { Grid.SetRow(boxes[i], i / columns); Grid.SetColumn(boxes[i], i % columns); }
        }
        LayoutProviders(400);
        grid.SizeChanged += (_, args) => { if (args.NewSize.Width > 0) LayoutProviders(args.NewSize.Width); };
        apply = () =>
        {
            ViewModel.SearchNetease = boxes[0].IsChecked == true; ViewModel.SearchQq = boxes[1].IsChecked == true;
            ViewModel.SearchMusicBrainz = boxes[2].IsChecked == true; ViewModel.SearchItunes = boxes[3].IsChecked == true;
            ViewModel.SearchKugou = boxes[4].IsChecked == true; ViewModel.SearchKuwo = boxes[5].IsChecked == true;
            ViewModel.SearchLastFm = boxes[6].IsChecked == true; ViewModel.SearchVgmdb = boxes[7].IsChecked == true;
        };
        return grid;
    }
}
