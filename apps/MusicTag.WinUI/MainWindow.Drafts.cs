using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace MusicTag.WinUI;

public sealed partial class MainWindow
{
    private bool _checkingClose;
    private async void OnPendingDrafts(object sender, RoutedEventArgs e) =>
        await SafeAsync(async () => await ManageDraftsAsync(false));

    private async Task<bool> ManageDraftsAsync(bool closing)
    {
        var drafts = ViewModel.InactiveDrafts().ToList();
        foreach (var (match, draft) in _agentReviewDrafts)
            drafts.Add(ViewModel.LyricDraft(match.Path, draft.Text, () => _agentReviewDrafts.Remove(match), match.SourceVersion));
        if (drafts.Count == 0)
        {
            if (!closing) ViewModel.Status = "没有其他暂存草稿。";
            return true;
        }
        var list = new ListView { SelectionMode = ListViewSelectionMode.Single, MaxHeight = 180 };
        foreach (var draft in drafts)
            list.Items.Add(new TextBlock { Text = L10n.T(draft.Kind) + "\n" + string.Join("\n", draft.Paths),
                TextWrapping = TextWrapping.Wrap, MaxWidth = 420, IsTextSelectionEnabled = true, Margin = new Thickness(0,5,0,5) });
        var text = new TextBox { IsReadOnly = true, AcceptsReturn = true, TextWrapping = TextWrapping.Wrap, MaxHeight = 150 };
        list.SelectionChanged += (_, _) => text.Text = list.SelectedIndex < 0 ? "" : drafts[list.SelectedIndex].Text;
        list.SelectedIndex = 0;
        var content = new StackPanel { Spacing = 8, Children = {
            new TextBlock { Text = L10n.T("关闭程序会丢失以下未保存的修改。可恢复到编辑区或复制文本。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 420 },
            list, text } };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = L10n.T("暂存草稿"), Content = content,
            PrimaryButtonText = L10n.T("恢复所选"), SecondaryButtonText = L10n.T(closing ? "放弃全部并关闭" : "放弃所选"),
            CloseButtonText = L10n.T("取消"), DefaultButton = ContentDialogButton.Close
        };
        var answer = await dialog.ShowAsync();
        if (answer == ContentDialogResult.Primary && list.SelectedIndex >= 0)
        {
            await drafts[list.SelectedIndex].Restore();
            RestoreSelection();
            ViewModel.Status = "草稿已恢复到编辑区。";
        }
        if (answer == ContentDialogResult.Secondary)
        {
            // For close, do not discard in-memory drafts until all dialogs
            // and the settings save have succeeded.
            if (closing) return true;
            if (list.SelectedIndex >= 0) drafts[list.SelectedIndex].Discard();
        }
        return false;
    }

    private async Task<bool> ConfirmPlanAsync(string text)
    {
        if (IsAgentActive) return true;
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot, Title = L10n.T("确认保存内容"),
            Content = new ScrollViewer { MaxHeight = 400, Content = new TextBlock {
                Text = text, MaxWidth = 450, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true } },
            PrimaryButtonText = L10n.T("保存标签"), CloseButtonText = L10n.T("取消"), DefaultButton = ContentDialogButton.Close
        };
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }
}
