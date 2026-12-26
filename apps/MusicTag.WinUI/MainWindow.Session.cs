using System.ComponentModel;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Windows.Graphics;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private readonly HashSet<string> _externalPaths = new(StringComparer.OrdinalIgnoreCase);
    private bool _sessionReady;

    internal void QueueExternalPaths(string[] paths)
    {
        foreach (string path in paths) _externalPaths.Add(path);
        DrainExternalPaths();
    }

    private async void DrainExternalPaths()
    {
        if (!_sessionReady || IsAgentActive || ViewModel.IsBusy || _closeApproved || _externalPaths.Count == 0) return;
        string[] paths = _externalPaths.ToArray();
        _externalPaths.Clear();
        RestoreFromTray();
        await ViewModel.ImportAsync(paths);
        RestoreSelection();
    }

    private void OnSessionViewModelChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName == nameof(MainViewModel.IsIdle) && ViewModel.IsIdle)
            DispatcherQueue.TryEnqueue(DrainExternalPaths);
    }

    private void RestoreWindowPlacement()
    {
        // Also fit the first launch on displays smaller than the default size.
        var saved = ViewModel.WindowPlacement is { HasRestorableSize: true } stored
            ? stored
            : new DesktopWindowPlacement(_appWindow.Position.X, _appWindow.Position.Y,
                _appWindow.Size.Width, _appWindow.Size.Height, false);
        if (saved.HasRestorableSize)
        {
            var rect = new RectInt32(saved.X, saved.Y, saved.Width, saved.Height);
            var area = DisplayArea.GetFromRect(rect, DisplayAreaFallback.Primary).WorkArea;
            if (saved.FitToWorkArea(area.X, area.Y, area.Width, area.Height) is { } placement)
            {
                _appWindow.MoveAndResize(new RectInt32(placement.X, placement.Y, placement.Width, placement.Height));
                ViewModel.WindowPlacement = placement;
                if (placement.Maximized && _appWindow.Presenter is OverlappedPresenter presenter) presenter.Maximize();
            }
        }
        CaptureWindowPlacement();
        _appWindow.Changed += (_, _) => CaptureWindowPlacement();
    }

    private void CaptureWindowPlacement()
    {
        if (_appWindow.Presenter is not OverlappedPresenter presenter) return;
        if (presenter.State == OverlappedPresenterState.Maximized && ViewModel.WindowPlacement is { } saved)
            ViewModel.WindowPlacement = saved with { Maximized = true };
        else if (presenter.State == OverlappedPresenterState.Restored)
            ViewModel.WindowPlacement = new DesktopWindowPlacement(_appWindow.Position.X, _appWindow.Position.Y, _appWindow.Size.Width, _appWindow.Size.Height, false);
    }

    private async Task ReadStartupUpdateAsync()
    {
        var result = await StartupUpdateNotice.CheckAsync(ViewModel.CheckUpdatesOnStartup,
            () => new CoreClient().ExecuteAsync("check_update"));
        if (_closeApproved || !ViewModel.CheckUpdatesOnStartup ||
            StartupUpdateNotice.VersionToShow(result, ViewModel.IgnoredUpdateVersion) is not { } latest) return;
        StartupUpdate.Message = L10n.F("有新版本 {0} 可用。", latest);
        StartupUpdate.Tag = latest;
        StartupUpdate.IsOpen = true;
    }

    private async void OnSkipStartupUpdate(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.IsIdle || IsAgentActive || StartupUpdate.Tag is not string latest) return;
        ViewModel.IgnoredUpdateVersion = latest;
        await ViewModel.SaveSettingsAsync();
        if (!ViewModel.HasError) StartupUpdate.IsOpen = false;
    }
}
