using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Windows.Media.Playback;

namespace MusicTag.WinUI;

public sealed partial class MatchReviewWindow
{
    private Func<bool>? _agentControlsReview;
    private Action? _stopAgentReview;
    private bool AgentControlsReview => _agentControlsReview?.Invoke() == true;
    internal MatchReviewSession AgentReviewSession => _session;

    internal void SetAgentReviewControls(Func<bool> controlsReview, Action stopReview)
    {
        _agentControlsReview = controlsReview;
        _stopAgentReview = stopReview;
        RefreshAgentReviewControls();
    }

    internal void RefreshAgentReviewControls()
    {
        if (_closed || !_ready) return;
        UpdateActions();
        UpdateMediaControls();
    }

    private void OnStopAgentReview(object sender, RoutedEventArgs e) => _stopAgentReview?.Invoke();

    internal object AgentReviewState() => new
    {
        path = _session.LocalPath,
        candidate = _session.Candidate,
        valid = _session.IsCurrent(),
        dirty = _session.Dirty,
        revision = _session.TextRevision,
        comparison_rows_created = _comparisonRowsCreated,
        can_stage = _session.CanCommit,
        current_lyrics = _session.CurrentLyrics,
        lines = _session.Rows.ToArray(),
        source_lines = _session.SourceRows.ToArray(),
        selected_indices = AgentSelectedLines(),
        source = _session.Sources.IndexOf(_session.SelectedSource!),
        sources = _session.Sources.Select((source, index) => new
        {
            index, source.Label, source.IsLocal, source.IsLoaded,
            id = source.IsLocal ? "local" : source.Candidate?.Id,
            provider = source.Candidate?.Provider
        }).ToArray(),
        tags = _session.TagComparisons.ToArray(),
        warnings = _session.Warnings.ToArray()
    };

    internal async Task AgentReviewSourceAsync(MatchReviewSource source, CancellationToken token)
    {
        await RunAgentReviewEditAsync(async () =>
        {
            if (!await _viewModel.LoadReviewSourceAsync(_session, source))
            {
                token.ThrowIfCancellationRequested();
                throw new AgentException("source_unavailable", _viewModel.HasError ? _viewModel.Error : "无法读取所选歌词来源。");
            }
        }, token);
    }

    internal void AgentReviewSelect(int[] indices)
    {
        EnsureAgentReviewCurrent();
        if (indices.Any(index => !_session.Rows.Any(row => row.Index == index)))
            throw new AgentException("review_line", "指定的歌词行不在当前复核中。");
        RebuildRows();
        TimelineList.SelectedItems.Clear();
        var selected = _playbackRows.Where(row => indices.Contains(row.Index)).ToArray();
        foreach (var row in selected) TimelineList.SelectedItems.Add(row);
        if (selected.Length > 0) TimelineList.ScrollIntoView(selected[0], ScrollIntoViewAlignment.Leading);
    }

    internal async Task AgentReviewReplaceAsync(int[]? indices, CancellationToken token)
    {
        if (indices is not null) AgentReviewSelect(indices);
        var selected = AgentSelectedLines();
        if (selected.Length == 0 || string.IsNullOrWhiteSpace(_session.SourceLyrics))
            throw new AgentException("review_source", "请选择歌词行和包含歌词的对照来源。");
        await RunAgentReviewEditAsync(async () =>
        {
            if (!await _viewModel.ReplaceReviewLyricsAsync(_session, selected, _session.SourceLyrics))
            {
                token.ThrowIfCancellationRequested();
                throw new AgentException("review_replace", _viewModel.HasError ? _viewModel.Error : "对照来源中没有可替换的歌词段落。");
            }
        }, token);
    }

    internal async Task AgentReviewEditAsync(string text, CancellationToken token)
    {
        if (text.Contains('\0') || System.Text.Encoding.UTF8.GetByteCount(text) > 2_097_152)
            throw new AgentException("review_lyrics", "复核歌词不能包含空字符或超过 2 MB。");
        await RunAgentReviewEditAsync(async () =>
        {
            FullLyricsExpander.IsExpanded = true;
            _session.CurrentLyrics = text;
            await _viewModel.RefreshReviewTimelineAsync(_session);
        }, token);
    }

    internal async Task AgentReviewUndoAsync(CancellationToken token)
    {
        await RunAgentReviewEditAsync(async () =>
        {
            _session.UndoLyrics();
            await _viewModel.RefreshReviewTimelineAsync(_session);
        }, token);
    }

    internal async Task<object> AgentReviewStageAsync()
    {
        EnsureAgentReviewCurrent();
        if (!_session.CanCommit) throw new AgentException("review_stage", "当前配置不允许暂存这次歌词修改。");
        var match = _session.Match;
        if (!await ConfirmAndCloseAsync(agent: true))
            throw new AgentException("review_stage", _viewModel.HasError ? _viewModel.Error : "当前歌词无法暂存。");
        return new { path = match.Path, staged = match.HasReviewedLyrics || match.Reviewed is not null, written = false };
    }

