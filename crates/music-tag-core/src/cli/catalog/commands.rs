use super::{Argument, Command, Effect, Kind};
use Effect::{Desktop, Network, Preview, Read, Settings, Write};
use Kind::{
    Array, Boolean, Candidate, Integer, Integers, Number, Object, Path, Paths, Text, Texts,
};
use serde_json::{Value as JsonValue, json};

const fn arg(name: &'static str, kind: Kind, description: &'static str) -> Argument {
    Argument {
        name,
        kind,
        description,
        default: None,
        positional: false,
    }
}

const PATH: Argument = arg("path", Path, "Path to the file.").positional();
const PATH_OPTION: Argument = arg("path", Path, "Path to the file.");
const SOURCE_VERSION: Argument = arg(
    "source_version",
    Text,
    "File fingerprint returned by tags read --versioned-preview or online reference.",
);
const MAX_BYTES: Argument = arg(
    "max_bytes",
    Integer,
    "Maximum encoded bytes. Zero adds no extra limit.",
)
.default("0");
const PATHS: Argument = arg("paths", Paths, "Files or directories to process.").positional();
const PATTERN: Argument = arg(
    "pattern",
    Text,
    "Filename, directory, or extraction template.",
);
const ITEMS: Argument = arg(
    "items",
    Array,
    "Array of changes from a compatible preview.",
);
const TEXT: Argument = arg("text", Text, "Text, preserving whitespace and line breaks.");
const OPERATION: Argument = arg("operation", Text, "Operation to perform.");
const FROM_ENCODING: Argument = arg(
    "from_encoding",
    Text,
    "Charset the text was interpreted as.",
);
const TO_ENCODING: Argument = arg("to_encoding", Text, "Charset to reinterpret the text as.");
const FIELDS: Argument = arg("fields", Texts, "Tag keys, such as TITLE or ARTIST.");
const FIND: Argument = arg("find", Text, "Text or regular expression to search for.");
const REPLACEMENT: Argument = arg("replacement", Text, "Replacement text.");
const LYRIC_CASE_SENSITIVE: Argument =
    arg("case_sensitive", Boolean, "Match the exact letter case.").default("true");
const LYRIC_MATCH_INDEX: Argument = arg(
    "match_index",
    Integer,
    "Zero-based match to replace. Omit it to replace all matches.",
);
const REGEX: Argument = arg(
    "regex",
    Boolean,
    "Interpret the pattern as a regular expression.",
)
.default("false");
const SIDECARS: Argument = arg(
    "include_sidecars",
    Boolean,
    "Include same-name lyrics and artwork files.",
)
.default("true");
const RENAME_SIDECARS: Argument = arg(
    "sidecars",
    Boolean,
    "Rename same-name lyrics and artwork along with the audio.",
)
.default("true");
const ID3: Argument = arg("id3v2_version", Integer, "ID3v2 version, 3 or 4.").default("settings");
const MODIFIED: Argument = arg(
    "keep_modified_time",
    Boolean,
    "Preserve the original modification time.",
)
.default("settings");
const PROVIDER: Argument = arg("provider", Text, "Metadata provider ID.");
const PROVIDERS: Argument = arg("providers", Texts, "Provider IDs to query.").default("settings");
const CANDIDATE: Argument = arg(
    "candidate",
    Object,
    "Candidate object returned by search or matching.",
);
const EXISTING: Argument = arg(
    "existing",
    Object,
    "Existing tags, keyed by TagLib property.",
);
const HAS_COVER: Argument = arg(
    "has_cover",
    Boolean,
    "Whether the source already has embedded artwork.",
)
.default("false");
const FIELD_OPTIONS: Argument = arg(
    "field_options",
    Object,
    "Per-field enabled, write_mode, and overwrite options.",
);
const LYRIC_MODE: Argument = arg(
    "lyric_translation_mode",
    Text,
    "Lyrics form for metadata application.",
)
.default("settings");
const LYRIC_CLEANUP: Argument = arg(
    "lyric_cleanup",
    Object,
    "Downloaded lyric processing options including translation script and timestamp cleanup.",
);
const NETWORK_CONCURRENCY: Argument = arg(
    "network_concurrency",
    Integer,
    "Maximum concurrent network operations, 1–12.",
)
.default("settings");
const SKIP_INSTRUMENTAL: Argument = arg(
    "skip_instrumental_lyrics",
    Boolean,
    "Skip instrumental-track lyrics.",
)
.default("settings");
const COMBINE: Argument = arg(
    "combine_sources",
    Boolean,
    "Combine results using field source priorities.",
)
.default("false");
const PICTURE: Argument = arg(
    "picture",
    Object,
    "Picture object with data as a byte array.",
);
const DIMENSION: Argument = arg(
    "max_dimension",
    Integer,
    "Maximum image dimension in pixels.",
)
.default("1600");
const FORMAT: Argument = arg("format", Text, "Output image format.").default("jpeg");
const QUALITY: Argument = arg("quality", Integer, "Image quality.").default("90");
const OFFSET: Argument = arg("offset_ms", Integer, "Signed offset in milliseconds.");
const ENCODING: Argument = arg("encoding", Text, "Output text encoding.").default("utf-8");
const ID: Argument = arg("id", Text, "Identifier returned by the preceding command.").positional();
const PREVIEW: Argument = arg(
    "preview",
    Text,
    "Identifier of an existing desktop preview.",
);
const TRACK: Argument = arg(
    "track",
    Text,
    "Track identifier returned by a desktop preview.",
);
const INDEX: Argument = arg("index", Integer, "Zero-based item index.");
const INDICES: Argument = arg("indices", Integers, "Zero-based row indices, such as 3,7.");
const SELECTED_INDICES: Argument = arg(
    "selected_indices",
    Integers,
    "Zero-based target row indices, such as 3,7.",
);
const DRAFT: Argument = arg(
    "draft",
    Text,
    "Policy for an existing draft: preserve, merge, save, or discard.",
);
const REVIEW_DRAFT: Argument = arg(
    "draft",
    Text,
    "Preserve or discard an open review draft. Use review stage to commit it to the preview.",
)
.default("preserve");
const ENABLED: Argument = arg(
    "enabled",
    Boolean,
    "Enable the feature. Use --no-enabled to disable it.",
);
const UPDATE: Argument = arg(
    "updates",
    Object,
    "Tag map. String arrays set values, null removes a key.",
);
const SAVE_FIELDS: &[Argument] = &[
    PATHS,
    UPDATE,
    arg(
        "pictures",
        Array,
        "Array of pictures replacing the embedded artwork.",
    ),
    arg(
        "preview_id",
        Text,
        "Bind this save to the exact settings and outputs returned by tags preview.",
    ),
    arg(
        "source_versions",
        Object,
        "Path to version map from tags preview.",
    ),
    arg(
        "mp3_layers",
        Text,
        "MP3 edit scope: sync, primary, or remove_legacy.",
    )
    .default("settings"),
    arg(
        "picture_mode",
        Text,
        "Merge pictures per file: append, replace_front, or replace_all.",
    )
    .default("replace_all"),
    arg(
        "skip_hardlinks",
        Boolean,
        "Skip files with multiple hard links.",
    )
    .default("false"),
    arg(
        "clear_all",
        Boolean,
        "Explicitly clear all tags and artwork. Cannot be combined with a named key.",
    )
    .default("false"),
    arg(
        "fill_empty_fields",
        Texts,
        "Only update these tag fields when they are empty.",
    ),
    arg(
        "fill_empty_cover",
        Boolean,
        "Only update the cover when none is present.",
    )
    .default("false"),
    arg(
        "online_exports",
        Array,
        "Array of explicit lyrics and artwork sidecar output requests.",
    ),
    ID3,
    MODIFIED,
    DRAFT,
];

