# Music Tag native audio bridge

This shared library wraps the official TagLib 2.x C++ API behind the versioned C ABI in
`include/music_tag_native.h`. It does not load or reuse the old application's
`MusicTag.dll`, `MediaInfo.dll` or SQLite library. The supported baseline is
TagLib 2.3.2, built with its default format modules (APE, ASF, DSF, DSDIFF, MP4,
and so on).

The bridge also recognizes TAK streams and uses TagLib to read, write and
clear their APEv2 metadata without modifying the encoded audio. Files with a
bad signature, invalid stream information or a truncated indexed last frame
are rejected. The tests exercise a bundled synthetic TAK sample on both
platforms. The reference encoder is needed only to regenerate that sample.

Build TagLib as a static library and install it into a prefix first.

## Windows x64

Use a Visual Studio developer shell.

```powershell
cmake -S native/taglib-bridge -B .build/native -A x64 `
  -DTAGLIB_ROOT="$PWD/.build/deps/taglib"
cmake --build .build/native --config Release
```

Use the same architecture and MSVC runtime for the application, bridge and
TagLib. If the TagLib installation enables zlib, its CMake package must also be
available while configuring the bridge. The imported `TagLib::tag` target
propagates this dependency. Enable zlib to decode compressed ID3 frames.

Deploy `.build/native/Release/music_tag_native.dll` beside the executable, or
set `MUSIC_TAG_NATIVE_PATH` to its absolute file path. Run the native integration
tests from the repository root.

```powershell
$env:MUSIC_TAG_NATIVE_PATH = "$PWD/.build/native/Release/music_tag_native.dll"
$env:MUSIC_TAG_TAGLIB_FIXTURES = "$PWD/.build/deps/taglib-2.3.2/tests/data"
cargo test -p music-tag-taglib --test native_roundtrip -- --ignored
```

## Linux x86-64

Build static TagLib and zlib with `-DCMAKE_POSITION_INDEPENDENT_CODE=ON`.
Set `TAGLIB_ROOT` and `ZLIB_ROOT` to their installation prefixes and
`TAGLIB_SOURCE` to the extracted TagLib source directory.

```sh
cmake -S native/taglib-bridge -B .build/native-linux -DCMAKE_BUILD_TYPE=Release \
  -DTAGLIB_ROOT="$TAGLIB_ROOT" -DZLIB_ROOT="$ZLIB_ROOT" -DZLIB_USE_STATIC_LIBS=ON
cmake --build .build/native-linux
export MUSIC_TAG_NATIVE_PATH="$PWD/.build/native-linux/libmusic_tag_native.so"
export MUSIC_TAG_TAGLIB_FIXTURES="$TAGLIB_SOURCE/tests/data"
cargo test -p music-tag-taglib --test native_roundtrip -- --ignored
```

Deploy `libmusic_tag_native.so` beside the executable. The runtime loader uses
that location by default on both platforms. For a custom installation, set
`MUSIC_TAG_NATIVE_PATH` to the absolute path of the shared library or its
directory. Missing native binaries produce a `Result::Err` on reading or writing
audio. Compiling the Rust crate does not require the binaries.

## Test coverage and ABI

The tests generate their own short PCM WAV files and copy upstream audio
fixtures into temporary directories. To run just the generated WAV cases when
upstream fixtures are unavailable, append `--skip official_taglib_formats_roundtrip`
after `--ignored`. The tests cover Unicode paths and values, multiple artist values and
pictures, picture type/description/data, unknown ID3 `PRIV` frame retention,
unrelated RIFF chunk retention, exact PCM byte retention, property deletion,
explicit cover removal, clearing and ID3v2.3/2.4 selection.

Strings crossing the bridge are UTF-8 except Windows paths, which are UTF-16.
All buffers remain owned by the opaque handle, and Rust copies getter results
before dropping it. C++ exceptions are caught at the ABI boundary; error text
is thread-local. Audio bitrate is in kb/s, duration in milliseconds, sample rate
in Hz, and unknown/nonapplicable sample depth is zero.

The optional ABI 1 tag family getters report formats present on disk. The Rust
crate can also return raw bytes for supported MP3 ID3v1, ID3v2.3 and ID3v2.4
text fields so applications can recover text discarded by normal decoding.

Ordinary writes start with TagLib's complete property map and replace only the
supplied keys. Omitting pictures preserves existing embedded artwork. TagLib
keeps metadata it does not map to portable properties unless the caller asks to
clear it. `clear` clears portable, unsupported and complex metadata exposed by
TagLib; it does not remove every possible application-specific container chunk.
Container capabilities still apply: MP4 cover art, for example, does not carry
the ID3 picture type/description fields, so reading those returns defaults.

The bridge directly saves the path supplied to it. The application must provide
its transaction policy. Copy to a sibling temporary path with the original
audio extension, edit that copy, verify it, and replace the original only after
success. This bridge alone does not guarantee crash recovery or bit-for-bit
preservation of all unsupported tag structures across format conversion.

Official API references used by this implementation:

- [FileRef portable and complex property API](https://github.com/taglib/taglib/blob/v2.3.2/taglib/fileref.h)
- [MPEG save options](https://github.com/taglib/taglib/blob/v2.3.2/taglib/mpeg/mpegfile.h)
- [WAV save options](https://github.com/taglib/taglib/blob/v2.3.2/taglib/riff/wav/wavfile.h)
- [Picture type API](https://github.com/taglib/taglib/blob/v2.3.2/taglib/mpeg/id3v2/frames/attachedpictureframe.h)

TagLib is third-party software under LGPL-2.1 / MPL-1.1 dual licensing; retain
its notices and meet the chosen license's distribution requirements.
