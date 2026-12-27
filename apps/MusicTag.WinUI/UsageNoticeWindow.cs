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
        var root = new Grid { Padding = new Thickness(24, 16, 24, 18), RowSpacing = 12 };
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });

        // Leave the keyboard focus rectangle clear of the first glyph on each line.
        var page = new StackPanel { Spacing = 10, Margin = new Thickness(6, 4, 18, 6) };
        bool loaded = LegalDocuments.RenderCopyright(page);
        var scroll = new ScrollView
        {
            Content = page, IsTabStop = true,
            ContentOrientation = ScrollingContentOrientation.Vertical,
            HorizontalScrollMode = ScrollingScrollMode.Disabled,
            HorizontalScrollBarVisibility = ScrollingScrollBarVisibility.Hidden,
            VerticalScrollBarVisibility = ScrollingScrollBarVisibility.Visible
        };
        AutomationProperties.SetAutomationId(scroll, "UsageNoticeScroll");
        AutomationProperties.SetName(scroll, L10n.T("版权声明"));
        root.Children.Add(scroll);

        var footer = new StackPanel { Spacing = 7 };
        Grid.SetRow(footer, 1);
        root.Children.Add(footer);
        var progress = new ProgressBar { Maximum = 100, Height = 4 };
        AutomationProperties.SetName(progress, L10n.T("阅读进度"));
        footer.Children.Add(progress);
        var hint = Paragraph("请向下滚动至声明末尾，再选择使用方式。");
        hint.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
        AutomationProperties.SetAutomationId(hint, "UsageNoticeHint");
        AutomationProperties.SetLiveSetting(hint, Microsoft.UI.Xaml.Automation.Peers.AutomationLiveSetting.Polite);
        footer.Children.Add(hint);
        footer.Children.Add(Paragraph("在线查询会向所选服务发送搜索词、作品标识或图片请求。", 13));
        footer.Children.Add(Paragraph("仅本地模式会阻止在线资料、封面和更新请求。可在“关于与隐私”中更改选择。", 13));
        var contact = Paragraph("版权投诉与联系  report@bqiu.net", 13);
        contact.IsTextSelectionEnabled = true;
        AutomationProperties.SetAutomationId(contact, "UsageNoticeContact");
        footer.Children.Add(contact);
        var error = new TextBlock { TextWrapping = TextWrapping.Wrap, Visibility = Visibility.Collapsed };
        footer.Children.Add(error);

        var cancel = new Button { Content = L10n.T("退出"), MinWidth = 72 };
        var local = new Button { Content = L10n.T("仅使用本地功能"), MinWidth = 124, IsEnabled = false };
        var confirm = new Button {
            Content = L10n.T("确认并继续"), MinWidth = 132, IsEnabled = false,
            Style = (Style)Application.Current.Resources["AccentButtonStyle"]
        };
        AutomationProperties.SetAutomationId(cancel, "UsageNoticeExit");
        AutomationProperties.SetAutomationId(local, "UsageNoticeLocal");
        AutomationProperties.SetAutomationId(confirm, "UsageNoticeConfirm");
        var actions = new StackPanel {
            Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right,
            Spacing = 10, Margin = new Thickness(0, 5, 0, 0), Children = { cancel, local, confirm }
        };
        footer.Children.Add(actions);
        bool reachedEnd = false;
        scroll.ViewChanged += (_, _) => UpdateReadingProgress();
        scroll.StateChanged += (_, _) => UpdateReadingProgress();
        void UpdateReadingProgress()
        {
            // The initial zero-size layout and an in-progress scroll are not consent.
            double extent = scroll.ScrollableHeight;
            if (!loaded || _finished || reachedEnd || extent <= 0 || scroll.ViewportHeight <= 0) return;
            progress.Value = Math.Clamp(100 * scroll.VerticalOffset / extent, 0, 100);
            if (scroll.State != ScrollingInteractionState.Idle || scroll.VerticalOffset <= 0 ||
                scroll.VerticalOffset + 0.5 < extent) return;
            reachedEnd = true;
            progress.Value = 100;
            hint.Text = L10n.T("已到声明末尾。保存选择后，下次不再提醒。");
            local.IsEnabled = confirm.IsEnabled = true;
        }

        cancel.Click += (_, _) => Close();
        confirm.Click += async (_, _) => await ChooseAsync("online");
        local.Click += async (_, _) => await ChooseAsync("local");

        async Task ChooseAsync(string mode)
        {
            if (_finished || !reachedEnd || !confirm.IsEnabled || !local.IsEnabled) return;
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
            LegalDocuments.Close();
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
        root.Loaded += (_, _) => scroll.Focus(FocusState.Programmatic);
        Content = root;

        LegalDocuments.Place(this, 740, 760);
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
