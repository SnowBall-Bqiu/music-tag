#include "music_tag_native.h"
#include "takfile.h"
#include "mpeg_edits.h"
#include "asf_edits.h"

#include <fileref.h>
#include <tfile.h>
#include <tpropertymap.h>
#include <tvariant.h>
#include <attachedpictureframe.h>
#include <id3v2tag.h>
#include <id3v1tag.h>
#include <id3v2header.h>
#include <mpegfile.h>
#include <flacfile.h>
#include <apefile.h>
#include <apetag.h>
#include <mpcfile.h>
#include <wavpackfile.h>
#include <trueaudiofile.h>
#include <wavfile.h>
#include <aifffile.h>
#include <dsffile.h>
#include <dsdifffile.h>
#include <flacproperties.h>
#include <wavproperties.h>
#include <aiffproperties.h>
#include <apeproperties.h>
#include <wavpackproperties.h>
#include <mp4properties.h>
#include <mp4file.h>
#include <asfproperties.h>
#include <asftag.h>
#include <xiphcomment.h>
#include <trueaudioproperties.h>
#include <dsfproperties.h>
#include <dsdiffproperties.h>

#include <algorithm>
#include <exception>
#include <filesystem>
#include <limits>
#include <memory>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace {
thread_local std::string last_error;

struct Picture {
  std::string mime;
  uint32_t type = 0;
  std::string description;
  std::vector<uint8_t> data;
};
using Property = std::pair<std::string, std::vector<std::string>>;

std::string utf8(const TagLib::String &text) { return text.to8Bit(true); }
const char *image_type(const TagLib::ByteVector &bytes) {
  if(bytes.startsWith(TagLib::ByteVector("\x89PNG\r\n\x1a\n", 8))) return "image/png";
  if(bytes.startsWith(TagLib::ByteVector("\xff\xd8\xff", 3))) return "image/jpeg";
  if(bytes.startsWith("GIF87a") || bytes.startsWith("GIF89a")) return "image/gif";
  if(bytes.startsWith("RIFF") && bytes.containsAt("WEBP", 8)) return "image/webp";
  if(bytes.startsWith("BM")) return "image/bmp";
  return "";
}
TagLib::String text(const char *value) {
  if(!value) throw std::invalid_argument("Null UTF-8 string");
  return TagLib::String(value, TagLib::String::UTF8);
}
uint32_t positive(int value) { return value > 0 ? static_cast<uint32_t>(value) : 0; }

template<class F> int guarded(F &&fn) noexcept {
  try {
    last_error.clear();
    fn();
    return 1;
  }
  catch(const std::exception &error) { last_error = error.what(); }
  catch(...) { last_error = "Unexpected native TagLib error"; }
  return 0;
}

uint32_t sample_bits(const TagLib::AudioProperties *audio) {
#define MT_SAMPLE_BITS(T) if(const auto *p = dynamic_cast<const T *>(audio)) return positive(p->bitsPerSample())
  MT_SAMPLE_BITS(TagLib::FLAC::Properties);
  MT_SAMPLE_BITS(TagLib::RIFF::WAV::Properties);
  MT_SAMPLE_BITS(TagLib::RIFF::AIFF::Properties);
  MT_SAMPLE_BITS(TagLib::APE::Properties);
  MT_SAMPLE_BITS(TagLib::WavPack::Properties);
  MT_SAMPLE_BITS(TagLib::MP4::Properties);
  MT_SAMPLE_BITS(TagLib::ASF::Properties);
  MT_SAMPLE_BITS(TagLib::TrueAudio::Properties);
  MT_SAMPLE_BITS(TagLib::DSF::Properties);
  MT_SAMPLE_BITS(TagLib::DSDIFF::Properties);
  MT_SAMPLE_BITS(riffden::TakProperties);
#undef MT_SAMPLE_BITS
  return 0; // Unknown or not meaningful for this lossy codec.
}

// Only the moov/trak/mdia/hdlr path matters. Read small box headers and skip
// media payloads, with explicit size/count bounds. TagLib's mp4atom header is
// private API and its File parameter depends on header inclusion order.
struct VideoScan {
  TagLib::File *file;
  unsigned int boxes = 0;
  bool movie = false;
  bool video = false;

