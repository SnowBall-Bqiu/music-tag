using System.Collections.ObjectModel;
using System.Collections.Specialized;
using System.ComponentModel;
using CommunityToolkit.Mvvm.ComponentModel;
using Microsoft.UI;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Controls.Primitives;
using Microsoft.UI.Xaml.Input;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Media.Imaging;
using Windows.Media.Core;
using Windows.Media.Playback;
using Windows.Storage;
using Windows.Storage.Streams;

namespace MusicTag.WinUI;

/// <summary>Local playback and a detached lyric draft; this window never saves audio files.</summary>
public sealed partial class MatchReviewWindow : Window
{
    private readonly MainViewModel _viewModel;
    private readonly MatchReviewSession _session;
    private readonly AppWindow _appWindow;
    private readonly ResettableRows<ReviewPlaybackLine> _playbackRows = [];
    private readonly DispatcherQueueTimer _parseTimer;
    private MediaPlayer? _player;
    private MediaSource? _mediaSource;
    private bool _ready, _closed, _busy, _updatingSeek, _syncingSource, _changingLyrics;
    private bool _closeApproved, _closeDialogOpen, _rowsRefreshQueued, _confirming;
    private int _positionUpdateQueued;
    private ReviewPlaybackLine? _activeLine;

    public bool IsConfirmed { get; private set; }
    public event EventHandler? Confirmed;

    public MatchReviewWindow(MainViewModel viewModel, MatchReviewSession session)
    {
        _viewModel = viewModel;
        _session = session;
        InitializeComponent();
        Root.DataContext = session;
        Root.RequestedTheme = viewModel.ThemeIndex switch { 1 => ElementTheme.Light, 2 => ElementTheme.Dark, _ => ElementTheme.Default };
        SystemBackdrop = new MicaBackdrop();
        Title = L10n.T("逐曲复核与播放");
        var windowId = Win32Interop.GetWindowIdFromWindow(WinRT.Interop.WindowNative.GetWindowHandle(this));
        _appWindow = AppWindow.GetFromWindowId(windowId);
        Brand.ApplyWindowIcon(_appWindow);
        var workArea = DisplayArea.GetFromWindowId(windowId, DisplayAreaFallback.Primary).WorkArea;
        int width = Math.Min(1260, Math.Max(320, workArea.Width - 48));
        int height = Math.Min(940, Math.Max(300, workArea.Height - 48));
        _appWindow.MoveAndResize(new Windows.Graphics.RectInt32(workArea.X + (workArea.Width - width) / 2, workArea.Y + (workArea.Height - height) / 2, width, height));
        _appWindow.Closing += OnWindowClosing;
        Closed += OnWindowClosed;
        _session.PropertyChanged += OnSessionChanged;
        _session.Rows.CollectionChanged += OnRowsChanged;
        _session.Warnings.CollectionChanged += OnWarningsChanged;
        _parseTimer = DispatcherQueue.CreateTimer();
        _parseTimer.Interval = TimeSpan.FromMilliseconds(450);
        _parseTimer.IsRepeating = false;
        _parseTimer.Tick += OnParseTimerTick;
        TimelineList.ItemsSource = _playbackRows;
        SourceSelector.ItemsSource = session.Sources;
        SourceSelector.Header = L10n.T("歌词对照来源（按需读取）");
        SongTitle.Text = session.DisplayTitle;
        FilePath.Text = session.LocalPath;
        ToolTipService.SetToolTip(FilePath, session.LocalPath);
    }

    private async void OnLoaded(object sender, RoutedEventArgs e)
    {
        if (_ready) return;
        _ready = true;
        _syncingSource = true;
        SourceSelector.SelectedItem = _session.SelectedSource;
        _syncingSource = false;
        RebuildRows();
        RebuildTagComparisons();
        RefreshLyricOrigins();
        ShowWarnings();
        if (!_session.Options.Field("LYRICS").Enabled)
            ShowMessage(L10n.T("当前配置未启用歌词，仍可播放、查看并确认关闭；若要暂存人工修改，请先启用歌词。"), InfoBarSeverity.Warning);
        UpdateActions();
        UpdateResponsiveLayout();
        await LoadArtworkAsync();
        await EnsurePlayerAsync();
    }