const fn command(
    name: &'static str,
    operation: &'static str,
    effect: Effect,
    summary: &'static str,
    example: &'static str,
    fields: &'static [Argument],
) -> Command {
    Command {
        name,
        operation,
        effect,
        summary,
        example,
        fields,
    }
}

pub(super) const COMMANDS: &[Command] = &[
    command("info", "info", Read, "Show engine, formats, providers, and data directory.", "info", &[]),
    command("scan", "scan", Read, "Scan audio files and folders.", r#"scan "D:\Music" --recursive"#, &[
        PATHS, arg("recursive", Boolean, "Walk nested directories.").default("true"),
        arg("use_preferences",Boolean,"Apply saved scan filters. Pass --no-use-preferences for an unfiltered scan.").default("true"),
        arg("restrict_extensions",Text,"Only include these extensions, separated by a comma, space or semicolon.").default("settings"),
        arg("minimum_duration_seconds",Integer,"Minimum track duration, in seconds.").default("settings"),
        arg("ignore_video", Boolean, "Skip files with a detected MP4 video stream.").default("settings"),
        arg("query", Text, "Keep files whose selected field contains this text."),
        arg("file_field", Text, "File filter field such as any, title, artist, album, or path.").default("any"),
    ]),
    command("tags read", "read", Read, "Read a file's tags, artwork, and technical metadata.", r#"tags read "song.flac""#, &[PATH, DRAFT, arg("versioned_preview", Boolean, "Include the full file fingerprint for a version-bound review.").default("false")]),
    command("tags preview","save_preview",Preview,"Preview per-file format normalization, sidecar targets and existing files.",r#"tags preview song.m4a --set TRACKNUMBER=03/12"#,SAVE_FIELDS),
    command("batch retry","retry_exports",Write,"Retry only failed exports. Pass the returned retry objects in items.","batch retry --input retry.json",&[ITEMS]),
    command("tags set", "save", Write, "Set, remove, or replace tags and artwork.", r#"tags set "song.flac" --set TITLE="Song" --set ARTIST="One" --set ARTIST="Two""#, SAVE_FIELDS),
    command("tags clear", "save", Write, "Clear named tags, or clear all tags and artwork when no keys are given.", r#"tags clear "song.flac" --tag COMMENT"#, SAVE_FIELDS),
    command("tags history", "history", Read, "Read tags and restore availability from the file's history.", "tags history song.flac", &[PATH]),
    command("tags undo", "undo", Write, "Restore the most recent eligible backup.", "tags undo song.flac", &[PATH, DRAFT]),
    command("batch history", "batch_operations", Read, "List recorded file operations and restore status.", "batch history", &[
        arg("limit",Integer,"Page size from 1 to 1000.").default("1000"),
        arg("offset",Integer,"First record offset.").default("0"),
    ]),
    command("batch cleanup","batch_cleanup",Write,"Preview removal of terminal batch records. Active and recoverable items are protected.","batch cleanup --keep 1000",&[
        arg("keep",Integer,"Newest terminal batches to keep.").default("1000"),
        arg("apply",Boolean,"Remove eligible metadata after review.").default("false")
    ]),
    command("batch check","batch_check",Read,"Check current file and backup fingerprints for one batch without modifying anything.","batch check BATCH_ID",&[ID]),
    command("batch undo", "undo_batch", Write, "Restore safe items in a recorded file operation and report conflicts.", "batch undo BATCH_ID", &[ID, DRAFT]),
    command("batch preview", "media_batch_preview", Preview, "Preview per-file lyric or cover work.", "batch preview song.flac --operation lyrics_import", &[
        PATHS, OPERATION, arg("operations", Array, "Lyric cleaning operations."), ENCODING,
        arg("directory", Path, "Alternate sidecar directory."), DIMENSION, FORMAT, QUALITY,
        MAX_BYTES, arg("picture_index", Integer, "Zero-based artwork index."),
    ]),
    command("batch apply", "media_batch_apply", Write, "Apply an explicit lyric or cover preview.", "batch apply --input media-preview.json", &[
        ITEMS, OPERATION, arg("operations", Array, "Lyric cleaning operations."), ENCODING,
        arg("directory", Path, "Alternate sidecar directory."), DIMENSION, FORMAT, QUALITY,
        MAX_BYTES, arg("picture_index", Integer, "Zero-based artwork index."), DRAFT,
    ]),
    command("files recycle", "recycle", Write, "Move explicitly listed audio files to the Windows Recycle Bin.", "files recycle song.flac", &[PATHS, DRAFT, arg("source_versions", Object, "Optional path to source_version map from tags read --versioned-preview. When provided it must cover every file.")]),
    command("files pending", "pending_moves", Read, "List pending moves, writes and undo records, including the observed version.", "files pending", &[]),
    command("files confirm","confirm_write",Write,"Reconcile an interrupted write or undo after inspecting files pending. Never writes audio.","files confirm song.flac --history-id 1 --source-version VERSION",&[
        PATH,arg("history_id",Integer,"Pending history ID."),arg("source_version",Text,"Current version from files pending."),
        arg("keep_current",Boolean,"Acknowledge an externally changed file. Retain backup and prevent undo across this boundary.").default("false"),
    ]),
    command("rename preview", "rename_preview", Preview, "Preview template-based filenames and optional conflict numbering.", r#"rename preview song.flac --pattern "{artist} - {title}""#, &[
        PATHS, PATTERN, RENAME_SIDECARS, arg("number_conflicts", Boolean, "Append a numeric suffix to occupied names.").default("false"),
    ]),
    command("rename apply", "rename_apply", Write, "Apply selected filename changes with optional sidecar moves.", "rename apply --input rename.json", &[ITEMS, RENAME_SIDECARS]),
    command("rename transform", "filename_transform_preview", Preview, "Preview a Simplified or Traditional Chinese filename conversion.", "rename transform song.flac --operation simplified", &[PATHS, OPERATION, RENAME_SIDECARS]),
    command("organize preview", "organize_preview", Preview, "Preview moving files to tag-based directories.", r#"organize preview song.flac --destination "D:\Music" --pattern "{artist}/{title}""#, &[
        PATHS, arg("destination", Path, "Destination root directory."), PATTERN, SIDECARS,
    ]),
    command("organize apply", "organize_apply", Write, "Apply directory organization changes, including configured sidecars.", "organize apply --input organize.json", &[ITEMS, SIDECARS]),
    command("tags from-filename", "filename_tags_preview", Preview, "Preview extracting tags using a filename template or regex.", r#"tags from-filename song.flac --pattern "{artist} - {title}""#, &[
        PATHS, PATTERN, REGEX, arg("groups", Object, "Map regex capture groups to tag keys."),
    ]),
    command("tags transform", "tags_transform_preview", Preview, "Preview tag search/replace, case, whitespace, or Chinese conversion.", "tags transform song.flac --field TITLE --operation trim", &[PATHS, FIELDS, OPERATION, FIND, REPLACEMENT, REGEX]),
    command("tags redecode", "tags_redecode_preview", Preview, "Preview repairing tag encoding from stored ID3 bytes or the current text.", "tags redecode song.mp3 --field TITLE --original-bytes --to-encoding gb18030", &[
        PATHS, FIELDS, FROM_ENCODING, TO_ENCODING, arg("original_bytes", Boolean, "Read original ID3 text payloads before Unicode decoding.").default("false"),
    ]),
    command("tags apply", "tags_apply", Write, "Apply explicit per-file tag updates from a preview.", "tags apply --input tags.json", &[ITEMS, ID3, MODIFIED]),
    command("text encodings", "text_encodings", Read, "List supported text encodings.", "text encodings", &[]),
    command("text redecode", "text_redecode", Read, "Reinterpret encoded text.", "text redecode --text text --from-encoding latin1 --to-encoding utf-8", &[TEXT, FROM_ENCODING, TO_ENCODING]),
    command("online search", "search", Network, "Search configured online metadata providers.", r#"online search "Artist Song" --provider itunes"#, &[arg("query", Text, "Metadata search query.").positional(), PROVIDERS]),
    command("online details", "fetch_details", Network, "Fetch a provider result by ID.", "online details itunes 123", &[PROVIDER.positional(), ID, arg("include_lyrics", Boolean, "Include provider lyrics when available.").default("true")]),
    command("online reference", "track_reference", Read, "Read a file's saved public provider association.", "online reference song.flac", &[PATH]),
    command("online reference-set", "write_track_reference", Write, "Save or clear a public provider association on a file.", "online reference-set song.flac --provider netease --id 123", &[PATH, PROVIDER, arg("id", Text, "Public track identifier."), arg("clear", Boolean, "Remove the association.").default("false"), SOURCE_VERSION, DRAFT]),
    command("online reference-resolve", "resolve_track_reference", Network, "Look up a file's saved public provider identifier.", "online reference-resolve song.flac", &[PATH]),
    command("online compose", "source_merge_preview", Preview, "Preview composing fields from multiple matching sources.", "online compose --input sources.json", &[
        arg("selected", Array, "Array of selected source candidates."), EXISTING, HAS_COVER, PATH_OPTION, DRAFT,
        arg("query", Text, "Query used to expand online sources."), PROVIDERS,
        arg("mode", Text, "Composition policy: fill_empty or overwrite.").default("fill_empty"),
        arg("priority", Object, "Per-field provider priority preferences."),
        arg("include_lyrics", Boolean, "Include lyrics in online source collection.").default("true"),
        arg("include_cover", Boolean, "Include cover art in online source collection.").default("true"),
        arg("expand_selected", Boolean, "Expand the selection with independent provider matches.").default("false"),
        LYRIC_MODE, LYRIC_CLEANUP,
    ]),
    command("online preview", "online_preview", Preview, "Preview applying a candidate with per-field settings.", "online preview --input candidate.json", &[
        CANDIDATE, EXISTING, HAS_COVER, PATH_OPTION, SOURCE_VERSION, arg("local_title", Text, "Local title hint for source matching."),
        FIELD_OPTIONS, LYRIC_MODE, LYRIC_CLEANUP, NETWORK_CONCURRENCY, SKIP_INSTRUMENTAL, COMBINE,
    ]),
    command("match preview", "batch_match", Preview, "Preview automatically matched candidates for audio files.", "match preview --selected", &[
        PATHS, PROVIDERS, NETWORK_CONCURRENCY, FIELD_OPTIONS, LYRIC_MODE, LYRIC_CLEANUP, SKIP_INSTRUMENTAL, COMBINE, DRAFT,
    ]),
    command("match apply", "batch_apply", Write, "Apply a desktop preview or explicit matches, including configured sidecars.", "match apply --preview P", &[
        arg("matches", Array, "Items with path and candidate. Pass source_version and reviewed from a version-bound online preview to commit the exact reviewed content. Optional reviewed_lyrics overrides just the lyric."), PREVIEW,
        FIELD_OPTIONS, LYRIC_MODE, LYRIC_CLEANUP, NETWORK_CONCURRENCY, SKIP_INSTRUMENTAL, COMBINE,
        arg("overwrite", Boolean, "Allow replacing populated metadata when no per-field options are supplied.").default("false"),
        arg("include_lyrics", Boolean, "Apply lyrics when no per-field options are supplied.").default("true"),
        arg("include_cover", Boolean, "Apply artwork when no per-field options are supplied.").default("true"),
    ]),
    command("cover import", "cover_import", Read, "Read artwork from an image file.", "cover import cover.jpg", &[PATH]),
    command("cover search", "cover_search", Network, "Find artwork by song, album, or artist.", r#"cover search "Album" --kind album"#, &[arg("query", Text, "Search terms.").positional(), arg("kind", Text, "One of song, album, or artist.").default("song"), PROVIDERS]),
    command("cover download", "cover_download", Network, "Read artwork from an online URL.", "cover download https://example.com/cover.jpg", &[arg("url", Text, "HTTP(S) image URL.").positional()]),
    command("cover export", "cover_export", Write, "Write a picture object to an image file.", "cover export cover.jpg --input picture.json", &[PATH, PICTURE,arg("overwrite",Boolean,"Replace only an existing image of the matching type.").default("false")]),
    command("cover resize", "cover_resize", Read, "Return resized, converted or compressed artwork.", "cover resize --max-dimension 800 --format auto --max-bytes 200000 --input picture.json", &[PICTURE, DIMENSION, FORMAT, QUALITY, MAX_BYTES]),
    command("lyrics transform", "lyrics_transform", Read, "Shift or normalize timestamps, remove headers, or replace text.", "lyrics transform --operation shift --offset-ms -250 --input lyrics.json", &[TEXT, OPERATION, OFFSET, FIND, REPLACEMENT, REGEX, LYRIC_CASE_SENSITIVE, LYRIC_MATCH_INDEX]),
    command("lyrics find", "lyrics_find", Read, "Find lyric matches and return UTF-16 selection ranges.", "lyrics find --find chorus --no-case-sensitive --input lyrics.json", &[TEXT, FIND, REGEX, LYRIC_CASE_SENSITIVE, arg("start_index",Integer,"Zero-based first occurrence on this page. Use next_index from the previous result.").default("0")]),
    command("lyrics timeline", "lyrics_timeline", Read, "Read timed lyric rows with stable indices.", "lyrics timeline --input lyrics.json", &[TEXT]),
    command("lyrics replace-lines", "lyrics_replace_lines", Read, "Replace selected timed lyric rows using a source timeline.", "lyrics replace-lines --line 3 --line 7 --input lyrics.json", &[
        arg("target", Text, "Lyrics text that receives the changes."), arg("source", Text, "Replacement lyrics source."), SELECTED_INDICES,
    ]),
    command("lyrics merge", "lyrics_merge", Read, "Merge original and translated lyrics.", "lyrics merge --mode interleave --input lyrics.json", &[
        arg("original", Text, "Original lyrics text."), arg("translation", Text, "Translated lyrics text."),
        arg("mode", Text, "Form: original, translation, interleave, same_line, translation_first, or delayed_translation.").default("interleave"),
        arg("connector", Text, "Separator for same-line output.").default("settings"),
    ]),
    command("lyrics import", "lyrics_import", Read, "Read a local lyrics file and detect or select its encoding.", "lyrics import song.lrc --encoding big5", &[PATH, arg("encoding", Text, "Input charset. Omit it for automatic detection.").default("auto")]),
    command("lyrics export", "lyrics_export", Write, "Write lyrics to a local encoded text file.", "lyrics export song.lrc --encoding utf-8 --input lyrics.json", &[PATH, TEXT, ENCODING,arg("overwrite",Boolean,"Allow replacing an existing lyric text file.").default("false")]),
    command("settings get", "settings_get", Read, "Read effective application settings.", "settings get", &[]),
    command("settings set", "settings_save", Settings, "Update supplied application settings.", "settings set --input settings.json", &[arg("settings", Object, "Object of settings to change."),arg("expected",Object,"Previous values of edited keys for conflict detection.")]),
    command("migration preview","migration_preview",Preview,"Review configuration changes without importing history.","migration preview ./v1",&[arg("directory",Path,"Legacy application directory.").positional()]),
    command("migration import", "migration_import", Settings, "Import supported settings and history from a legacy directory.", r#"migration import "D:\MusicTag v1""#, &[arg("directory", Path, "Legacy application directory.").positional(),arg("preview_id",Text,"Refuse changes since migration preview.")]),
    command("update check", "check_update", Network, "Check for a newer release.", "update check", &[]),
    command("desktop instances", "desktop_instances", Read, "List reachable desktop instances.", "desktop instances", &[]),
    command("task begin", "task_begin", Desktop, "Start an AI task and return its task ID.", "task begin", &[]),
    command("task status", "task_status", Desktop, "Show the status of an AI task.", "task status T", &[ID]),
    command("task end", "task_end", Desktop, "Finish an AI task and return control to the user.", "task end T", &[ID]),
    command("task cancel", "task_cancel", Desktop, "Cancel an AI task and prevent its remaining commands from executing.", "task cancel T", &[ID]),
    command("window status", "window_status", Desktop, "Read current desktop window state.", "window status", &[]),
    command("window show", "window_show", Desktop, "Show or restore the main window.", "window show", &[]),
    command("window hide", "window_hide", Desktop, "Hide the main window.", "window hide", &[]),
    command("window folder", "window_folder", Desktop, "Open a song's folder in Explorer.", "window folder", &[PATH]),
    command("window locate", "window_locate", Desktop, "Select a song in Windows Explorer.", "window locate song.flac", &[PATH]),
    command("window details", "window_details", Desktop, "Read the current operation and recovery details.", "window details", &[]),
    command("list get", "list_get", Desktop, "Read the desktop's current file list.", "list get", &[]),
    command("list selected", "list_selected", Desktop, "Read the desktop's current selection.", "list selected", &[]),
    command("list select", "list_select", Desktop, "Change the selection in the desktop file list.", "list select song.flac", &[PATHS, DRAFT]),
    command("list all", "list_all", Desktop, "Select all files shown by the desktop.", "list all", &[DRAFT]),
    command("list clear", "list_clear", Desktop, "Clear the desktop selection.", "list clear", &[DRAFT]),
    command("list invert", "list_invert", Desktop, "Invert the desktop selection.", "list invert", &[DRAFT]),
    command("list import", "list_import", Desktop, "Add files or folders to the current desktop list.", r#"list import "D:\Music" --recursive"#, &[
        PATHS, arg("recursive", Boolean, "Walk nested directories.").default("settings"),
    ]),
    command("list refresh", "list_refresh", Desktop, "Reread the desktop list or its current selection.", "list refresh --selected-only", &[arg("selected_only", Boolean, "Only reread selected files.").default("false"), DRAFT]),
    command("list remove", "list_remove", Desktop, "Remove items from the list while leaving the files in place.", "list remove song.flac", &[PATHS, DRAFT]),
    command("list filter", "list_filter", Desktop, "Set the visible file list filter.", "list filter album --file-field album", &[arg("query", Text, "Filter query.").positional(), arg("file_field", Text, "Video or audio metadata field such as any, title, artist, album, or path.")]),
    command("list sort", "list_sort", Desktop, "Set the current desktop file sort.", "list sort --key name --descending", &[
        arg("key", Text, "File column to sort by."), arg("descending", Boolean, "Sort in descending order."),
    ]),
    command("list columns", "list_columns", Desktop, "Read or change the desktop file list columns and optional widths.", "list columns --input columns.json", &[
        arg("columns", Texts, "Column names in display order."), arg("widths", Object, "Map of column names to pixel widths."),
    ]),
    command("editor get", "editor_get", Desktop, "Read the current desktop tag editor and draft.", "editor get", &[]),
    command("editor set", "editor_set", Desktop, "Stage per-field changes in the desktop editor.", "editor set --set TITLE=Song", &[UPDATE, DRAFT]),
    command("editor save", "editor_save", Desktop, "Save the current desktop editor draft to disk.", "editor save", &[]),
    command("editor discard", "editor_discard", Desktop, "Discard or reset the current desktop editor draft.", "editor discard", &[]),
    command("editor history", "editor_history", Desktop, "Read history or stage a history entry in the editor.", "editor history --index 0", &[INDEX]),
    command("editor cover", "editor_cover", Desktop, "Manipulate artwork in the desktop editor.", "editor cover --action add --path cover.jpg", &[
        arg("action", Text, "add, remove, select, resize, export, metadata, or copy."),
        arg("picture_mode",Text,"For multi-selection add or copy: append, replace_front or replace_all.").default("append"),
        PATH, INDEX, arg("format", Text, "Output image format: auto, jpeg, or png."),
        QUALITY, arg("max_dimension", Integer, "Maximum image dimension in pixels.").default("settings"),
        MAX_BYTES,
        arg("type", Integer, "Embedded picture type."),
        arg("description", Text, "Embedded picture description."), DRAFT,
    ]),
    command("editor lyrics", "editor_lyrics", Desktop, "Import, export, set, or transform lyrics in the desktop editor.", "editor lyrics --action import --path song.lrc", &[
        arg("action", Text, "import, export, set, or transform."), PATH, TEXT, OPERATION, OFFSET,
        arg("encoding", Text, "Encoding for file import or export.").default("settings"), FIND, REPLACEMENT, REGEX, LYRIC_CASE_SENSITIVE, LYRIC_MATCH_INDEX, DRAFT,
    ]),
    command("online stage", "online_stage", Desktop, "Stage an online candidate in the existing desktop editor.", "online stage --index 0", &[
        arg("candidate", Candidate, "Candidate ID or object."), ID, INDEX, PROVIDER, PATH_OPTION, DRAFT,
        FIELD_OPTIONS, LYRIC_MODE, LYRIC_CLEANUP, NETWORK_CONCURRENCY, SKIP_INSTRUMENTAL, COMBINE,
    ]),
    command("online compose-stage", "source_merge_stage", Desktop, "Stage fields from the current online composition preview in the desktop editor.", "online compose-stage --field TITLE", &[FIELDS]),
    command("match status", "match_status", Desktop, "Read the current desktop match preview and candidate IDs.", "match status", &[PREVIEW]),
    command("match select", "match_select", Desktop, "Set a match candidate's checkbox in the current desktop preview.", "match select --track S --selected", &[
        PATHS, PATH_OPTION, PREVIEW, TRACK, arg("selected", Boolean, "Check the candidate. Use --no-selected to uncheck it.").default("true"),
    ]),
    command("match candidate", "match_candidate", Desktop, "Choose another candidate for a song in the desktop preview.", "match candidate --track S --candidate C", &[
        PATH, PREVIEW, TRACK, arg("id", Text, "Candidate ID."), INDEX, PROVIDER, arg("candidate", Candidate, "Candidate ID or object."),
    ]),
    command("match stage", "match_stage", Desktop, "Stage a match candidate in the existing desktop editor.", "match stage --track S", &[
        PATH, PREVIEW, TRACK, DRAFT, FIELD_OPTIONS, LYRIC_MODE, LYRIC_CLEANUP, NETWORK_CONCURRENCY, SKIP_INSTRUMENTAL, COMBINE,
    ]),
    command("review open", "review_open", Desktop, "Open the desktop review for a preview track or a file with a supplied candidate.", "review open --path song.wav --input candidate.json", &[
        PATH, PREVIEW, TRACK, arg("candidate", Object, "Supplied candidate with provider, id, and title. Use with path."),
        arg("alternatives", Array, "Optional array of candidate objects or {candidate, score} objects."),
        FIELD_OPTIONS, LYRIC_MODE, LYRIC_CLEANUP, NETWORK_CONCURRENCY, SKIP_INSTRUMENTAL, COMBINE, REVIEW_DRAFT,
    ]),
    command("review status", "review_status", Desktop, "Read the current desktop review, selected rows, and draft.", "review status", &[]),
    command("review source", "review_source", Desktop, "Switch the source used for lyrics comparison.", "review source --candidate C", &[
        INDEX, PROVIDER, ID, arg("candidate", Candidate, "Source candidate ID or object."),
        arg("source", Text, "Source candidate ID, or local."),
        arg("local", Boolean, "Use the local lyrics source."),
    ]),
    command("review select", "review_select", Desktop, "Select timeline rows in the review window.", "review select --lines 3,7", &[INDICES]),
    command("review replace", "review_replace", Desktop, "Replace the selected lyric rows in the review draft.", "review replace --lines 3,7", &[INDICES]),
    command("review edit", "review_edit", Desktop, "Set the text of the current lyrics draft.", "review edit --input lyrics.json", &[TEXT]),
    command("review undo", "review_undo", Desktop, "Undo the last lyrics edit in the review window.", "review undo", &[]),
    command("review stage", "review_stage", Desktop, "Stage reviewed lyrics in the current match preview.", "review stage", &[]),
    command("review close", "review_close", Desktop, "Close the open review window.", "review close", &[REVIEW_DRAFT]),
    command("playback status", "playback_status", Desktop, "Read player state and the currently highlighted lyric index and timestamp when available.", "playback status", &[]),
    command("playback play", "playback_play", Desktop, "Start playback in the desktop review window.", "playback play", &[]),
    command("playback pause", "playback_pause", Desktop, "Pause playback in the desktop review window.", "playback pause", &[]),
    command("playback seek", "playback_seek", Desktop, "Seek to a position in the desktop review player.", "playback seek 30000", &[
        arg("position_ms", Integer, "Position in milliseconds.").positional(),
    ]),
    command("playback volume", "playback_volume", Desktop, "Set the desktop review player's volume.", "playback volume 50", &[
        arg("volume", Number, "Volume from 0 to 100.").positional(),
    ]),
    command("playback follow", "playback_follow", Desktop, "Turn lyric following on or off in the review window.", "playback follow --enabled", &[ENABLED]),
];

pub(super) fn required(operation: &str) -> &'static [&'static str] {
    match operation {
        "rename_preview" | "filename_tags_preview" => &["pattern"],
        "rename_apply" | "tags_apply" | "organize_apply" | "retry_exports" => &["items"],
        "filename_transform_preview" => &["operation"],
        "organize_preview" => &["destination", "pattern"],
        "tags_transform_preview" => &["fields", "operation"],
        "tags_redecode_preview" => &["fields", "to_encoding"],
        "text_redecode" => &["text", "from_encoding", "to_encoding"],
        "search" | "cover_search" => &["query"],
        "undo_batch" | "batch_check" => &["id"],
        "confirm_write" => &["path", "history_id", "source_version"],
        "media_batch_preview" => &["operation"],
        "media_batch_apply" => &["operation", "items"],
        "track_reference" | "write_track_reference" | "resolve_track_reference" => &["path"],
        "fetch_details" => &["provider", "id"],
        "online_preview" => &["candidate"],
        "cover_import" | "lyrics_import" => &["path"],
        "cover_download" => &["url"],
        "cover_export" => &["path", "picture"],
        "cover_resize" => &["picture"],
        "lyrics_transform" => &["text", "operation"],
        "lyrics_timeline" | "review_edit" => &["text"],
        "lyrics_find" => &["text", "find"],
        "lyrics_replace_lines" => &["target", "source", "selected_indices"],
        "lyrics_merge" => &["original"],
        "lyrics_export" => &["path", "text"],
        "settings_save" => &["settings"],
        "migration_import" | "migration_preview" => &["directory"],
        "list_import" | "list_select" => &["paths"],
        "list_sort" => &["key"],
        "editor_cover" | "editor_lyrics" => &["action"],
        "review_select" => &["indices"],
        "playback_seek" => &["position_ms"],
        "playback_volume" => &["volume"],
        "playback_follow" => &["enabled"],
        _ => &[],
    }
}

pub(super) fn conditional_requirements(operation: &str) -> Vec<JsonValue> {
    match operation {
        "tags_redecode_preview" => vec![
            json!({"when":{"original_bytes":false},"required":["from_encoding"]}),
            json!({"when":{"absent":["original_bytes"]},"required":["from_encoding"]}),
        ],
        "online_preview" => vec![
            json!({"when":{"present":["path"]},"required":["source_version"]}),
            json!({"when":{"present":["source_version"]},"required":["path"]}),
        ],
        "write_track_reference" => vec![json!({"any_of":[
            {"required":["provider","id"]},{"equals":{"clear":true}}
        ]})],
        "media_batch_preview" | "media_batch_apply" => {
            vec![json!({"when":{"operation":"lyrics_transform"},"required":["operations"]})]
        }
        "batch_apply" => vec![
            json!({"when":{"resolved_mode":"headless"},"required":["matches"]}),
            json!({"when":{"resolved_mode":"desktop"},"any_of":[
                {"required":["matches"]},
                {"session":"a current match preview; provide preview to pin its ID"}
            ]}),
        ],
        "review_open" => vec![
            json!({"when":{"present":["candidate"]},"forbidden":["preview"],"any_of":[
                {"required":["path"]},{"required":["track"],"description":"Use an absolute audio path for track."}
            ]}),
            json!({"when":{"absent":["candidate"]},"session":"a current match preview; use preview to pin its ID and track or path if ambiguous"}),
        ],
        "review_source" => vec![json!({"any_of":[
            {"required":["candidate"]},{"required":["id"]},{"required":["index"]},
            {"required":["source"]},{"equals":{"local":true}}
        ]})],
        "review_replace" => vec![json!({"any_of":[
            {"required":["indices"]},{"session":"selected lyrics lines"}
        ]})],
        "match_candidate" | "online_stage" => vec![json!({"any_of":[
            {"required":["candidate"]},{"required":["id"]},{"required":["index"]}
        ]})],
        "editor_set" => vec![json!({"any_of":[
            {"required":["updates"]},{"required_flags":["--set"]},{"required_flags":["--untag"]}
        ]})],
        "editor_cover" => vec![
            json!({"when":{"action":"add"},"required":["path"]}),
            json!({"when":{"action":"copy"},"required":["path"]}),
            json!({"when":{"action":"export"},"required":["path"]}),
        ],
        "editor_lyrics" => vec![
            json!({"when":{"action":"import"},"required":["path"]}),
            json!({"when":{"action":"export"},"required":["path"]}),
            json!({"when":{"action":"set"},"required":["text"]}),
            json!({"when":{"action":"transform"},"required":["operation"]}),
            json!({"when":{"action":"transform","operation":"replace"},"required":["find"]}),
        ],
        "lyrics_transform" | "tags_transform_preview" => {
            vec![json!({"when":{"operation":"replace"},"required":["find"]})]
        }
        "task_status" | "task_end" | "task_cancel" => vec![json!({"any_of":[
            {"required":["id"]},{"required_flags":["--task"]}
        ]})],
        _ => Vec::new(),
    }
}

pub(super) fn choices(operation: &str, argument: &str) -> Option<JsonValue> {
    let values = match (operation, argument) {
        ("media_batch_preview" | "media_batch_apply", "operation") => &[
            "lyrics_transform",
            "lyrics_import",
            "lyrics_export",
            "cover_export",
            "cover_resize",
        ][..],
        ("cover_search", "kind") => &["song", "album", "artist"][..],
        (_, "provider" | "providers") => {
            let ids: Vec<_> = music_tag_providers::available_providers()
                .into_iter()
                .map(|provider| provider.id)
                .collect();
            return Some(json!(ids));
        }
        (_, "id3v2_version") => return Some(json!([3, 4])),
        ("review_open" | "review_close", "draft") => &["preserve", "discard"][..],
        (
            "list_all" | "list_clear" | "list_invert" | "list_refresh" | "list_remove"
            | "list_select",
            "draft",
        ) => &["preserve", "save", "discard"][..],
        (_, "draft") => &["preserve", "merge", "save", "discard"][..],
        ("source_merge_preview", "mode") => &["fill_empty", "overwrite"][..],
        ("lyrics_merge", "mode") | (_, "lyric_translation_mode") => &[
            "original",
            "translation",
            "interleave",
            "same_line",
            "translation_first",
            "delayed_translation",
        ][..],
        ("filename_transform_preview", "operation") => &["simplified", "traditional"][..],
        ("tags_transform_preview", "operation") if cfg!(target_os = "linux") => {
            &["replace", "upper", "lower", "title", "trim"][..]
        }
        ("tags_transform_preview", "operation") => &[
            "replace",
            "upper",
            "lower",
            "title",
            "trim",
            "simplified",
            "traditional",
        ][..],
        ("lyrics_transform" | "editor_lyrics", "operation") => &[
            "shift",
            "remove_timestamps",
            "normalize_timestamps",
            "remove_blank_lines",
            "remove_headers",
            "replace",
        ][..],
        ("editor_cover", "action") => &[
            "add", "remove", "select", "resize", "export", "metadata", "copy",
        ][..],
        ("editor_lyrics", "action") => &["import", "export", "set", "transform"][..],
        (
            "cover_resize" | "editor_cover" | "media_batch_preview" | "media_batch_apply",
            "format",
        ) => &["auto", "jpeg", "jpg", "png"][..],
        (_, "mp3_layers") => &["sync", "primary", "remove_legacy"][..],
        (_, "picture_mode") => &["append", "replace_front", "replace_all"][..],
        ("list_sort", "key") | ("list_columns", "columns") | (_, "file_field") => {
            let columns: Vec<JsonValue> =
                serde_json::from_str(include_str!("../../columns.json")).unwrap();
            let mut keys = Vec::new();
            if argument == "file_field" {
                keys.extend([json!("any"), json!("path")]);
            }
            keys.extend(
                columns
                    .iter()
                    .filter(|c| {
                        argument != "file_field" || c["key"] == "name" || c["tag"].is_string()
                    })
                    .map(|c| c["key"].clone()),
            );
            return Some(json!(keys));
        }
        _ => return None,
    };
    Some(json!(values))
}

pub(super) fn input_example(operation: &str) -> Option<JsonValue> {
    let value = match operation {
        "review_open" => json!({
            "path":"song.wav",
            "candidate":{
                "provider":"itunes","id":"123","title":"Song","artists":["Artist"],"album":"Album",
                "lyrics":"[00:01.00]First line"
            }
        }),
        "rename_apply" | "organize_apply" => json!({"items":[{
            "from":"old.flac","to":"new.flac","include_sidecars":true,
            "sidecars":[],"source_version":"<from preview>","destination_root":if operation=="organize_apply"{Some("<from preview>")}else{None},"plan_id":"<from preview>"}]}),
        "tags_apply" => {
            json!({"items":[{"path":"song.flac","source_version":"<from preview>","updates":{"TITLE":["Song"]}}]})
        }
        "settings_save" => json!({"settings":{"backup_enabled":true}}),
        "lyrics_transform" => {
            json!({"text":"[00:05.00]First line","operation":"shift","offset_ms":1000})
        }
        _ => return None,
    };
    Some(value)
}

pub(super) fn result(operation: &str) -> JsonValue {
    let fields: &[&str] = match operation {
        "info" => &[
            "name",
            "version",
            "abi_version",
            "data_directory",
            "engine",
            "supported_extensions",
            "unsupported_extensions",
            "providers",
            "pending_moves",
            "pending_writes",
            "product",
        ],
        "scan" => &[
            "files",
            "errors",
            "filtered_video",
            "filtered_duration",
            "filtered_extension",
            "filtered_query",
            "use_preferences",
            "cancelled",
            "totals",
        ],
        "list_import" => &[
            "files",
            "errors",
            "filtered_video",
            "filtered_duration",
            "filtered_extension",
            "cancelled",
        ],
        "read" => {
            return json!({"data_type":"object","fields":["path","tags","pictures","format","duration_ms","capabilities","edit_revision"],"optional_fields":["source_version","tag_layers"]});
        }
        "undo" => &["path", "tags", "pictures", "format", "duration_ms"],
        "save_preview" => &["items", "cancelled", "preview_id"],
        "migration_import" | "migration_preview" => &[
            "preview",
            "preview_id",
            "configuration",
            "history",
            "history_rows",
            "migration_status",
            "settings_imported",
            "history_imported",
            "decisions",
            "changes",
            "warnings",
        ],
        "save"
        | "retry_exports"
        | "rename_apply"
        | "tags_apply"
        | "organize_apply"
        | "batch_apply"
        | "recycle"
        | "editor_save"
        | "undo_batch"
        | "media_batch_apply"
        | "write_track_reference" => {
            return json!({
                "data_type":"object", "fields":["succeeded","failed","uncertain","cancelled","summary"],
                "optional_fields":["operation_id","undo_available","unreported","skipped","remaining","retryable","unvisited","reference","requested_reference","interrupted","not_started","unchanged"],
                "alternatives":if operation=="editor_save"{json!([{"unchanged":true},{"cancelled":true}])}else{json!([])},
                "summary_fields":["total","succeeded","written","unchanged","duplicate","partial","failed","uncertain","skipped","interrupted","not_started","unreported"]
            });
        }
        "history" => {
            return json!({"data_type":"array","item_fields":["id","path","created_at","tags","tag_changes","can_undo","operation_state","backup_status","backup","has_backup"]});
        }
        "pending_moves" => {
            return json!({"data_type":"array","one_of_item_fields":[["journal","kind","phase","files"],["journal","error"],["kind","phase","history_id","path","backup"]]});
        }
        "batch_operations" => &["operations", "has_more", "next_offset", "offset", "limit"],
        "batch_check" => &[
            "operation_id",
            "items",
            "verified",
            "restored",
            "blocked",
            "unvisited",
            "cancelled",
        ],
        "batch_cleanup" => &["eligible", "removed", "operation_ids", "applied"],
        "confirm_write" => &["path", "history_id", "status", "file_modified"],
        "media_batch_preview" => &["items", "failed", "cancelled"],
        "rename_preview" | "organize_preview" | "filename_transform_preview" => {
            return json!({"data_type":"array","item_fields":["from","to"],"optional_item_fields":["source_version","sidecars","include_sidecars","destination_root","plan_id","undo_supported","error"]});
        }
        "filename_tags_preview" | "tags_transform_preview" | "tags_redecode_preview" => {
            return json!({"data_type":"array","item_fields":["path","updates"],"optional_item_fields":["source_version","before","error","skipped_fields","tag_source"]});
        }
        "search" => &["results", "errors"],
        "cover_search" => &["results", "errors", "search_modes"],
        "track_reference" => {
            return json!({"data_type":"object","fields":["path","reference","source_version"],"optional_fields":["reference_error","invalid_values"]});
        }
        "resolve_track_reference" => &["path", "reference", "track"],
        "fetch_details" => &["provider", "id", "title", "artists", "album"],
        "source_merge_preview" => &[
            "updates",
            "field_sources",
            "selected",
            "candidates",
            "warnings",
            "cancelled",
        ],
        "online_preview" => {
            return json!({"data_type":"object","fields":["updates","field_sources","pictures","exports","warnings","cancelled"],"optional_fields":["review_id"]});
        }
        "online_stage" | "source_merge_stage" | "match_stage" | "review_stage" => {
            &["staged", "written"]
        }
        "batch_match" => {
            return json!({"data_type":"object","fields":["matches","errors","cancelled"],"desktop_fields":["preview"]});
        }
        "match_status" | "match_select" | "match_candidate" => &["preview", "matches", "status"],
        "cover_import" | "cover_download" | "cover_resize" => {
            &["mime_type", "picture_type", "description", "data"]
        }
        "cover_export" | "lyrics_export" => &["path"],
        "lyrics_import" => &[
            "text",
            "encoding",
            "confidence",
            "requires_confirmation",
            "warnings",
            "candidates",
            "suspicious_lines",
        ],
        "lyrics_transform" | "lyrics_merge" | "text_redecode" => &["text"],
        "lyrics_timeline" => &["lines", "synchronized", "warnings"],
        "lyrics_find" => &["matches", "truncated", "start_index", "next_index", "total"],
        "lyrics_replace_lines" => &["text", "replaced_count", "warnings"],
        "text_encodings" => &["encodings", "presets"],
        "check_update" => &["available", "status", "current_version", "message"],
        "settings_get" | "settings_save" => &[
            "language",
            "theme",
            "backup_enabled",
            "history_limit",
            "providers",
            "lastfm_key_configured",
            "online_search_limit",
            "online_provider_search_limits",
            "source_field_priority",
            "mp3_layers",
            "id3v2_version",
            "recursive",
            "online_application_options",
            "auto_match_options",
        ],
        "desktop_instances" => &["instances"],
        "window_status" | "window_show" | "window_hide" => &[
            "visible",
            "tray",
            "review_open",
            "language",
            "status",
            "error",
            "is_busy",
            "is_dirty",
            "visible_files",
            "filter",
            "selected",
            "total",
        ],
        "window_folder" => &["directory"],
        "window_locate" => &["path"],
        "window_details" => &["operations", "recovery"],
        "task_begin" | "task_status" | "task_end" | "task_cancel" => &["task_id", "state"],
        "list_sort" | "list_columns" => &["available", "columns", "widths", "key", "descending"],
        "list_selected" => &["files", "selected"],
        "list_get" | "list_select" | "list_all" | "list_clear" | "list_invert" | "list_refresh"
        | "list_remove" | "list_filter" => &[
            "files",
            "selected",
            "total",
            "filter",
            "filter_field",
            "selection_summary",
            "list_summary",
            "sort_key",
            "sort_descending",
        ],
        "editor_history" => {
            return json!({"data_type":"object","one_of_fields":[["history"],["paths","dirty","fields","pictures","pending_exports"]]});
        }
        "editor_get" | "editor_set" | "editor_discard" | "editor_cover" | "editor_lyrics" => &[
            "paths",
            "dirty",
            "fields",
            "pictures",
            "pending_exports",
            "pictures_edited",
            "picture_mode",
            "fill_empty_cover",
            "save_progress",
            "edit_revisions",
            "preserved_selections",
        ],
        "review_open" => &[
            "preview",
            "track",
            "path",
            "candidate",
            "current_lyrics",
            "lines",
            "sources",
            "selected_indices",
            "comparison_rows_created",
            "dirty",
        ],
        "review_status" | "review_source" | "review_select" | "review_replace" | "review_edit"
        | "review_undo" => &[
            "path",
            "candidate",
            "current_lyrics",
            "lines",
            "sources",
            "selected_indices",
            "comparison_rows_created",
            "dirty",
        ],
        "review_close" => &["path", "closed", "preserved", "written"],
        "playback_status" | "playback_play" | "playback_pause" | "playback_seek"
        | "playback_volume" | "playback_follow" => {
            return json!({"data_type":"object",
                "fields":["path","state","position_ms","duration_ms","can_seek","volume","follow"],
                "optional_fields":["active_line_index","active_line_time_ms"]});
        }
        _ => &[],
    };
    json!({"data_type":"object","fields":fields})
}