  bool inspect(TagLib::offset_t start, TagLib::offset_t end, unsigned int depth) {
    static constexpr const char *path[] = {"moov", "trak", "mdia", "hdlr"};
    bool found = false;
    while(start < end) {
      if(end - start < 8 || ++boxes > 50000) return false;
      file->seek(start);
      const auto header = file->readBlock(static_cast<unsigned int>(std::min<TagLib::offset_t>(16, end - start)));
      if(header.size() < 8) return false;
      uint64_t size = header.mid(0, 4).toUInt();
      unsigned int header_size = 8;
      if(size == 1) {
        if(header.size() < 16) return false;
        size = 0;
        for(unsigned int i = 8; i < 16; ++i)
          size = (size << 8) | static_cast<unsigned char>(header[i]);
        header_size = 16;
      }
      else if(size == 0) size = static_cast<uint64_t>(end - start);
      if(size < header_size || size > static_cast<uint64_t>(end - start)) return false;
      const auto box_end = start + static_cast<TagLib::offset_t>(size);
      if(header.containsAt(path[depth], 4)) {
        found = true;
        if(depth == 0) movie = true;
        if(depth < 3) {
          if(!inspect(start + header_size, box_end, depth + 1)) return false;
          if(video) return true;
        }
        else {
          if(size - header_size < 12) return false;
          file->seek(start + header_size);
          const auto handler = file->readBlock(12);
          if(handler.size() != 12) return false;
          if(handler.containsAt("vide", 8)) { video = true; return true; }
        }
      }
      start = box_end;
    }
    // An absent handler/media box cannot prove that a track has no video.
    return depth == 0 || found;
  }
};

int video_tracks(TagLib::File *file) {
  if(!dynamic_cast<TagLib::MP4::File *>(file)) return 0;
  const auto position = file->tell();
  const auto length = file->length();
  VideoScan scan{file};
  const bool valid = length > 0 && scan.inspect(0, length, 0);
  file->seek(position);
  return scan.video ? 1 : valid && scan.movie ? 0 : -1;
}

std::string extension(const mt_path_char *path) {
  auto ext = std::filesystem::path(path).extension().u8string();
  if(!ext.empty() && ext.front() == '.') ext.erase(ext.begin());
  std::transform(ext.begin(), ext.end(), ext.begin(), [](unsigned char c) {
    return c >= 'a' && c <= 'z' ? static_cast<char>(c - 'a' + 'A') : static_cast<char>(c);
  });
  return ext;
}

TagLib::FileRef open_file(const mt_path_char *path, bool summary) {
  if(extension(path) == "TAK") return TagLib::FileRef(new riffden::TakFile(path));
  return TagLib::FileRef(path, true, summary ? TagLib::AudioProperties::Average
                                             : TagLib::AudioProperties::Accurate);
}

