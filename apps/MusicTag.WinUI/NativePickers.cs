using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;

namespace MusicTag.WinUI;

/// <summary>Owned Windows common dialogs, shown on their own STA message loop.</summary>
internal static class NativePickers
{
    private static readonly Guid OpenClass = new("DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7");
    private static readonly Guid SaveClass = new("C0B4E2F3-BA21-4773-8DBA-335EC946EB8B");
    private static readonly Guid OpenState = new("CFC948D7-9B1A-48FA-AC24-26886A570634");
    private static readonly Guid FolderState = new("86A09F65-BA79-47B1-B7A6-8AB5CB012C20");
    private static readonly Guid SaveState = new("B8F350EA-D22B-4593-A428-A4D7B453FA2D");
    private static readonly SemaphoreSlim PickerGate = new(1, 1);
    private const int Cancelled = unchecked((int)0x800704C7);
    private const uint ForceFileSystem = 0x40, AllowMultiSelect = 0x200, PathMustExist = 0x800;
    private const uint FileMustExist = 0x1000, PickFolders = 0x20, OverwritePrompt = 0x2;
    private const uint NoChangeDirectory = 0x8, DontAddToRecent = 0x02000000;

    [DllImport("shell32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int SHParseDisplayName(string name, nint context, out nint item, uint flags, out uint attributes);

    [DllImport("shell32.dll", ExactSpelling = true)]
    private static extern int SHOpenFolderAndSelectItems(nint item, uint count, nint children, uint flags);

    internal static Task LocateFileAsync(nint owner, string path) => RunSta(owner, () =>
    {
        if (!File.Exists(path)) throw new FileNotFoundException(L10n.T("文件不存在。"), path);
        Marshal.ThrowExceptionForHR(SHParseDisplayName(path, 0, out var item, 0, out _));
        // With count zero the shell selects the absolute item in its parent folder.
        int result;
        try { result = SHOpenFolderAndSelectItems(item, 0, 0, 0); }
        finally { Marshal.FreeCoTaskMem(item); }
        SelectInExplorerView(path, openIfMissing: result < 0);
        return true;
    });

    // The shell can acknowledge the PIDL while a preceding folder navigation
    // is still loading. Confirm selection in the exact view after it settles.
    private static void SelectInExplorerView(string path, bool openIfMissing)
    {
        string folder = Path.GetDirectoryName(path)!;
        string name = Path.GetFileName(path);
        Type type = Type.GetTypeFromProgID("Shell.Application", throwOnError: true)!;
        dynamic shell = Activator.CreateInstance(type)!;
        try
        {
            bool previouslySelected = false;
            for (int attempt = 0; attempt < 40; attempt++)
            {
                bool selected = false;
                dynamic windows = shell.Windows();
                try
                {
                    foreach (dynamic window in windows)
                    {
                        try
                        {
                            if (!Uri.TryCreate((string)window.LocationURL, UriKind.Absolute, out Uri? uri) ||
                                !uri.IsFile || !Path.TrimEndingDirectorySeparator(uri.LocalPath).Equals(folder, StringComparison.OrdinalIgnoreCase)) continue;
                            openIfMissing = false;
                            if (window.Busy) continue;
                            dynamic view = window.Document;
                            dynamic current = view.SelectedItems();
                            if (current.Count == 1 && string.Equals((string)current.Item(0).Path, path, StringComparison.OrdinalIgnoreCase))
                            {
                                selected = true;
                                break;
                            }
                            dynamic entry = view.Folder.ParseName(name);
                            if (entry is null || !string.Equals((string)entry.Path, path, StringComparison.OrdinalIgnoreCase)) continue;
                            view.SelectItem(entry, 1 | 4 | 8 | 16); // select, deselect others, ensure visible, focus
                            break;
                        }
                        catch (COMException) { /* The view may still be loading or have closed. */ }
                    }
                }
                finally { Release(windows); }
                if (selected && previouslySelected) return;
                previouslySelected = selected;
                if (openIfMissing) { shell.Open(folder); openIfMissing = false; }
                Thread.Sleep(125);
            }
            throw new IOException(L10n.F("无法在资源管理器中定位文件：{0}", path));
        }
        finally { Release(shell); }
    }

    public static Task<string[]> OpenFilesAsync(nint owner, IReadOnlyList<string> extensions, bool multiSelect = true)
    {
        string title = L10n.T("选择文件");
        string supported = L10n.T("支持的文件");
        string all = L10n.T("所有文件");
        var filters = BuildFilters(extensions, supported, all);
        return RunSta<string[]>(owner, () =>
        {
            object instance = Create(OpenClass);
            try
            {
                var dialog = (IFileDialog)instance;
                Configure(dialog, OpenState, ForceFileSystem | PathMustExist | FileMustExist | (multiSelect ? AllowMultiSelect : 0));
                dialog.SetTitle(title);
                dialog.SetFileTypes((uint)filters.Length, filters);
                dialog.SetFileTypeIndex(1);
                using var placement = new InitialPlacement(owner);
                if (!Show(dialog, owner)) return [];
                if (!multiSelect) return [ResultPath(dialog)];
                ((IFileOpenDialog)instance).GetResults(out IShellItemArray items);
                try
                {
                    items.GetCount(out uint count);
                    var paths = new List<string>(checked((int)count));
                    for (uint index = 0; index < count; index++)
                    {
                        items.GetItemAt(index, out IShellItem item);
                        try { paths.Add(ItemPath(item)); }
                        finally { Release(item); }
                    }
                    return paths.ToArray();
                }
                finally { Release(items); }
            }
            finally { Release(instance); }
        });
    }

    public static Task<string?> PickFolderAsync(nint owner)
    {
        string title = L10n.T("选择文件夹");
        return RunSta<string?>(owner, () =>
        {
            object instance = Create(OpenClass);
            try
            {
                var dialog = (IFileDialog)instance;
                Configure(dialog, FolderState, ForceFileSystem | PathMustExist | PickFolders);
                dialog.SetTitle(title);
                using var placement = new InitialPlacement(owner);
                return Show(dialog, owner) ? ResultPath(dialog) : null;
            }
            finally { Release(instance); }
        });
    }

    public static Task<string?> SaveFileAsync(nint owner, string suggested, string label, string extension)
    {
        string title = L10n.T("另存为");
        var filters = BuildFilters([extension], label, L10n.T("所有文件"));
        return RunSta<string?>(owner, () =>
        {
            object instance = Create(SaveClass);
            try
            {
                var dialog = (IFileDialog)instance;
                Configure(dialog, SaveState, ForceFileSystem | PathMustExist | OverwritePrompt);
                dialog.SetTitle(title);
                dialog.SetFileTypes(1, [filters[0]]);
                dialog.SetFileTypeIndex(1);
                dialog.SetDefaultExtension(extension.TrimStart('.'));
                dialog.SetFileName(suggested);
                using var placement = new InitialPlacement(owner);
                return Show(dialog, owner) ? ResultPath(dialog) : null;
            }
            finally { Release(instance); }
        });
    }

    private static object Create(Guid clsid) => Activator.CreateInstance(Type.GetTypeFromCLSID(clsid, throwOnError: true)!)
        ?? throw new InvalidOperationException("Windows 文件对话框无法初始化。");

    private static void Configure(IFileDialog dialog, Guid state, uint flags)
    {
        dialog.GetOptions(out uint current);
        // Distinct client IDs prevent a previous folder picker or another app's
        // persisted view from being reused as this picker. Keep normal MRU paths.
        dialog.SetClientGuid(ref state);
        dialog.SetOptions(current | flags | NoChangeDirectory | DontAddToRecent);
    }

    private static bool Show(IFileDialog dialog, nint owner)
    {
        int result = dialog.Show(owner);
        if (result == Cancelled) return false;
        Marshal.ThrowExceptionForHR(result);
        return true;
    }

    private static string ResultPath(IFileDialog dialog)
    {
        dialog.GetResult(out IShellItem item);
        try { return ItemPath(item); }
        finally { Release(item); }
    }

    private static string ItemPath(IShellItem item)
    {
        item.GetDisplayName(0x80058000, out nint value); // SIGDN_FILESYSPATH
        try { return Marshal.PtrToStringUni(value) ?? throw new InvalidOperationException("所选项目没有本地文件路径。"); }
        finally { Marshal.FreeCoTaskMem(value); }
    }

    private static void Release(object value)
    {
        if (Marshal.IsComObject(value)) Marshal.FinalReleaseComObject(value);
    }

    private static FilterSpec[] BuildFilters(IReadOnlyList<string> extensions, string label, string all)
    {
        var patterns = new List<string>();
        foreach (string extension in extensions)
        {
            if (extension is "*" or "*.*") return [new(all, "*.*")];
            string suffix = extension.Trim().TrimStart('.');
            if (suffix.Length == 0 || suffix.Any(c => !char.IsAsciiLetterOrDigit(c)))
                throw new ArgumentException("文件筛选条件必须是实际扩展名。", nameof(extensions));
            patterns.Add("*." + suffix);
        }
        if (patterns.Count == 0) return [new(all, "*.*")];
        return [new(label, string.Join(';', patterns.Distinct(StringComparer.OrdinalIgnoreCase))), new(all, "*.*")];
    }

    private static async Task<T> RunSta<T>(nint owner, Func<T> action)
    {
        await PickerGate.WaitAsync();
        try
        {
            var completion = new TaskCompletionSource<T>(TaskCreationOptions.RunContinuationsAsynchronously);
            var thread = new Thread(() =>
            {
                int initialized = OleInitialize(0);
                if (initialized < 0) { completion.SetException(Marshal.GetExceptionForHR(initialized)!); return; }
                try
                {
                    GetWindowThreadProcessId(owner, out uint process);
                    if (owner == 0 || !IsWindow(owner) || process != (uint)Environment.ProcessId)
                        throw new InvalidOperationException(L10n.F("文件对话框的 {0} 主窗口已关闭。", Brand.Name));
                    completion.SetResult(action());
                }
                catch (Exception error) { completion.SetException(error); }
                finally { OleUninitialize(); }
            }) { IsBackground = true, Name = "MusicTag native picker" };
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
            return await completion.Task;
        }
        finally { PickerGate.Release(); }
    }

    /// <summary>Only observes dialogs created on our dedicated picker thread.</summary>
    private sealed class InitialPlacement : IDisposable
    {
        private readonly nint _owner;
        private readonly HookProc _callback;
        private nint _hook;
        private bool _placed;

        public InitialPlacement(nint owner)
        {
            _owner = owner;
            _callback = OnHook;
            _hook = SetWindowsHookEx(5, _callback, 0, GetCurrentThreadId()); // WH_CBT, this thread only
            if (_hook == 0) throw new Win32Exception(Marshal.GetLastWin32Error(), "无法设置文件对话框的初始窗口位置。");
        }

        private nint OnHook(int code, nint window, nint details)
        {
            if (code == 5 && !_placed && GetWindow(window, 4) == _owner) // HCBT_ACTIVATE, GW_OWNER
            {
                var name = new StringBuilder(64);
                GetClassName(window, name, name.Capacity);
                GetWindowThreadProcessId(window, out uint process);
                if (process == (uint)Environment.ProcessId && name.ToString() == "#32770")
                {
                    _placed = true;
                    try { Place(window); }
                    catch (Exception error) { System.Diagnostics.Debug.WriteLine(error); }
                }
            }
            return CallNextHookEx(_hook, code, window, details);
        }

        private void Place(nint window)
        {
            var monitor = new MonitorInfo { Size = (uint)Marshal.SizeOf<MonitorInfo>() };
            if (!GetMonitorInfo(MonitorFromWindow(_owner, 2), ref monitor)) return;
            Rect work = monitor.Work;
            double scale = Math.Max(96, GetDpiForWindow(_owner)) / 96d;
            int margin = (int)Math.Round(24 * scale);
            int width = Math.Min((int)Math.Round(960 * scale), Math.Max(320, work.Right - work.Left - margin * 2));
            int height = Math.Min((int)Math.Round(680 * scale), Math.Max(240, work.Bottom - work.Top - margin * 2));
            GetWindowRect(_owner, out Rect ownerRect);
            int x = Math.Clamp(ownerRect.Left + (ownerRect.Right - ownerRect.Left - width) / 2, work.Left, Math.Max(work.Left, work.Right - width));
            int y = Math.Clamp(ownerRect.Top + (ownerRect.Bottom - ownerRect.Top - height) / 2, work.Top, Math.Max(work.Top, work.Bottom - height));
            if (IsZoomed(window) || IsIconic(window)) ShowWindow(window, 9); // SW_RESTORE
            SetWindowPos(window, 0, x, y, width, height, 0x14); // SWP_NOZORDER | SWP_NOACTIVATE
        }

        public void Dispose()
        {
            if (_hook != 0) { UnhookWindowsHookEx(_hook); _hook = 0; }
            GC.KeepAlive(_callback);
        }
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private readonly struct FilterSpec
    {
        [MarshalAs(UnmanagedType.LPWStr)] public readonly string Name;
        [MarshalAs(UnmanagedType.LPWStr)] public readonly string Pattern;
        public FilterSpec(string name, string pattern) { Name = name; Pattern = pattern; }
    }
    [StructLayout(LayoutKind.Sequential)] private struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] private struct MonitorInfo { public uint Size; public Rect Monitor, Work; public uint Flags; }
    [UnmanagedFunctionPointer(CallingConvention.Winapi)] private delegate nint HookProc(int code, nint window, nint details);

    [DllImport("ole32.dll")] private static extern int OleInitialize(nint reserved);
    [DllImport("ole32.dll")] private static extern void OleUninitialize();
    [DllImport("kernel32.dll")] private static extern uint GetCurrentThreadId();
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(nint window, out uint process);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool IsWindow(nint window);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] private static extern nint SetWindowsHookEx(int kind, HookProc callback, nint module, uint thread);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool UnhookWindowsHookEx(nint hook);
    [DllImport("user32.dll")] private static extern nint CallNextHookEx(nint hook, int code, nint window, nint details);
    [DllImport("user32.dll")] private static extern nint GetWindow(nint window, uint command);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int GetClassName(nint window, StringBuilder name, int capacity);
    [DllImport("user32.dll")] private static extern nint MonitorFromWindow(nint window, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool GetMonitorInfo(nint monitor, ref MonitorInfo info);
    [DllImport("user32.dll")] private static extern uint GetDpiForWindow(nint window);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool GetWindowRect(nint window, out Rect rectangle);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool IsZoomed(nint window);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool IsIconic(nint window);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool ShowWindow(nint window, int command);
    [DllImport("user32.dll")] [return: MarshalAs(UnmanagedType.Bool)] private static extern bool SetWindowPos(nint window, nint after, int x, int y, int width, int height, uint flags);

    // Vtables match shobjidl_core.h in the Windows SDK. Redeclare inherited
    // slots on IFileOpenDialog, as required by classic COM interop.
    [ComImport, Guid("42F85136-DB7E-439C-85F1-E4075D135FC8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IFileDialog
    {
        [PreserveSig] int Show(nint owner);
        void SetFileTypes(uint count, [MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 0)] FilterSpec[] filters);
        void SetFileTypeIndex(uint index);
        void GetFileTypeIndex(out uint index);
        void Advise(nint events, out uint cookie);
        void Unadvise(uint cookie);
        void SetOptions(uint options);
        void GetOptions(out uint options);
        void SetDefaultFolder(IShellItem folder);
        void SetFolder(IShellItem folder);
        void GetFolder(out IShellItem folder);
        void GetCurrentSelection(out IShellItem item);
        void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string name);
        void GetFileName(out nint name);
        void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string title);
        void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string text);
        void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string text);
        void GetResult(out IShellItem item);
        void AddPlace(IShellItem item, uint alignment);
        void SetDefaultExtension([MarshalAs(UnmanagedType.LPWStr)] string extension);
        void Close(int result);
        void SetClientGuid(ref Guid guid);
        void ClearClientData();
        void SetFilter(nint filter);
    }

    [ComImport, Guid("D57C7288-D4AD-4768-BE02-9D969532D960"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IFileOpenDialog : IFileDialog
    {
        [PreserveSig] new int Show(nint owner);
        new void SetFileTypes(uint count, [MarshalAs(UnmanagedType.LPArray, SizeParamIndex = 0)] FilterSpec[] filters);
        new void SetFileTypeIndex(uint index);
        new void GetFileTypeIndex(out uint index);
        new void Advise(nint events, out uint cookie);
        new void Unadvise(uint cookie);
        new void SetOptions(uint options);
        new void GetOptions(out uint options);
        new void SetDefaultFolder(IShellItem folder);
        new void SetFolder(IShellItem folder);
        new void GetFolder(out IShellItem folder);
        new void GetCurrentSelection(out IShellItem item);
        new void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string name);
        new void GetFileName(out nint name);
        new void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string title);
        new void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string text);
        new void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string text);
        new void GetResult(out IShellItem item);
        new void AddPlace(IShellItem item, uint alignment);
        new void SetDefaultExtension([MarshalAs(UnmanagedType.LPWStr)] string extension);
        new void Close(int result);
        new void SetClientGuid(ref Guid guid);
        new void ClearClientData();
        new void SetFilter(nint filter);
        void GetResults(out IShellItemArray items);
        void GetSelectedItems(out IShellItemArray items);
    }

    [ComImport, Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItem
    {
        void BindToHandler(nint context, ref Guid handler, ref Guid iid, out nint result);
        void GetParent(out IShellItem parent);
        void GetDisplayName(uint kind, out nint name);
        void GetAttributes(uint mask, out uint attributes);
        void Compare(IShellItem other, uint hint, out int order);
    }

    [ComImport, Guid("B63EA76D-1F85-456F-A19C-48159EFA858B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface IShellItemArray
    {
        void BindToHandler(nint context, ref Guid handler, ref Guid iid, out nint result);
        void GetPropertyStore(uint flags, ref Guid iid, out nint store);
        void GetPropertyDescriptionList(nint key, ref Guid iid, out nint list);
        void GetAttributes(uint flags, uint mask, out uint attributes);
        void GetCount(out uint count);
        void GetItemAt(uint index, out IShellItem item);
        void EnumItems(out nint items);
    }
}
