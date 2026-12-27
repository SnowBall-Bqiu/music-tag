#ifndef MUSIC_TAG_NATIVE_H
#define MUSIC_TAG_NATIVE_H

#include <stddef.h>
#include <stdint.h>

#ifdef _WIN32
#include <wchar.h>
typedef wchar_t mt_path_char;
#ifdef MUSIC_TAG_NATIVE_EXPORTS
#define MT_API __declspec(dllexport)
#else
#define MT_API __declspec(dllimport)
#endif
#else
typedef char mt_path_char;
#define MT_API __attribute__((visibility("default")))
#endif

#ifdef __cplusplus
extern "C" {
#endif

/* ABI 1. Strings use UTF-8 except paths on Windows (UTF-16). Getter results are
 * borrowed until the handle is mutated or closed; copy them before that.
 * Each handle must be used by only one thread at a time. Errors are local to
 * the calling thread. No allocation is transferred across this C boundary. */
typedef struct mt_file mt_file;
typedef struct mt_audio_info {
  uint64_t duration_ms;
  uint32_t bitrate_kbps;
  uint32_t sample_rate;
  uint32_t channels;
  uint32_t bits_per_sample;
} mt_audio_info;

MT_API uint32_t mt_abi_version(void);
MT_API const char *mt_last_error(void);
MT_API mt_file *mt_open(const mt_path_char *path);
/* Lightweight list/scan view: avoids copying embedded picture byte buffers.
 * mt_has_pictures reports presence; mt_picture_count is unavailable (zero) for
 * summary handles. Mutation functions must not be used on a summary handle. */
MT_API mt_file *mt_open_summary(const mt_path_char *path);
MT_API int mt_has_pictures(const mt_file *file);
/* 1: MP4/M4A contains a video handler; 0: no video; -1: undetermined. */
MT_API int mt_has_video(const mt_file *file);
MT_API void mt_close(mt_file *file);
MT_API int mt_get_audio_info(const mt_file *file, mt_audio_info *info);
MT_API const char *mt_format(const mt_file *file);
/* Optional ABI 1 getters for tag families present on disk. */
MT_API size_t mt_tag_format_count(const mt_file *file);
MT_API const char *mt_tag_format(const mt_file *file, size_t index);
/* Select exported read-only text values. 0 = preferred, 1 = ID3v2, 2 = APE,
   3 = ID3v1. Invalidates prior property string pointers for this handle only. */
MT_API int mt_select_property_layer(mt_file *file, uint32_t layer);
MT_API size_t mt_property_count(const mt_file *file);
MT_API const char *mt_property_key(const mt_file *file, size_t index);
MT_API size_t mt_property_value_count(const mt_file *file, size_t index);
MT_API const char *mt_property_value(const mt_file *file, size_t index, size_t value_index);
MT_API size_t mt_picture_count(const mt_file *file);
MT_API const char *mt_picture_mime(const mt_file *file, size_t index);
MT_API const char *mt_picture_description(const mt_file *file, size_t index);
MT_API uint32_t mt_picture_type(const mt_file *file, size_t index);
MT_API const uint8_t *mt_picture_data(const mt_file *file, size_t index, size_t *size);

/* Mutations stage changes in memory. They do not save the file. An empty
 * value array deletes a property. clear removes properties, unsupported
 * properties and complex metadata exposed by TagLib. */
MT_API int mt_clear(mt_file *file);
MT_API int mt_set_property(mt_file *file, const char *key,
                           const char *const *values, size_t count);
MT_API int mt_clear_pictures(mt_file *file);
MT_API int mt_add_picture(mt_file *file, const char *mime, uint32_t picture_type,
                          const char *description, const uint8_t *data, size_t size);
/* id3v2_version must be 3 or 4. Save modifies the path opened by mt_open.
 * The application should copy to a sibling temporary file and replace the
 * original after verifying the result when transactional saving is required. */
/* MPEG field edits: 0 sync representable existing values, 1 primary only,
 * 2 remove old layers. Full clear always removes all recognized layers. */
MT_API int mt_set_layer_policy(mt_file *file, uint32_t mode);
MT_API int mt_save(mt_file *file, uint32_t id3v2_version);

#ifdef __cplusplus
}
#endif
#endif
