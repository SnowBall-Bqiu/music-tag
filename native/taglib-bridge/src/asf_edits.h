#pragma once

#include <asffile.h>
#include <asftag.h>
#include <asfattribute.h>
#include <tpropertymap.h>
#include <utility>

namespace riffden {
constexpr const char *referenceKey = "RIFFDEN_TRACK_REFERENCE";

inline void readAsfExtensions(TagLib::ASF::Tag &tag, TagLib::PropertyMap &properties) {
  TagLib::StringList authors;
  if(!tag.artist().isEmpty()) authors.append(tag.artist());
  for(const auto &entry : tag.attribute("Author"))
    if(entry.type() == TagLib::ASF::Attribute::UnicodeType) authors.append(entry.toString());
  if(!authors.isEmpty()) properties.replace("ARTIST", authors);
  TagLib::StringList references;
  for(const auto &entry : tag.attribute(referenceKey))
    if(entry.type() == TagLib::ASF::Attribute::UnicodeType) references.append(entry.toString());
  if(!references.isEmpty()) properties.replace(referenceKey, references);
}

inline TagLib::PropertyMap writeAsfProperties(TagLib::ASF::Tag &tag, TagLib::PropertyMap props) {
  using namespace TagLib;
  // ASF content description has just one Author. Store additional authors
  // as repeated Unicode attributes, never join unrelated names with spaces.
  const auto authors = props.value("ARTIST");
  if(!authors.isEmpty()) props.replace("ARTIST", StringList(authors.front()));
  const auto references = props.value(referenceKey);
  props.erase(referenceKey);
  auto unsupported = tag.setProperties(props);
  tag.removeItem("Author");
  bool first = true;
  for(const auto &value : authors) {
    if(!first) tag.addAttribute("Author", ASF::Attribute(value));
    first = false;
  }
  tag.removeItem(referenceKey);
  for(const auto &value : references) tag.addAttribute(referenceKey, ASF::Attribute(value));
  return unsupported;
}

// TagLib serializes the first small value to Extended Content Description
// and the rest to Metadata Library. Some encoders place the containing
// Header Extension first. Preserve the order observed by ASF readers.
inline bool metadataFirst(TagLib::ASF::File &file) {
  using namespace TagLib;
  file.seek(0);
  const auto header = file.readBlock(30);
  if(header.size() != 30) return false;
  const auto count = header.toUInt(24, false);
  offset_t pos = 30;
  const auto end = file.length();
  for(unsigned int i=0; i<count && i<4096 && pos<=end-24; ++i) {
    file.seek(pos);
    const auto obj = file.readBlock(24);
    if(obj.size() != 24) break;
    if(obj.startsWith(ByteVector("\x40\xa4\xd0\xd2\x07\xe3\xd2\x11\x97\xf0\x00\xa0\xc9\x5e\xa8\x50",16))) return false;
    if(obj.startsWith(ByteVector("\xb5\x03\xbf\x5f\x2e\xa9\xcf\x11\x8e\xe3\x00\xc0\x0c\x20\x53\x65",16))) return true;
    const auto size = obj.toULongLong(16, false);
    if(size < 24 || size > static_cast<unsigned long long>(end-pos)) break;
    pos += static_cast<offset_t>(size);
  }
  return false;
}

inline void prepareAsfOrder(TagLib::ASF::File &file) {
  using namespace TagLib;
  if(!metadataFirst(file)) return;
  auto &attrs = file.tag()->attributeListMap();
  for(auto &pair : attrs) {
    auto &values = pair.second;
    if(values.size()<2) continue;
    const auto &last = values.back();
    if(last.language() || last.stream() || last.type() == ASF::Attribute::GuidType || last.dataSize()>65535)
      continue;
    const auto copy = last;
    values.erase(--values.end());
    values.prepend(copy);
  }
}
}
