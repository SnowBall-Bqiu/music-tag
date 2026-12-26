using System.Runtime.InteropServices;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private ITaskbarProgress? _taskbarProgress;
    private TaskProgress? _currentTaskProgress;

    private void InitializeTaskbar()
    {
        try
        {
            var type = Type.GetTypeFromCLSID(new Guid("56FDF344-FD6D-11D0-958A-006097C9A090"));
            if (type is null) return;
            _taskbarProgress = (ITaskbarProgress)Activator.CreateInstance(type)!;
            _taskbarProgress.HrInit();
            ViewModel.Core.TaskProgressChanged += OnTaskProgress;
            ViewModel.PropertyChanged += (_, args) =>
            {
                if (args.PropertyName == nameof(MainViewModel.IsBusy)) DispatcherQueue.TryEnqueue(UpdateTaskbarProgress);
            };
            Closed += (_, _) =>
            {
                ViewModel.Core.TaskProgressChanged -= OnTaskProgress;
                if (_taskbarProgress is not null)
                {
                    Marshal.FinalReleaseComObject(_taskbarProgress);
                    _taskbarProgress = null;
                }
            };
        }
        catch (COMException) { _taskbarProgress = null; }
    }

    private void UpdateTaskbarProgress()
    {
        if (_taskbarProgress is null || _trayClosed) return;
        try
        {
            if (_currentTaskProgress is { IsIndeterminate: false, Total: > 0 } progress)
            {
                _taskbarProgress.SetProgressState(_trayWindow, 2u);
                _taskbarProgress.SetProgressValue(_trayWindow, (ulong)Math.Clamp(progress.Completed, 0, progress.Total.Value), (ulong)progress.Total.Value);
            }
            else _taskbarProgress.SetProgressState(_trayWindow, ViewModel.IsBusy || _currentTaskProgress is not null ? 1u : 0u);
        }
        catch (COMException) { /* Explorer may be restarting. The app remains usable. */ }
    }

    private void OnTaskProgress(TaskProgress? progress) => DispatcherQueue.TryEnqueue(() =>
    {
        _currentTaskProgress = progress;
        UpdateTaskbarProgress();
    });

    // ITaskbarList3 inherits all preceding methods. Only the progress subset is used.
    [ComImport, Guid("EA1AFB91-9E28-4B86-90E9-9E9F8A5EEFAF"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    private interface ITaskbarProgress
    {
        void HrInit();
        void AddTab(nint window);
        void DeleteTab(nint window);
        void ActivateTab(nint window);
        void SetActiveAlt(nint window);
        void MarkFullscreenWindow(nint window, [MarshalAs(UnmanagedType.Bool)] bool fullscreen);
        void SetProgressValue(nint window, ulong completed, ulong total);
        void SetProgressState(nint window, uint flags);
    }
}