    private async Task EnsurePlayerAsync()
    {
        if (_closed || _player is not null) return;
        try
        {
            // WinRT file access expects a normal Win32 path, while the core may return an extended path.
            string path = _session.LocalPath;
            if (path.StartsWith(@"\\?\UNC\", StringComparison.OrdinalIgnoreCase)) path = @"\\" + path[8..];
            else if (path.StartsWith(@"\\?\", StringComparison.Ordinal)) path = path[4..];
            var file = await StorageFile.GetFileFromPathAsync(path);
            if (_closed || _player is not null) return;
            _mediaSource = MediaSource.CreateFromStorageFile(file);
            var player = new MediaPlayer { AutoPlay = false, Volume = VolumeSlider.Value / 100d };
            _player = player;
            player.MediaOpened += OnMediaOpened;
            player.MediaFailed += OnMediaFailed;
            player.MediaEnded += OnMediaEnded;
            player.PlaybackSession.PositionChanged += OnMediaPositionChanged;
            player.PlaybackSession.NaturalDurationChanged += OnMediaDurationChanged;
            player.PlaybackSession.PlaybackStateChanged += OnMediaStateChanged;
            player.Source = _mediaSource;
        }
        catch (Exception ex)
        {
            DisposePlayer();
            if (!_closed) ShowMessage(L10n.T("无法播放此本地音频，仍可复核标签和歌词。") + Environment.NewLine + ex.Message, InfoBarSeverity.Warning);
        }
    }

    private void OnMediaOpened(MediaPlayer sender, object args) => QueueMediaUpdate();
    private void OnMediaEnded(MediaPlayer sender, object args) => QueueMediaUpdate();
    private void OnMediaPositionChanged(MediaPlaybackSession sender, object args) => QueueMediaUpdate();
    private void OnMediaDurationChanged(MediaPlaybackSession sender, object args) => QueueMediaUpdate();
    private void OnMediaStateChanged(MediaPlaybackSession sender, object args) => QueueMediaUpdate();
    private void OnMediaFailed(MediaPlayer sender, MediaPlayerFailedEventArgs args)
    {
        string message = args.ErrorMessage;
        DispatcherQueue.TryEnqueue(() =>
        {
            if (_closed || sender != _player) return;
            DisposePlayer();
            ShowMessage(L10n.T("无法播放此本地音频，仍可复核标签和歌词。") + Environment.NewLine + message, InfoBarSeverity.Warning);
        });
    }

    private void QueueMediaUpdate()
    {
        if (Interlocked.Exchange(ref _positionUpdateQueued, 1) != 0) return;
        if (!DispatcherQueue.TryEnqueue(() =>
        {
            Interlocked.Exchange(ref _positionUpdateQueued, 0);
            if (!_closed) UpdateMediaControls();
        })) Interlocked.Exchange(ref _positionUpdateQueued, 0);
    }

    private void UpdateMediaControls()
    {
        var player = _player;
        if (player is null) return;
        try
        {
            var playback = player.PlaybackSession;
            double position = Math.Max(0, playback.Position.TotalMilliseconds);
            double duration = Math.Max(0, playback.NaturalDuration.TotalMilliseconds);
            bool playing = playback.PlaybackState == MediaPlaybackState.Playing;
            _updatingSeek = true;
            SeekSlider.Maximum = Math.Max(1, duration);
            SeekSlider.Value = Math.Min(position, SeekSlider.Maximum);
            _updatingSeek = false;
            SeekSlider.IsEnabled = !AgentControlsReview && duration > 0 && playback.CanSeek;
            PlayButton.IsEnabled = !AgentControlsReview && playback.PlaybackState is not MediaPlaybackState.None and not MediaPlaybackState.Opening;
            PlayLabel.Text = L10n.T(playing ? "暂停" : "播放");
            PlayIcon.Glyph = playing ? "\uE769" : "\uE768";
            PositionText.Text = $"{FormatTime(position)} / {FormatTime(duration)}";
            UpdateActiveLyric((long)position);
        }
        catch (ObjectDisposedException) { }
        catch (System.Runtime.InteropServices.COMException) { }
        finally { _updatingSeek = false; }
    }

    private static string FormatTime(double milliseconds)
    {
        var time = TimeSpan.FromMilliseconds(Math.Clamp(milliseconds, 0, TimeSpan.MaxValue.TotalMilliseconds - 1));
        return time.ToString(time.TotalHours >= 1 ? @"h\:mm\:ss" : @"m\:ss");
    }

    private async void OnPlayPause(object sender, RoutedEventArgs e)
    {
        if (AgentControlsReview) return;
        if (_player is null) { await EnsurePlayerAsync(); return; }
        try
        {
            if (_player.PlaybackSession.PlaybackState == MediaPlaybackState.Playing) _player.Pause();
            else _player.Play();
        }
        catch (Exception ex) { ShowMessage(ex.Message, InfoBarSeverity.Warning); }
    }

    private void OnSeekChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (AgentControlsReview || _updatingSeek || !_ready || _player is null) return;
        try
        {
            if (_player.PlaybackSession.CanSeek) _player.PlaybackSession.Position = TimeSpan.FromMilliseconds(e.NewValue);
            UpdateActiveLyric((long)e.NewValue);
        }
        catch (Exception ex) { ShowMessage(ex.Message, InfoBarSeverity.Warning); }
    }

    private void OnVolumeChanged(object sender, RangeBaseValueChangedEventArgs e)
    {
        if (!AgentControlsReview && _player is not null) _player.Volume = Math.Clamp(e.NewValue / 100d, 0, 1);
    }

    private void OnTimelineDoubleTapped(object sender, DoubleTappedRoutedEventArgs e)
    {
        if (AgentControlsReview) return;
        var source = e.OriginalSource as FrameworkElement;
        while (source is not null && source.DataContext is not ReviewPlaybackLine)
            source = VisualTreeHelper.GetParent(source) as FrameworkElement;
        if (source?.DataContext is ReviewPlaybackLine { TimeMs: long time } && _player is not null)
        {
            try { if (_player.PlaybackSession.CanSeek) _player.PlaybackSession.Position = TimeSpan.FromMilliseconds(Math.Max(0, time)); }
            catch (Exception ex) { ShowMessage(ex.Message, InfoBarSeverity.Warning); }
        }
    }

    private void UpdateActiveLyric(long position)
    {
        var active = _playbackRows.LastOrDefault(line => line.TimeMs is long time && time <= position && (line.EndMs is null || position < line.EndMs));
        if (ReferenceEquals(active, _activeLine)) return;
        if (_activeLine is not null) _activeLine.IsCurrent = false;
        _activeLine = active;
        if (active is null) return;
        active.IsCurrent = true;
        if (FollowPlayback.IsChecked == true) TimelineList.ScrollIntoView(active, ScrollIntoViewAlignment.Default);
    }

    private void OnRowsChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        if (_rowsRefreshQueued || _closed) return;
        _rowsRefreshQueued = true;
        DispatcherQueue.TryEnqueue(() => { _rowsRefreshQueued = false; if (!_closed) RebuildRows(); });
    }

    private void RebuildRows()
    {
        var selected = TimelineList.SelectedItems.OfType<ReviewPlaybackLine>().Select(line => line.Index).ToHashSet();
        _activeLine = null;
        _playbackRows.ReplaceRows(_session.Rows.Select(line => new ReviewPlaybackLine(line)).ToArray());
        foreach (var line in _playbackRows.Where(line => selected.Contains(line.Index))) TimelineList.SelectedItems.Add(line);
        UpdateMediaControls();
        UpdateActions();
    }

    private void OnTimelineSelectionChanged(object sender, SelectionChangedEventArgs e) { if (_ready) UpdateActions(); }

    private async void OnSourceChanged(object sender, SelectionChangedEventArgs e)
    {
        if (AgentControlsReview || !_ready || _syncingSource || _closed || _busy || SourceSelector.SelectedItem is not MatchReviewSource source) return;
        await WithBusyAsync(async () =>
        {
            if (!await _viewModel.LoadReviewSourceAsync(_session, source)) ShowViewModelError();
            else ShowWarnings();
        });
    }

    private async void OnReplaceLines(object sender, RoutedEventArgs e)
    {
        if (AgentControlsReview) return;
        int[] indices = TimelineList.SelectedItems.OfType<ReviewPlaybackLine>().Select(line => line.Index).Distinct().Order().ToArray();
        if (indices.Length == 0 || string.IsNullOrWhiteSpace(_session.SourceLyrics)) return;
        _parseTimer.Stop();
        await WithBusyAsync(async () =>
        {
            _changingLyrics = true;
            try
            {
                if (!await _viewModel.ReplaceReviewLyricsAsync(_session, indices, _session.SourceLyrics)) ShowViewModelError();
                else ShowWarnings();
            }
            finally { _changingLyrics = false; }
        });
    }

    private async void OnUndoLyrics(object sender, RoutedEventArgs e)
    {
        if (AgentControlsReview) return;
        _parseTimer.Stop();
        await WithBusyAsync(async () =>
        {
            _changingLyrics = true;
            try { _session.UndoLyrics(); await _viewModel.RefreshReviewTimelineAsync(_session); }
            finally { _changingLyrics = false; }
        });
    }

    private void OnLyricsTextChanged(object sender, TextChangedEventArgs e)
    {
        if (!_ready || _closed || _changingLyrics) return;
        _parseTimer.Stop();
        _parseTimer.Start();
    }

    private async void OnParseTimerTick(DispatcherQueueTimer sender, object args)
    {
        if (_closed) return;
        if (_busy) { _parseTimer.Start(); return; }
        await WithBusyAsync(async () => { if (!await _viewModel.RefreshReviewTimelineAsync(_session)) ShowViewModelError(); });
    }

    private async Task WithBusyAsync(Func<Task> action)
    {
        if (_busy || _closed) return;
        _busy = true;
        UpdateActions();
        try { await action(); }
        catch (Exception ex) { if (!_closed) ShowMessage(ex.Message, InfoBarSeverity.Error); }
        finally { _busy = false; if (!_closed) UpdateActions(); }
    }

    private void OnSessionChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (!DispatcherQueue.HasThreadAccess) { DispatcherQueue.TryEnqueue(() => OnSessionChanged(sender, e)); return; }
        if (_closed || !_ready) return;
        if (e.PropertyName == nameof(MatchReviewSession.SelectedSource))
        {
            _syncingSource = true; SourceSelector.SelectedItem = _session.SelectedSource; _syncingSource = false;
        }
        if (e.PropertyName == nameof(MatchReviewSession.SourceLyrics)) RefreshLyricOrigins();
        if (e.PropertyName == nameof(MatchReviewSession.CurrentLyrics))
        {
            // Rust row indices belong to one exact draft; do not carry a selection into edited text.
            TimelineList.SelectedItems.Clear();
            RefreshLyricOrigins();
            if (_lyricsComparison is { } row)
            {
                row.Value.Text = string.IsNullOrEmpty(row.Tag.FinalValue) ? "—" : row.Tag.FinalValue;
                row.Border.Background = row.Tag.Changed ? _changed : _unchanged;
                FieldCreditView.Set(row.Source, row.Tag.Credit, L10n.T("待暂存值"));
            }
        }
        UpdateActions();
    }

    private void UpdateActions()
    {
        bool available = !_busy && !_closed && !_confirming && !AgentControlsReview;
        SourceSelector.IsEnabled = available;
        LyricsEditor.IsEnabled = available;
        TimelineList.IsEnabled = !AgentControlsReview;
        FollowPlayback.IsEnabled = !AgentControlsReview;
        VolumeSlider.IsEnabled = !AgentControlsReview;
        StopAgentReviewButton.Visibility = AgentControlsReview ? Visibility.Visible : Visibility.Collapsed;
        ReplaceButton.IsEnabled = available && TimelineList.SelectedItems.Count > 0 && !string.IsNullOrWhiteSpace(_session.SourceLyrics);
        UndoButton.IsEnabled = available && _session.CanUndo;
        ConfirmButton.IsEnabled = available && _session.CanCommit;
        WorkRing.IsActive = _busy;
        WorkRing.Visibility = _busy ? Visibility.Visible : Visibility.Collapsed;
        SelectionHint.Text = TimelineList.SelectedItems.Count == 0 ? L10n.T("双击歌词定位播放；选中多行后可替换对应时间段。")
            : L10n.F("已选择 {0} 行歌词", TimelineList.SelectedItems.Count);
        Title = L10n.T("逐曲复核与播放") + (_session.Dirty ? " · " + L10n.T("未暂存") : "");
    }

    private readonly SolidColorBrush _changed = new(Windows.UI.Color.FromArgb(22, 0, 120, 212));
    private readonly SolidColorBrush _unchanged = new(Colors.Transparent);
    private (MatchReviewTag Tag, TextBlock Value, Border Border, TextBlock Source)? _lyricsComparison;

    private void RefreshLyricOrigins()
    {
        bool sidecar = _session.Exports.Any(item => item.Field == "LYRICS" && item.Text is not null);
        FieldCreditView.Set(CurrentLyricOrigin, _session.CurrentLyricsCredit, sidecar ? L10n.T("旁挂歌词") : null);
        FieldCreditView.Set(ComparisonLyricOrigin, _session.SelectedSource?.Credit ?? FieldCredit.Unknown);
    }

    private int _comparisonRowsCreated;
    private void RebuildTagComparisons()
    {
        TagComparisonsPanel.Children.Clear();
        foreach (var tag in _session.TagComparisons)
        {
            bool lyrics = tag.Key.Equals("LYRICS", StringComparison.OrdinalIgnoreCase);
            string final = tag.FinalValue;
            var panel = new StackPanel { Spacing = 4 };
            panel.Children.Add(new TextBlock { Text = tag.Key, FontWeight = Microsoft.UI.Text.FontWeights.SemiBold });
            panel.Children.Add(new TextBlock { Text = L10n.T("本地原值"), FontSize = 11, Opacity = 0.6 });
            panel.Children.Add(new TextBlock { Text = string.IsNullOrEmpty(tag.OriginalValue) ? "—" : tag.OriginalValue, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true, FontSize = 12 });
            var source = new TextBlock { FontSize = 12, TextWrapping = TextWrapping.Wrap };
            FieldCreditView.Set(source, tag.Credit, L10n.T("待暂存值"));
            panel.Children.Add(source);
            var text = new TextBlock { Text = string.IsNullOrEmpty(final) ? "—" : final, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true, FontSize = 12 };
            panel.Children.Add(text);
            var border = new Border
            {
                Child = panel, Padding = new Thickness(10), CornerRadius = new CornerRadius(6),
                Background = tag.Changed ? _changed : _unchanged
            };
            if (lyrics && _session.Options.Field("LYRICS").WritesTag) _lyricsComparison = (tag, text, border, source);
            TagComparisonsPanel.Children.Add(border);
            _comparisonRowsCreated++;
        }
    }

    private async Task LoadArtworkAsync()
    {
        Picture? picture = _session.PreparedPictures.FirstOrDefault() ?? _session.FinalPictures.FirstOrDefault();
        if (picture is null || picture.Data.Length == 0) return;
        bool sidecar = _session.Exports.Any(item => item.Field == "COVER" && item.Picture is not null);
        string target = (_session.EmbedsCover, sidecar) switch
        {
            (true, true) => L10n.T("嵌入并另存封面"),
            (true, false) => L10n.T("嵌入封面"),
            (false, true) => L10n.T("仅另存封面"),
            _ => L10n.T("保留本地封面")
        };
        FieldCreditView.Set(CoverCaption, _session.CoverCredit, target);
        try
        {
            using var stream = new InMemoryRandomAccessStream();
            using (var writer = new DataWriter(stream.GetOutputStreamAt(0))) { writer.WriteBytes(picture.Data); await writer.StoreAsync(); }
            stream.Seek(0);
            var bitmap = new BitmapImage();
            await bitmap.SetSourceAsync(stream);
            if (_closed) return;
            CoverImage.Source = bitmap;
            NoCoverText.Visibility = Visibility.Collapsed;
        }
        catch (Exception ex) { if (!_closed) ShowMessage(L10n.T("封面预览失败") + Environment.NewLine + ex.Message, InfoBarSeverity.Warning); }
    }

    private void OnWarningsChanged(object? sender, NotifyCollectionChangedEventArgs e)
    {
        DispatcherQueue.TryEnqueue(() => { if (!_closed) ShowWarnings(); });
    }
    private void ShowWarnings()
    {
        if (_session.Warnings.Count > 0) ShowMessage(string.Join(Environment.NewLine, _session.Warnings.Select(L10n.Message)), InfoBarSeverity.Warning);
    }
    private void ShowViewModelError()
    {
        if (_viewModel.HasError) ShowMessage(_viewModel.Error, InfoBarSeverity.Warning);
    }
    private void ShowMessage(string message, InfoBarSeverity severity)
    {
        if (_closed || string.IsNullOrWhiteSpace(message)) return;
        MessageText.Text = message;
        MessageBar.Severity = severity;
        MessageBar.IsOpen = true;
    }

    private void OnRootSizeChanged(object sender, SizeChangedEventArgs e) { if (_ready) UpdateResponsiveLayout(); }
    private void UpdateResponsiveLayout()
    {
        bool narrow = Root.ActualWidth < 960;
        // The transport stays fixed. Short windows scroll this finite body instead of
        // measuring the virtualized lyric list at infinite height or clipping buttons.
        ReviewBody.Height = Math.Max(narrow ? 600 : 450, BodyScroll.ActualHeight);
        ReviewBody.ColumnDefinitions[0].Width = narrow ? new GridLength(1, GridUnitType.Star) : new GridLength(310);
        ReviewBody.ColumnDefinitions[1].Width = narrow ? new GridLength(0) : new GridLength(1, GridUnitType.Star);
        ReviewBody.RowDefinitions[0].Height = narrow ? new GridLength(Math.Clamp(ReviewBody.ActualHeight * 0.3, 155, 215)) : new GridLength(1, GridUnitType.Star);
        ReviewBody.RowDefinitions[1].Height = narrow ? new GridLength(1, GridUnitType.Star) : new GridLength(0);
        Grid.SetRow(LyricsPane, narrow ? 1 : 0); Grid.SetColumn(LyricsPane, narrow ? 0 : 1);
        Grid.SetColumnSpan(LyricsPane, narrow ? 2 : 1); Grid.SetColumnSpan(ArtworkPane, narrow ? 2 : 1);
        ArtworkPane.ColumnSpacing = narrow ? 12 : 0;
        ArtworkPane.ColumnDefinitions[0].Width = narrow ? new GridLength(180) : new GridLength(1, GridUnitType.Star);
        ArtworkPane.ColumnDefinitions[1].Width = narrow ? new GridLength(1, GridUnitType.Star) : new GridLength(0);
        ArtworkPane.RowDefinitions[0].Height = narrow ? new GridLength(1, GridUnitType.Star) : GridLength.Auto;
        ArtworkPane.RowDefinitions[1].Height = narrow ? new GridLength(0) : new GridLength(1, GridUnitType.Star);
        Grid.SetRow(TagsPane, narrow ? 0 : 1); Grid.SetColumn(TagsPane, narrow ? 1 : 0);
        CoverFrame.Height = narrow ? Math.Max(88, ReviewBody.RowDefinitions[0].Height.Value - 62) : 245;
        bool stackLyrics = LyricsPane.ActualWidth < 520;
        LyricColumns.ColumnDefinitions[0].Width = new GridLength(stackLyrics ? 1 : 3, GridUnitType.Star);
        LyricColumns.ColumnDefinitions[1].Width = stackLyrics ? new GridLength(0) : new GridLength(2, GridUnitType.Star);
        LyricColumns.RowDefinitions[1].Height = stackLyrics ? new GridLength(0.7, GridUnitType.Star) : new GridLength(0);
        Grid.SetRow(SourcePane, stackLyrics ? 1 : 0); Grid.SetColumn(SourcePane, stackLyrics ? 0 : 1);
        Grid.SetColumnSpan(TimelinePane, stackLyrics ? 2 : 1); Grid.SetColumnSpan(SourcePane, stackLyrics ? 2 : 1);
        bool stackTransport = Root.ActualWidth < 850;
        TransportGrid.ColumnDefinitions[2].Width = new GridLength(stackTransport ? 130 : 170);
        TransportGrid.ColumnDefinitions[3].Width = stackTransport ? new GridLength(0) : GridLength.Auto;
        TransportGrid.RowDefinitions[1].Height = stackTransport ? GridLength.Auto : new GridLength(0);
        Grid.SetRow(ConfirmPane, stackTransport ? 1 : 0); Grid.SetColumn(ConfirmPane, stackTransport ? 0 : 3);
        Grid.SetColumnSpan(ConfirmPane, stackTransport ? 3 : 1);
        ConfirmPane.HorizontalAlignment = HorizontalAlignment.Right;
    }

    private async void OnConfirm(object sender, RoutedEventArgs e) { if (!AgentControlsReview) await ConfirmAndCloseAsync(); }
    private async Task<bool> ConfirmAndCloseAsync(bool agent = false)
    {
        if (_busy || _closed || _confirming) return false;
        _confirming = true;
        UpdateActions();
        _parseTimer.Stop();
        try
        {
            if (_session.Dirty && string.IsNullOrWhiteSpace(_session.CurrentLyrics))
            {
                if (!agent)
                {
                var clear = new ContentDialog
                {
                    XamlRoot = Root.XamlRoot, RequestedTheme = Root.ActualTheme,
                    Title = L10n.T("确认清空歌词？"),
                    Content = new TextBlock { Text = L10n.T("仅在启用写入标签时清空内嵌歌词。已有旁挂歌词文件会保留。"), TextWrapping = TextWrapping.Wrap },
                    PrimaryButtonText = L10n.T("确认清空并暂存"), CloseButtonText = L10n.T("继续复核"), DefaultButton = ContentDialogButton.Close
                };
                _closeDialogOpen = true;
                try { if (await clear.ShowAsync() != ContentDialogResult.Primary || _closed) return false; }
                finally { _closeDialogOpen = false; }
                }
                // The core treats only the empty string as explicit lyric removal.
                _changingLyrics = true;
                try { _session.CurrentLyrics = ""; }
                finally { _changingLyrics = false; }
            }
            // No file writes here. Release playback before the parent can enable batch saving.
            DisposePlayer();
            if (!_viewModel.CommitMatchReview(_session)) { ShowViewModelError(); return false; }
            IsConfirmed = true;
            _closeApproved = true;
            Confirmed?.Invoke(this, EventArgs.Empty);
            Close();
            return true;
        }
        catch (Exception ex) { ShowMessage(ex.Message, InfoBarSeverity.Error); return false; }
        finally { _confirming = false; if (!_closed) UpdateActions(); }
    }

    private void OnCloseClick(object sender, RoutedEventArgs e)
    {
        if (AgentControlsReview) _stopAgentReview?.Invoke();
        else Close();
    }
    private void OnWindowClosing(AppWindow sender, AppWindowClosingEventArgs args)
    {
        if (!_closeApproved && AgentControlsReview)
        {
            args.Cancel = true;
            _stopAgentReview?.Invoke();
            return;
        }
        if (_closeApproved || !_session.Dirty) return;
        args.Cancel = true;
        if (!_closeDialogOpen) _ = ConfirmCloseAsync();
    }

    private async Task ConfirmCloseAsync()
    {
        _closeDialogOpen = true;
        try
        {
            var dialog = new ContentDialog
            {
                XamlRoot = Root.XamlRoot, RequestedTheme = Root.ActualTheme,
                Title = L10n.T("复核修改尚未暂存"),
                Content = new TextBlock { Text = L10n.T("要暂存本次歌词修改后关闭，还是放弃本次修改？音频文件尚未写入。"), TextWrapping = TextWrapping.Wrap },
                PrimaryButtonText = L10n.T("暂存并关闭"), SecondaryButtonText = L10n.T("放弃本次修改"), CloseButtonText = L10n.T("继续复核"),
                IsPrimaryButtonEnabled = !_busy && _session.CanCommit, DefaultButton = ContentDialogButton.Close
            };
            var result = await dialog.ShowAsync();
            if (_closed) return;
            if (result == ContentDialogResult.Primary) await ConfirmAndCloseAsync();
            else if (result == ContentDialogResult.Secondary) { _closeApproved = true; Close(); }
        }
        catch (Exception ex) { if (!_closed) ShowMessage(ex.Message, InfoBarSeverity.Warning); }
        finally { _closeDialogOpen = false; }
    }

    private void DisposePlayer()
    {
        var player = _player;
        _player = null;
        if (player is not null)
        {
            player.MediaOpened -= OnMediaOpened;
            player.MediaFailed -= OnMediaFailed;
            player.MediaEnded -= OnMediaEnded;
            player.PlaybackSession.PositionChanged -= OnMediaPositionChanged;
            player.PlaybackSession.NaturalDurationChanged -= OnMediaDurationChanged;
            player.PlaybackSession.PlaybackStateChanged -= OnMediaStateChanged;
            try { player.Pause(); player.Source = null; } catch (Exception) { }
            player.Dispose();
        }
        _mediaSource?.Dispose(); _mediaSource = null;
        if (!_closed) { PlayButton.IsEnabled = true; SeekSlider.IsEnabled = false; PlayLabel.Text = L10n.T("播放"); PlayIcon.Glyph = "\uE768"; }
    }

    private void OnWindowClosed(object sender, WindowEventArgs args)
    {
        _closed = true;
        _parseTimer.Stop();
        _parseTimer.Tick -= OnParseTimerTick;
        _session.PropertyChanged -= OnSessionChanged;
        _session.Rows.CollectionChanged -= OnRowsChanged;
        _session.Warnings.CollectionChanged -= OnWarningsChanged;
        _appWindow.Closing -= OnWindowClosing;
        _session.Close();
        DisposePlayer();
    }
}

/// <summary>Playback highlighting is presentation state; it never changes a lyric selection or draft.</summary>
public sealed class ReviewPlaybackLine(MatchReviewLyricLine line) : ObservableObject
{
    public int Index { get; } = line.Index;
    public long? TimeMs { get; } = line.TimeMs;
    public long? EndMs { get; } = line.EndMs;
    public string Text { get; } = line.Text;
    public string TimeLabel => TimeMs is long ms ? $"{Math.Max(0, ms) / 60000:00}:{Math.Max(0, ms) % 60000 / 1000:00}.{Math.Max(0, ms) % 1000 / 10:00}" : "—";
    private bool _isCurrent;
    public bool IsCurrent { get => _isCurrent; set { if (SetProperty(ref _isCurrent, value)) OnPropertyChanged(nameof(Background)); } }
    public Brush Background => new SolidColorBrush(IsCurrent ? Windows.UI.Color.FromArgb(46, 0, 120, 212) : Colors.Transparent);
}
