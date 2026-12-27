using System.Diagnostics;
using System.Text.Json.Nodes;
using System.Text.Json;
using Microsoft.UI;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Input;
using Windows.ApplicationModel.DataTransfer;
using Windows.System;

namespace MusicTag.WinUI;

public sealed partial class MainWindow : Window
{
    public MainViewModel ViewModel { get; } = new();
    private bool _loaded;
    private bool _restoringSelection;
    private bool _closeApproved;
    private bool _selectionChanging;
    private readonly AppWindow _appWindow;

    public MainWindow()
    {
        InitializeComponent();
        Title = Brand.WindowTitle;
        Root.DataContext = ViewModel;
        ViewModel.FilesUpdated += RestoreSelection;
        ViewModel.ConfirmSavePlan = ConfirmPlanAsync;
        ViewModel.ConfirmPictureRemoval = count => IsAgentActive ? Task.FromResult(true)
            : ConfirmAsync("确认替换封面", L10n.F("本次将移除 {0} 张原图。继续保存吗？", count), "替换封面");
        ViewModel.PropertyChanged += OnSessionViewModelChanged;
        SystemBackdrop = new MicaBackdrop();
        var id = Win32Interop.GetWindowIdFromWindow(WinRT.Interop.WindowNative.GetWindowHandle(this));
        _appWindow = AppWindow.GetFromWindowId(id);
        Brand.ApplyWindowIcon(_appWindow);
        _appWindow.Resize(new Windows.Graphics.SizeInt32(1340, 900));
        _appWindow.Closing += OnClosing;
        Root.ActualThemeChanged += (_, _) => ApplyTitleBarTheme();
        L10n.Changed += ApplyLanguage;
        Closed += (_, _) => L10n.Changed -= ApplyLanguage;
        InitializeTray();
    }

