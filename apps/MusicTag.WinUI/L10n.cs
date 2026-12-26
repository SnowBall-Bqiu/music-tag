using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace MusicTag.WinUI;

/// <summary>UI text only. Audio tags, filenames and server messages are never translated.</summary>
public static partial class L10n
{
    private static readonly Dictionary<string, string> English = ReadEnglish();
    private static readonly List<(WeakReference<DependencyObject> Target, DependencyProperty Property)> Targets = [];
    public static string Language { get; private set; } = "zh-CN";
    public static event Action? Changed;

    public static string T(string text)
    {
        if (Language == "en-US") return English.GetValueOrDefault(text, text);
        // Only registered UI templates are converted; formatted arguments may contain song names or paths.
        if (Language != "zh-TW" || string.IsNullOrEmpty(text) || !English.ContainsKey(text)) return text;
        int count = LCMapStringEx("zh-TW", 0x04000000, text, text.Length, null, 0, 0, 0, 0);
        if (count <= 0) return text;
        var translated = new StringBuilder(count);
        return LCMapStringEx("zh-TW", 0x04000000, text, text.Length, translated, count, 0, 0, 0) > 0 ? translated.ToString() : text;
    }

    public static string F(string key, params object?[] args) => string.Format(System.Globalization.CultureInfo.CurrentCulture, T(key), args);

    public static object Key(string key) => new UiArgument(key);
    private sealed record UiArgument(string Value) { public override string ToString() => T(Value); }
    public static string Markup(string markup) => System.Text.RegularExpressions.Regex.Replace(markup, @"Content='([^']+)'", match =>
        English.ContainsKey(match.Groups[1].Value) ? "Content='" + System.Security.SecurityElement.Escape(T(match.Groups[1].Value)) + "'" : match.Value);

    public static void SetLanguage(string language)
    {
        language = language is "en-US" or "zh-TW" ? language : "zh-CN";
        if (Language == language) return;
        Language = language;
        for (int i = Targets.Count - 1; i >= 0; i--)
        {
            var target = Targets[i];
            if (target.Target.TryGetTarget(out var element)) Apply(element, target.Property);
            else Targets.RemoveAt(i);
        }
        Changed?.Invoke();
    }

    private static Dictionary<string, string> ReadEnglish()
    {
        using var stream = typeof(L10n).Assembly.GetManifestResourceStream("MusicTag.WinUI.L10n.en.json");
        return stream is null ? [] : JsonSerializer.Deserialize<Dictionary<string, string>>(stream) ?? [];
    }

    private static DependencyProperty Register(string name) => DependencyProperty.RegisterAttached(name, typeof(string), typeof(L10n), new PropertyMetadata(null, OnKeyChanged));
    private static void OnKeyChanged(DependencyObject target, DependencyPropertyChangedEventArgs args)
    {
        var property = args.Property;
        Targets.Add((new WeakReference<DependencyObject>(target), property));
        Apply(target, property);
    }
    private static void Apply(DependencyObject target, DependencyProperty property)
    {
        var text = T((string?)target.GetValue(property) ?? "");
        if (property == TextProperty)
        {
            if (target is TextBlock block) block.Text = text;
            else if (target is MenuFlyoutItem item) item.Text = text;
        }
        else if (property == ContentProperty && target is ContentControl control) control.Content = text;
        else if (property == LabelProperty && target is AppBarButton button) button.Label = text;
        else if (property == PlaceholderProperty)
        {
            if (target is TextBox box) box.PlaceholderText = text;
            else if (target is AutoSuggestBox search) search.PlaceholderText = text;
        }
        else if (property == HeaderProperty)
        {
            if (target is NumberBox number) number.Header = text;
            else if (target is TextBox box) box.Header = text;
        }
    }

    public static readonly DependencyProperty TextProperty = Register("Text");
    public static string GetText(DependencyObject target) => (string)target.GetValue(TextProperty);
    public static void SetText(DependencyObject target, string value) => target.SetValue(TextProperty, value);
    public static readonly DependencyProperty ContentProperty = Register("Content");
    public static string GetContent(DependencyObject target) => (string)target.GetValue(ContentProperty);
    public static void SetContent(DependencyObject target, string value) => target.SetValue(ContentProperty, value);
    public static readonly DependencyProperty LabelProperty = Register("Label");
    public static string GetLabel(DependencyObject target) => (string)target.GetValue(LabelProperty);
    public static void SetLabel(DependencyObject target, string value) => target.SetValue(LabelProperty, value);
    public static readonly DependencyProperty PlaceholderProperty = Register("Placeholder");
    public static string GetPlaceholder(DependencyObject target) => (string)target.GetValue(PlaceholderProperty);
    public static void SetPlaceholder(DependencyObject target, string value) => target.SetValue(PlaceholderProperty, value);
    public static readonly DependencyProperty HeaderProperty = Register("Header");
    public static string GetHeader(DependencyObject target) => (string)target.GetValue(HeaderProperty);
    public static void SetHeader(DependencyObject target, string value) => target.SetValue(HeaderProperty, value);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern int LCMapStringEx(string locale, uint flags, string source, int sourceLength, StringBuilder? destination, int destinationLength, nint version, nint reserved, nint sortHandle);
}