std::vector<std::string> tag_formats(TagLib::File *file) {
  std::vector<std::string> formats;
  auto id3v2 = [&](const TagLib::ID3v2::Tag *tag) {
    if(tag) formats.emplace_back("ID3v2." + std::to_string(tag->header()->majorVersion()));
  };
  auto has = [&](bool present, const char *family) {
    if(present) formats.emplace_back(family);
  };
  if(auto *mpeg = dynamic_cast<TagLib::MPEG::File *>(file)) {
    if(mpeg->hasID3v2Tag()) id3v2(mpeg->ID3v2Tag());
    has(mpeg->hasID3v1Tag(), "ID3v1");
    has(mpeg->hasAPETag(), "APEv2");
  }
  else if(auto *flac = dynamic_cast<TagLib::FLAC::File *>(file)) {
    has(flac->hasXiphComment(), "Vorbis Comment");
    if(flac->hasID3v2Tag()) id3v2(flac->ID3v2Tag());
    has(flac->hasID3v1Tag(), "ID3v1");
  }
  else if(const auto *wav = dynamic_cast<const TagLib::RIFF::WAV::File *>(file)) {
    if(wav->hasID3v2Tag()) id3v2(wav->ID3v2Tag());
    has(wav->hasInfoTag(), "RIFF INFO");
  }
  else if(const auto *aiff = dynamic_cast<const TagLib::RIFF::AIFF::File *>(file)) {
    if(aiff->hasID3v2Tag()) id3v2(aiff->tag());
  }
  else if(const auto *dff = dynamic_cast<const TagLib::DSDIFF::File *>(file)) {
    if(dff->hasID3v2Tag()) id3v2(dff->ID3v2Tag());
    has(dff->hasDIINTag(), "DSDIFF DIIN");
  }
  else if(auto *tta = dynamic_cast<TagLib::TrueAudio::File *>(file)) {
    if(tta->hasID3v2Tag()) id3v2(tta->ID3v2Tag());
    has(tta->hasID3v1Tag(), "ID3v1");
  }
  else if(const auto *ape = dynamic_cast<const TagLib::APE::File *>(file)) {
    has(ape->hasAPETag(), "APEv2");
    has(ape->hasID3v1Tag(), "ID3v1");
  }
  else if(const auto *wv = dynamic_cast<const TagLib::WavPack::File *>(file)) {
    has(wv->hasAPETag(), "APEv2");
    has(wv->hasID3v1Tag(), "ID3v1");
  }
  else if(const auto *mpc = dynamic_cast<const TagLib::MPC::File *>(file)) {
    has(mpc->hasAPETag(), "APEv2");
    has(mpc->hasID3v1Tag(), "ID3v1");
  }
  else if(const auto *tak = dynamic_cast<const riffden::TakFile *>(file)) {
    has(tak->hasApeTag(), "APEv2");
    has(tak->hasLegacyTag(), "ID3v1");
  }
  else if(const auto *mp4 = dynamic_cast<const TagLib::MP4::File *>(file)) {
    has(mp4->hasMP4Tag(), "MP4");
  }
  else if(const auto *tag = file->tag(); tag && !tag->isEmpty()) {
    if(const auto *id3 = dynamic_cast<const TagLib::ID3v2::Tag *>(tag)) id3v2(id3);
    else if(dynamic_cast<const TagLib::Ogg::XiphComment *>(tag)) has(true, "Vorbis Comment");
    else if(dynamic_cast<const TagLib::ASF::Tag *>(tag)) has(true, "ASF");
  }
  return formats;
}
}

struct mt_file {
  TagLib::FileRef ref;
  TagLib::PropertyMap properties;
  TagLib::StringList changed;
  riffden::LayerPolicy layers = riffden::LayerPolicy::SyncExisting;
  std::vector<Property> exported;
  std::vector<Picture> pictures;
  mt_audio_info info{};
  std::string format;
  std::vector<std::string> tag_families;
  bool properties_dirty = false;
  bool pictures_dirty = false;
  bool clear_requested = false;
  bool summary_only = false;
  bool has_pictures = false;
  int has_video = 0;

  void exportProperties(const TagLib::PropertyMap &map) {
    exported.clear();
    for(const auto &[key, values] : map) {
      Property item{utf8(key), {}};
      for(const auto &value : values) item.second.push_back(utf8(value));
      exported.push_back(std::move(item));
    }
  }

