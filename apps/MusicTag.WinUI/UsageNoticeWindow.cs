using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using System.Globalization;
using System.IO;
using System.Text.Json;
using Windows.System;

namespace MusicTag.WinUI;

// A separate window keeps the editor, tray, IPC and startup update check dormant
// until a choice is saved in the same data directory used by the CLI.
internal sealed partial class UsageNoticeWindow : Window
{
    private bool _finished;

    internal UsageNoticeWindow(Action startSession)
    {
        Title = Brand.Name + " · " + L10n.T("使用前请确认");
        SystemBackdrop = new MicaBackdrop();
        Brand.ApplyWindowIcon(AppWindow);
        var root = new Grid { Padding = new Thickness(28, 22, 28, 22), RowSpacing = 18 };
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        var body = new StackPanel { Spacing = 12, Margin = new Thickness(0, 0, 12, 0) };
        var heading = Paragraph("音乐与第三方内容", 22);
        heading.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        body.Children.Add(heading);
        body.Children.Add(Paragraph("Riffden 是独立工具，与各音乐平台没有官方隶属或合作关系。"));
        body.Children.Add(Paragraph("音乐、歌词、译文与封面归各自权利人所有。软件的 AGPL-3.0-only 许可不涵盖这些内容。请确认你有权使用相关内容，并遵守来源平台的条款。"));
        body.Children.Add(Paragraph("在线查询会向所选服务发送搜索词、作品标识或图片请求。"));
        var contact = Paragraph("版权投诉与联系  report@bqiu.net");
        contact.IsTextSelectionEnabled = true;
        AutomationProperties.SetAutomationId(contact, "UsageNoticeContact");
        body.Children.Add(contact);
        body.Children.Add(Paragraph("仅本地模式会阻止在线资料、封面和更新请求。可在“关于与隐私”中更改选择。", 13));
        var rights = new HyperlinkButton { Content = L10n.T("查看版权声明"), Padding = new Thickness(0, 4, 0, 4) };
        AutomationProperties.SetAutomationId(rights, "UsageNoticeCopyright");
        rights.Click += (_, _) => LegalDocuments.ShowCopyright();
        body.Children.Add(rights);
        var error = new TextBlock { TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
        body.Children.Add(error);
        root.Children.Add(new ScrollViewer {
            Content = body,
            HorizontalScrollMode = ScrollMode.Disabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled
        });

        var cancel = new Button { Content = L10n.T("退出"), MinWidth = 74 };
        var local = new Button { Content = L10n.T("仅使用本地功能"), MinWidth = 124 };
        AutomationProperties.SetAutomationId(local, "UsageNoticeLocal");
        var confirm = new Button {
            Content = L10n.T("确认并继续"), MinWidth = 132,
            Style = (Style)Application.Current.Resources["AccentButtonStyle"]
        };
        AutomationProperties.SetAutomationId(cancel, "UsageNoticeExit");
        AutomationProperties.SetAutomationId(confirm, "UsageNoticeConfirm");
        var actions = new StackPanel {
            Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right,
            Spacing = 10, Children = { cancel, local, confirm }
        };
        Grid.SetRow(actions, 1);
        root.Children.Add(actions);
        cancel.Click += (_, _) => Close();
        confirm.Click += async (_, _) => await ChooseAsync("online");
        local.Click += async (_, _) => await ChooseAsync("local");

        async Task ChooseAsync(string mode)
        {
            if (_finished || !confirm.IsEnabled) return;
            cancel.IsEnabled = local.IsEnabled = confirm.IsEnabled = false;
            try
            {
                await new CoreClient().ExecuteAsync("settings_save", new
                {
                    settings = new { network_choice = mode },
                    expected = new { network_choice = "ask" }
                });
            }
            catch (Exception ex)
            {
                if (_finished) return;
                error.Text = L10n.ExceptionMessage(ex);
                error.Visibility = Visibility.Visible;
                cancel.IsEnabled = local.IsEnabled = confirm.IsEnabled = true;
                error.StartBringIntoView();
                return;
            }
            if (_finished) return;
            _finished = true;
            startSession();
            Close();
        }
        Closed += (_, _) => _finished = true;
        root.KeyDown += (_, e) =>
        {
            if (e.Key != VirtualKey.Escape) return;
            e.Handled = true;
            Close();
        };
        root.Loaded += (_, _) => cancel.Focus(FocusState.Programmatic);
        Content = root;

        LegalDocuments.Place(this, 600, 522);
        if (AppWindow.Presenter is OverlappedPresenter presenter)
        {
            presenter.IsMaximizable = false;
            presenter.IsResizable = false;
        }
    }

    private static TextBlock Paragraph(string key, double size = 15) => new()
    {
        Text = L10n.T(key), TextWrapping = TextWrapping.Wrap, FontSize = size
    };

    internal static (string Language, string Choice) ReadPreferences()
    {
        // No database, migration, account access or network activity before consent.
        string language = CultureInfo.CurrentUICulture.Name switch
        {
            "zh-TW" or "zh-HK" or "zh-MO" => "zh-TW",
            var locale when locale.StartsWith("zh", StringComparison.OrdinalIgnoreCase) => "zh-CN",
            _ => "en-US"
        };
        try
        {
            var file = new FileInfo(Path.Combine(AppContext.BaseDirectory, "MusicTag.settings.json"));
            if (file.Exists && !file.Attributes.HasFlag(FileAttributes.ReparsePoint))
            {
                using var input = file.OpenRead();
                using var data = JsonDocument.Parse(input);
                if (data.RootElement.ValueKind == JsonValueKind.Object)
                {
                    string? Setting(string name) => data.RootElement.TryGetProperty(name, out var item)
                        && item.ValueKind == JsonValueKind.String ? item.GetString() : null;
                    if (Setting("language") is string saved && saved is "zh-CN" or "en-US" or "zh-TW") language = saved;
                    if (Setting("network_choice") is string choice && choice is "local" or "online") return (language, choice);
                }
            }
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException or JsonException) { }
        return (language, "ask");
    }
}
