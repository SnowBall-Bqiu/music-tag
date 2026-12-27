using System.Text.Json;
using System.Text.RegularExpressions;

namespace MusicTag.WinUI;

// Source information is for the user interface only. Neither these labels nor
// the validated outbound links participate in the tag or sidecar payload.
internal static class SourceAttribution
{
    internal static string Label(string provider) => provider switch
    {
        "netease" => L10n.T("网易云音乐"),
        "qq" => L10n.T("QQ 音乐"),
        "musicbrainz" => "MusicBrainz",
        "itunes" => "Apple iTunes",
        "kugou" => L10n.T("酷狗"),
        "kuwo" => L10n.T("酷我"),
        "vgmdb" => "VGMdb",
        "lastfm" => "Last.fm",
        _ => string.IsNullOrWhiteSpace(provider) ? L10n.T("未知来源") : provider
    };

    internal static string Credit(string provider) => provider switch
    {
        "lastfm" => "Music data provided by Last.fm.",
        "vgmdb" => L10n.T("资料来自 VGMdb，由 vgmdb.info 提供"),
        _ => L10n.F("资料来自 {0}", Label(provider))
    };

    internal static string CoverCredit(string provider) => provider is "lastfm" or "vgmdb"
        ? Credit(provider)
        : L10n.F("封面来自 {0}", provider == "musicbrainz" ? "Cover Art Archive / MusicBrainz" : Label(provider));

    internal static string LinkText(string provider) => provider == "itunes"
        ? L10n.T("在 Apple 商店查看")
        : L10n.F("在 {0} 查看原始资料", Label(provider));

    // Candidates may also arrive from the CLI. Never turn an arbitrary URL
    // into a clickable link, even on a host which can serve artwork or media.
    internal static Uri? Link(string provider, string? url)
    {
        if (string.IsNullOrEmpty(url) || url.Length > 4096 ||
            !url.StartsWith("https://", StringComparison.OrdinalIgnoreCase) ||
            url.Any(c => c == '\\' || char.IsControl(c) || char.IsWhiteSpace(c)) ||
            !Uri.TryCreate(url, UriKind.Absolute, out var uri) || uri.Scheme != Uri.UriSchemeHttps ||
            uri.Port != 443 || uri.UserInfo.Length != 0 || uri.HostNameType != UriHostNameType.Dns ||
            !uri.IsWellFormedOriginalString())
            return null;

        int start = url.IndexOf('/', "https://".Length);
        if (start < 0) return null;
        string authority = url["https://".Length..start];
        if (!authority.Equals(uri.Host, StringComparison.OrdinalIgnoreCase) &&
            !authority.Equals(uri.Host + ":443", StringComparison.OrdinalIgnoreCase)) return null;

        // Validate the original path before System.Uri removes dot segments.
        string route = url[start..];
        string path = route.Split(new[] { '?', '#' }, 2)[0];
        foreach (string part in path.Split('/'))
        {
            string value = Uri.UnescapeDataString(part);
            if (value is "." or ".." || value.Any(c => char.IsControl(c) || c is '/' or '\\' or '?' or '#') ||
                Uri.UnescapeDataString(value) != value) return null;
        }
        bool Is(string pattern) => Regex.IsMatch(route, @"\A" + pattern + @"\z", RegexOptions.CultureInvariant | RegexOptions.NonBacktracking);
        bool valid = provider switch
        {
            "musicbrainz" => uri.Host == "musicbrainz.org" &&
                Is(@"/(?:recording|release|release-group|artist)/[0-9a-fA-F]{8}(?:-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}/?"),
            "itunes" => (uri.Host is "music.apple.com" or "itunes.apple.com") &&
                Is(@"/(?:[a-zA-Z]{2}/)?(?:album|song|artist)/(?:[^/?#]+/)?(?:id)?[0-9]+/?(?:\?(?:i|uo|mt|ls|l|app)=[a-zA-Z0-9_-]+(?:&(?:i|uo|mt|ls|l|app)=[a-zA-Z0-9_-]+)*)?"),
            "netease" => uri.Host == "music.163.com" && Is(@"/(?:#/)?(?:song|album|artist)\?id=[0-9]+"),
            "qq" => uri.Host == "y.qq.com" && Is(@"/n/ryqq/(?:songDetail|albumDetail|singer)/[A-Za-z0-9]{1,32}/?") ||
                uri.Host == "i2.y.qq.com" && Is(@"/a/(?:song|album|singer)/[A-Za-z0-9]{1,32}/?"),
            "kugou" => uri.Host == "www.kugou.com" &&
                Is(@"/(?:song/#hash=[0-9a-fA-F]{32}|yy/album/single/[0-9]+\.html)"),
            "kuwo" => uri.Host == "www.kuwo.cn" && Is(@"/(?:play_detail|album_detail|singer_detail)/[0-9]+/?"),
            "vgmdb" => uri.Host == "vgmdb.net" && Is(@"/album/[0-9]+/?"),
            "lastfm" => (uri.Host is "www.last.fm" or "last.fm") &&
                Is(@"/(?:[a-z]{2}/)?music/[^/?#]+(?:/(?:_/)?[^/?#]+)?/?") &&
                !Uri.UnescapeDataString(path).Split('/').Any(s => s.StartsWith('+') || IsResource(s)),
            _ => false
        };
        return valid ? uri : null;
    }

    private static bool IsResource(string segment) => System.IO.Path.GetExtension(segment).ToLowerInvariant() is
        ".mp3" or ".mp4" or ".m4a" or ".flac" or ".wav" or ".ogg" or ".aac" or ".wma" or ".opus" or
        ".ape" or ".alac" or ".webm" or ".m3u" or ".m3u8" or ".pls" or ".mkv" or ".mov" or ".mid" or
        ".jpg" or ".jpeg" or ".png" or ".svg" or ".gif" or ".webp" or ".lrc" or ".txt" or ".zip" or ".exe";

    internal sealed record AppliedField(string Key, string Label, string Provider, string Destination, Uri? Page)
    {
        internal string Credit => Key == "COVER" ? CoverCredit(Provider) : SourceAttribution.Credit(Provider);
        internal string Display => $"{Label} · {Credit} · {Destination}";
    }

    // A preview can contain fields that were subsequently skipped by editor
    // guards. Only report this call's accepted tag and pending export fields.
    internal static IReadOnlyList<AppliedField> Applied(
        OnlinePreviewResponse preview, OnlineApplicationOptions options, IReadOnlySet<string> edited,
        IReadOnlySet<string> queued, IEnumerable<SearchResult> candidates)
    {
        var fields = new List<AppliedField>();
        if (preview.FieldSources is not { Count: > 0 } origins) return fields;
        foreach (var option in options.Fields)
        {
            bool tag = edited.Contains(option.Key), file = queued.Contains(option.Key);
            if ((!tag && !file) || !origins.TryGetValue(option.Key, out var source)
                || source.ValueKind != JsonValueKind.Object || !source.TryGetProperty("provider", out var name)
                || name.ValueKind != JsonValueKind.String) continue;
            string? provider = name.GetString();
            if (string.IsNullOrWhiteSpace(provider)) continue;
            var page = FieldCredit.ForField(source, candidates).Page;
            string destination = tag && file ? L10n.T("已填入编辑区并待导出")
                : tag ? L10n.T("已填入编辑区") : L10n.T("待导出");
            fields.Add(new(option.Key, option.Label, provider, destination, page));
        }
        return fields;
    }
}
