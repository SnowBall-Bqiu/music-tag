using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Storage;
using Windows.Storage.Streams;
using Windows.System;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private static StackPanel OnlineContentNotice()
    {
        var more = new HyperlinkButton
        {
            Content = L10n.T("查看版权声明"), Padding = new Thickness(0, 4, 0, 4),
            HorizontalAlignment = HorizontalAlignment.Left
        };
        more.Click += (_, _) => LegalDocuments.ShowCopyright();
        var note = new TextBlock
        {
            Text = L10n.T("在线资料来自第三方服务，相关权利归各自权利人所有。请尊重创作者的劳动成果。"),
            TextWrapping = TextWrapping.Wrap, FontSize = 12, Opacity = 0.85
        };
        AutomationProperties.SetAutomationId(note, "OnlineContentCredit");
        AutomationProperties.SetAutomationId(more, "OnlineCopyrightNotice");
        return new StackPanel { Spacing = 2, Children = { note, more } };
    }

    private static void UpdateOriginalPage(HyperlinkButton button, string provider, Uri? page)
    {
        button.Visibility = Visibility.Collapsed;
        button.ClearValue(HyperlinkButton.NavigateUriProperty);
        button.Content = "";
        if (page is null) return;
        button.Content = SourceAttribution.LinkText(provider);
        button.NavigateUri = page;
        button.Visibility = Visibility.Visible;
    }

    private static void ConfigureOnlineResults(ListView results, bool artwork)
    {
        string credit = artwork ? nameof(SearchResult.CoverCredit) : nameof(SearchResult.SourceCredit);
        results.ItemTemplate = (DataTemplate)Microsoft.UI.Xaml.Markup.XamlReader.Load(
            "<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation' xmlns:x='http://schemas.microsoft.com/winfx/2006/xaml'>" +
            "<StackPanel Padding='4,6'><TextBlock Text='{Binding Title}' FontWeight='SemiBold' TextWrapping='Wrap'/>" +
            "<TextBlock Text='{Binding ArtistAlbum}' FontSize='12' Opacity='0.8' TextWrapping='Wrap'/>" +
            "<TextBlock Text='{Binding " + credit + "}' FontSize='12' TextWrapping='Wrap'/>" +
            "<HyperlinkButton x:Name='OriginalSourcePage' Padding='0,2' FontSize='12' Visibility='Collapsed'/>" +
            "</StackPanel></DataTemplate>");
        void BindLink(ContainerContentChangingEventArgs args)
        {
            if (FindReviewControl<HyperlinkButton>(args.ItemContainer, "OriginalSourcePage") is not { } button) return;
            // Virtualized result rows must never retain the preceding song's link.
            var item = args.InRecycleQueue ? null : args.Item as SearchResult;
            UpdateOriginalPage(button, item?.Provider ?? "", item?.SourcePage);
        }
        results.ContainerContentChanging += (_, args) =>
        {
            BindLink(args);
            if (!args.InRecycleQueue && args.Phase == 0)
                args.RegisterUpdateCallback(1, (_, next) => BindLink(next));
        };
    }

    private static void ShowAppliedSources(StackPanel panel, IReadOnlyList<SourceAttribution.AppliedField> fields)
    {
        panel.Children.Clear();
        panel.Visibility = fields.Count == 0 ? Visibility.Collapsed : Visibility.Visible;
        foreach (var group in fields.GroupBy(field => (field.Provider, field.Page, field.Credit, field.Destination)))
        {
            string labels = string.Join(" / ", group.Select(field => field.Label));
            panel.Children.Add(new TextBlock
            {
                Text = $"{labels} · {group.Key.Credit} · {group.Key.Destination}",
                TextWrapping = TextWrapping.Wrap, FontSize = 12
            });
            if (group.Key.Page is not null)
            {
                var button = new HyperlinkButton { Padding = new Thickness(0, 2, 0, 2), FontSize = 12 };
                UpdateOriginalPage(button, group.Key.Provider, group.Key.Page);
                panel.Children.Add(button);
            }
        }
    }

    private async void OnOpenCoverSearch(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        string[] originalSelection = ViewModel.Selection.Select(file => file.Path).ToArray();
        var query = new TextBox { PlaceholderText = L10n.T("输入歌曲、专辑或艺术家"), Text = ViewModel.SearchQuery };
        var kind = new ComboBox { SelectedValuePath = "Tag", MinWidth = 120 };
        kind.Items.Add(new ComboBoxItem { Content = L10n.T("歌曲"), Tag = "song" });
        kind.Items.Add(new ComboBoxItem { Content = L10n.T("专辑"), Tag = "album" });
        kind.Items.Add(new ComboBoxItem { Content = L10n.T("艺术家"), Tag = "artist" });
        kind.SelectedIndex = 0;
        var search = new Button { Content = L10n.T("搜索") };
        var cancel = new Button { Content = L10n.T("取消搜索"), IsEnabled = false };
        var controls = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        foreach (var control in new UIElement[] { kind, search, cancel }) controls.Children.Add(control);
        var providers = CreateOnlineProviderSelector(out var applyProviders);
        var results = new ListView { SelectionMode = ListViewSelectionMode.Single, Height = 216 };
        ConfigureOnlineResults(results, artwork: true);
        var thumbnail = new Image { Height = 128, Stretch = Stretch.Uniform, Visibility = Visibility.Collapsed };
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var preview = new TextBlock { TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
        var retry = new Button { Content = L10n.T("重试预览") };
        var other = new Button();
        var recovery = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8, Visibility = Visibility.Collapsed };
        recovery.Children.Add(retry);
        recovery.Children.Add(other);
        var content = new StackPanel { Spacing = 10 };
        foreach (var item in new UIElement[] { query, controls, providers, OnlineContentNotice(), message, results, preview, recovery, thumbnail })
            content.Children.Add(item);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = L10n.T("在线查找封面"), Content = scroll,
            PrimaryButtonText = L10n.T("加入编辑区"), CloseButtonText = L10n.T("关闭"),
            IsPrimaryButtonEnabled = false
        };

        var pictures = new Dictionary<SearchResult, Picture>();
        SearchResult[] candidates = [];
        SearchResult? alternative = null;
        bool cancelled = false;
        void ResetPreview()
        {
            alternative = null;
            preview.Text = "";
            preview.Visibility = recovery.Visibility = Visibility.Collapsed;
            cancelled = false;
        }
        Picture? selectedPicture = null;
        Picture? approvedPicture = null;
        bool loading = false;
        void SetLoading(bool value)
        {
            loading = value;
            query.IsEnabled = kind.IsEnabled = search.IsEnabled = results.IsEnabled = !value;
            if (providers is Panel panel)
                foreach (var control in panel.Children.OfType<Control>()) control.IsEnabled = !value;
            cancel.IsEnabled = value;
            dialog.IsPrimaryButtonEnabled = !value && selectedPicture is not null && originalSelection.Length > 0;
        }

        async Task LoadThumbnailAsync()
        {
            if (loading || IsAgentActive) return;
            ResetPreview();
            selectedPicture = null;
            thumbnail.Source = null;
            thumbnail.Visibility = Visibility.Collapsed;
            dialog.IsPrimaryButtonEnabled = false;
            if (results.SelectedItem is not SearchResult candidate || string.IsNullOrWhiteSpace(candidate.CoverUrl)) return;
            SetLoading(true);
            try
            {
                bool loaded = await ViewModel.RunAsync("正在载入封面预览…", async () =>
                {
                    if (!pictures.TryGetValue(candidate, out var picture))
                        picture = await ViewModel.Core.ExecuteAsync<Picture>("cover_download", new { url = candidate.CoverUrl });
                    if (cancelled) return;
                    using var stream = new InMemoryRandomAccessStream();
                    using (var writer = new DataWriter(stream.GetOutputStreamAt(0)))
                    {
                        writer.WriteBytes(picture.Data);
                        await writer.StoreAsync();
                    }
                    stream.Seek(0);
                    var source = new BitmapImage { DecodePixelWidth = 256 };
                    await source.SetSourceAsync(stream);
                    if (cancelled || !ReferenceEquals(results.SelectedItem, candidate)) return;
                    // Cache only a successfully decoded preview of the selected result.
                    if (!pictures.ContainsKey(candidate))
                    {
                        while (pictures.Count > 0 && pictures.Values.Sum(p => (long)p.Data.Length) + picture.Data.Length > 32 * 1024 * 1024)
                            pictures.Remove(pictures.Keys.First());
                        pictures[candidate] = picture;
                    }
                    thumbnail.Source = source;
                    thumbnail.Visibility = Visibility.Visible;
                    selectedPicture = picture;
                });
                if (!loaded || selectedPicture is null)
                {
                    pictures.Remove(candidate);
                    preview.Text = cancelled ? L10n.T("任务已取消，编辑内容已保留。") : (ViewModel.HasError ? ViewModel.Error : ViewModel.Status);
                    preview.Visibility = recovery.Visibility = Visibility.Visible;
                    alternative = SearchResult.OtherCoverSource(candidates, results.SelectedIndex);
                    other.Visibility = alternative is null ? Visibility.Collapsed : Visibility.Visible;
                    if (alternative is not null) other.Content = L10n.F("查看 {0} 的结果", alternative.ProviderLabel);
                }
            }
            finally { SetLoading(false); }
        }

        async Task SearchAsync()
        {
            if (loading || IsAgentActive) return;
            SetLoading(true);
            pictures.Clear();
            ResetPreview();
            message.Text = "";
            candidates = [];
            selectedPicture = null;
            results.ItemsSource = null;
            thumbnail.Source = null;
            thumbnail.Visibility = Visibility.Collapsed;
            try
            {
                bool searched = await ViewModel.RunAsync("正在搜索在线封面…", async () =>
                {
                    if (string.IsNullOrWhiteSpace(query.Text))
                        throw new InvalidOperationException(L10n.T("请输入歌曲、专辑或艺术家"));
                    applyProviders();
                    var activeProviders = ViewModel.OnlineCoverProviders();
                    if (activeProviders.Length == 0)
                        throw new InvalidOperationException(L10n.T("请至少选择一个搜索来源。"));
                    var data = await ViewModel.Core.ExecuteAsync("cover_search",
                        new { query = query.Text, kind = kind.SelectedValue as string ?? "song", providers = activeProviders });
                    if (cancelled) return;
                    candidates = data.GetProperty("results").Deserialize<SearchResult[]>(CoreClient.JsonOptions) ?? [];
                    results.ItemsSource = candidates;
                    var errors = data.GetProperty("errors").EnumerateArray()
                        .Select(error => $"{error.GetProperty("provider").GetString()}: {error.GetProperty("message").GetString()}");
                    var modes = data.GetProperty("search_modes").EnumerateObject().ToArray();
                    var albums = modes.Where(kv => kv.Value.GetString() == "artist_albums").Select(kv => kv.Name).ToArray();
                    if (albums.Length > 0) errors = errors.Prepend(L10n.F("以下来源检索艺术家发行的专辑封面：{0}", string.Join(", ", albums)));
                    var fallback = modes.Where(kv => kv.Value.GetString() == "song_filter").Select(kv => kv.Name).ToArray();
                    if (fallback.Length > 0) errors = errors.Prepend(L10n.F("以下来源从歌曲结果中筛选封面：{0}", string.Join(", ", fallback)));
                    var notices = candidates.SelectMany(c => c.Warnings).Distinct().Select(L10n.T);
                    message.Text = string.Join("\n", errors.Concat(notices).Prepend(
                        L10n.F("找到 {0} 张候选封面。", candidates.Length)));
                });
                if (!searched || cancelled) message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            }
            finally { SetLoading(false); }
            if (!cancelled && results.Items.Count != 0) results.SelectedIndex = 0;
        }

        results.SelectionChanged += async (_, _) => await LoadThumbnailAsync();
        retry.Click += async (_, _) => await LoadThumbnailAsync();
        other.Click += (_, _) =>
        {
            if (loading || IsAgentActive || alternative is not { } next) return;
            results.SelectedItem = next;
            results.ScrollIntoView(next);
        };
        search.Click += async (_, _) => await SearchAsync();
        query.KeyDown += async (_, args) =>
        {
            if (args.Key != VirtualKey.Enter) return;
            args.Handled = true;
            await SearchAsync();
        };
        cancel.Click += async (_, _) =>
        {
            cancelled = true;
            await ViewModel.CancelAsync();
        };
        dialog.Closing += async (_, args) =>
        {
            if (!loading) return;
            cancelled = true;
            args.Cancel = true;
            await ViewModel.CancelAsync();
        };
        dialog.PrimaryButtonClick += (_, args) =>
        {
            args.Cancel = loading || selectedPicture is null || IsAgentActive;
            if (!args.Cancel) approvedPicture = selectedPicture;
        };

        var detachLayout = ConfigureOnlineDialogLayout(dialog, scroll);
        try { await ShowManualAgentReviewDialogAsync(dialog); }
        finally { detachLayout(); }
        if (approvedPicture is null) return;
        if (IsAgentActive || !originalSelection.SequenceEqual(ViewModel.Selection.Select(file => file.Path), StringComparer.OrdinalIgnoreCase))
            throw new InvalidOperationException(L10n.T("音乐选区已改变，请重新选择封面。"));
        await ViewModel.AddAudioPicturesAsync([approvedPicture]);
        CoverSection.StartBringIntoView();
    });

    private static string ViewedCoverFolder => System.IO.Path.Combine(System.IO.Path.GetTempPath(), "Riffden-ViewedCovers");
    private static void CleanupViewedCovers() => ViewedCoverCache.Cleanup(ViewedCoverFolder, DateTime.UtcNow);

    private async void OnOpenFullCover(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        if (IsAgentActive) return;
        var picture = CoverList.SelectedItem as Picture ?? ViewModel.Pictures.FirstOrDefault();
        if (picture is null)
            throw new InvalidOperationException(L10n.T("没有可导出的封面。"));
        await ViewModel.RunAsync("正在打开原始封面…", () =>
            ViewedCoverCache.OpenAsync(ViewedCoverFolder, ViewModel.Core, picture, async path =>
                await Launcher.LaunchFileAsync(await StorageFile.GetFileFromPathAsync(path))));
    });

    private async void OnOpenTrackReference(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        if (IsAgentActive) return;
        if (!ViewModel.SingleSelection) throw new InvalidOperationException(L10n.T("请选择一首音乐。"));
        string path = ViewModel.Selection[0].Path;
        JsonElement reference = default;
        string? invalid = null, version = null;
        if (!await ViewModel.RunAsync("正在读取在线曲目关联…", async () =>
        {
            var result = await ViewModel.Core.ExecuteAsync("track_reference", new { path });
            reference = result.GetProperty("reference");
            version = result.GetProperty("source_version").GetString();
            if (result.TryGetProperty("reference_error", out var error))
                invalid = L10n.Message(error.GetString() ?? "") + "\n" + result.GetProperty("invalid_values").ToString();
        })) return;

        var provider = new ComboBox { Header = L10n.T("在线来源"), SelectedValuePath = "Tag", HorizontalAlignment = HorizontalAlignment.Stretch };
        (string Key, string Label)[] sources =
        [
            ("netease", "网易云"), ("qq", "QQ 音乐"), ("musicbrainz", "MusicBrainz"), ("itunes", "iTunes"),
            ("kugou", "酷狗"), ("kuwo", "酷我"), ("lastfm", "Last.fm"), ("vgmdb", "VGMdb")
        ];
        foreach (var source in sources)
            provider.Items.Add(new ComboBoxItem { Content = L10n.T(source.Label), Tag = source.Key });
        var id = new TextBox { Header = L10n.T("曲目 ID") };
        bool hasReference = reference.ValueKind == JsonValueKind.Object;
        if (hasReference)
        {
            provider.SelectedValue = reference.GetProperty("provider").GetString();
            id.Text = reference.GetProperty("id").GetString() ?? "";
        }
        var resolve = new Button { Content = L10n.T("解析已保存的关联"), IsEnabled = hasReference };
        var message = new TextBlock { Text = invalid ?? "", TextWrapping = TextWrapping.Wrap, MaxWidth = 480, IsTextSelectionEnabled = true };
        var page = new HyperlinkButton { Visibility = Visibility.Collapsed };
        var content = new StackPanel { Spacing = 10, MinWidth = 360 };
        content.Children.Add(new TextBlock { Text = path, TextWrapping = TextWrapping.Wrap, MaxWidth = 480 });
        foreach (var control in new UIElement[] { provider, id, resolve, message, page, OnlineContentNotice() }) content.Children.Add(control);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = L10n.T("在线曲目关联"), Content = scroll,
            PrimaryButtonText = L10n.T("保存关联"), SecondaryButtonText = L10n.T("清除关联"),
            CloseButtonText = L10n.T("关闭"), IsSecondaryButtonEnabled = hasReference || invalid is not null
        };
        bool save = false, clear = false;
        void UpdateSave() => dialog.IsPrimaryButtonEnabled =
            !ViewModel.IsBusy && provider.SelectedValue is string && !string.IsNullOrWhiteSpace(id.Text);
        void ReferenceEdited()
        {
            UpdateOriginalPage(page, "", null);
            message.Text = invalid ?? "";
            UpdateSave();
        }
        provider.SelectionChanged += (_, _) => ReferenceEdited();
        id.TextChanged += (_, _) => ReferenceEdited();
        UpdateSave();
        resolve.Click += async (_, _) =>
        {
            if (ViewModel.IsBusy || IsAgentActive) return;
            var initialProvider = provider.SelectedValue;
            var initialId = id.Text;
            UpdateOriginalPage(page, "", null);
            message.Text = "";
            resolve.IsEnabled = dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = false;
            try
            {
                bool resolved = await ViewModel.RunAsync("正在解析在线曲目关联…", async () =>
                {
                    var result = await ViewModel.Core.ExecuteAsync("resolve_track_reference", new { path });
                    var track = result.GetProperty("track").Deserialize<SearchResult>(CoreClient.JsonOptions);
                    if (track is not null && Equals(initialProvider, provider.SelectedValue) && initialId == id.Text)
                    {
                        message.Text = $"{track.Title}\n{track.Subtitle}";
                        UpdateOriginalPage(page, track.Provider, track.SourcePage);
                    }
                });
                if (!resolved) message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            }
            finally { resolve.IsEnabled = dialog.IsSecondaryButtonEnabled = hasReference; UpdateSave(); }
        };
        dialog.Closing += async (_, args) =>
        {
            if (!ViewModel.IsBusy) return;
            args.Cancel = true;
            await ViewModel.CancelAsync();
        };
        dialog.PrimaryButtonClick += (_, _) => save = !IsAgentActive && provider.SelectedValue is string;
        dialog.SecondaryButtonClick += (_, _) => clear = !IsAgentActive && (hasReference || invalid is not null);
        var detachLayout = ConfigureOnlineDialogLayout(dialog, scroll);
        try { await ShowManualAgentReviewDialogAsync(dialog); }
        finally { detachLayout(); }
        if (!save && !clear) return;
        if (IsAgentActive || !ViewModel.SingleSelection
            || !path.Equals(ViewModel.Selection[0].Path, StringComparison.OrdinalIgnoreCase))
            throw new InvalidOperationException(L10n.T("音乐选区已改变，请重新打开曲目关联。"));
        ViewModel.AgentEnsureKnownState([path]);
        var args = new { path, source_version = version, provider = clear ? null : provider.SelectedValue as string, id = clear ? null : id.Text };
        await ViewModel.RunAsync("正在保存在线曲目关联…", async () =>
        {
            var result = await ViewModel.Core.ExecuteAsync("write_track_reference", args);
            await ViewModel.SyncAgentFilesAsync("write_track_reference", result);
        });
    });
}

public sealed partial class MainViewModel
{
    internal string[] OnlineCoverProviders() => EnabledProviders();
}
