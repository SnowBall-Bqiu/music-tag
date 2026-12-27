using System;
using System.IO;

namespace MusicTag.WinUI;

internal static class ViewedCoverCache
{
    internal static async Task OpenAsync(string directory, CoreClient core, Picture picture, Func<string, Task<bool>> launch)
    {
        string extension = picture.MimeType.ToLowerInvariant() switch
        {
            "image/jpeg" => ".jpg", "image/png" => ".png", "image/gif" => ".gif",
            "image/bmp" => ".bmp", "image/webp" => ".webp",
            _ => throw new InvalidOperationException(L10n.T("当前封面格式无法在外部查看器打开。"))
        };
        var folder = Directory.CreateDirectory(directory);
        if (folder.Attributes.HasFlag(FileAttributes.ReparsePoint)) throw new IOException(L10n.T("临时封面目录不能是链接。"));
        await Task.Run(() => Cleanup(directory, DateTime.UtcNow));
        var path = Path.Combine(folder.FullName, $"cover-{Guid.NewGuid():N}{extension}");
        await core.ExecuteAsync("cover_export", new { picture, path, overwrite = false });
        bool handedOff = false;
        try
        {
            handedOff = await launch(path);
            if (!handedOff) throw new InvalidOperationException(L10n.T("Windows 未能打开图片查看器。"));
        }
        finally
        {
            if (!handedOff)
            {
                try { File.Delete(path); }
                catch (Exception error) when (error is IOException or UnauthorizedAccessException) { }
            }
        }
    }

    internal static void Cleanup(string directory, DateTime utcNow)
    {
        try
        {
            var folder = new DirectoryInfo(directory);
            if (!folder.Exists || folder.Attributes.HasFlag(FileAttributes.ReparsePoint)) return;
            var oldest = utcNow.AddDays(-2);
            foreach (var file in folder.EnumerateFiles("cover-*", SearchOption.TopDirectoryOnly))
            {
                try
                {
                    var name = Path.GetFileNameWithoutExtension(file.Name);
                    if (name.Length == 38 && name.StartsWith("cover-", StringComparison.Ordinal) &&
                        Guid.TryParseExact(name[6..], "N", out _) &&
                        file.Extension is ".jpg" or ".png" or ".gif" or ".webp" or ".bmp" &&
                        !file.Attributes.HasFlag(FileAttributes.ReparsePoint) && file.LastWriteTimeUtc < oldest)
                        file.Delete();
                }
                catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
            }
        }
        catch (Exception e) when (e is IOException or UnauthorizedAccessException) { }
    }
}
