using System.Collections.ObjectModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Markup;

namespace MusicTag.WinUI;

internal static class FieldCreditView
{
    internal static void Set(TextBlock target, FieldCredit credit, string? context = null)
    {
        // Repeated lyric edits keep the same controls and current keyboard focus.
        // Uri.Equals ignores the fragment, which can identify the song.
        string current = string.Concat(context, "\n", credit.Text, "\n", credit.Page?.AbsoluteUri);
        if (target.Tag is string previous && previous == current) return;
        target.Tag = current;
        target.Inlines.Clear();
        if (!string.IsNullOrEmpty(context)) target.Inlines.Add(new Run { Text = context + " · " });
        var text = new Run { Text = credit.Text };
        if (credit.Page is { } page)
        {
            var link = new Hyperlink { NavigateUri = page };
            link.Inlines.Add(text);
            target.Inlines.Add(link);
        }
        else target.Inlines.Add(text);
        ToolTipService.SetToolTip(target, credit.CanOpen ? credit.PageLabel : credit.Text);
    }
}

public sealed partial class MainWindow
{
    private async void OnComposeSources(object sender, RoutedEventArgs e) => await ShowSourceCompositionAsync(null);

    private static DataTemplate CompositionTemplate(bool candidate, bool readOnly)
    {
        // Only constant markup is interpolated. Values and validated pages
        // arrive through bindings even when a candidate was supplied by a caller.
        string details = candidate
            ? "<TextBlock Text='{Binding Display}' TextWrapping='Wrap'/><TextBlock Text='{Binding ScoreDisplay}' FontSize='11' Opacity='0.7' TextWrapping='Wrap'/>"
            : "<TextBlock Text='{Binding Label}' FontWeight='SemiBold'/><TextBlock Text='{Binding Display}' MaxHeight='100' TextWrapping='Wrap'/>";
        string editable = readOnly ? "False" : "True";
        return (DataTemplate)XamlReader.Load($$"""
            <DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'>
              <Grid ColumnSpacing='8' Padding='2,5'>
                <Grid.ColumnDefinitions><ColumnDefinition Width='Auto'/><ColumnDefinition Width='*'/></Grid.ColumnDefinitions>
                <CheckBox IsChecked='{Binding Selected,Mode=TwoWay}' IsEnabled='{{editable}}'/>
                <StackPanel Grid.Column='1' Spacing='2'>
                  {{details}}
                  <Grid ColumnSpacing='8'>
                    <Grid.ColumnDefinitions><ColumnDefinition Width='*'/><ColumnDefinition Width='Auto'/></Grid.ColumnDefinitions>
                    <TextBlock Text='{Binding SourceDisplay}' FontSize='12' TextWrapping='Wrap' VerticalAlignment='Center'/>
                    <HyperlinkButton Grid.Column='1' NavigateUri='{Binding Credit.Page}'
                                     IsEnabled='{Binding Credit.CanOpen}' MinHeight='24' Padding='2,1'>
                      <TextBlock Text='{Binding Credit.PageLabel}' FontSize='12' TextWrapping='Wrap' MaxWidth='150'/>
                    </HyperlinkButton>
                  </Grid>
                </StackPanel>
              </Grid>
            </DataTemplate>
            """);
    }

