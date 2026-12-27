using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Documents;
using Microsoft.UI.Xaml.Media;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using Windows.Graphics;
using Windows.System;

namespace MusicTag.WinUI;

internal static class LegalDocuments
{
    private static Window? _reader;
    private static readonly (string File, string Label)[] Documents =
    [
        ("COPYRIGHT.md", "版权声明（中文）"),
        ("COPYRIGHT.en.md", "Copyright (English)"),
        ("PRIVACY.md", "隐私说明"),
        ("LICENSE", "AGPL-3.0-only"),
        ("THIRD-PARTY-NOTICES.txt", "第三方组件"),
        ("DEPENDENCIES.txt", "依赖清单")
    ];

    internal static void ShowCopyright() => Show(L10n.Language == "en-US" ? "COPYRIGHT.en.md" : "COPYRIGHT.md");

    internal static void Show(string file)
    {
        int selected = Array.FindIndex(Documents, item => item.File == file);
        if (selected < 0) throw new ArgumentException(nameof(file));
        var window = new Window { SystemBackdrop = new MicaBackdrop() };
        var layout = new Grid { Padding = new Thickness(24, 16, 24, 20), RowSpacing = 16 };
        layout.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        layout.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        var bar = new Grid { ColumnSpacing = 12 };
        bar.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        bar.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        var selector = new ComboBox
        {
            ItemsSource = Documents.Select(item => L10n.T(item.Label)).ToArray(),
            HorizontalAlignment = HorizontalAlignment.Stretch,
            SelectedIndex = selected
        };
        AutomationProperties.SetAutomationId(selector, "LegalDocumentSelector");
        var done = new Button { Content = L10n.T("关闭"), MinWidth = 80 };
        AutomationProperties.SetAutomationId(done, "LegalDocumentClose");
        Grid.SetColumn(done, 1);
        bar.Children.Add(selector);
        bar.Children.Add(done);
        layout.Children.Add(bar);
        var page = new StackPanel { Spacing = 10, Margin = new Thickness(0, 0, 14, 0) };
        var scroll = new ScrollViewer { Content = page };
        AutomationProperties.SetAutomationId(scroll, "LegalDocumentContent");
        Grid.SetRow(scroll, 1);
        layout.Children.Add(scroll);

        void Refresh()
        {
            if (selector.SelectedIndex < 0) return;
            var item = Documents[selector.SelectedIndex];
            window.Title = Brand.Name + " · " + item.File;
            page.Children.Clear();
            try
            {
                string text = File.ReadAllText(Path.Combine(AppContext.BaseDirectory, item.File));
                if (item.File.EndsWith(".md", StringComparison.Ordinal))
                {
                    RenderMarkdown(page, text);
                }
                else page.Children.Add(new TextBlock { Text = text, IsTextSelectionEnabled = true, TextWrapping = TextWrapping.Wrap });
            }
            catch (Exception e) when (e is IOException or UnauthorizedAccessException)
            {
                page.Children.Clear();
                page.Children.Add(new TextBlock { Text = L10n.F("无法读取 {0}，请重新完整解压程序包。", item.File), TextWrapping = TextWrapping.Wrap });
            }
            scroll.ChangeView(null, 0, null, true);
        }
        selector.SelectionChanged += (_, _) => Refresh();
        done.Click += (_, _) => window.Close();
        layout.KeyDown += (_, e) => { if (e.Key == VirtualKey.Escape && !selector.IsDropDownOpen) window.Close(); };
        window.Closed += (_, _) => { if (ReferenceEquals(_reader, window)) _reader = null; };
        window.Content = layout;
        Brand.ApplyWindowIcon(window.AppWindow);
        Place(window, 790, 700);
        Refresh();
        var previous = _reader;
        _reader = window;
        window.Activate();
        previous?.Close();
    }

    internal static bool RenderCopyright(StackPanel page)
    {
        // Render the same documents we distribute, even in a fresh developer build.
        string file = L10n.Language == "en-US" ? "COPYRIGHT.en.md" : "COPYRIGHT.md";
        using var source = typeof(LegalDocuments).Assembly.GetManifestResourceStream("Riffden." + file);
        if (source != null)
        {
            using var reader = new StreamReader(source);
            RenderMarkdown(page, reader.ReadToEnd());
            if (page.Children.Count > 1)
            {
                AutomationProperties.SetAutomationId(page.Children[0], "UsageNoticeFirstLine");
                AutomationProperties.SetAutomationId(page.Children[page.Children.Count - 1], "UsageNoticeLastLine");
                return true;
            }
        }
        page.Children.Add(new TextBlock { Text = L10n.F("无法读取 {0}，请重新完整解压程序包。", file), TextWrapping = TextWrapping.Wrap });
        return false;
    }

    private static void RenderMarkdown(StackPanel page, string text)
    {
        foreach (string line in text.Split('\n', StringSplitOptions.TrimEntries | StringSplitOptions.RemoveEmptyEntries))
        {
            if (line.StartsWith('|') && line.All(c => c is '|' or '-' or ':' or ' ')) continue;
            bool heading = line.StartsWith('#');
            var row = new TextBlock { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true,
                FontSize = heading ? 19 : 15 };
            if (heading)
            {
                row.FontWeight = Microsoft.UI.Text.FontWeights.SemiBold;
                if (page.Children.Count == 0) row.FontSize = 22;
                else row.Margin = new Thickness(0, 10, 0, 0);
            }
            string content = line.TrimStart('#', ' ').Replace("**", "").Replace("`", "");
            if (content.StartsWith('|')) content = content.Trim('|', ' ').Replace(" | ", "  ·  ");
            if (content.StartsWith("- ", StringComparison.Ordinal)) content = "• " + content[2..];
            // Local navigation is limited to the bundled documents. Never execute HTML or file URIs.
            int start = 0;
            foreach (Match link in Regex.Matches(content, @"\[([^\]]+)\]\(([^()\s]+)\)"))
            {
                row.Inlines.Add(new Run { Text = content[start..link.Index] });
                string target = link.Groups[2].Value;
                if (Uri.TryCreate(target, UriKind.Absolute, out var uri) &&
                    ((uri.Scheme == "https" && uri.IsDefaultPort && uri.UserInfo.Length == 0) ||
                     target == "mailto:report@bqiu.net"))
                {
                    row.Inlines.Add(new Hyperlink { NavigateUri = uri, Inlines = { new Run { Text = link.Groups[1].Value } } });
                }
                else if (Documents.Any(item => item.File == target))
                {
                    var reference = new Hyperlink { Inlines = { new Run { Text = link.Groups[1].Value } } };
                    reference.Click += (_, _) => Show(target);
                    row.Inlines.Add(reference);
                }
                else row.Inlines.Add(new Run { Text = link.Groups[1].Value });
                start = link.Index + link.Length;
            }
            row.Inlines.Add(new Run { Text = content[start..] });
            page.Children.Add(row);
        }
    }

    internal static void Close() => _reader?.Close();

    internal static void Place(Window window, int width, int height)
    {
        var area = DisplayArea.GetFromWindowId(window.AppWindow.Id, DisplayAreaFallback.Primary).WorkArea;
        double scale = Math.Max(96, GetDpiForWindow(WinRT.Interop.WindowNative.GetWindowHandle(window))) / 96d;
        int w = Math.Min(area.Width, (int)Math.Ceiling(width * scale));
        int h = Math.Min(area.Height, (int)Math.Ceiling(height * scale));
        window.AppWindow.MoveAndResize(new RectInt32(area.X + (area.Width - w) / 2, area.Y + (area.Height - h) / 2, w, h));
    }

    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(nint window);
}