  explicit mt_file(const mt_path_char *path, bool summary = false) :
    ref(open_file(path, summary)),
    summary_only(summary) {
    if(ref.isNull() || !ref.file() || !ref.file()->isValid())
      throw std::runtime_error("TagLib could not open this audio file or its format is unsupported");
    // The RIFF constructors can report isValid() for a file whose extension
    // matches but which contains no RIFF header. Reject that before any edit.
    if(dynamic_cast<TagLib::RIFF::WAV::File *>(ref.file()) ||
       dynamic_cast<TagLib::RIFF::AIFF::File *>(ref.file())) {
      ref.file()->seek(0);
      const auto header = ref.file()->readBlock(12);
      const bool wave = header.size() == 12 && header.mid(8, 4) == "WAVE" &&
        (header.startsWith("RIFF") || header.startsWith("RF64") || header.startsWith("BW64"));
      const bool aiff = header.size() == 12 && header.startsWith("FORM") &&
        (header.mid(8, 4) == "AIFF" || header.mid(8, 4) == "AIFC");
      if(!wave && !aiff) throw std::runtime_error("Invalid RIFF/WAV/AIFF audio container header");
    }
    properties = ref.properties();
    if(auto *asf = dynamic_cast<TagLib::ASF::File *>(ref.file()))
      riffden::readAsfExtensions(*asf->tag(), properties);
    tag_families = tag_formats(ref.file());
    has_video = video_tracks(ref.file());
    exportProperties(properties);
    has_pictures = ref.complexPropertyKeys().contains("PICTURE");
    if(!summary) for(const auto &value : ref.complexProperties("PICTURE")) {
      Picture picture;
      picture.mime = utf8(value.value("mimeType").toString());
      picture.description = utf8(value.value("description").toString());
      picture.type = static_cast<uint32_t>(TagLib::ID3v2::AttachedPictureFrame::typeFromString(
        value.value("pictureType").toString()));
      const auto bytes = value.value("data").toByteVector();
      if(const auto *actual = image_type(bytes); *actual) picture.mime = actual;
      if(!bytes.isEmpty()) {
        const auto *begin = reinterpret_cast<const uint8_t *>(bytes.data());
        picture.data.assign(begin, begin + bytes.size());
      }
      pictures.push_back(std::move(picture));
    }
    if(const auto *audio = ref.audioProperties()) {
      info.duration_ms = positive(audio->lengthInMilliseconds());
      info.bitrate_kbps = positive(audio->bitrate());
      info.sample_rate = positive(audio->sampleRate());
      info.channels = positive(audio->channels());
      info.bits_per_sample = sample_bits(audio);
    }
    format = extension(path);
  }
};

namespace {
mt_file &checked(mt_file *file) {
  if(!file) throw std::invalid_argument("Null audio handle");
  if(file->summary_only) throw std::invalid_argument("Cannot edit a summary audio handle");
  return *file;
}
const Picture *picture_at(const mt_file *file, size_t index) noexcept {
  return file && index < file->pictures.size() ? &file->pictures[index] : nullptr;
}

void save(mt_file &file, uint32_t version) {
  if(version != 3 && version != 4) throw std::invalid_argument("ID3v2 version must be 3 or 4");
  if(file.ref.file()->readOnly()) throw std::runtime_error("Audio file is read-only or cannot be opened for writing");
  if(file.clear_requested) {
    if(auto *tak = dynamic_cast<riffden::TakFile *>(file.ref.file())) tak->clearLegacyTag();
    file.ref.removeUnsupportedProperties(file.ref.properties().unsupportedData());
    for(const auto &key : file.ref.complexPropertyKeys()) {
      if(!file.ref.setComplexProperties(key, {}))
        throw std::runtime_error("TagLib could not clear complex metadata: " + utf8(key));
    }
    // MPEG's portable map represents only the preferred tag. Remove a hidden
    // APEv2 tag too, otherwise a later reader can resurrect cleared metadata.
    if(auto *mpeg = dynamic_cast<TagLib::MPEG::File *>(file.ref.file())) {
      if(auto *ape = mpeg->APETag()) {
        ape->removeUnsupportedProperties(ape->properties().unsupportedData());
        ape->setProperties(TagLib::PropertyMap());
      }
    }
    // FLAC's property map writes Vorbis comments only, and DSDIFF's writes
    // ID3v2 only. Clear their otherwise hidden legacy metadata as well.
    if(auto *flac = dynamic_cast<TagLib::FLAC::File *>(file.ref.file()))
      flac->strip(TagLib::FLAC::File::ID3v1 | TagLib::FLAC::File::ID3v2);
    if(auto *dff = dynamic_cast<TagLib::DSDIFF::File *>(file.ref.file()))
      dff->strip(TagLib::DSDIFF::File::DIIN);
  }
  if(file.properties_dirty && !dynamic_cast<TagLib::MPEG::File *>(file.ref.file())) {
    auto *asf = dynamic_cast<TagLib::ASF::File *>(file.ref.file());
    const auto unsupported = asf ? riffden::writeAsfProperties(*asf->tag(), file.properties)
                                 : file.ref.setProperties(file.properties);
    if(!unsupported.isEmpty())
      throw std::runtime_error("TagLib rejected metadata values: " + utf8(unsupported.toString()));
  }
  if(file.pictures_dirty) {
    if(auto *mpeg = dynamic_cast<TagLib::MPEG::File *>(file.ref.file())) {
      // A cover-only edit must also work when an MP3 originally has no tags.
      mpeg->ID3v2Tag(true);
    }
    TagLib::List<TagLib::VariantMap> pictures;
    for(const auto &picture : file.pictures) {
      TagLib::VariantMap value;
      value.insert("mimeType", text(picture.mime.c_str()));
      value.insert("description", text(picture.description.c_str()));
      value.insert("pictureType", TagLib::ID3v2::AttachedPictureFrame::typeToString(
        static_cast<TagLib::ID3v2::AttachedPictureFrame::Type>(picture.type)));
      value.insert("data", TagLib::ByteVector(reinterpret_cast<const char *>(picture.data.data()),
        static_cast<unsigned int>(picture.data.size())));
      pictures.append(value);
    }
    if(!file.ref.setComplexProperties("PICTURE", pictures))
      throw std::runtime_error("This audio format does not support embedded cover art through TagLib");
  }
  if(auto *asf = dynamic_cast<TagLib::ASF::File *>(file.ref.file())) riffden::prepareAsfOrder(*asf);
  const auto id3_version = version == 3 ? TagLib::ID3v2::v3 : TagLib::ID3v2::v4;
  bool result;
  if(auto *mpeg = dynamic_cast<TagLib::MPEG::File *>(file.ref.file())) {
    riffden::saveMpeg(*mpeg, file.properties, file.changed, file.clear_requested, id3_version, file.layers);
    return;
  }
  else if(auto *wav = dynamic_cast<TagLib::RIFF::WAV::File *>(file.ref.file()))
    result = wav->save(TagLib::RIFF::WAV::File::AllTags, TagLib::File::StripNone, id3_version);
  else if(auto *aiff = dynamic_cast<TagLib::RIFF::AIFF::File *>(file.ref.file()))
    result = aiff->save(id3_version);
  else if(auto *dsf = dynamic_cast<TagLib::DSF::File *>(file.ref.file()))
    result = dsf->save(id3_version);
  else if(auto *dff = dynamic_cast<TagLib::DSDIFF::File *>(file.ref.file()))
    result = dff->save(TagLib::DSDIFF::File::AllTags, TagLib::File::StripNone, id3_version);
  else result = file.ref.save();
  if(!result) throw std::runtime_error("TagLib could not save this audio file");
}
}