    private async Task ShowSourceCompositionAsync(SearchResult[]? selected, bool agent = false)
    {
        if (!agent && !ViewModel.SingleSelection) { ViewModel.Error = "请选择一首本地音乐以预览多来源组合。"; return; }
        var query = new TextBox { Header = L10n.T("搜索词"), Text = ViewModel.SearchQuery };
        var mode = new ComboBox { Header = L10n.T("填入方式"), HorizontalAlignment = HorizontalAlignment.Stretch };
        mode.Items.Add(L10n.T("只补齐空字段")); mode.Items.Add(L10n.T("覆盖所选字段")); mode.SelectedIndex = 0;
        var lyrics = new CheckBox { Content = L10n.T("歌词"), IsChecked = true };
        var cover = new CheckBox { Content = L10n.T("封面"), IsChecked = true };
        var automatic = new Button { Content = L10n.T("自动选择并组合") };
        var manual = new Button { Content = L10n.T("组合勾选候选") };
        var cancel = new Button { Content = L10n.T("取消任务"), IsEnabled = false };
        var actions = CreateWrappingDialogOptions([automatic, manual, cancel, lyrics, cover]);
        var candidates = new ListView { ItemsSource = ViewModel.SourceMergeCandidates, Height = 150, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            SelectionMode = ListViewSelectionMode.None, ItemTemplate = CompositionTemplate(true, agent) };
        var rows = new ListView { ItemsSource = ViewModel.SourceMergeRows, Height = 230, HorizontalContentAlignment = HorizontalAlignment.Stretch,
            SelectionMode = ListViewSelectionMode.None, ItemTemplate = CompositionTemplate(false, agent) };
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 720, IsTextSelectionEnabled = true };
        var content = new StackPanel { Spacing = 10, MinWidth = 0 };
        if (agent)
        {
            // The agent owns the checkboxes, but a user can still inspect a source.
            content.Children.Add(candidates);
            content.Children.Add(rows);
            ShowAgentReviewSurface("compose", L10n.T("多来源字段组合"), content, () =>
            {
                candidates.Visibility = ViewModel.SourceMergeCandidates.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
                rows.Visibility = ViewModel.SourceMergeRows.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
            });
            return;
        }
        content.Children.Add(new TextBlock { Text = L10n.T("每个字段按设置中的来源顺序取首个非空值。自动匹配证据不足时仅显示候选；请人工核对后勾选候选，再生成组合预览。填入后仍需保存标签。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 720, Opacity = 0.75 });
        foreach (var item in new UIElement[] { query, mode, actions, candidates, rows, message }) content.Children.Add(item);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("多来源字段组合"), Content = scroll, PrimaryButtonText = L10n.T("填入勾选字段"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false };
        var detachLayout = ConfigureScrollableDialogLayout(dialog, scroll);
        async Task PreviewAsync(SearchResult[]? candidatesToUse)
        {
            if (candidatesToUse is { Length: > 0 } && (candidatesToUse.Length > 8 || candidatesToUse.GroupBy(candidate => candidate.Provider, StringComparer.OrdinalIgnoreCase).Any(group => group.Count() > 1)))
            {
                message.Text = L10n.T("每个来源只能选择一个候选，最多组合八个来源。请取消同来源重复勾选。"); return;
            }
            automatic.IsEnabled = manual.IsEnabled = query.IsEnabled = mode.IsEnabled = lyrics.IsEnabled = cover.IsEnabled = false;
            cancel.IsEnabled = true; dialog.IsPrimaryButtonEnabled = false;
            await ViewModel.PreviewSourceMergeAsync(query.Text, mode.SelectedIndex == 0 ? "fill_empty" : "overwrite", candidatesToUse, lyrics.IsChecked == true, cover.IsChecked == true);
            message.Text = (ViewModel.HasError ? ViewModel.Error : ViewModel.Status) + (ViewModel.OperationDetails.Count > 0 ? "\n" + string.Join("\n", ViewModel.OperationDetails) : "");
            automatic.IsEnabled = manual.IsEnabled = query.IsEnabled = mode.IsEnabled = lyrics.IsEnabled = cover.IsEnabled = true;
            cancel.IsEnabled = false; dialog.IsPrimaryButtonEnabled = !ViewModel.HasError && ViewModel.IsIdle && ViewModel.SourceMergeRows.Count > 0;
        }
        automatic.Click += async (_, _) => await PreviewAsync(null);
        manual.Click += async (_, _) =>
        {
            var chosen = ViewModel.SourceMergeCandidates.Where(c => c.Selected).Select(c => c.Candidate).ToArray();
            if (chosen.Length == 0) { message.Text = L10n.T("请先勾选经过核对的候选资料。"); return; }
            await PreviewAsync(chosen);
        };
        cancel.Click += async (_, _) => await ViewModel.CancelAsync();
        query.TextChanged += (_, _) => dialog.IsPrimaryButtonEnabled = false;
        mode.SelectionChanged += (_, _) => dialog.IsPrimaryButtonEnabled = false;
        lyrics.Checked += (_, _) => dialog.IsPrimaryButtonEnabled = false; lyrics.Unchecked += (_, _) => dialog.IsPrimaryButtonEnabled = false;
        cover.Checked += (_, _) => dialog.IsPrimaryButtonEnabled = false; cover.Unchecked += (_, _) => dialog.IsPrimaryButtonEnabled = false;
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral(); await ViewModel.ApplySourceMergeAsync(); args.Cancel = ViewModel.HasError; message.Text = ViewModel.Error; deferral.Complete();
        };
        dialog.Closing += async (_, args) => { if (ViewModel.IsBusy) { args.Cancel = true; await ViewModel.CancelAsync(); } };
        ViewModel.SourceMergeRows.Clear(); ViewModel.SourceMergeCandidates.Clear();
        if (selected is { Length: > 0 }) dialog.Opened += async (_, _) => await PreviewAsync(selected);
        try { await ShowManualAgentReviewDialogAsync(dialog); }
        finally { detachLayout(); }
    }

    private static readonly (string Id, string Label)[] CompositionProviders = [("netease", "网易云音乐"), ("qq", "QQ 音乐"), ("musicbrainz", "MusicBrainz"), ("itunes", "iTunes"), ("kugou", "酷狗"), ("kuwo", "酷我"), ("lastfm", "Last.fm"), ("vgmdb", "VGMdb")];
    private UIElement CreateSourcePrioritySettings(out Func<Dictionary<string,string[]>> save, out Action reload)
    {
        var content = new StackPanel { Spacing = 12 };
        content.Children.Add(new TextBlock { Text = L10n.T("为每个字段勾选可用来源，并拖动调整先后顺序。首个非空值优先；全部不选表示不组合该字段。默认在线来源开关仍控制网络请求。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 480, Opacity = 0.7 });
        var lists = new Dictionary<string, ObservableCollection<ProviderOrderChoice>>();
        var initialValues = new Dictionary<string, string[]>();
        var originalPriorities = new Dictionary<string, string[]>();
        foreach (var (key, label) in new[] { ("TITLE", "标题"), ("ARTIST", "艺术家"), ("ALBUM", "专辑"), ("DATE", "年份 / 日期"), ("TRACKNUMBER", "音轨"), ("DISCNUMBER", "碟号"), ("GENRE", "流派"), ("COMMENT", "备注"), ("LYRICS", "歌词"), ("COVER", "封面") })
        {
            var values = new ObservableCollection<ProviderOrderChoice>(); lists[key] = values;
            var list = new ListView { ItemsSource = values, CanDragItems = true, CanReorderItems = true, AllowDrop = true, SelectionMode = ListViewSelectionMode.Single, MaxHeight = 300 };
            list.ItemTemplate = (DataTemplate)XamlReader.Load("<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'><CheckBox Content='{Binding Label}' IsChecked='{Binding Enabled,Mode=TwoWay}' Padding='4,2'/></DataTemplate>");
            var up = new Button { Content = L10n.T("上移") }; var down = new Button { Content = L10n.T("下移") };
            var controls = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 }; controls.Children.Add(up); controls.Children.Add(down);
            void Move(int step) { if (list.SelectedItem is not ProviderOrderChoice selected) return; int index = values.IndexOf(selected), next = index + step; if (next >= 0 && next < values.Count) { values.Move(index, next); list.SelectedItem = selected; } }
            up.Click += (_, _) => Move(-1); down.Click += (_, _) => Move(1);
            var body = new StackPanel { Spacing = 6 }; body.Children.Add(list); body.Children.Add(controls);
            content.Children.Add(new Expander { Header = L10n.T(label), Content = body, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch });
        }
        save = () =>
        {
            var saved = originalPriorities.ToDictionary(p => p.Key, p => p.Value.ToArray());
            foreach (var (key, choices) in lists)
            {
                var current = choices.Where(choice => choice.Enabled).Select(choice => choice.Id).ToArray();
                if (!current.SequenceEqual(initialValues[key])) saved[key] = current;
            }
            return saved;
        };
        reload = () =>
        {
            originalPriorities = ViewModel.SourceFieldPriority.ToDictionary(p => p.Key, p => p.Value.ToArray());
            foreach (var (key, values) in lists)
            {
                values.Clear(); var order = ViewModel.FieldPriority(key);
                initialValues[key] = order.ToArray();
                foreach (string id in order.Concat(CompositionProviders.Select(p => p.Id)).Distinct().Where(id => CompositionProviders.Any(p => p.Id == id)))
                    values.Add(new ProviderOrderChoice { Id = id, Label = L10n.T(CompositionProviders.First(p => p.Id == id).Label), Enabled = order.Contains(id) });
            }
        };
        reload();
        return new Expander { Header = L10n.T("多来源字段优先级"), Content = content, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
    }
}
public sealed class ProviderOrderChoice
{
    public string Id { get; set; } = "";
    public string Label { get; set; } = "";
    public bool Enabled { get; set; }
}