    internal void AgentReviewClose()
    {
        _closeApproved = true;
        Close();
    }

    private void EnsureAgentReviewCurrent()
    {
        if (_closed || !_session.IsCurrent()) throw new AgentException("review_stale", "当前复核已失效，请重新打开。");
        if (_busy || _confirming || _closeDialogOpen) throw new AgentException("review_busy", "当前复核仍在处理另一项操作。");
    }

    private int[] AgentSelectedLines() => TimelineList.SelectedItems.OfType<ReviewPlaybackLine>()
        .Select(line => line.Index).Distinct().Order().ToArray();

    private async Task RunAgentReviewEditAsync(Func<Task> action, CancellationToken token)
    {
        EnsureAgentReviewCurrent();
        token.ThrowIfCancellationRequested();
        _parseTimer.Stop();
        _busy = _changingLyrics = true;
        UpdateActions();
        try
        {
            await action();
            token.ThrowIfCancellationRequested();
            RebuildRows();
            ShowWarnings();
        }
        finally
        {
            _busy = _changingLyrics = false;
            if (!_closed) UpdateActions();
        }
    }

    internal object AgentPlaybackState()
    {
        var playback = _player?.PlaybackSession;
        return new
        {
            path = _session.LocalPath,
            state = playback?.PlaybackState.ToString().ToLowerInvariant() ?? "unavailable",
            position_ms = (long)(playback?.Position.TotalMilliseconds ?? 0),
            duration_ms = (long)(playback?.NaturalDuration.TotalMilliseconds ?? 0),
            can_seek = playback?.CanSeek ?? false,
            volume = VolumeSlider.Value,
            follow = FollowPlayback.IsChecked == true,
            // Report the row highlighted by the UI, without returning any lyric text.
            active_line_index = _activeLine?.Index,
            active_line_time_ms = _activeLine?.TimeMs
        };
    }

    internal async Task<object> AgentPlaybackAsync(string command, double? value, bool? enabled, CancellationToken token)
    {
        EnsureAgentReviewCurrent();
        token.ThrowIfCancellationRequested();
        if (command == "playback_volume")
        {
            double volume = value ?? throw new AgentException("argument", "请指定 volume (0–100)。");
            if (!double.IsFinite(volume) || volume is < 0 or > 100) throw new AgentException("argument", "volume 必须为 0–100。");
            VolumeSlider.Value = volume;
            if (_player is not null) _player.Volume = volume / 100d;
        }
        else if (command == "playback_follow")
        {
            FollowPlayback.IsChecked = enabled ?? throw new AgentException("argument", "请指定 enabled。");
            if (FollowPlayback.IsChecked == true && _activeLine is not null)
                TimelineList.ScrollIntoView(_activeLine, ScrollIntoViewAlignment.Default);
        }
        else if (command != "playback_status")
        {
            await EnsurePlayerAsync();
            var player = _player ?? throw new AgentException("playback_unavailable", "系统无法播放此音频。");
            await WaitForAgentPlaybackAsync(player, playback => playback.PlaybackState is not MediaPlaybackState.Opening and not MediaPlaybackState.None, token);
            if (command == "playback_seek")
            {
                double position = value ?? throw new AgentException("argument", "请指定 position_ms。");
                if (!double.IsFinite(position) || position < 0 || position > player.PlaybackSession.NaturalDuration.TotalMilliseconds)
                    throw new AgentException("argument", "position_ms 必须在当前音频时长内。");
                if (!player.PlaybackSession.CanSeek) throw new AgentException("playback_unavailable", "当前音频不支持定位播放。");
                player.PlaybackSession.Position = TimeSpan.FromMilliseconds(position);
                UpdateActiveLyric((long)position);
            }
            else if (command == "playback_play")
            {
                player.Play();
                try { await WaitForAgentPlaybackAsync(player, playback => playback.PlaybackState == MediaPlaybackState.Playing, token); }
                catch (OperationCanceledException) when (token.IsCancellationRequested)
                {
                    if (ReferenceEquals(_player, player)) player.Pause();
                    throw;
                }
            }
            else if (command == "playback_pause")
            {
                player.Pause();
                await WaitForAgentPlaybackAsync(player, playback => playback.PlaybackState == MediaPlaybackState.Paused, token);
            }
        }
        UpdateMediaControls();
        return AgentPlaybackState();
    }

    private async Task WaitForAgentPlaybackAsync(MediaPlayer player, Func<MediaPlaybackSession, bool> condition, CancellationToken token)
    {
        var wait = System.Diagnostics.Stopwatch.StartNew();
        while (ReferenceEquals(_player, player) && !condition(player.PlaybackSession))
        {
            if (wait.Elapsed >= TimeSpan.FromSeconds(4)) throw new AgentException("playback_unavailable", "播放器未进入所请求的状态。");
            await Task.Delay(25, token);
        }
        if (!ReferenceEquals(_player, player)) throw new AgentException("playback_unavailable", "系统无法播放此音频。");
    }
}
