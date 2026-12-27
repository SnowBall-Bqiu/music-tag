using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private Action ConfigureOnlineDialogLayout(ContentDialog dialog, ScrollViewer body) => ConfigureScrollableDialogLayout(dialog, body);

    private Action ConfigureScrollableDialogLayout(ContentDialog dialog, ScrollViewer body, double maxWidth = 840)
    {
        body.HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled;
        body.HorizontalScrollMode = ScrollMode.Disabled;
        body.VerticalScrollBarVisibility = ScrollBarVisibility.Visible;
        body.VerticalScrollMode = ScrollMode.Enabled;
        body.HorizontalContentAlignment = HorizontalAlignment.Stretch;
        body.Padding = new Thickness(0, 0, 12, 0);

        void UpdateSize(object? sender, SizeChangedEventArgs? args)
        {
            double width = Math.Max(0, Math.Min(maxWidth, Root.ActualWidth - 48));
            double height = Math.Max(0, Root.ActualHeight - 32);
            // The template's BackgroundElement uses these resources, rather
            // than ContentDialog.MaxWidth. Keep its padded body inside it.
            dialog.Resources["ContentDialogMaxWidth"] = width;
            dialog.Resources["ContentDialogMinWidth"] = width;
            dialog.Resources["ContentDialogMaxHeight"] = height;
            body.Width = Math.Max(0, width - 50);
            // Reserve space for the dialog title and fixed action buttons,
            // and give the body an explicit viewport within that budget.
            body.Height = Math.Max(0, Math.Min(640, height - 208));
            body.MaxHeight = body.Height;
        }

        UpdateSize(null, null);
        Root.SizeChanged += UpdateSize;
        return () => Root.SizeChanged -= UpdateSize;
    }

    private static Grid CreateWrappingDialogOptions(IEnumerable<FrameworkElement> controls, double minimumColumnWidth = 160)
    {
        var children = controls.ToArray();
        var grid = new Grid { ColumnSpacing = 8, RowSpacing = 6, MinWidth = 0 };
        foreach (var child in children) grid.Children.Add(child);
        int previousColumns = 0;
        void Layout(double width)
        {
            int columns = Math.Clamp((int)((width + grid.ColumnSpacing) / minimumColumnWidth), 1, Math.Max(1, children.Length));
            if (columns == previousColumns) return;
            previousColumns = columns;
            grid.ColumnDefinitions.Clear(); grid.RowDefinitions.Clear();
            for (int i = 0; i < columns; i++) grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            for (int i = 0; i < (children.Length + columns - 1) / columns; i++) grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            for (int i = 0; i < children.Length; i++) { Grid.SetRow(children[i], i / columns); Grid.SetColumn(children[i], i % columns); }
        }
        Layout(500);
        grid.SizeChanged += (_, args) => Layout(args.NewSize.Width);
        return grid;
    }

    // The ViewModel outlives each dialog. Subscribe once per item, including
    // items already present when a dialog reopens, and release every handler.
    private static Action ObserveDialogItems<T>(ObservableCollection<T> items, Action<T, string?> itemChanged, Action collectionChanged)
        where T : class, INotifyPropertyChanged
    {
        var subscribed = new HashSet<T>();
        void OnItemChanged(object? sender, PropertyChangedEventArgs args)
        {
            if (sender is T item) itemChanged(item, args.PropertyName);
        }
        void Attach(T item) { if (subscribed.Add(item)) item.PropertyChanged += OnItemChanged; }
        void Detach(T item) { if (subscribed.Remove(item)) item.PropertyChanged -= OnItemChanged; }
        void OnCollectionChanged(object? sender, NotifyCollectionChangedEventArgs args)
        {
            if (args.Action == NotifyCollectionChangedAction.Reset)
            {
                foreach (var item in subscribed.ToArray()) Detach(item);
                foreach (var item in items) Attach(item);
            }
            else
            {
                if (args.OldItems is not null) foreach (T item in args.OldItems) Detach(item);
                if (args.NewItems is not null) foreach (T item in args.NewItems) Attach(item);
            }
            collectionChanged();
        }
        foreach (var item in items) Attach(item);
        items.CollectionChanged += OnCollectionChanged;
        return () =>
        {
            items.CollectionChanged -= OnCollectionChanged;
            foreach (var item in subscribed.ToArray()) Detach(item);
        };
    }
}
