# Session import call-layer regression

This console harness links the production `MainViewModel`, `BatchToolsViewModel`,
`SourceComposition`, `LocalizedStatusViewModel`, `PendingRecoveryViewModel`, and
`Models` sources. It directly calls their real initialize/import/select/refresh/
remove/organize methods. It does **not** duplicate the import implementation.

The only doubles are the native transport, bitmap/stream rendering, localization,
and UI-dispatcher progress hookup. The recording transport snapshots the actual
serialized scan arguments, returns in-memory audio metadata, and fails on unknown
commands. No WinUI window or native DLL is loaded. No audio file or user settings
are opened or written. Fixture directories are unique, empty trees under Windows
TEMP and are removed after each case.

Music sources and directory management have been removed. The library is now
session-only: startup opens an empty list even if old settings contain workspaces;
import scans only explicitly provided paths; refresh rereads exact current files.
Refresh never resubscribes imported folders or discovers new siblings. Removing a
row does not delete its file or leave a permanent exclusion. Explicit import can
add the file again. Organizing updates session paths only.

Run from PowerShell on Windows with .NET SDK 10:

```powershell
./scripts/test-import-regression.ps1
```

The harness reuses the existing CommunityToolkit.Mvvm 8.4.0 dependency, locks its
package version, and needs no test framework package. If the application's local
package cache exists, restore uses that cache as an offline package source.

The 12 session cases cover empty startup despite raw legacy source settings, exact
single-file requests, dirty title/lyrics/artwork and selection retention, guarded
list updates, case/extended-path deduplication, explicit folder imports and mixed
recursion, cancellation and partial-result merging, exact-file refresh including
missing files, remove/refresh/explicit reimport, and organize results. Settings
writes must omit `workspaces` and `excluded_paths`, preserving unrelated settings.

Online application cases also compile the shared `OnlineApplicationOptions` model.
They cover independent search/match settings, all six lyric modes, concurrency
limits, disabled fields, tag/file/both modes, mixed-selection fill-empty guards,
manual edit overrides, queued sidecar exports, successful/failed/cancelled/partial
saves, stale preview selection, and actual match/preview/save request arguments.
These verify the calling contract; the transport does not simulate native tag or
sidecar writing, which has separate core tests.

The harness now runs 50 cases. Ten confirmed-fix regressions exercise failed,
invalidated and late rename/tag previews; selection and parameter changes;
successful applications; organize destination/sidecar policy; source-composition
fill-empty guards through Save; explicit manual overrides; and following
tag-and-file lyric/artwork exports. They compile the production
`ToolPreviewValidity` source alongside the view models.

The old `-VerifyLegacyFailure` switch has been removed: its mutation point belonged
to the deleted directory-management implementation. `-NoRestore` skips package
restore after the first successful run.

This is a deterministic call-layer regression. It does not claim native audio
roundtrip, WinUI rendering, or real filesystem cancellation coverage; those belong
to separate native/integration checks.