extern "C" {
uint32_t mt_abi_version(void) { return 1; }
const char *mt_last_error(void) { return last_error.c_str(); }
mt_file *mt_open(const mt_path_char *path) {
  mt_file *result = nullptr;
  guarded([&] {
    if(!path || !*path) throw std::invalid_argument("An audio file path is required");
    result = new mt_file(path);
  });
  return result;
}
mt_file *mt_open_summary(const mt_path_char *path) {
  mt_file *result = nullptr;
  guarded([&] {
    if(!path || !*path) throw std::invalid_argument("An audio file path is required");
    result = new mt_file(path, true);
  });
  return result;
}
int mt_has_pictures(const mt_file *file) { return file && file->has_pictures ? 1 : 0; }
int mt_has_video(const mt_file *file) { return file ? file->has_video : -1; }
void mt_close(mt_file *file) { delete file; }
int mt_get_audio_info(const mt_file *file, mt_audio_info *info) {
  return guarded([&] {
    if(!file || !info) throw std::invalid_argument("Null audio info argument");
    *info = file->info;
  });
}
const char *mt_format(const mt_file *file) { return file ? file->format.c_str() : nullptr; }
size_t mt_tag_format_count(const mt_file *file) { return file ? file->tag_families.size() : 0; }
const char *mt_tag_format(const mt_file *file, size_t index) {
  return file && index < file->tag_families.size() ? file->tag_families[index].c_str() : nullptr;
}
int mt_select_property_layer(mt_file *file, uint32_t layer) {
  return guarded([&] {
    auto &f = checked(file);
    if(layer == 0) {
      f.exportProperties(f.properties);
      return;
    }
    auto *mpeg = dynamic_cast<TagLib::MPEG::File *>(f.ref.file());
    if(!mpeg) throw std::invalid_argument("Tag layer selection requires MPEG audio");
    TagLib::PropertyMap map;
    switch(layer) {
    case 1: if(mpeg->hasID3v2Tag()) map = mpeg->ID3v2Tag()->properties(); break;
    case 2: if(mpeg->hasAPETag()) map = mpeg->APETag()->properties(); break;
    case 3: if(mpeg->hasID3v1Tag()) map = mpeg->ID3v1Tag()->properties(); break;
    default: throw std::invalid_argument("Invalid property layer");
    }
    f.exportProperties(map);
  });
}
size_t mt_property_count(const mt_file *file) { return file ? file->exported.size() : 0; }
const char *mt_property_key(const mt_file *file, size_t index) {
  return file && index < file->exported.size() ? file->exported[index].first.c_str() : nullptr;
}
size_t mt_property_value_count(const mt_file *file, size_t index) {
  return file && index < file->exported.size() ? file->exported[index].second.size() : 0;
}
const char *mt_property_value(const mt_file *file, size_t index, size_t value_index) {
  if(!file || index >= file->exported.size()) return nullptr;
  const auto &values = file->exported[index].second;
  return value_index < values.size() ? values[value_index].c_str() : nullptr;
}
size_t mt_picture_count(const mt_file *file) { return file ? file->pictures.size() : 0; }
const char *mt_picture_mime(const mt_file *file, size_t index) {
  const auto *p = picture_at(file, index); return p ? p->mime.c_str() : nullptr;
}
const char *mt_picture_description(const mt_file *file, size_t index) {
  const auto *p = picture_at(file, index); return p ? p->description.c_str() : nullptr;
}
uint32_t mt_picture_type(const mt_file *file, size_t index) {
  const auto *p = picture_at(file, index); return p ? p->type : 0;
}
const uint8_t *mt_picture_data(const mt_file *file, size_t index, size_t *size) {
  const auto *p = picture_at(file, index);
  if(size) *size = p ? p->data.size() : 0;
  return p && !p->data.empty() ? p->data.data() : nullptr;
}
int mt_clear(mt_file *file) {
  return guarded([&] {
    auto &f = checked(file);
    f.properties = TagLib::PropertyMap();
    f.properties_dirty = true;
    f.pictures.clear();
    f.clear_requested = true;
    // Clear existing complex keys in save; unsupported artwork must not make
    // clearing a picture-less format fail merely because it has no artwork API.
    f.pictures_dirty = false;
  });
}
int mt_set_property(mt_file *file, const char *key, const char *const *values, size_t count) {
  return guarded([&] {
    auto &f = checked(file);
    auto name = text(key);
    if(name.isEmpty() || name != name.upper())
      throw std::invalid_argument("Property names must be nonempty uppercase TagLib names");
    if(count && !values) throw std::invalid_argument("Null metadata value array");
    TagLib::StringList list;
    for(size_t i = 0; i < count; ++i) list.append(text(values[i]));
    if(!f.changed.contains(name)) f.changed.append(name);
    if(count == 0) f.properties.erase(name);
    else if(!f.properties.replace(name, list)) throw std::invalid_argument("Invalid TagLib property name");
    f.properties_dirty = true;
  });
}
int mt_clear_pictures(mt_file *file) {
  return guarded([&] { auto &f = checked(file); f.pictures.clear(); f.pictures_dirty = true; });
}
int mt_add_picture(mt_file *file, const char *mime, uint32_t picture_type,
                   const char *description, const uint8_t *data, size_t size) {
  return guarded([&] {
    auto &f = checked(file);
    if(picture_type > 20) throw std::invalid_argument("Picture type must be an ID3 picture type from 0 to 20");
    if(size == 0 || !data) throw std::invalid_argument("Cover art must contain image bytes");
    if(size > std::numeric_limits<unsigned int>::max()) throw std::invalid_argument("Cover art is too large for TagLib");
    Picture picture{utf8(text(mime)), picture_type, utf8(text(description)), {}};
    picture.data.assign(data, data + size);
    f.pictures.push_back(std::move(picture));
    f.pictures_dirty = true;
  });
}
int mt_set_layer_policy(mt_file *file, uint32_t mode) {
  return guarded([&] {
    if(mode > 2) throw std::invalid_argument("Invalid MP3 layer mode");
    checked(file).layers = static_cast<riffden::LayerPolicy>(mode);
  });
}
int mt_save(mt_file *file, uint32_t id3v2_version) {
  return guarded([&] { save(checked(file), id3v2_version); });
}
}
