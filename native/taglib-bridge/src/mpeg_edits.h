#pragma once

#include <mpegfile.h>
#include <tpropertymap.h>

namespace riffden {
enum class LayerPolicy { SyncExisting, PrimaryOnly, RemoveLegacy };
void saveMpeg(TagLib::MPEG::File &file, const TagLib::PropertyMap &properties,
              const TagLib::StringList &changed, bool clear,
              TagLib::ID3v2::Version version, LayerPolicy policy);
}
