using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private async void OnOpenAbout(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.IsIdle || IsAgentActive) return;
        var original = UsageNoticeWindow.ReadPreferences().Choice;
        var panel = new StackPanel { Spacing = 10, Margin = new Thickness(0, 0, 12, 0) };

        void Paragraph(string key) => panel.Children.Add(new TextBlock
        {
            Text = L10n.T(key), TextWrapping = TextWrapping.Wrap
        });

        static HyperlinkButton External(string key, string url) => new()
        {
            Content = L10n.T(key), NavigateUri = new Uri(url), Padding = new Thickness(0, 3, 0, 3)
        };

        static HyperlinkButton Document(string key, Action show)
        {
            var button = new HyperlinkButton { Content = L10n.T(key), Padding = new Thickness(0, 3, 0, 3) };
            button.Click += (_, _) => show();
            return button;
        }

        var version = typeof(App).Assembly.GetName().Version?.ToString(3);
        panel.Children.Add(new TextBlock { Text = $"{Brand.Name}  {version}", FontSize = 21, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
        Paragraph("给每首歌一个小窝。ฅ(•ω•)ฅ");
        Paragraph("Riffden 是开源、本地优先的音乐标签编辑与音乐库整理工具，采用 Rust 与 WinUI 3 开发。");
        Paragraph("部分功能设计与操作流程参照了 vinlxc 开发的《音乐标签》（MusicTag）。感谢原作者带来的设计启发。Riffden 独立开发与维护，与原作者及其产品不存在官方隶属、合作或授权关系。");
        panel.Children.Add(External("vinlxc ·《音乐标签》原始发布页", "https://www.cnblogs.com/vinlxc/p/11347744.html"));

        var online = new ToggleSwitch
        {
            Header = L10n.T("允许在线资料、封面与更新请求"),
            IsOn = original == "online",
            OnContent = L10n.T("允许联网"),
            OffContent = L10n.T("仅使用本地功能")
        };
        AutomationProperties.SetAutomationId(online, "AboutNetworkChoice");
        panel.Children.Add(online);
        Paragraph("在线查询会向所选服务发送搜索词、作品标识或图片请求。");
        Paragraph("软件采用 AGPL-3.0-only。第三方内容与组件适用各自的权利和许可。");
        var legal = new StackPanel { Spacing = 3 };
        legal.Children.Add(Document("开源许可证", () => LegalDocuments.Show("LICENSE")));
        legal.Children.Add(Document("第三方组件", () => LegalDocuments.Show("THIRD-PARTY-NOTICES.txt")));
        legal.Children.Add(Document("查看版权声明", LegalDocuments.ShowCopyright));
        legal.Children.Add(Document("隐私说明", () => LegalDocuments.Show("PRIVACY.md")));
        panel.Children.Add(legal);
        Paragraph("数据来源");
        Paragraph("Riffden 与各音乐平台无官方隶属、合作、赞助或背书关系。");
        foreach (var (label, url) in new[]
        {
            ("MusicBrainz", "https://musicbrainz.org/"),
            ("Cover Art Archive", "https://musicbrainz.org/doc/Cover_Art_Archive"),
            ("Apple iTunes Search API", "https://performance-partners.apple.com/search-api"),
            ("网易云音乐", "https://music.163.com/"),
            ("QQ 音乐", "https://y.qq.com/"),
            ("酷狗音乐", "https://www.kugou.com/"),
            ("酷我音乐", "https://www.kuwo.cn/"),
            ("Music data provided by Last.fm.", "https://www.last.fm/"),
            ("VGMdb · vgmdb.info", "https://vgmdb.net/")
        }) panel.Children.Add(External(label, url));
        panel.Children.Add(External("版权投诉与联系  report@bqiu.net", "mailto:report@bqiu.net"));
        var error = new TextBlock { TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
        panel.Children.Add(error);
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = L10n.T("关于与隐私"),
            Content = new ScrollViewer { Content = panel, MaxHeight = Math.Max(180, Root.ActualHeight - 240) },
            PrimaryButtonText = L10n.T("保存选择"), CloseButtonText = L10n.T("关闭"),
            DefaultButton = ContentDialogButton.Close, IsPrimaryButtonEnabled = false
        };
        online.Toggled += (_, _) => dialog.IsPrimaryButtonEnabled = online.IsOn != (original == "online");
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            online.IsEnabled = false;
            try
            {
                string mode = online.IsOn ? "online" : "local";
                await new CoreClient().ExecuteAsync("settings_save", new
                {
                    settings = new { network_choice = mode },
                    expected = new { network_choice = original }
                });
                if (mode == "local") StartupUpdate.IsOpen = false;
            }
            catch (Exception ex)
            {
                args.Cancel = true;
                online.IsEnabled = true;
                error.Text = L10n.ExceptionMessage(ex);
                error.Visibility = Visibility.Visible;
                error.StartBringIntoView();
            }
            finally { deferral.Complete(); }
        };
        await dialog.ShowAsync();
    }
}
