using System.Runtime.InteropServices;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private const uint TrayCallback = 0x8000 + 84;
    private SubclassCallback _trayCallbackDelegate = null!;
    private uint _taskbarCreated;
    private nint _trayWindow;
    private nint _trayIcon;
    private bool _ownsTrayIcon;
    private bool _trayVisible;
    private bool _trayClosed;

    private void InitializeTray()
    {
        _trayWindow = WinRT.Interop.WindowNative.GetWindowHandle(this);
        _trayCallbackDelegate = TrayWindowCallback;
        InitializeTaskbar();
        _taskbarCreated = RegisterWindowMessageW("TaskbarCreated");
        Closed += (_, _) =>
        {
            _trayClosed = true;
            SetTrayVisible(false);
            RemoveWindowSubclass(_trayWindow, _trayCallbackDelegate, 84);
            if (_ownsTrayIcon && _trayIcon != 0) DestroyIcon(_trayIcon);
            _trayIcon = 0;
            _ownsTrayIcon = false;
        };
        if (!SetWindowSubclass(_trayWindow, _trayCallbackDelegate, 84, 0)) return;
        _appWindow.Changed += (_, args) =>
        {
            if (!args.DidPresenterChange || _trayClosed) return;
            HandleWindowState();
        };
    }

    private void HandleWindowState()
    {
        if (_trayClosed) return;
        if (_appWindow.Presenter is OverlappedPresenter presenter && presenter.State == OverlappedPresenterState.Minimized && ViewModel.MinimizeToTray)
        {
            SetTrayVisible(true);
            if (_trayVisible) _appWindow.Hide();
        }
        else UpdateTray();
    }

    private void UpdateTray()
    {
        if (_trayClosed) return;
        bool minimized = _appWindow.Presenter is OverlappedPresenter presenter && presenter.State == OverlappedPresenterState.Minimized;
        SetTrayVisible(ViewModel.AlwaysShowTrayIcon || (ViewModel.MinimizeToTray && minimized));
        if (!ViewModel.MinimizeToTray && !IsWindowVisible(_trayWindow)) RestoreFromTray();
    }

    private void RestoreFromTray()
    {
        // Opening files also activates an already-visible window. Restoring it
        // unconditionally would undo the maximized state saved on shutdown.
        bool wasMaximized = _appWindow.Presenter is OverlappedPresenter current &&
            (current.State == OverlappedPresenterState.Maximized ||
             current.State == OverlappedPresenterState.Minimized && ViewModel.WindowPlacement?.Maximized == true);
        if (!IsWindowVisible(_trayWindow)) _appWindow.Show();
        if (_appWindow.Presenter is OverlappedPresenter presenter)
        {
            if (wasMaximized && presenter.State != OverlappedPresenterState.Maximized) presenter.Maximize();
            else if (presenter.State == OverlappedPresenterState.Minimized) presenter.Restore();
        }
        Activate();
        SetForegroundWindow(_trayWindow);
        SetTrayVisible(ViewModel.AlwaysShowTrayIcon);
    }

    private void SetTrayVisible(bool visible)
    {
        if (!visible && !_trayVisible) return;
        var data = new NotifyIconData
        {
            Size = (uint)Marshal.SizeOf<NotifyIconData>(),
            Window = _trayWindow,
            Id = 1,
            Flags = 1 | 2 | 4,
            CallbackMessage = TrayCallback,
            Icon = GetTrayIcon(),
            Tip = Brand.WindowTitle,
            Info = "",
            InfoTitle = ""
        };
        // NIM_MODIFY also refreshes the translated tooltip of a visible icon.
        uint command = visible ? (_trayVisible ? 1u : 0u) : 2u;
        if (Shell_NotifyIconW(command, ref data)) _trayVisible = visible;
    }

    private nint GetTrayIcon()
    {
        if (_trayIcon != 0) return _trayIcon;
        // LR_LOADFROMFILE returns an owned handle. The fallback LoadIcon handle
        // is shared by Windows and must never be passed to DestroyIcon.
        _trayIcon = LoadImageW(0, Brand.IconPath, 1, GetSystemMetrics(49), GetSystemMetrics(50), 0x10);
        _ownsTrayIcon = _trayIcon != 0;
        if (_trayIcon == 0) _trayIcon = LoadIconW(0, (nint)32512);
        return _trayIcon;
    }

    private nint TrayWindowCallback(nint window, uint message, nuint wParam, nint lParam, nuint subclass, nuint reference)
    {
        if (message == 0x0005) DispatcherQueue.TryEnqueue(HandleWindowState); // WM_SIZE includes minimize/restore.
        // Let WinUI handle WM_DPICHANGED, WM_DISPLAYCHANGE and work-area changes first.
        if (message is 0x02E0 or 0x007E || (message == 0x001A && wParam == 0x002F))
            DispatcherQueue.TryEnqueue(() => RecheckWindowArea(scaleOnly: message == 0x02E0));
        if (_taskbarCreated != 0 && message == _taskbarCreated)
        {
            _trayVisible = false;
            DispatcherQueue.TryEnqueue(UpdateTray);
            DispatcherQueue.TryEnqueue(UpdateTaskbarProgress);
        }
        if (message == TrayCallback)
        {
            uint action = (uint)((long)lParam & 0xffff);
            if (action is 0x0202 or 0x0203 or 0x0400 or 0x0401) DispatcherQueue.TryEnqueue(RestoreFromTray);
            else if (action is 0x0205 or 0x007b) ShowTrayMenu();
            return 0;
        }
        return DefSubclassProc(window, message, wParam, lParam);
    }

    private void ShowTrayMenu()
    {
        nint menu = CreatePopupMenu();
        if (menu == 0) return;
        try
        {
            AppendMenuW(menu, 0, 1, L10n.F("打开 {0}", Brand.Name));
            AppendMenuW(menu, 0x0800, 0, null);
            AppendMenuW(menu, 0, 2, L10n.T("退出"));
            GetCursorPos(out var point);
            SetForegroundWindow(_trayWindow);
            uint selected = TrackPopupMenu(menu, 0x0100 | 0x0002, point.X, point.Y, 0, _trayWindow, 0);
            if (selected == 1) DispatcherQueue.TryEnqueue(RestoreFromTray);
            else if (selected == 2) DispatcherQueue.TryEnqueue(async () =>
            {
                RestoreFromTray();
                await RequestCloseAsync();
            });
        }
        finally { DestroyMenu(menu); }
    }

    [UnmanagedFunctionPointer(CallingConvention.Winapi)]
    private delegate nint SubclassCallback(nint window, uint message, nuint wParam, nint lParam, nuint subclass, nuint reference);
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct NotifyIconData
    {
        public uint Size;
        public nint Window;
        public uint Id, Flags, CallbackMessage;
        public nint Icon;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 128)] public string Tip;
        public uint State, StateMask;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Info;
        public uint Timeout;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 64)] public string InfoTitle;
        public uint InfoFlags;
        public Guid Guid;
        public nint BalloonIcon;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct TrayPoint { public int X, Y; }
    [DllImport("comctl32.dll", SetLastError = true)] [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool SetWindowSubclass(nint window, SubclassCallback callback, nuint id, nuint reference);
    [DllImport("comctl32.dll")] [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool RemoveWindowSubclass(nint window, SubclassCallback callback, nuint id);
    [DllImport("comctl32.dll")] private static extern nint DefSubclassProc(nint window, uint message, nuint wParam, nint lParam);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] [return: MarshalAs(UnmanagedType.Bool)]
    private static extern bool Shell_NotifyIconW(uint message, ref NotifyIconData data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint LoadIconW(nint instance, nint name);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern nint LoadImageW(nint instance, string name, uint type, int width, int height, uint flags);
    [DllImport("user32.dll")] private static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool DestroyIcon(nint icon);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool IsWindowVisible(nint window);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool SetForegroundWindow(nint window);
    [DllImport("user32.dll")] private static extern nint CreatePopupMenu();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool AppendMenuW(nint menu, uint flags, nuint id, string? text);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool GetCursorPos(out TrayPoint point);
    [DllImport("user32.dll")] private static extern uint TrackPopupMenu(nint menu, uint flags, int x, int y, int reserved, nint window, nint rectangle);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool DestroyMenu(nint menu);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern uint RegisterWindowMessageW(string name);
}
