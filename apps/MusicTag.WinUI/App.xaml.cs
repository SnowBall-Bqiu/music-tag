using Microsoft.UI.Xaml;

namespace MusicTag.WinUI;

public partial class App : Application
{
    private Window? _window;
    public App() => InitializeComponent();

    protected override async void OnLaunched(LaunchActivatedEventArgs args)
    {
        var paths = ExternalFileActivation.LaunchPaths();
        if (paths.Length > 0 && await ExternalFileActivation.ForwardAsync(paths))
        {
            Exit();
            return;
        }

        var window = new MainWindow();
        _window = window;
        var activation = new ExternalFileActivation(externalPaths =>
            window.DispatcherQueue.TryEnqueue(() => window.QueueExternalPaths(externalPaths)));
        window.Closed += (_, _) =>
        {
            activation.Dispose();
            if (ReferenceEquals(_window, window)) _window = null;
        };
        window.Activate();
        if (paths.Length > 0) window.QueueExternalPaths(paths);
    }
}
