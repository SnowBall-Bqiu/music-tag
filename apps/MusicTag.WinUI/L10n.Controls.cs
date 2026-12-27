using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace MusicTag.WinUI;

public static partial class L10n
{
    private static readonly List<(WeakReference<DependencyObject> Target, DependencyProperty Property)> Targets = [];

    static partial void ApplyTargets()
    {
        for (int i = Targets.Count - 1; i >= 0; i--)
        {
            var target = Targets[i];
            if (target.Target.TryGetTarget(out var element)) Apply(element, target.Property);
            else Targets.RemoveAt(i);
        }
    }

    private static DependencyProperty Register(string name) => DependencyProperty.RegisterAttached(name, typeof(string), typeof(L10n), new PropertyMetadata(null, OnKeyChanged));
    private static void OnKeyChanged(DependencyObject target, DependencyPropertyChangedEventArgs args)
    {
        var property = args.Property;
        Targets.Add((new WeakReference<DependencyObject>(target), property));
        Apply(target, property);
    }
    private static void Apply(DependencyObject target, DependencyProperty property)
    {
        var text = T((string?)target.GetValue(property) ?? "");
        if (property == TextProperty)
        {
            if (target is TextBlock block) block.Text = text;
            else if (target is MenuFlyoutItem item) item.Text = text;
        }
        else if (property == ContentProperty && target is ContentControl control) control.Content = text;
        else if (property == LabelProperty && target is AppBarButton button) button.Label = text;
        else if (property == PlaceholderProperty)
        {
            if (target is TextBox box) box.PlaceholderText = text;
            else if (target is AutoSuggestBox search) search.PlaceholderText = text;
        }
        else if (property == HeaderProperty)
        {
            if (target is NumberBox number) number.Header = text;
            else if (target is TextBox box) box.Header = text;
        }
    }

    public static readonly DependencyProperty TextProperty = Register("Text");
    public static string GetText(DependencyObject target) => (string)target.GetValue(TextProperty);
    public static void SetText(DependencyObject target, string value) => target.SetValue(TextProperty, value);
    public static readonly DependencyProperty ContentProperty = Register("Content");
    public static string GetContent(DependencyObject target) => (string)target.GetValue(ContentProperty);
    public static void SetContent(DependencyObject target, string value) => target.SetValue(ContentProperty, value);
    public static readonly DependencyProperty LabelProperty = Register("Label");
    public static string GetLabel(DependencyObject target) => (string)target.GetValue(LabelProperty);
    public static void SetLabel(DependencyObject target, string value) => target.SetValue(LabelProperty, value);
    public static readonly DependencyProperty PlaceholderProperty = Register("Placeholder");
    public static string GetPlaceholder(DependencyObject target) => (string)target.GetValue(PlaceholderProperty);
    public static void SetPlaceholder(DependencyObject target, string value) => target.SetValue(PlaceholderProperty, value);
    public static readonly DependencyProperty HeaderProperty = Register("Header");
    public static string GetHeader(DependencyObject target) => (string)target.GetValue(HeaderProperty);
    public static void SetHeader(DependencyObject target, string value) => target.SetValue(HeaderProperty, value);
}
