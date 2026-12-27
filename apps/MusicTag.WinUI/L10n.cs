using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;

namespace MusicTag.WinUI;

/// <summary>UI text only. Audio tags, filenames and server messages are never translated.</summary>
public static partial class L10n
{
    private static readonly Dictionary<string, string> English = ReadEnglish();
    public static string Language { get; private set; } = "zh-CN";
    public static event Action? Changed;

    public static string T(string text)
    {
        if (Language == "en-US") return English.GetValueOrDefault(text, text);
        // Only registered UI templates are converted; formatted arguments may contain song names or paths.
        if (Language != "zh-TW" || !OperatingSystem.IsWindows() || string.IsNullOrEmpty(text) || !English.ContainsKey(text)) return text;
        int count = LCMapStringEx("zh-TW", 0x04000000, text, text.Length, null, 0, 0, 0, 0);
        if (count <= 0) return text;
        var translated = new StringBuilder(count + 1);
        return LCMapStringEx("zh-TW", 0x04000000, text, text.Length, translated, count, 0, 0, 0) > 0 ? translated.ToString() : text;
    }

    public static string F(string key, params object?[] args) => string.Format(System.Globalization.CultureInfo.CurrentCulture, T(key), args);

    public static object Key(string key) => new UiArgument(key);
    private sealed record UiArgument(string Value) { public override string ToString() => T(Value); }
    public static string Markup(string markup) => System.Text.RegularExpressions.Regex.Replace(markup, @"(Content|Text|Header)='([^']+)'", match =>
        English.ContainsKey(match.Groups[2].Value) ? match.Groups[1].Value + "='" + System.Security.SecurityElement.Escape(T(match.Groups[2].Value)) + "'" : match.Value);

    public static void SetLanguage(string language)
    {
        language = language is "en-US" or "zh-TW" ? language : "zh-CN";
        if (Language == language) return;
        Language = language;
        ApplyTargets();
        Changed?.Invoke();
    }

    static partial void ApplyTargets();

    private static Dictionary<string, string> ReadEnglish()
    {
        using var stream = typeof(L10n).Assembly.GetManifestResourceStream("MusicTag.WinUI.L10n.en.json");
        return stream is null ? [] : JsonSerializer.Deserialize<Dictionary<string, string>>(stream) ?? [];
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
    private static extern int LCMapStringEx(string locale, uint flags, string source, int sourceLength, StringBuilder? destination, int destinationLength, nint version, nint reserved, nint sortHandle);
}