    private async void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_loaded) return;
        _loaded = true;
        await ViewModel.InitializeAsync();
        _ = Task.Run(CleanupViewedCovers);
        RestoreWindowPlacement();
        BuildFileColumns();
        BuildFilterFieldChoices();
        ApplyTheme();
        UpdateTray();
        StartAgentPipe();
        _sessionReady = true;
        DrainExternalPaths();
        _ = ReadStartupUpdateAsync();
    }

    private void ApplyTheme()
    {
        Root.RequestedTheme = ViewModel.ThemeIndex switch { 1 => ElementTheme.Light, 2 => ElementTheme.Dark, _ => ElementTheme.Default };
        ApplyTitleBarTheme();
    }
    private void ApplyLanguage()
    {
        Title = Brand.WindowTitle;
        ViewModel.RefreshLanguage();
        if (_loaded) { BuildFileColumns(); BuildFilterFieldChoices(); UpdateTray(); }
    }
    private void ApplyTitleBarTheme()
    {
        bool dark = Root.ActualTheme == ElementTheme.Dark;
        var foreground = dark ? Colors.White : Colors.Black;
        var background = dark ? Windows.UI.Color.FromArgb(255, 32, 32, 32) : Windows.UI.Color.FromArgb(255, 243, 243, 243);
        _appWindow.TitleBar.ForegroundColor = foreground;
        _appWindow.TitleBar.BackgroundColor = background;
        _appWindow.TitleBar.ButtonForegroundColor = foreground;
        _appWindow.TitleBar.ButtonBackgroundColor = background;
        _appWindow.TitleBar.InactiveForegroundColor = dark ? Colors.Gray : Colors.DimGray;
        _appWindow.TitleBar.InactiveBackgroundColor = background;
        _appWindow.TitleBar.ButtonInactiveForegroundColor = dark ? Colors.Gray : Colors.DimGray;
        _appWindow.TitleBar.ButtonInactiveBackgroundColor = background;
    }

    private string[] AudioExtensions => ViewModel.AudioExtensions;
    private nint WindowHandle => WinRT.Interop.WindowNative.GetWindowHandle(this);
    private Task<string[]> OpenPathsAsync(bool multiple, params string[] extensions) => NativePickers.OpenFilesAsync(WindowHandle, extensions, multiple);
    private Task<string?> PickFolderAsync() => NativePickers.PickFolderAsync(WindowHandle);
    private Task<string?> SavePathAsync(string suggested, string display, string extension) => NativePickers.SaveFileAsync(WindowHandle, suggested, L10n.T(display), extension);

    private async Task SafeAsync(Func<Task> action)
    {
        try { await action(); }
        catch (Exception ex) { ViewModel.ShowError(ex); }
    }

    private async void OnAddFiles(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        var files = await OpenPathsAsync(true, AudioExtensions);
        if (files.Length > 0) await ViewModel.ImportAsync(files);
    });

    private async void OnAddFolder(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        string? path = await PickFolderAsync();
        if (path is not null) await ViewModel.ImportAsync([path], directories: true);
    });

    private void OnDragOver(object sender, DragEventArgs e)
    {
        e.AcceptedOperation = !ViewModel.IsBusy && e.DataView.Contains(StandardDataFormats.StorageItems) ? DataPackageOperation.Copy : DataPackageOperation.None;
        e.DragUIOverride.Caption = L10n.T("添加音乐文件和文件夹");
    }

    private async void OnDrop(object sender, DragEventArgs e)
    {
        if (ViewModel.IsBusy || !e.DataView.Contains(StandardDataFormats.StorageItems)) return;
        var deferral = e.GetDeferral();
        await SafeAsync(async () =>
        {
            var items = await e.DataView.GetStorageItemsAsync();
            await ViewModel.ImportAsync(items.Select(i => i.Path).Where(p => !string.IsNullOrEmpty(p)).ToArray());
        });
        deferral.Complete();
    }

    private async void OnFileSelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (_restoringSelection || ViewModel.IsBusy || ViewModel.IsUpdatingFiles || _selectionChanging) return;
        var requestedPaths = FileList.SelectedItems.Cast<AudioSummary>().Select(f => f.Path).ToHashSet(StringComparer.OrdinalIgnoreCase);
        if (ViewModel.IsDirty)
        {
            _selectionChanging = true;
            bool discard;
            try { discard = await ConfirmDiscardAsync(); }
            finally { _selectionChanging = false; }
            if (!discard)
            {
                RestoreSelection();
                return;
            }
            _restoringSelection = true;
            FileList.SelectedItems.Clear();
            foreach (var file in ViewModel.Files.Where(f => requestedPaths.Contains(f.Path))) FileList.SelectedItems.Add(file);
            _restoringSelection = false;
        }
        // Each selection owns a generation; a slower old read cannot overwrite a newer selection.
        await ViewModel.SelectAsync(FileList.SelectedItems.Cast<AudioSummary>().ToArray());
        await ViewModel.RestoreAgentDraftAsync();
    }

    private async Task<bool> ConfirmDiscardAsync(bool deferDiscard = false)
    {
        var message = new TextBlock { Text = L10n.T("当前编辑尚未保存。可先保存，或丢弃修改后继续。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 440 };
        var dialog = new ContentDialog
        {
            XamlRoot = Root.XamlRoot,
            Title = L10n.T("编辑尚未保存"),
            Content = message,
            PrimaryButtonText = L10n.T("保存并继续"),
            SecondaryButtonText = L10n.T("丢弃修改"),
            CloseButtonText = L10n.T("继续编辑"),
            DefaultButton = ContentDialogButton.Close
        };
        var result = await dialog.ShowAsync();
        if (result == ContentDialogResult.Primary)
        {
            await ViewModel.SaveAsync();
            return !ViewModel.HasError && !ViewModel.IsDirty;
        }
        if (result == ContentDialogResult.Secondary && !deferDiscard) await ViewModel.SelectAsync(ViewModel.Selection.ToArray());
        return result != ContentDialogResult.None;
    }

    private async Task<bool> ConfirmAsync(string title, string message, string primary)
    {
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T(title), Content = L10n.T(message), PrimaryButtonText = L10n.T(primary), CloseButtonText = L10n.T("取消"), DefaultButton = ContentDialogButton.Close };
        return await dialog.ShowAsync() == ContentDialogResult.Primary;
    }

    private void RestoreSelection()
    {
        _restoringSelection = true;
        FileList.SelectedItems.Clear();
        foreach (var selected in ViewModel.Selection)
        {
            var item = ViewModel.VisibleFile(selected.Path);
            if (item is not null) FileList.SelectedItems.Add(item);
        }
        _restoringSelection = false;
    }

    private async void OnSave(object sender, RoutedEventArgs e)
    {
        await ViewModel.SaveAsync();
        await ViewModel.RestoreAgentDraftAsync();
        RestoreSelection();
    }
    private void OnSaveShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; if (ViewModel.IsEditorEnabled) OnSave(sender, null!); }
    private void OnOpenShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; if (ViewModel.IsIdle) OnAddFiles(sender, null!); }
    private void OnFilterShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; FilterBox.Focus(FocusState.Keyboard); }
    private void OnRefreshShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; if (ViewModel.IsIdle) OnRefresh(sender, null!); }
    private void OnRefreshSelectedShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        args.Handled = true;
        if (ViewModel.IsIdle && ViewModel.HasSelection) OnRefreshSelected(sender, null!);
    }
    private void OnFolderShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; if (ViewModel.IsIdle) OnAddFolder(sender, null!); }
    private void OnRenameSingleShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args)
    {
        args.Handled = true;
        if (ViewModel.SingleSelection) OnRenameSingle(sender, null!);
    }
    private void OnClearShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; if (ViewModel.IsIdle) OnClearSelection(sender, null!); }
    private void OnInvertShortcut(KeyboardAccelerator sender, KeyboardAcceleratorInvokedEventArgs args) { args.Handled = true; if (ViewModel.IsIdle) OnInvertSelection(sender, null!); }
    private async void OnCancel(object sender, RoutedEventArgs e)
    {
        if (IsAgentActive) StopAgentTask();
        else await ViewModel.CancelAsync();
    }
    private async void OnRefresh(object sender, RoutedEventArgs e)
    {
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        await ViewModel.RefreshAsync();
        RestoreSelection();
    }
    private async void OnRefreshSelected(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection || IsAgentActive) return;
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        await ViewModel.RefreshSelectedAsync();
        RestoreSelection();
    }

    private void BuildFilterFieldChoices()
    {
        string selected = ViewModel.FilterField;
        FilterFieldBox.Items.Clear();
        foreach (var field in ViewModel.FilterFields)
            FilterFieldBox.Items.Add(new ComboBoxItem { Tag = field.Key, Content = L10n.T(field.Label) });
        FilterFieldBox.SelectedValue = selected;
    }

    private int _filterRevision;
    private async void OnFilterInput(AutoSuggestBox sender, AutoSuggestBoxTextChangedEventArgs e)
    {
        int revision = ++_filterRevision;
        if (e.Reason != AutoSuggestionBoxTextChangeReason.UserInput) return;
        await Task.Delay(125);
        if (revision == _filterRevision && !IsAgentActive) ViewModel.Filter = sender.Text;
    }
    private void OnFilterSubmit(AutoSuggestBox sender, AutoSuggestBoxQuerySubmittedEventArgs e)
    {
        ++_filterRevision;
        if (!IsAgentActive) ViewModel.Filter = sender.Text;
    }

    private void OnFilterFieldChanged(object sender, SelectionChangedEventArgs e)
    {
        if (FilterFieldBox.SelectedItem is ComboBoxItem { Tag: string key }) ViewModel.FilterField = key;
    }

    private void OnChooseExistingTagValue(object sender, RoutedEventArgs e)
    {
        if (sender is not Button { DataContext: TagField field } button || IsAgentActive) return;
        var menu = new MenuFlyout();
        foreach (string value in field.ExistingValues)
        {
            var item = new MenuFlyoutItem { Text = value };
            item.Click += (_, _) => { field.Choose(value); };
            menu.Items.Add(item);
        }
        menu.ShowAt(button);
    }
    private async void OnUndo(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.SingleSelection) { ViewModel.Error = "请选择一首音乐以撤销保存。"; return; }
        if (!await ConfirmAsync("撤销最近一次保存", "将使用备份恢复音频文件，并丢弃当前编辑区修改。", "恢复备份")) return;
        await ViewModel.UndoAsync(); RestoreSelection();
    }
    private void OnSelectAll(object sender, RoutedEventArgs e) => FileList.SelectAll();
    private void OnClearSelection(object sender, RoutedEventArgs e) => FileList.SelectedItems.Clear();
    private void OnInvertSelection(object sender, RoutedEventArgs e)
    {
        var selected = FileList.SelectedItems.Cast<AudioSummary>().ToHashSet();
        _restoringSelection = true;
        FileList.SelectedItems.Clear();
        foreach (var file in ViewModel.Files.Where(f => !selected.Contains(f))) FileList.SelectedItems.Add(file);
        _restoringSelection = false;
        OnFileSelectionChanged(FileList, null!);
    }
    private async void OnRemoveItems(object sender, RoutedEventArgs e)
    {
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        await ViewModel.RemoveFromLibraryAsync();
    }
    private async void OnRecycleItems(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection) { ViewModel.Error = L10n.T("请先选择音乐文件。"); return; }
        string message = string.Format(L10n.T("将把所选 {0} 个音频文件移到 Windows 回收站。不会移动旁挂歌词、图片或程序备份。仅支持本机固定磁盘上的普通文件；无法回收时不会永久删除。"), ViewModel.Selection.Count);
        if (!await ConfirmAsync("移到回收站", message, "移到回收站")) return;
        // Do not discard or reload a draft until the user has confirmed the
        // operation. Keep the revision the user actually selected if they discard.
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync(deferDiscard: true)) return;
        await ViewModel.RecycleSelectionAsync(); RestoreSelection();
    }
    private async void OnRemoveTags(object sender, RoutedEventArgs e)
    {
        if (!ViewModel.HasSelection) { ViewModel.Error = "请先选择音乐文件。"; return; }
        if (ViewModel.IsDirty && !await ConfirmAsync("编辑尚未保存", "移除成功后会放弃当前草稿。取消会保留编辑和文件。", "继续确认")) return;
        if (!await ConfirmAsync("移除所选文件全部标签", L10n.F("将删除 {0} 首音乐的标签与封面。", ViewModel.Selection.Count) + L10n.T("外部歌词和封面文件保持不变。") + L10n.T(ViewModel.BackupEnabled ? "程序先创建文件备份。" : "当前已关闭文件备份。"), "移除标签")) return;
        await ViewModel.RemoveTagsAsync(); RestoreSelection();
    }
    private async void OnOpenDirectory(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        if (!ViewModel.HasSelection) throw new InvalidOperationException("请先选择音乐文件。");
        string? directory = System.IO.Path.GetDirectoryName(ViewModel.Selection[0].Path);
        if (directory is not null) await Launcher.LaunchFolderPathAsync(directory);
    });

    private async void OnLocateFile(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        if (ViewModel.Selection.FirstOrDefault() is not AudioSummary file)
            throw new InvalidOperationException(L10n.T("请先选择音乐文件。"));
        await LocateFileAsync(file.Path);
    });

    private Task LocateFileAsync(string path) => NativePickers.LocateFileAsync(WindowHandle, MainViewModel.AgentPath(path));

    private async void OnRenameSingle(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        if (!ViewModel.SingleSelection || IsAgentActive || !ViewModel.IsIdle) return;
        var file = ViewModel.Selection[0];
        string path = file.Path;
        string? name = await EditFileNameAsync(file);
        if (name is null || IsAgentActive || !ViewModel.IsIdle || !ViewModel.SingleSelection || ViewModel.Selection[0] != file) return;
        if (name.Length == 0 || name is "." or ".." || name.IndexOfAny(System.IO.Path.GetInvalidFileNameChars()) >= 0)
            throw new InvalidOperationException(L10n.T("请输入有效的文件名。"));
        string target = System.IO.Path.Combine(file.Directory, name + System.IO.Path.GetExtension(path));
        if (target.Equals(path, StringComparison.Ordinal)) return;
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        await ViewModel.RunAsync("正在重命名文件…", async () =>
        {
            ViewModel.AgentEnsureKnownState([path]);
            var items = await ViewModel.Core.ExecuteAsync<List<RenameItem>>("rename_preview",
                new { path, target_name = System.IO.Path.GetFileName(target), sidecars = ViewModel.RenameSidecars });
            if (items.Count != 1 || !items[0].CanApply)
                throw new InvalidOperationException(items.FirstOrDefault()?.Error ?? L10n.T("预览已失效，请重新生成并核对后应用。"));
            var receipt = await ViewModel.Core.ExecuteAsync("rename_apply", new { items, sidecars = ViewModel.RenameSidecars });
            await ViewModel.SyncAgentFilesAsync("rename_apply", receipt);
        });
        RestoreSelection();
    });
    private async void OnSort(object sender, RoutedEventArgs e)
    {
        ViewModel.Sort(((Button)sender).Tag?.ToString() ?? "name");
        BuildFileColumns();
        await Task.CompletedTask;
    }

    private async void OnCoverSelection(object sender, SelectionChangedEventArgs e) => await ViewModel.PreviewCoverAsync(CoverList.SelectedItem as Picture);
    private async void OnAddCover(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        var file = (await OpenPathsAsync(false, ".jpg", ".jpeg", ".png", ".webp", ".bmp", ".gif")).FirstOrDefault();
        if (file is not null) await ViewModel.AddCoverAsync(file);
    });
    private async void OnImportAudioCovers(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        var file = (await OpenPathsAsync(false, AudioExtensions)).FirstOrDefault();
        if (file is null) return;
        var pictures = await ViewModel.ReadAudioPicturesAsync(file);
        if (pictures.Count == 0) return;
        var list = new ListView { ItemsSource = pictures, DisplayMemberPath = "Display", SelectionMode = ListViewSelectionMode.Multiple, Height = 280, IsMultiSelectCheckBoxEnabled = true };
        foreach (var picture in pictures) list.SelectedItems.Add(picture);
        var content = new StackPanel { Spacing = 12, MinWidth = 500 };
        var thumbnail = new Image { Height = 150, Stretch = Stretch.Uniform };
        content.Children.Add(new TextBlock { Text = file, TextWrapping = TextWrapping.Wrap, MaxWidth = 580 });
        content.Children.Add(new TextBlock { Text = L10n.T("选择要加入编辑区的封面，可多选。保存标签后写入当前所选音乐。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 580 });
        content.Children.Add(list);
        content.Children.Add(thumbnail);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("从音频导入封面"), Content = content, PrimaryButtonText = L10n.T("加入编辑区"), CloseButtonText = L10n.T("取消") };
        list.SelectionChanged += async (_, _) =>
        {
            dialog.IsPrimaryButtonEnabled = list.SelectedItems.Count > 0;
            if (list.SelectedItem is not Picture picture) { thumbnail.Source = null; return; }
            try
            {
                using var stream = new Windows.Storage.Streams.InMemoryRandomAccessStream();
                using (var writer = new Windows.Storage.Streams.DataWriter(stream.GetOutputStreamAt(0))) { writer.WriteBytes(picture.Data); await writer.StoreAsync(); }
                stream.Seek(0);
                var image = new Microsoft.UI.Xaml.Media.Imaging.BitmapImage(); await image.SetSourceAsync(stream);
                if (ReferenceEquals(list.SelectedItem, picture)) thumbnail.Source = image;
            }
            catch { thumbnail.Source = null; }
        };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) await ViewModel.AddAudioPicturesAsync(list.SelectedItems.Cast<Picture>());
    });
    private async void OnRemoveCover(object sender, RoutedEventArgs e)
    {
        if (CoverList.SelectedItem is Picture picture) await ViewModel.RemoveCoverAsync(picture);
        else ViewModel.Error = "请先选择一张封面。";
    }
    private async void OnCoverMetadata(object sender, RoutedEventArgs e)
    {
        var picture = CoverList.SelectedItem as Picture ?? ViewModel.Pictures.FirstOrDefault();
        if (picture is null) { ViewModel.Error = "请先选择一张封面。"; return; }
        var types = new[] { "其它", "文件图标", "其它图标", "封面（正面）", "封面（背面）", "内页", "介质", "主艺术家", "艺术家", "指挥", "乐队 / 乐团", "作曲", "作词", "录音场所", "录音期间", "演出期间", "视频截帧", "彩色鱼", "插图", "艺术家标志", "出版方标志" };
        var type = new ComboBox { Header = L10n.T("封面类型"), HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string text in types) type.Items.Add(L10n.T(text));
        type.SelectedIndex = Math.Clamp(picture.PictureType, 0, 20);
        var description = new TextBox { Header = L10n.T("描述"), Text = picture.Description };
        var content = new StackPanel { Spacing = 12, MinWidth = 360 }; content.Children.Add(type); content.Children.Add(description);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("封面类型与描述"), Content = content, PrimaryButtonText = L10n.T("应用"), CloseButtonText = L10n.T("取消") };
        if (await dialog.ShowAsync() == ContentDialogResult.Primary) ViewModel.UpdateCoverMetadata(picture, (uint)type.SelectedIndex, description.Text);
    }
    private async void OnExportCover(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        var picture = CoverList.SelectedItem as Picture ?? ViewModel.Pictures.FirstOrDefault();
        if (picture is null) throw new InvalidOperationException("没有可导出的封面。");
        string extension = picture.MimeType switch { "image/png" => ".png", "image/webp" => ".webp", "image/bmp" => ".bmp", "image/gif" => ".gif", "image/jpeg" => ".jpg", _ => throw new InvalidOperationException(L10n.T("封面图片格式不受支持")) };
        string? path = await SavePathAsync("cover", "封面图片", extension);
        if (path is not null) await ViewModel.ExportCoverAsync(picture, path, overwrite: true);
    });
    private async void OnResizeCover(object sender, RoutedEventArgs e)
    {
        var picture = CoverList.SelectedItem as Picture ?? ViewModel.Pictures.FirstOrDefault();
        if (picture is null) { ViewModel.Error = "请先添加或选择一张封面。"; return; }
        var size = new NumberBox { Header = L10n.T("最长边像素（保持比例）"), Minimum = 1, Maximum = 16384, Value = 1000, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var format = new ComboBox { Header = L10n.T("图片格式"), HorizontalAlignment = HorizontalAlignment.Stretch };
        format.Items.Add(L10n.T("自动")); format.Items.Add("JPEG"); format.Items.Add("PNG"); format.SelectedIndex = 0;
        var quality = new NumberBox { Header = L10n.T("JPEG 质量（1–100）"), Minimum = 1, Maximum = 100, Value = ViewModel.CoverWriteQuality, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var maxBytes = new NumberBox { Header = L10n.T("封面大小上限（KB，0 为不限）"), Minimum = 0, Maximum = 102400, Value = 0, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var content = new StackPanel { Spacing = 12, MinWidth = 380 };
        foreach (var control in new UIElement[] { size, format, quality, maxBytes, message }) content.Children.Add(control);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("调整封面"), Content = content, PrimaryButtonText = L10n.T("应用到编辑区"), CloseButtonText = L10n.T("取消") };
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            await ViewModel.ResizeCoverAsync(picture,
                double.IsFinite(size.Value) ? (int)size.Value : 1000,
                format.SelectedIndex switch { 1 => "jpeg", 2 => "png", _ => "auto" },
                double.IsFinite(quality.Value) ? (int)quality.Value : 90,
                double.IsFinite(maxBytes.Value) ? (long)(Math.Clamp(maxBytes.Value, 0, 102400) * 1024) : 0);
            args.Cancel = ViewModel.HasError; message.Text = ViewModel.Error;
            deferral.Complete();
        };
        await dialog.ShowAsync();
    }
    private async void OnImportLyrics(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        var file = (await OpenPathsAsync(false, ".lrc", ".txt")).FirstOrDefault();
        if (file is null) return;
        string[] encodings = ["auto", "UTF-8", "UTF-16LE", "UTF-16BE", "GB18030", "BIG5", "Shift_JIS", "EUC-KR", "WINDOWS-1252"];
        var encoding = new ComboBox { Header = L10n.T("歌词文件编码"), HorizontalAlignment = HorizontalAlignment.Stretch };
        encoding.Items.Add(L10n.T("自动检测"));
        foreach (string name in encodings.Skip(1)) encoding.Items.Add(name);
        encoding.SelectedIndex = 0;
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var content = new StackPanel { Spacing = 12, MinWidth = 320 };
        content.Children.Add(encoding); content.Children.Add(message);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("导入歌词"), Content = content, PrimaryButtonText = L10n.T("导入"), CloseButtonText = L10n.T("取消") };
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try
            {
                await ViewModel.ImportLyricsAsync(file, encodings[Math.Max(0, encoding.SelectedIndex)]);
                args.Cancel = ViewModel.HasError;
                message.Text = ViewModel.Error;
            }
            finally { deferral.Complete(); }
        };
        await dialog.ShowAsync();
    });
    private async void OnExportLyrics(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        string suggested = ViewModel.HasSelection ? System.IO.Path.GetFileNameWithoutExtension(ViewModel.Selection[0].Name) : "lyrics";
        string? path = await SavePathAsync(suggested, "LRC 歌词", ".lrc");
        if (path is not null) await ViewModel.ExportLyricsAsync(path);
    });
    private async void OnTransformLyrics(object sender, RoutedEventArgs e)
    {
        ViewModel.LyricOffset = double.IsFinite(LyricOffsetBox.Value) ? (int)Math.Clamp(LyricOffsetBox.Value, int.MinValue, int.MaxValue) : 0;
        await ViewModel.TransformLyricsAsync(((Button)sender).Tag?.ToString() ?? "shift");
    }
    private async void OnReplaceLyrics(object sender, RoutedEventArgs e)
    {
        var find = new TextBox { Header = L10n.T("查找") };
        var replacement = new TextBox { Header = L10n.T("替换为") };
        var regex = new CheckBox { Content = L10n.T("使用正则表达式") };
        var matchCase = new CheckBox { Content = L10n.T("区分大小写"), IsChecked = true };
        var preview = new TextBox
        {
            Text = ViewModel.Lyrics, IsReadOnly = true, AcceptsReturn = true,
            TextWrapping = TextWrapping.Wrap, MinHeight = 130, MaxHeight = 220
        };
        var previous = new Button { Content = L10n.T("上一处") };
        var next = new Button { Content = L10n.T("下一处") };
        var replaceOne = new Button { Content = L10n.T("替换当前"), IsEnabled = false };
        var actions = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        actions.Children.Add(previous); actions.Children.Add(next); actions.Children.Add(replaceOne);
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var content = new StackPanel { Spacing = 12, MinWidth = 420 };
        foreach (var control in new UIElement[] { find, replacement, regex, matchCase, actions, preview, message }) content.Children.Add(control);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("歌词查找替换"), Content = content, PrimaryButtonText = L10n.T("全部替换"), CloseButtonText = L10n.T("关闭") };
        MainViewModel.LyricSearchResponse? search = null;
        int current = -1;
        bool busy = false;
        void Reset()
        {
            search = null; current = -1; replaceOne.IsEnabled = false;
            preview.Select(0, 0); message.Text = "";
        }
        find.TextChanged += (_, _) => Reset();
        regex.Checked += (_, _) => Reset(); regex.Unchecked += (_, _) => Reset();
        matchCase.Checked += (_, _) => Reset(); matchCase.Unchecked += (_, _) => Reset();
        async Task RefreshAsync()
        {
            string source = ViewModel.Lyrics;
            if (search is not null && preview.Text == source) return;
            preview.Text = source;
            current = -1;
            search = await ViewModel.FindLyricsAsync(source, find.Text, regex.IsChecked == true, matchCase.IsChecked == true);
        }
        void ShowMatch()
        {
            var matches = search?.Matches ?? [];
            if (current < 0 || current >= matches.Length)
            {
                replaceOne.IsEnabled = false;
                message.Text = L10n.T("未找到匹配");
                return;
            }
            var selected = matches[current];
            preview.Focus(FocusState.Programmatic);
            preview.Select(selected.StartUtf16, selected.LengthUtf16);
            replaceOne.IsEnabled = true;
            message.Text = $"{selected.Index + 1} / {search!.Total}";
        }
        async Task<bool> RunDialogAsync(Func<Task> action)
        {
            if (busy) return false;
            busy = true;
            find.IsEnabled = false; replacement.IsEnabled = false; regex.IsEnabled = false; matchCase.IsEnabled = false;
            try { await action(); return true; }
            catch (Exception ex) { message.Text = L10n.ExceptionMessage(ex); return false; }
            finally
            {
                busy = false;
                find.IsEnabled = true; replacement.IsEnabled = true; regex.IsEnabled = true; matchCase.IsEnabled = true;
            }
        }
        async Task MoveAsync(int direction) => await RunDialogAsync(async () =>
        {
            await RefreshAsync();
            int count = search!.Total;
            int index = current < 0 ? (direction > 0 ? 0 : count - 1) : (search.Matches[current].Index + direction + count) % count;
            if (count > 0 && (index < search.StartIndex || index >= search.StartIndex + search.Matches.Length))
                search = await ViewModel.FindLyricsAsync(preview.Text, find.Text, regex.IsChecked == true, matchCase.IsChecked == true, index / 10000 * 10000);
            current = count == 0 ? -1 : index - search.StartIndex;
            ShowMatch();
        });
        previous.Click += async (_, _) => await MoveAsync(-1);
        next.Click += async (_, _) => await MoveAsync(1);
        replaceOne.Click += async (_, _) => await RunDialogAsync(async () =>
        {
            await RefreshAsync();
            if (current < 0) return;
            var selected = search!.Matches[current];
            int lengthBefore = ViewModel.Lyrics.Length;
            await ViewModel.ReplaceLyricsAsync(find.Text, replacement.Text, regex.IsChecked == true, matchCase.IsChecked == true, selected.Index);
            if (ViewModel.HasError) { message.Text = ViewModel.Error; return; }
            int nextOffset = selected.StartUtf16 + selected.LengthUtf16 + ViewModel.Lyrics.Length - lengthBefore;
            search = null;
            await RefreshAsync();
            while (true)
            {
                current = Array.FindIndex(search!.Matches, match => match.StartUtf16 >= nextOffset);
                if (current >= 0 || search.NextIndex is not int nextIndex) break;
                search = await ViewModel.FindLyricsAsync(preview.Text, find.Text, regex.IsChecked == true, matchCase.IsChecked == true, nextIndex);
            }
            ShowMatch();
        });
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try
            {
                args.Cancel = !await RunDialogAsync(async () =>
                {
                    await ViewModel.ReplaceLyricsAsync(find.Text, replacement.Text, regex.IsChecked == true, matchCase.IsChecked == true);
                    message.Text = ViewModel.Error;
                }) || ViewModel.HasError;
            }
            finally { deferral.Complete(); }
        };
        await dialog.ShowAsync();
    }
    private async void OnOpenHistory(object sender, RoutedEventArgs e)
    {
        await ViewModel.LoadHistoryAsync();
        if (ViewModel.HasError) return;
        var list = new ListView { ItemsSource = ViewModel.History, ItemTemplate = (DataTemplate)Root.Resources["HistoryRow"], Height = 196 };
        var table = new StackPanel { Width = 1001 };
        table.Children.Add((UIElement)((DataTemplate)Root.Resources["HistoryHeader"]).LoadContent());
        table.Children.Add(list);
        var difference = new TextBlock { TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
        var content = new StackPanel { Spacing = 12 };
        content.Children.Add(new TextBlock { Text = L10n.T("只将历史记录中实际存在的字段填回编辑区。撤销保存会从备份恢复整个文件。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 560 });
        content.Children.Add(new ScrollViewer { Content = table, HorizontalScrollMode = ScrollMode.Enabled,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Auto, VerticalScrollMode = ScrollMode.Disabled, VerticalScrollBarVisibility = ScrollBarVisibility.Disabled });
        content.Children.Add(difference);
        var body = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("标签历史"), Content = body, PrimaryButtonText = L10n.T("填入所选历史"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false };
        list.SelectionChanged += (_, _) =>
        {
            if (list.SelectedItem is not HistoryItem item || ViewModel.Selection.FirstOrDefault() is not AudioSummary current)
            {
                dialog.IsPrimaryButtonEnabled = false;
                difference.Text = "";
                return;
            }
            dialog.IsPrimaryButtonEnabled = true;
            var lines = item.Differences(current)
                .Select(field => L10n.F("{0}：{1} → {2}", ViewModel.Fields.FirstOrDefault(f => f.Key == field.Key)?.Label ?? field.Key,
                    string.IsNullOrEmpty(field.Before) ? L10n.T("空") : field.Before,
                    string.IsNullOrEmpty(field.After) ? L10n.T("空") : field.After)).ToArray();
            var identity = L10n.F("记录 #{0} · 年份 {1} · 音轨 {2} · 碟号 {3}", item.Id, item.Tag("DATE"), item.Tag("TRACKNUMBER"), item.Tag("DISCNUMBER"));
            if (item.Backup is not null) identity += Environment.NewLine + L10n.F("备份文件：{0}", item.Backup);
            identity += Environment.NewLine + item.Display;
            string comparison = item.TagChanges is null ? L10n.T("缺少当次保存结果，以下对比历史与当前载入值。") : L10n.T("本次保存前 → 保存后");
            difference.Text = identity + Environment.NewLine + comparison + Environment.NewLine
                + (lines.Length == 0 ? L10n.T("文字标签没有差异") : string.Join(Environment.NewLine, lines));
        };
        if (ViewModel.History.Count > 0) list.SelectedIndex = 0;
        var release = ConfigureScrollableDialogLayout(dialog, body, 1100);
        try
        {
            if (await dialog.ShowAsync() == ContentDialogResult.Primary && list.SelectedItem is HistoryItem item)
            {
                ViewModel.ApplyHistory(item);
                EditorScroll.ChangeView(null, 0, null);
            }
        }
        finally { release(); }
    }

    private async void OnOpenSearch(object sender, RoutedEventArgs e) => await ShowSearchSurfaceAsync((sender as FrameworkElement)?.Tag as string);

    private async Task ShowSearchSurfaceAsync(string? target, bool agent = false)
    {
        var query = new TextBox { PlaceholderText = L10n.T("标题、艺术家或专辑"), Text = ViewModel.SearchQuery, HorizontalAlignment = HorizontalAlignment.Stretch };
        var sources = CreateOnlineProviderSelector(out var applyProviders);
        var search = new Button { Content = L10n.T("搜索"), HorizontalAlignment = HorizontalAlignment.Left };
        var cancel = new Button { Content = L10n.T("取消搜索"), IsEnabled = false };
        var searchButtons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        searchButtons.Children.Add(search); searchButtons.Children.Add(cancel);
        var results = new ListView { ItemsSource = ViewModel.SearchResults, SelectionMode = ListViewSelectionMode.Extended, IsMultiSelectCheckBoxEnabled = true };
        void UpdateResultsLayout()
        {
            results.Visibility = ViewModel.SearchResults.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            results.Height = Math.Clamp(ViewModel.SearchResults.Count * 112, 112, 268);
        }
        UpdateResultsLayout();
        ConfigureOnlineResults(results, artwork: false);
        var options = ViewModel.SearchApplicationOptions;
        if (target is not null)
        {
            options = ViewModel.SearchApplicationOptions.Clone();
            foreach (var field in options.Fields) field.Enabled = field.Key.Equals(target, StringComparison.OrdinalIgnoreCase);
        }
        var applyOptions = CreateApplicationOptionsEditor(options, showNetwork: false);
        var compose = new Button { Content = L10n.T("组合所选多个来源…"), IsEnabled = ViewModel.SingleSelection };
        SearchResult[]? compositionSelection = null;
        var help = new TextBlock { Text = L10n.T("资料先填入编辑区；选择存到文件的歌词和封面，也会在点击保存标签后输出。来源没有返回的内容会保留原值。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 620, Opacity = 0.7 };
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 620 };
        var applied = new StackPanel { Spacing = 4, Visibility = Visibility.Collapsed };
        var content = new StackPanel { Spacing = 12 };
        if (agent)
        {
            query.IsReadOnly = true;
            results.IsEnabled = false;
            foreach (var item in new UIElement[] { query, results, help, OnlineContentNotice() }) content.Children.Add(item);
            ShowAgentReviewSurface("search", L10n.T("在线音乐资料"), content, () =>
            {
                query.Text = ViewModel.SearchQuery;
                UpdateResultsLayout();
                if (results.SelectedItem != _agentFocusedResult) results.SelectedItem = _agentFocusedResult;
            });
            return;
        }
        foreach (var control in new UIElement[] { query, sources, searchButtons, OnlineContentNotice(), message, applied, results, applyOptions, compose, help }) content.Children.Add(control);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("在线音乐资料"), Content = scroll, PrimaryButtonText = L10n.T("填入所选资料"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false };
        var detachLayout = ConfigureOnlineDialogLayout(dialog, scroll);
        results.SelectionChanged += (_, _) =>
        {
            ShowAppliedSources(applied, []);
            dialog.IsPrimaryButtonEnabled = results.SelectedItems.Count == 1 && ViewModel.HasSelection && !ViewModel.IsBusy;
        };
        compose.Click += (_, _) =>
        {
            if (ViewModel.IsBusy) return;
            var selected = results.SelectedItems.Cast<SearchResult>().ToArray();
            if (selected.Length == 0) { message.Text = L10n.T("请先勾选经过核对的候选资料。"); return; }
            compositionSelection = selected; dialog.Hide();
        };
        async Task RunSearchAsync()
        {
            if (ViewModel.IsBusy) return;
            ShowAppliedSources(applied, []);
            query.IsEnabled = search.IsEnabled = false;
            cancel.IsEnabled = true;
            dialog.IsPrimaryButtonEnabled = false;
            ViewModel.SearchQuery = query.Text;
            applyProviders();
            await ViewModel.SearchAsync();
            UpdateResultsLayout();
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            query.IsEnabled = search.IsEnabled = true;
            cancel.IsEnabled = false;
            dialog.IsPrimaryButtonEnabled = results.SelectedItems.Count == 1 && ViewModel.HasSelection;
        }
        search.Click += async (_, _) => await RunSearchAsync();
        query.KeyDown += async (_, args) => { if (args.Key == VirtualKey.Enter) { args.Handled = true; await RunSearchAsync(); } };
        cancel.Click += async (_, _) => await ViewModel.CancelAsync();
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            if (results.SelectedItem is not SearchResult result) { args.Cancel = true; return; }
            var deferral = args.GetDeferral();
            search.IsEnabled = false; cancel.IsEnabled = true;
            ShowAppliedSources(applied, []);
            IReadOnlyList<SourceAttribution.AppliedField> accepted = [];
            await ViewModel.ApplySearchAsync(result, options, options.CombineSources, fields => accepted = fields);
            args.Cancel = true;
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            if (!ViewModel.HasError)
            {
                if (results.SelectedItems.Count == 1 && ReferenceEquals(results.SelectedItem, result))
                    ShowAppliedSources(applied, accepted);
                if (target == "lyrics") LyricsSection.StartBringIntoView();
                else if (target == "cover") CoverSection.StartBringIntoView();
            }
            search.IsEnabled = true; cancel.IsEnabled = false;
            deferral.Complete();
        };
        dialog.Closing += async (_, args) =>
        {
            if (!ViewModel.IsBusy) return;
            args.Cancel = true;
            await ViewModel.CancelAsync();
            message.Text = L10n.T("正在取消任务，完成后可以关闭。");
        };
        try { await ShowManualAgentReviewDialogAsync(dialog); }
        finally { detachLayout(); }
        if (compositionSelection is not null) await ShowSourceCompositionAsync(compositionSelection);
    }

    private async void OnOpenRename(object sender, RoutedEventArgs e)
    {
        if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        ViewModel.InvalidateRenamePreview();
        var pattern = new TextBox { Header = L10n.T("文件名模板"), Text = ViewModel.RenamePattern, PlaceholderText = "{artist} - {title}" };
        var presets = new ComboBox { PlaceholderText = L10n.T("选择预设") };
        foreach (string template in new[] { "{artist} - {title}", "{track:02} - {title}", "{albumartist} - {album} - {track:02} - {title}", "{title}" }) presets.Items.Add(template);
        if (!string.IsNullOrWhiteSpace(ViewModel.FilenameCustomPattern)) presets.Items.Add(ViewModel.FilenameCustomPattern);
        var sidecars = new CheckBox { Content = L10n.T("同步移动同名歌词与图片"), IsChecked = ViewModel.RenameSidecars };
        var numberConflicts = new CheckBox { Content = L10n.T("重名时追加序号"), IsChecked = ViewModel.RenameNumberConflicts };
        var help = new TextBlock { Text = L10n.T("支持 {artist} {first_artist} {title} {album} {albumartist} {track:02} {disc} {year} {comment} {composer} {lyricist} {genre} {filename} {ext}。省略 {ext} 时保留原扩展名。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 620, Opacity = 0.7 };
        var preview = new Button { Content = L10n.T("生成预览") };
        var list = MovePreviewList(ViewModel.RenameItems);
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap };
        var content = new StackPanel { Spacing = 12, MinWidth = 0 };
        foreach (var control in new UIElement[] { presets, pattern, sidecars, numberConflicts, help, preview, list, message }) content.Children.Add(control);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("批量重命名"), Content = scroll, PrimaryButtonText = L10n.T("应用重命名"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false };
        var detachLayout = ConfigureScrollableDialogLayout(dialog, scroll);
        var detachItems = ObserveRenameItems(dialog);
        void Invalidate() { ViewModel.InvalidateRenamePreview(); dialog.IsPrimaryButtonEnabled = false; }
        pattern.TextChanged += (_, _) => Invalidate();
        presets.SelectionChanged += (_, _) => { if (presets.SelectedItem is string template) pattern.Text = template; };
        sidecars.Checked += (_, _) => Invalidate(); sidecars.Unchecked += (_, _) => Invalidate();
        numberConflicts.Checked += (_, _) => Invalidate(); numberConflicts.Unchecked += (_, _) => Invalidate();
        preview.Click += async (_, _) =>
        {
            preview.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = numberConflicts.IsEnabled = presets.IsEnabled = false;
            dialog.IsPrimaryButtonEnabled = false;
            ViewModel.RenamePattern = pattern.Text;
            ViewModel.RenameSidecars = sidecars.IsChecked == true;
            ViewModel.RenameNumberConflicts = numberConflicts.IsChecked == true;
            await ViewModel.PreviewRenameAsync();
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            dialog.IsPrimaryButtonEnabled = !ViewModel.HasError && ViewModel.IsIdle && ViewModel.RenameItems.Any(i => i.Selected && i.CanApply);
            preview.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = numberConflicts.IsEnabled = presets.IsEnabled = true;
        };
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            preview.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = numberConflicts.IsEnabled = presets.IsEnabled = false;
            await ViewModel.ApplyRenameAsync();
            args.Cancel = ViewModel.HasError; message.Text = ViewModel.Error;
            dialog.IsPrimaryButtonEnabled = false;
            preview.IsEnabled = pattern.IsEnabled = sidecars.IsEnabled = numberConflicts.IsEnabled = presets.IsEnabled = true;
            deferral.Complete();
        };
        dialog.Closing += async (_, args) => { if (ViewModel.IsBusy) { args.Cancel = true; await ViewModel.CancelAsync(); } };
        try { await dialog.ShowAsync(); }
        finally { detachItems(); detachLayout(); ViewModel.InvalidateRenamePreview(); }
        ViewModel.FilenameWorkspace = "rename";
        ViewModel.RenamePattern = pattern.Text;
        if (!presets.Items.Contains(pattern.Text) && !string.IsNullOrWhiteSpace(pattern.Text)) ViewModel.FilenameCustomPattern = pattern.Text;
        ViewModel.RenameSidecars = sidecars.IsChecked == true;
        ViewModel.RenameNumberConflicts = numberConflicts.IsChecked == true;
        await ViewModel.RememberNamingToolAsync();
    }

    private async void OnOpenBatchMatch(object sender, RoutedEventArgs e) => await ShowMatchSurfaceAsync();

    private async Task ShowMatchSurfaceAsync(bool agent = false)
    {
        if (!agent && !ViewModel.HasSelection) { ViewModel.Error = "请先选择要自动匹配的音乐文件。"; return; }
        if (!agent && ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
        var note = new TextBlock { Text = L10n.T("请逐首核对候选。90% 以上默认勾选，其它候选可核对后手动勾选，或单独填入编辑区。确认保存后，每首使用自己的资料。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 680, Opacity = 0.7 };
        var preview = new Button { Content = L10n.T("生成匹配预览") };
        var cancel = new Button { Content = L10n.T("取消任务"), IsEnabled = false };
        var buttons = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 8 };
        buttons.Children.Add(preview); buttons.Children.Add(cancel);
        var list = new ListView { ItemsSource = ViewModel.Matches, SelectionMode = ListViewSelectionMode.Single };
        var originalPage = new HyperlinkButton { Visibility = Visibility.Collapsed, HorizontalAlignment = HorizontalAlignment.Left };
        void UpdateMatchPage()
        {
            var selected = (list.SelectedItem as BatchMatch)?.Candidate;
            UpdateOriginalPage(originalPage, selected?.Provider ?? "", selected?.SourcePage);
        }
        void UpdateMatchesLayout()
        {
            list.Visibility = ViewModel.Matches.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            list.Height = Math.Clamp(ViewModel.Matches.Count * 88, 96, 240);
        }
        UpdateMatchesLayout();
        list.ItemTemplate = (DataTemplate)Microsoft.UI.Xaml.Markup.XamlReader.Load(L10n.Markup("<DataTemplate xmlns='http://schemas.microsoft.com/winfx/2006/xaml/presentation'><Grid Padding='2,6' ColumnSpacing='10'><Grid.ColumnDefinitions><ColumnDefinition Width='Auto'/><ColumnDefinition Width='*'/><ColumnDefinition Width='Auto'/></Grid.ColumnDefinitions><CheckBox IsChecked='{Binding Selected, Mode=TwoWay}' IsEnabled='{Binding CanApply}' VerticalAlignment='Center'/><StackPanel Grid.Column='1'><TextBlock Text='{Binding FileName}' FontWeight='SemiBold' TextTrimming='CharacterEllipsis'/><TextBlock Text='{Binding MatchInfo}' TextWrapping='Wrap' FontSize='12'/><TextBlock Text='{Binding ScoreInfo}' FontSize='12' Opacity='0.7'/></StackPanel><Button x:Name='ReviewMatchButton' xmlns:x='http://schemas.microsoft.com/winfx/2006/xaml' Grid.Column='2' Content='复核' IsEnabled='{Binding CanApply}' VerticalAlignment='Center'/></Grid></DataTemplate>"));
        var options = ViewModel.AutoMatchOptions;
        var applyOptions = CreateApplicationOptionsEditor(options, showNetwork: true);
        var sources = CreateOnlineProviderSelector(out var applyProviders);
        var combineSources = new CheckBox { Content = L10n.T("按字段优先级组合多个来源"), IsChecked = options.CombineSources };
        combineSources.Checked += (_, _) => options.CombineSources = true;
        combineSources.Unchecked += (_, _) => options.CombineSources = false;
        ToolTipService.SetToolTip(combineSources, L10n.T("会增加网络请求。请先核对匹配预览；仅在勾选时按字段来源策略扩展其它来源，默认只使用已核对的候选。"));
        var alternatives = new ComboBox { Header = L10n.T("所选歌曲的其它候选（无需重新联网）"), DisplayMemberPath = "Display", HorizontalAlignment = HorizontalAlignment.Stretch, IsEnabled = false, Visibility = Visibility.Collapsed };
        bool restoringAlternative = false;
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 680 };
        var content = new StackPanel { Spacing = 12 };
        if (agent)
        {
            list.IsEnabled = false;
            alternatives.IsEnabled = false;
            foreach (var item in new UIElement[] { note, list, originalPage, alternatives, OnlineContentNotice() }) content.Children.Add(item);
            ShowAgentReviewSurface("match", L10n.T("批量自动匹配"), content, () =>
            {
                UpdateMatchesLayout();
                list.SelectedItem = _agentFocusedMatch;
                UpdateMatchPage();
                alternatives.ItemsSource = _agentFocusedMatch?.Alternatives;
                alternatives.SelectedItem = _agentFocusedMatch?.Alternatives.FirstOrDefault(item => item.Candidate == _agentFocusedMatch.Candidate);
                alternatives.Visibility = _agentFocusedMatch?.Alternatives.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
            });
            return;
        }
        foreach (var control in new UIElement[] { note, sources, buttons, OnlineContentNotice(), message, list, originalPage, alternatives, applyOptions, combineSources }) content.Children.Add(control);
        var scroll = new ScrollViewer { Content = content };
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("批量自动匹配"), Content = scroll, PrimaryButtonText = L10n.T("保存选中匹配"), SecondaryButtonText = L10n.T("单独编辑所选项"), CloseButtonText = L10n.T("关闭"), IsPrimaryButtonEnabled = false, IsSecondaryButtonEnabled = false };
        var detachLayout = ConfigureOnlineDialogLayout(dialog, scroll);
        void UpdateMatchSelection() => dialog.IsPrimaryButtonEnabled = ViewModel.IsIdle && _matchReviewWindow is null && ViewModel.Matches.Any(m => m.Selected && m.CanApply);
        var detachMatches = ObserveDialogItems(ViewModel.Matches,
            (_, property) =>
            {
                if (property is nameof(BatchMatch.Selected) or nameof(BatchMatch.CanApply)) UpdateMatchSelection();
                if (property == nameof(BatchMatch.Candidate)) UpdateMatchPage();
            },
            () => { UpdateMatchesLayout(); UpdateMatchSelection(); UpdateMatchPage(); });
        UpdateMatchSelection();
        async Task ReviewAsync(BatchMatch match)
        {
            if (ViewModel.IsBusy) return;
            preview.IsEnabled = false; cancel.IsEnabled = true;
            dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = false;
            try
            {
                var window = await OpenMatchReviewAsync(match, options, combineSources.IsChecked == true);
                if (window is not null)
                {
                    dialog.IsEnabled = false;
                    window.Closed += (_, _) =>
                    {
                        dialog.IsEnabled = true;
                        if (IsAgentActive)
                        {
                            _manualAgentReviewEnabled = true;
                            UpdateManualAgentReviewInput();
                        }
                        preview.IsEnabled = true;
                        UpdateMatchSelection();
                        dialog.IsSecondaryButtonEnabled = list.SelectedItem is BatchMatch { Candidate: not null } && ViewModel.IsIdle;
                        message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
                    };
                }
            }
            catch (Exception ex) { ViewModel.ShowError(ex); }
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            cancel.IsEnabled = false; preview.IsEnabled = _matchReviewWindow is null;
            UpdateMatchSelection();
        }
        AttachMatchReviewActions(list, ReviewAsync);
        list.SelectionChanged += (_, _) =>
        {
            UpdateMatchPage();
            dialog.IsSecondaryButtonEnabled = list.SelectedItem is BatchMatch { Candidate: not null } && !ViewModel.IsBusy && _matchReviewWindow is null;
            restoringAlternative = true;
            if (list.SelectedItem is BatchMatch match)
            {
                alternatives.Visibility = Visibility.Visible;
                alternatives.ItemsSource = match.Alternatives;
                alternatives.SelectedItem = match.Alternatives.FirstOrDefault(a => a.Candidate.Provider == match.Candidate?.Provider && a.Candidate.Id == match.Candidate?.Id);
                alternatives.IsEnabled = match.Alternatives.Count > 0 && !ViewModel.IsBusy;
            }
            else { alternatives.ItemsSource = null; alternatives.IsEnabled = false; alternatives.Visibility = Visibility.Collapsed; }
            restoringAlternative = false;
        };
        alternatives.SelectionChanged += (_, _) =>
        {
            if (restoringAlternative || ViewModel.IsBusy || list.SelectedItem is not BatchMatch match || alternatives.SelectedItem is not BatchAlternative alternative) return;
            match.Candidate = alternative.Candidate; match.Score = alternative.Score; match.Selected = true;
            message.Text = L10n.T("已切换候选并勾选此歌曲，请核对标题、艺术家和专辑后保存。");
            dialog.IsSecondaryButtonEnabled = true; UpdateMatchSelection();
        };
        preview.Click += async (_, _) =>
        {
            preview.IsEnabled = false; cancel.IsEnabled = true;
            dialog.IsPrimaryButtonEnabled = dialog.IsSecondaryButtonEnabled = false;
            applyProviders();
            await ViewModel.PreviewMatchesAsync();
            UpdateMatchesLayout();
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            preview.IsEnabled = true; cancel.IsEnabled = false;
            UpdateMatchSelection();
        };
        cancel.Click += async (_, _) => await ViewModel.CancelAsync();
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            preview.IsEnabled = false; cancel.IsEnabled = true;
            applyProviders();
            await ViewModel.ApplyMatchesAsync(options, combineSources.IsChecked == true);
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            args.Cancel = true;
            preview.IsEnabled = true; cancel.IsEnabled = false;
            UpdateMatchSelection();
            RestoreSelection();
            deferral.Complete();
        };
        dialog.SecondaryButtonClick += async (_, args) =>
        {
            if (list.SelectedItem is not BatchMatch match) { args.Cancel = true; return; }
            var deferral = args.GetDeferral();
            await ViewModel.EditMatchAsync(match, options); RestoreSelection();
            args.Cancel = ViewModel.HasError; message.Text = ViewModel.Error;
            deferral.Complete();
        };
        dialog.Closing += async (_, args) =>
        {
            if (_matchReviewWindow is not null)
            {
                args.Cancel = true;
                _matchReviewWindow.Activate();
                return;
            }
            if (!ViewModel.IsBusy) return;
            args.Cancel = true;
            await ViewModel.CancelAsync();
            message.Text = L10n.T("正在取消任务，完成后可以关闭。");
        };
        try { await ShowManualAgentReviewDialogAsync(dialog); }
        finally { detachMatches(); detachLayout(); }
    }

    private async void OnOpenSettings(object sender, RoutedEventArgs e)
    {
        var recursive = new ToggleSwitch { Header = L10n.T("目录扫描"), OnContent = L10n.T("包含子文件夹"), OffContent = L10n.T("仅当前文件夹"), IsOn = ViewModel.Recursive };
        var keepTime = new ToggleSwitch { Header = L10n.T("保留文件修改时间"), IsOn = ViewModel.KeepModifiedTime };
        var backup = new ToggleSwitch { Header = L10n.T("保存前备份原文件"), IsOn = ViewModel.BackupEnabled };
        var alwaysTray = new CheckBox { Content = L10n.T("始终在通知区域显示图标"), IsChecked = ViewModel.AlwaysShowTrayIcon };
        var minimizeTray = new CheckBox { Content = L10n.T("最小化到通知区域"), IsChecked = ViewModel.MinimizeToTray };
        var id3 = new ComboBox { Header = L10n.T("MP3 标签版本"), SelectedIndex = ViewModel.Id3VersionIndex, HorizontalAlignment = HorizontalAlignment.Stretch };
        var layers = new ComboBox { Header = L10n.T("MP3 多层标签"), HorizontalAlignment = HorizontalAlignment.Stretch };
        layers.Items.Add(L10n.T("同步旧层已有的可表达字段"));
        layers.Items.Add(L10n.T("只编辑 ID3v2，保留旧层原值"));
        layers.SelectedIndex = ViewModel.Mp3LayerIndex;
        id3.Items.Add("ID3v2.3 · UTF-16"); id3.Items.Add("ID3v2.4 · UTF-8"); id3.SelectedIndex = ViewModel.Id3VersionIndex;
        var limit = new NumberBox { Header = L10n.T("每个文件保留的历史条数"), Minimum = 1, Maximum = 1000, Value = ViewModel.HistoryLimit, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var theme = new ComboBox { Header = L10n.T("外观"), HorizontalAlignment = HorizontalAlignment.Stretch };
        theme.Items.Add(L10n.T("跟随 Windows")); theme.Items.Add(L10n.T("浅色")); theme.Items.Add(L10n.T("深色")); theme.SelectedIndex = ViewModel.ThemeIndex;
        var language = new ComboBox { Header = L10n.T("界面语言"), HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string item in new[] { "简体中文", "繁體中文", "English" }) language.Items.Add(item);
        language.SelectedIndex = ViewModel.Language switch { "zh-TW" => 1, "en-US" => 2, _ => 0 };
        var sidecar = new ToggleSwitch { Header = L10n.T("保存标签时同步输出 LRC 歌词"), IsOn = ViewModel.SaveSidecarLyrics };
        var encoding = new ComboBox { Header = L10n.T("歌词文件编码"), HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string item in new[] { "utf-8", "utf-16le", "utf-16be", "gb18030", "big5" }) encoding.Items.Add(item);
        encoding.SelectedItem = ViewModel.LyricsEncoding; if (encoding.SelectedIndex < 0) encoding.SelectedIndex = 0;
        var lyricDirectory = new TextBox { Header = L10n.T("歌词输出目录（留空为音乐所在目录）"), Text = ViewModel.LyricsDirectory };
        var lyricPattern = new TextBox { Header = L10n.T("歌词文件名模板"), Text = ViewModel.LyricsFilenamePattern, PlaceholderText = "{filename}" };
        string[] translationModes = ["original", "translation", "interleave", "same_line", "translation_first", "delayed_translation"];
        var translationMode = new ComboBox { Header = L10n.T("默认在线歌词形式"), HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string item in new[] { "原文", "译文", "原文与译文分行", "原文与译文同一行", "译文在前、原文在后", "译文错开到下一句前" }) translationMode.Items.Add(L10n.T(item));
        translationMode.SelectedIndex = Math.Max(0, Array.IndexOf(translationModes, ViewModel.LyricTranslationMode));
        var translationConnector = new TextBox { Header = L10n.T("同一行歌词连接符"), Text = ViewModel.LyricTranslationConnector };
        var artistConnector = new TextBox { Header = L10n.T("多人艺术家连接符"), Text = ViewModel.ArtistConnector, MaxLength = 20 };
        var checkAtStartup = new CheckBox { Content = L10n.T("启动时检查更新"), IsChecked = ViewModel.CheckUpdatesOnStartup };
        var ignoredVersion = new TextBox { Header = L10n.T("跳过的更新版本"), Text = ViewModel.IgnoredUpdateVersion, MaxLength = 32 };
        var searchLimit = new NumberBox { Header = L10n.T("每个来源默认返回条数"), Value = ViewModel.OnlineSearchLimit, Minimum = 1, Maximum = 50, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var maxDimension = new NumberBox { Header = L10n.T("封面最长边（像素）"), Value = ViewModel.CoverMaxDimension, Minimum = 32, Maximum = 8192, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var maxBytes = new NumberBox { Header = L10n.T("封面大小上限（KB，0 为不限）"), Value = ViewModel.MaxCoverBytes / 1024d, Minimum = 0, Maximum = 102400, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        string[] coverWriteFormats = ["auto", "jpeg", "png"];
        var coverWriteFormat = new ComboBox { Header = L10n.T("封面保存格式"), HorizontalAlignment = HorizontalAlignment.Stretch };
        foreach (string label in new[] { L10n.T("自动"), "JPEG", "PNG" }) coverWriteFormat.Items.Add(label);
        coverWriteFormat.SelectedIndex = Math.Max(0, Array.IndexOf(coverWriteFormats, ViewModel.CoverWriteFormat));
        var coverWriteQuality = new NumberBox { Header = L10n.T("JPEG 质量（1–100）"), Value = ViewModel.CoverWriteQuality, Minimum = 1, Maximum = 100, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var lastfmKey = new PasswordBox { Header = L10n.T("Last.fm API Key（留空保留现有密钥）") };
        var clearKey = new CheckBox { Content = L10n.T("移除已保存的 Last.fm 密钥"), IsEnabled = ViewModel.LastFmConfigured };
        clearKey.Checked += (_, _) => { lastfmKey.Password = ""; lastfmKey.IsEnabled = false; };
        clearKey.Unchecked += (_, _) => lastfmKey.IsEnabled = true;
        var itunesCountry = new TextBox { Header = L10n.T("iTunes 商店国家（两位代码）"), Text = ViewModel.ItunesCountry, MaxLength = 2, CharacterCasing = CharacterCasing.Upper };
        var searchFilename = new CheckBox { Content = L10n.T("用文件名作为搜索词"), IsChecked = ViewModel.SearchUseFilename };
        var searchArtist = new CheckBox { Content = L10n.T("搜索词包含艺术家"), IsChecked = ViewModel.SearchUseArtist };
        var searchAlbum = new CheckBox { Content = L10n.T("搜索词包含专辑"), IsChecked = ViewModel.SearchUseAlbum };
        var providerChoices = new (string Label, Func<bool> Get, Action<bool> Set)[]
        {
            ("网易云音乐", () => ViewModel.SearchNetease, value => ViewModel.SearchNetease = value),
            ("QQ 音乐", () => ViewModel.SearchQq, value => ViewModel.SearchQq = value),
            ("MusicBrainz", () => ViewModel.SearchMusicBrainz, value => ViewModel.SearchMusicBrainz = value),
            ("iTunes", () => ViewModel.SearchItunes, value => ViewModel.SearchItunes = value),
            ("酷狗", () => ViewModel.SearchKugou, value => ViewModel.SearchKugou = value),
            ("酷我", () => ViewModel.SearchKuwo, value => ViewModel.SearchKuwo = value),
            ("Last.fm", () => ViewModel.SearchLastFm, value => ViewModel.SearchLastFm = value),
            ("VGMdb", () => ViewModel.SearchVgmdb, value => ViewModel.SearchVgmdb = value)
        }.Select(item => (item.Get, item.Set, Box: new CheckBox { Content = L10n.T(item.Label), IsChecked = item.Get() })).ToArray();
        var providersContent = new StackPanel { Spacing = 4 };
        foreach (var choice in providerChoices) providersContent.Children.Add(choice.Box);
        providersContent.Children.Add(searchLimit);
        var sourceLimits = new StackPanel { Spacing = 6 };
        var sourceIds = new[] { "netease", "qq", "musicbrainz", "itunes", "kugou", "kuwo", "lastfm", "vgmdb" };
        var sourceLimitBoxes = sourceIds.Select(id => new NumberBox
        {
            Header = id, Minimum = 0, Maximum = 50, Value = ViewModel.OnlineProviderSearchLimits.GetValueOrDefault(id),
            SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline
        }).ToArray();
        foreach (var box in sourceLimitBoxes) sourceLimits.Children.Add(box);
        providersContent.Children.Add(new Expander { Header = L10n.T("各来源返回条数（0 为使用默认值）"), Content = sourceLimits });
        providersContent.Children.Add(new TextBlock { Text = L10n.T("Last.fm 需要填写自己的 API Key。未启用的来源不会发起请求。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 400, Opacity = 0.7 });
        var providers = new Expander { Header = L10n.T("默认在线来源"), Content = providersContent, HorizontalAlignment = HorizontalAlignment.Stretch };
        var extensions = new TextBox { Header = L10n.T("仅载入这些后缀（留空为全部支持格式）"), Text = ViewModel.RestrictExtensions, PlaceholderText = "mp3; flac; m4a" };
        var ignoreVideo = new CheckBox { Content = L10n.T("忽略包含视频轨的 MP4 / M4A 文件"), IsChecked = ViewModel.FileFilterIgnoreVideo };
        var replaceOnAdd = new CheckBox { Content = L10n.T("手动添加封面时替换全部原图（保存前确认）"), IsChecked = ViewModel.ReplacePicturesOnAdd };
        var sourcePriorities = CreateSourcePrioritySettings(out var saveSourcePriorities, out var reloadSourcePriorities);
        var minimumDuration = new NumberBox { Header = L10n.T("最短音频时长（秒，0 为不限）"), Value = ViewModel.MinimumDurationSeconds, Minimum = 0, Maximum = 86400, SpinButtonPlacementMode = NumberBoxSpinButtonPlacementMode.Inline };
        var advancedContent = new StackPanel { Spacing = 14 };
        foreach (UIElement element in new UIElement[] { sidecar, encoding, lyricDirectory, lyricPattern, translationMode, translationConnector, maxDimension, maxBytes, coverWriteFormat, coverWriteQuality, replaceOnAdd, lastfmKey, clearKey, itunesCountry, searchFilename, searchArtist, searchAlbum, extensions, minimumDuration, ignoreVideo }) advancedContent.Children.Add(element);
        var advanced = new Expander { Header = L10n.T("歌词输出、封面与在线服务"), Content = advancedContent, HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch };
        var migration = new Button { Content = L10n.T("从旧版 MusicTag 文件夹导入…") };
        var note = new TextBlock { Text = L10n.T("设置、备份与历史均存放在程序目录。旧版导入仅迁移设置与标签历史；音乐列表只保留在当前会话，请手动添加文件或文件夹。"), TextWrapping = TextWrapping.Wrap, MaxWidth = 500, Opacity = 0.7 };
        var checkUpdate = new Button { Content = L10n.T("检查更新") };
        var release = new HyperlinkButton { Content = L10n.T("打开发布页面"), Visibility = Visibility.Collapsed };
        var updateMessage = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 500, IsTextSelectionEnabled = true };
        var message = new TextBlock { TextWrapping = TextWrapping.Wrap, MaxWidth = 500 };
        var content = new StackPanel { Spacing = 16, MinWidth = 460 };
        foreach (var control in new UIElement[] { recursive, keepTime, backup, id3, layers, limit, theme, language, alwaysTray, minimizeTray, artistConnector, providers, sourcePriorities, advanced, migration, checkAtStartup, ignoredVersion, checkUpdate, updateMessage, release, note, message }) content.Children.Add(control);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("设置"), Content = new ScrollViewer { Content = content, MaxHeight = 600 }, PrimaryButtonText = L10n.T("保存"), CloseButtonText = L10n.T("关闭") };
        checkUpdate.Click += async (_, _) =>
        {
            checkUpdate.IsEnabled = false;
            release.Visibility = Visibility.Collapsed;
            release.ClearValue(HyperlinkButton.NavigateUriProperty);
            updateMessage.Text = L10n.T("正在检查发布版本…");
            try
            {
                await ViewModel.CheckUpdateAsync();
                updateMessage.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.UpdateMessage;
                if (!ViewModel.HasError && Uri.TryCreate(ViewModel.UpdateUrl, UriKind.Absolute, out var uri)
                    && uri.Scheme == "https" && uri.Host == "github.com" && uri.IsDefaultPort
                    && uri.UserInfo.Length == 0 && uri.Query.Length == 0 && uri.Fragment.Length == 0
                    && (uri.AbsolutePath == "/SnowBall-Bqiu/music-tag/releases"
                        || uri.AbsolutePath.StartsWith("/SnowBall-Bqiu/music-tag/releases/tag/", StringComparison.Ordinal)))
                {
                    release.NavigateUri = uri;
                    release.Visibility = Visibility.Visible;
                }
            }
            finally { checkUpdate.IsEnabled = true; }
        };
        string? migrationFolder = null, previewId = null;
        var resetMigration = new Button { Content = L10n.T("重新选择目录"), Visibility = Visibility.Collapsed };
        content.Children.Insert(content.Children.IndexOf(migration) + 1, resetMigration);
        void ResetMigration()
        {
            migrationFolder = previewId = null;
            migration.Content = L10n.T("从旧版 MusicTag 文件夹导入…");
            resetMigration.Visibility = Visibility.Collapsed;
            message.Text = "";
        }
        resetMigration.Click += (_, _) => ResetMigration();
        migration.Click += async (_, _) => await SafeAsync(async () =>
        {
            if (migrationFolder is null)
            {
                string? directory = await PickFolderAsync();
                if (directory is null) return;
                var plan = await ViewModel.Core.ExecuteAsync("migration_preview", new { directory });
                var summary = new List<string> { directory, L10n.T("以下为导入预览，尚未写入。") };
                foreach (var change in plan.GetProperty("changes").EnumerateArray())
                    summary.Add($"{change.GetProperty("target")}   {change.GetProperty("before")} → {change.GetProperty("after")}");
                foreach (var row in plan.GetProperty("decisions").EnumerateArray())
                {
                    var decision = row.GetProperty("status").GetString() switch
                    {
                        "adopted" => "采用旧值", "preserved" => "保留新版", "invalid" => "无效", "unsupported" => "不再支持", _ => "仅存档"
                    };
                    var destination = row.TryGetProperty("target", out var target) ? " → " + target.GetString() : "";
                    summary.Add($"{row.GetProperty("source")}{destination} · {L10n.T(decision)}");
                }
                if (plan.GetProperty("history_rows").ValueKind == JsonValueKind.Number)
                    summary.Add(L10n.F("发现旧历史 {0} 条，实际导入时去重。", plan.GetProperty("history_rows").GetInt64()));
                foreach (var warning in plan.GetProperty("warnings").EnumerateArray()) summary.Add(L10n.Message(warning.ToString()));
                message.Text = string.Join("\n", summary);
                if (plan.GetProperty("migration_status").GetString() is "no_source" or "failed") return;
                migrationFolder = directory;
                previewId = plan.GetProperty("preview_id").GetString();
                migration.Content = L10n.T("确认导入并重新载入设置");
                resetMigration.Visibility = Visibility.Visible;
                return;
            }
            migration.IsEnabled = false;
            await ViewModel.ImportMigrationAsync(migrationFolder, previewId);
            ResetMigration();
            message.Text = ViewModel.HasError ? ViewModel.Error : ViewModel.Status;
            recursive.IsOn = ViewModel.Recursive; keepTime.IsOn = ViewModel.KeepModifiedTime;
            backup.IsOn = ViewModel.BackupEnabled; id3.SelectedIndex = ViewModel.Id3VersionIndex; layers.SelectedIndex = ViewModel.Mp3LayerIndex;
            limit.Value = ViewModel.HistoryLimit; theme.SelectedIndex = ViewModel.ThemeIndex;
            sidecar.IsOn = ViewModel.SaveSidecarLyrics; encoding.SelectedItem = ViewModel.LyricsEncoding;
            lyricDirectory.Text = ViewModel.LyricsDirectory; lyricPattern.Text = ViewModel.LyricsFilenamePattern;
            translationMode.SelectedIndex = Math.Max(0, Array.IndexOf(translationModes, ViewModel.LyricTranslationMode)); translationConnector.Text = ViewModel.LyricTranslationConnector;
            maxDimension.Value = ViewModel.CoverMaxDimension; maxBytes.Value = ViewModel.MaxCoverBytes / 1024d;
            coverWriteFormat.SelectedIndex = Math.Max(0, Array.IndexOf(coverWriteFormats, ViewModel.CoverWriteFormat));
            coverWriteQuality.Value = ViewModel.CoverWriteQuality;
            replaceOnAdd.IsChecked = ViewModel.ReplacePicturesOnAdd;
            lastfmKey.Password = ""; clearKey.IsChecked = false; clearKey.IsEnabled = ViewModel.LastFmConfigured; extensions.Text = ViewModel.RestrictExtensions;
            itunesCountry.Text = ViewModel.ItunesCountry;
            searchFilename.IsChecked = ViewModel.SearchUseFilename; searchArtist.IsChecked = ViewModel.SearchUseArtist; searchAlbum.IsChecked = ViewModel.SearchUseAlbum;
            alwaysTray.IsChecked = ViewModel.AlwaysShowTrayIcon; minimizeTray.IsChecked = ViewModel.MinimizeToTray;
            artistConnector.Text = ViewModel.ArtistConnector;
            checkAtStartup.IsChecked = ViewModel.CheckUpdatesOnStartup;
            ignoredVersion.Text = ViewModel.IgnoredUpdateVersion;
            searchLimit.Value = ViewModel.OnlineSearchLimit;
            for (int i = 0; i < sourceIds.Length; i++) sourceLimitBoxes[i].Value = ViewModel.OnlineProviderSearchLimits.GetValueOrDefault(sourceIds[i]);
            language.SelectedIndex = ViewModel.Language switch { "zh-TW" => 1, "en-US" => 2, _ => 0 };
            minimumDuration.Value = ViewModel.MinimumDurationSeconds;
            ignoreVideo.IsChecked = ViewModel.FileFilterIgnoreVideo; reloadSourcePriorities();
            foreach (var choice in providerChoices) choice.Box.IsChecked = choice.Get();
            migration.IsEnabled = true;
        });
        dialog.PrimaryButtonClick += async (_, args) =>
        {
            var deferral = args.GetDeferral();
            try
            {
                if (itunesCountry.Text.Length != 2 || !itunesCountry.Text.All(char.IsAsciiLetter))
                {
                    message.Text = L10n.T("iTunes 国家代码须为两个英文字母，例如 US、CN 或 JP。");
                    args.Cancel = true;
                    return;
                }
                var limits = sourceIds.Select((id, index) => (Id: id, Value: sourceLimitBoxes[index].Value))
                    .Where(choice => double.IsFinite(choice.Value) && choice.Value >= 1)
                    .ToDictionary(choice => choice.Id, choice => (int)choice.Value);
                var draft = new JsonObject
                {
                    ["recursive"] = recursive.IsOn, ["keep_modified_time"] = keepTime.IsOn,
                    ["backup_enabled"] = backup.IsOn, ["id3v2_version"] = id3.SelectedIndex == 0 ? 3 : 4,
                    ["mp3_layers"] = layers.SelectedIndex == 1 ? "primary" : "sync",
                    ["history_limit"] = double.IsFinite(limit.Value) ? (int)limit.Value : 20,
                    ["theme"] = theme.SelectedIndex switch { 1 => "light", 2 => "dark", _ => "system" },
                    ["language"] = language.SelectedIndex switch { 1 => "zh-TW", 2 => "en-US", _ => "zh-CN" },
                    ["always_show_tray_icon"] = alwaysTray.IsChecked == true, ["minimize_to_tray"] = minimizeTray.IsChecked == true,
                    ["artist_connector"] = artistConnector.Text, ["check_updates_on_startup"] = checkAtStartup.IsChecked == true,
                    ["ignored_update_version"] = ignoredVersion.Text.Trim(),
                    ["online_search_limit"] = double.IsFinite(searchLimit.Value) ? (int)searchLimit.Value : 15,
                    ["online_provider_search_limits"] = JsonSerializer.SerializeToNode(limits),
                    ["save_sidecar_lyrics"] = sidecar.IsOn, ["lyrics_encoding"] = encoding.SelectedItem?.ToString() ?? "utf-8",
                    ["lyrics_directory"] = lyricDirectory.Text, ["lyrics_filename_pattern"] = lyricPattern.Text,
                    ["lyric_translation_mode"] = translationModes[Math.Clamp(translationMode.SelectedIndex, 0, translationModes.Length - 1)],
                    ["lyric_translation_connector"] = translationConnector.Text,
                    ["cover_max_dimension"] = double.IsFinite(maxDimension.Value) ? (int)maxDimension.Value : 1600,
                    ["max_cover_bytes"] = double.IsFinite(maxBytes.Value) ? (long)(maxBytes.Value * 1024d) : 20971520,
                    ["cover_write_format"] = coverWriteFormats[Math.Max(0, coverWriteFormat.SelectedIndex)],
                    ["picture_add_mode"] = replaceOnAdd.IsChecked == true ? "replace_all" : "append",
                    ["cover_write_quality"] = double.IsFinite(coverWriteQuality.Value) ? (int)coverWriteQuality.Value : 90,
                    ["itunes_country"] = itunesCountry.Text.ToUpperInvariant(),
                    ["search_use_filename"] = searchFilename.IsChecked == true, ["search_use_artist"] = searchArtist.IsChecked == true,
                    ["search_use_album"] = searchAlbum.IsChecked == true, ["restrict_extensions"] = extensions.Text,
                    ["minimum_duration_seconds"] = double.IsFinite(minimumDuration.Value) ? (int)minimumDuration.Value : 0,
                    ["file_filter_ignore_video"] = ignoreVideo.IsChecked == true,
                    ["providers"] = JsonSerializer.SerializeToNode(ViewModel.OrderProviders(sourceIds.Where((_, i) => providerChoices[i].Box.IsChecked == true))),
                    ["source_field_priority"] = JsonSerializer.SerializeToNode(saveSourcePriorities())
                };
                if (clearKey.IsChecked == true || lastfmKey.Password.Length > 0) draft["lastfm_api_key"] = lastfmKey.Password;
                if (await ViewModel.CommitPreferencesAsync(draft)) { ApplyTheme(); UpdateTray(); }
                else { args.Cancel = true; message.Text = ViewModel.Error; }
            }
            catch (Exception error) { args.Cancel = true; message.Text = L10n.ExceptionMessage(error); }
            finally { deferral.Complete(); }
        };
        await dialog.ShowAsync();
    }

    private async void OnOperationDetails(object sender, RoutedEventArgs e) => await SafeAsync(async () =>
    {
        var details = ViewModel.RecoveryDetails.Concat(ViewModel.OperationDetails).Distinct().ToArray();
        var text = details.Length == 0 ? "最近的操作没有返回错误。" : string.Join(Environment.NewLine + Environment.NewLine, details);
        var dialog = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("操作记录"), CloseButtonText = L10n.T("关闭"), Content = new ScrollViewer { MaxHeight = 500, Content = new TextBlock { Text = text, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true, MaxWidth = 650 } } };
        if (ViewModel.UnconfirmedPaths.Length > 0 && ViewModel.IsIdle && !IsAgentActive)
            dialog.PrimaryButtonText = L10n.T("核对未决文件");
        if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;
        var records = await ViewModel.Core.ExecuteAsync("pending_moves");
        var writes = records.EnumerateArray().Where(r => r.TryGetProperty("kind", out var k) && k.GetString() == "write").ToArray();
        var choices = new ListView { Height = 220, MaxWidth = 640, ItemsSource = ViewModel.UnconfirmedPaths };
        var choose = new ContentDialog { XamlRoot = Root.XamlRoot, Title = L10n.T("核对未决文件"), Content = choices,
            PrimaryButtonText = L10n.T("重新读取"), CloseButtonText = L10n.T("取消"), IsPrimaryButtonEnabled = false };
        choices.SelectionChanged += (_, _) => choose.IsPrimaryButtonEnabled = choices.SelectedItem is string;
        if (await choose.ShowAsync() != ContentDialogResult.Primary || choices.SelectedItem is not string path) return;
        var file = await ViewModel.Core.ExecuteAsync<AudioFile>("read", new { path, versioned_preview = true });
        var row = writes.FirstOrDefault(r => string.Equals(r.GetProperty("path").GetString(), path, StringComparison.OrdinalIgnoreCase));
        bool pending = row.ValueKind == System.Text.Json.JsonValueKind.Object;
        bool changed = pending && row.GetProperty("observed").GetString() == "changed";
        string message = $"{path}\n{file.Title} · {file.Artist} · {file.DurationMs / 1000d:0.0}s\n"
            + (pending ? L10n.F("备份文件：{0}", row.GetProperty("backup").ToString()) + "\n" : "")
            + L10n.T(changed ? "当前文件与两种预期状态均不一致。确认保留当前文件后，旧备份将保留，此处之前的操作将不可撤销。" : "请核对当前内容和备份。确认只更新恢复记录，不改写音频。");
        if (!await ConfirmAsync("核对未决文件", message, "确认保留当前文件")) return;
        if (pending) await ViewModel.Core.ExecuteAsync("confirm_write", new {
            path, history_id = row.GetProperty("history_id").GetInt64(), source_version = file.SourceVersion, keep_current = changed });
        await ViewModel.AcknowledgeVerifiedFileAsync(path, file.SourceVersion);
    });

    private async void OnClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (_closeApproved) return;
        args.Cancel = true;
        await RequestCloseAsync();
    }

    // WinUI Window.Close() can bypass AppWindow.Closing. Every exit request,
    // including the tray command, must finish these checks before calling Close.
    private async Task RequestCloseAsync()
    {
        if (_closeApproved || _trayClosed || _checkingClose) return;
        if (IsAgentActive)
        {
            StopAgentTask();
            return;
        }
        if (_matchReviewWindow is not null)
        {
            ViewModel.Status = "请先完成或关闭逐曲复核窗口。";
            _matchReviewWindow.Activate();
            return;
        }
        if (ViewModel.IsBusy) { ViewModel.Error = "任务正在进行，请等待完成后关闭。"; return; }
        _checkingClose = true;
        try
        {
            if (!await ManageDraftsAsync(true)) return;
            if (ViewModel.IsDirty && !await ConfirmDiscardAsync()) return;
            CaptureWindowPlacement();
            await ViewModel.SaveSettingsAsync();
            if (ViewModel.HasError) return;
            CloseAgentReview();
            _closeApproved = true;
        }
        catch (Exception ex) { ViewModel.Error = L10n.ExceptionMessage(ex); return; }
        finally { _checkingClose = false; }
        Close();
    }
}
