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

        // Forwarding above can only reach a session that has already confirmed.
        var (language, choice) = UsageNoticeWindow.ReadPreferences();
        if (choice is "local" or "online")
        {
            StartSession(paths);
            return;
        }
        L10n.SetLanguage(language);
        var notice = new UsageNoticeWindow(() => StartSession(paths));
        _window = notice;
        notice.Closed += (_, _) =>
        {
            if (!ReferenceEquals(_window, notice)) return;
            _window = null;
            LegalDocuments.Close();
            Exit();
        };
        notice.Activate();
    }

    private void StartSession(string[] paths)
    {
        var window = new MainWindow();
        _window = window;
        var activation = new ExternalFileActivation(externalPaths =>
            window.DispatcherQueue.TryEnqueue(() => window.QueueExternalPaths(externalPaths)));
        window.Closed += (_, _) =>
        {
            activation.Dispose();
            LegalDocuments.Close();
            if (ReferenceEquals(_window, window)) _window = null;
        };
        window.Activate();
        if (paths.Length > 0) window.QueueExternalPaths(paths);
    }
}
