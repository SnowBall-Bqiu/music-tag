//! Explain the disposition of every v1 setting, including entries which map to
//! the same v2 control. Values come from the production converter, not a second
//! parser for the legacy file.
use super::*;

fn nested<'a>(v: &'a Value, path: &str) -> &'a Value {
    path.split('.').fold(v, |v, k| &v[k])
}

fn target(name: &str) -> Option<&'static str> {
    Some(match name {
        "Language" => "language",
        "LyricDownload_DownloadTrans_Enable"
        | "LyricDownload_DownloadTrans_DontDownloadOrigLyric"
        | "LyricDownload_DownloadTrans_LyricFormat" => "lyric_translation_mode",
        "LyricDownload_DownloadTrans_ChineseConvMode" => "lyric_cleanup.translation_script",
        "LyricDownload_ReformatTimetag" => "lyric_cleanup.normalize_timestamps",
        "LyricDownload_RemoveTimetag" => "lyric_cleanup.remove_timestamps",
        "LyricDownload_DeleteLinesOfBlankText" => "lyric_cleanup.remove_blank_lines",
        "LyricDownload_DeleteHeadTag" => "lyric_cleanup.remove_headers",
        "SearchCondition_UseOnlyFilename" => "search_use_filename",
        "SearchCondition_UseArtist" => "search_use_artist",
        "SearchCondition_UseAlbum" => "search_use_album",
        "PictureSizeLimitsKB" => "max_cover_bytes",
        "SaveLrcFileDefaultEncoding" | "SaveLrcFileEncoding" => "lyrics_encoding",
        "ID3v2Version" => "id3v2_version",
        "LyricInfo_SourceItemList" => "source_field_priority.LYRICS",
        "PictureInfo_SourceItemList" => "source_field_priority.COVER",
        "CombTagsInfo_SourceItemList" => "source_field_priority.TITLE",
        "ItunesSearchParams_Country" => "itunes_country",
        "FileFilterIgnoreVideoFile" => "file_filter_ignore_video",
        "MainFormPosSizeInfo" => "window_placement",
        "SaveTagsKeepUpdateTime" => "keep_modified_time",
        "WebSearchItemsLimit" => "online_search_limit",
        "SaveLrcWhileSaveTags" | "SaveLrcFile" => "save_sidecar_lyrics",
        "SaveLrcDirectory" => "lyrics_directory",
        "SaveLrcFilenameFormat" => "lyrics_filename_pattern",
        "ConnectorsLyricAndTLyric" => "lyric_translation_connector",
        "IgnoreCheckSpecAppVersion" => "ignored_update_version",
        "CheckForUpdatesOnStartup" => "check_updates_on_startup",
        "PictureFormatLimits" => "cover_write_format",
        "FilterListViewType" => "file_filter_field",
        "FilterListViewKeyword" => "file_filter_text",
        "ConnectorsArtists" => "artist_connector",
        "PictureResolutionLimits" => "cover_max_dimension",
        "AlwaysShowIconInNofiArea" => "always_show_tray_icon",
        "MinimizeToNotiArea" => "minimize_to_tray",
        _ => return None,
    })
}

pub(super) fn describe(
    values: &BTreeMap<String, String>,
    source: &Path,
    current: &Value,
    explicit: &Value,
    previous: &Value,
    rows: &mut Vec<Value>,
) -> Result<()> {
    let mut candidate = json!({"online_application_options":{"lyric_cleanup":{}},
                              "auto_match_options":{"lyric_cleanup":{}}});
    map_settings(
        &mut candidate,
        values,
        source,
        false,
        Some(&json!({})),
        &mut Vec::new(),
    )?;
    for (name, original) in values {
        if settings::retired_source_key(name) || rows.iter().any(|row| row["source"] == *name) {
            continue;
        }
        let Some(destination) = target(name) else {
            rows.push(json!({"source":name,"status":"archived"}));
            continue;
        };
        let fields = if destination.starts_with("lyric_cleanup.") {
            vec![
                format!("online_application_options.{destination}"),
                format!("auto_match_options.{destination}"),
            ]
        } else if name == "CombTagsInfo_SourceItemList" {
            [
                "TITLE",
                "ARTIST",
                "ALBUM",
                "DATE",
                "TRACKNUMBER",
                "DISCNUMBER",
                "GENRE",
                "COMMENT",
            ]
            .iter()
            .map(|k| format!("source_field_priority.{k}"))
            .collect()
        } else {
            vec![destination.to_owned()]
        };
        for field in fields {
            let value = nested(&candidate, &field);
            let status = if value.is_null() {
                if original.trim().is_empty()
                    || (destination == "lyric_translation_mode"
                        && !values.contains_key("LyricDownload_DownloadTrans_Enable"))
                    || (name == "PictureResolutionLimits" && original.trim() == "0")
                {
                    "archived"
                } else {
                    "invalid"
                }
            } else if !nested(explicit, &field).is_null()
                || nested(current, &field) != value
                || previous["settings_imported"] == true
                    && previous[EXPANDED_PREFERENCES_MARKER] == true
                    && previous["source_priorities_imported"] == true
                    && previous["file_filter_imported"] == true
            {
                "preserved"
            } else {
                "adopted"
            };
            rows.push(json!({"source":name,"target":field,"status":status,"value":value}));
        }
    }
    rows.sort_by(|a, b| a["source"].as_str().cmp(&b["source"].as_str()));
    Ok(())
}
