using Microsoft.UI.Windowing;

namespace MusicTag.WinUI;

internal static class Brand
{
    public const string Name = "Riffden";
    public const string WindowTitleKey = Name + " · 音乐标签";
    public static string WindowTitle => L10n.T(WindowTitleKey);
    public static string IconPath => System.IO.Path.Combine(AppContext.BaseDirectory, "Assets", Name + ".ico");

    public static void ApplyWindowIcon(AppWindow window)
    {
        if (!System.IO.File.Exists(IconPath)) return;
        try { window.SetIcon(IconPath); }
        catch (Exception error) when (error is System.Runtime.InteropServices.COMException or System.IO.IOException or ArgumentException)
        {
            System.Diagnostics.Debug.WriteLine(error);
        }
    }
}
