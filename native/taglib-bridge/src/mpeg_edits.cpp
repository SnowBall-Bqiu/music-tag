#include "mpeg_edits.h"

#include <apetag.h>
#include <id3v1tag.h>
#include <id3v2tag.h>
#include <id3v2frame.h>
#include <stdexcept>
#include <string>
#include <utility>
#include <vector>

namespace {
using namespace TagLib;

// Tag::setProperties() folds all frames for one property into one frame.
// Rebuild only the frames carrying edited keys. Use a one-frame Tag to read
// the public property mapping (including described USLT, COMM, TXXX and the
// multiple fields of a TIPL/TMCL). Move the other objects back unchanged.
void patchFrames(ID3v2::Tag &tag, const PropertyMap &properties, const StringList &changed) {
  if(changed.isEmpty()) return;
  StringList rewrite = changed;
  // The owning TagLib FrameList uses copy-on-write and autoDelete. Copying
  // that list before mutating the tag can delete frames we already moved.
  const auto &original = tag.frameList();
  const std::vector<ID3v2::Frame *> frames(original.begin(), original.end());
  for(auto *frame : frames) {
    tag.removeFrame(frame, false);
    ID3v2::Tag isolated;
    isolated.addFrame(frame);
    const auto keys = isolated.properties();
    bool remove = false;
    for(const auto &entry : keys)
      if(changed.contains(entry.first)) remove = true;
    if(!remove) {
      isolated.removeFrame(frame, false);
      tag.addFrame(frame);
    }
    else {
      for(const auto &entry : keys)
        if(!rewrite.contains(entry.first)) rewrite.append(entry.first);
    }
  }
  PropertyMap updates;
  for(const auto &key : std::as_const(rewrite))
    if(properties.contains(key)) updates.insert(key, properties.value(key));
  ID3v2::Tag additions;
  if(!additions.setProperties(updates).isEmpty())
    throw std::runtime_error("Cannot encode selected ID3v2 fields");
  const auto &generated = additions.frameList();
  const std::vector<ID3v2::Frame *> added(generated.begin(), generated.end());
  for(auto *frame : added) {
    additions.removeFrame(frame, false);
    tag.addFrame(frame);
  }
}

bool patchApe(APE::Tag &tag, const PropertyMap &properties, const StringList &changed) {
  auto ape = tag.properties();
  bool dirty = false;
  for(const auto &key : changed) {
    if(!ape.contains(key)) continue;
    if(properties.contains(key)) ape.replace(key, properties.value(key));
    else ape.erase(key);
    dirty = true;
  }
  if(!dirty) return false;
  const auto previous = tag.itemListMap();
  if(!tag.setProperties(ape).isEmpty())
    throw std::runtime_error("Cannot synchronize the selected APEv2 fields");
  // APE keys are case-insensitive. TagLib normalizes updated keys to
  // uppercase. Retain the spelling and attributes seen by other players.
  for(const auto &[key, prior] : previous) {
    if(prior.type() != APE::Item::Text) continue;
    const bool present = tag.itemListMap().contains(key);
    const auto item = tag.itemListMap().value(key);
    if(prior.isReadOnly() && (!present || prior.values() != item.values()))
      throw std::runtime_error("Cannot synchronize a read-only APEv2 item");
    if(present && item.key() != prior.key()) {
      auto copy = prior;
      copy.setValues(item.values());
      tag.setItem(key, copy);
    }
  }
  return true;
}

// Preserve the original bytes of fields not edited by the user. Re-rendering
// the whole ID3v1 tag can lose legacy encodings, comment padding or fields
// which exist only in this layer. Never create an ID3v1 track byte in a
// full-length comment, and never truncate an unrepresentable text update.
ByteVector patchLegacy(MPEG::File &file, const PropertyMap &properties, const StringList &changed) {
  if(!file.hasID3v1Tag() || changed.isEmpty()) return {};
  file.seek(file.length() - 128);
  auto raw = file.readBlock(128);
  if(raw.size() != 128 || !raw.startsWith("TAG"))
    throw std::runtime_error("Invalid ID3v1 suffix");
  auto *legacy = file.ID3v1Tag();
  const auto old = legacy->properties();
  const bool track = raw[125] == 0 && raw[126] != 0;
  auto desired = old;
  for(const auto &key : changed) {
    if(!old.contains(key)) continue;
    if(properties.contains(key)) desired.replace(key, properties.value(key));
    else desired.erase(key);
  }
  legacy->setProperties(desired);
  const auto rendered = legacy->render();
  if(rendered.size() != 128) throw std::runtime_error("Invalid rendered ID3v1 suffix");
  const auto updated = legacy->properties();
  bool dirty = false;
  const auto patch = [&](const String &key, unsigned int begin, unsigned int count) {
    if(!changed.contains(key) || !old.contains(key)) return;
    const auto values = properties.value(key);
    if(!values.isEmpty()) {
      const auto result = updated.value(key);
      if(values.size() != 1 || result.isEmpty() || values.front().upper() != result.front().upper()) return;
      if(key != "GENRE" && key != "TRACKNUMBER") {
        if(values.front().length() > count || String(values.front().to8Bit(false), String::Latin1) != values.front())
          return;
      }
    }
    if(key == "COMMENT") {
      // TagLib renders a v1.1 comment in 28 bytes even for a v1.0 file.
      // Its final two bytes must not truncate a v1.0 comment or create a track.
      const auto bytes = values.isEmpty() ? std::string() : values.front().to8Bit(false);
      for(unsigned int i = 0; i < count; ++i) raw[begin+i] = i < bytes.size() ? bytes[i] : 0;
    }
    else {
      for(unsigned int i = begin; i < begin + count; ++i) raw[i] = rendered[i];
    }
    dirty = true;
  };
  patch("TITLE", 3, 30);
  patch("ARTIST", 33, 30);
  patch("ALBUM", 63, 30);
  patch("DATE", 93, 4);
  patch("COMMENT", 97, track ? 28 : 30);
  if(track) patch("TRACKNUMBER", 125, 2);
  patch("GENRE", 127, 1);
  return dirty ? raw : ByteVector();
}
}

void riffden::saveMpeg(TagLib::MPEG::File &file, const TagLib::PropertyMap &properties,
                       const TagLib::StringList &changed, bool clear,
                       TagLib::ID3v2::Version version, LayerPolicy policy) {
  using namespace TagLib;
  const bool newV2 = !file.hasID3v2Tag();
  auto *primary = file.ID3v2Tag(true);
  if(clear || newV2) {
    if(!primary->setProperties(properties).isEmpty())
      throw std::runtime_error("Cannot write ID3v2 fields");
  }
  else patchFrames(*primary, properties, changed);

  int tags = MPEG::File::ID3v2;
  ByteVector legacy;
  if(clear || policy == LayerPolicy::RemoveLegacy) {
    if(!file.strip(MPEG::File::ID3v1 | MPEG::File::APE))
      throw std::runtime_error("Cannot remove secondary MP3 tags");
  }
  else if(policy == LayerPolicy::SyncExisting) {
    legacy = patchLegacy(file, properties, changed);
    if(file.hasAPETag() && patchApe(*file.APETag(), properties, changed)) tags |= MPEG::File::APE;
  }
  if(!file.save(tags, File::StripNone, version, File::DoNotDuplicate))
    throw std::runtime_error("Cannot write MP3 metadata");
  if(!legacy.isEmpty()) {
    file.seek(file.length() - 128);
    file.writeBlock(legacy);
    file.seek(file.length() - 128);
    if(file.readBlock(128) != legacy) throw std::runtime_error("ID3v1 verification failed");
  }
}
