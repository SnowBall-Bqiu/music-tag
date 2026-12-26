using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private MatchReviewWindow? _matchReviewWindow;

    private async Task<MatchReviewWindow?> OpenMatchReviewAsync(BatchMatch match, OnlineApplicationOptions options, bool combineSources, bool useSuppliedLyrics = false)
    {
        if (_matchReviewWindow is not null)
        {
            _matchReviewWindow.Activate();
            return _matchReviewWindow;
        }
        var session = await ViewModel.PrepareMatchReviewAsync(match, options, combineSources, useSuppliedLyrics);
        if (session is null) return null;
        var window = new MatchReviewWindow(ViewModel, session);
        window.SetAgentReviewControls(() => IsAgentActive, StopAgentTask);
        _matchReviewWindow = window;
        window.Closed += (_, _) =>
        {
            if (ReferenceEquals(_matchReviewWindow, window)) _matchReviewWindow = null;
            Activate();
        };
        window.Activate();
        return window;
    }

    private static T? FindReviewControl<T>(DependencyObject root, string name) where T : FrameworkElement
    {
        if (root is T element && element.Name == name) return element;
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(root); i++)
            if (FindReviewControl<T>(VisualTreeHelper.GetChild(root, i), name) is { } found) return found;
        return null;
    }

    private static void AttachMatchReviewActions(ListView list, Func<BatchMatch, Task> review)
    {
        async void OnReviewClick(object sender, RoutedEventArgs args)
        {
            if (sender is Button { DataContext: BatchMatch match }) await review(match);
        }
        void BindContainer(ContainerContentChangingEventArgs args)
        {
            if (args.InRecycleQueue || args.Item is not BatchMatch match) return;
            var menu = new MenuFlyout();
            var item = new MenuFlyoutItem { Text = L10n.T("播放器复核…"), Icon = new SymbolIcon(Symbol.Play), IsEnabled = match.CanApply };
            item.Click += async (_, _) => await review(match);
            menu.Items.Add(item);
            args.ItemContainer.ContextFlyout = menu;
            if (FindReviewControl<Button>(args.ItemContainer, "ReviewMatchButton") is { } button)
            {
                button.Click -= OnReviewClick;
                button.Click += OnReviewClick;
            }
        }
        list.ContainerContentChanging += (_, args) =>
        {
            BindContainer(args);
            if (!args.InRecycleQueue && args.Phase == 0)
                args.RegisterUpdateCallback(1, (_, next) => BindContainer(next));
        };
    }
}
