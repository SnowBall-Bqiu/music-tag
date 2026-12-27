#include "takfile.h"

#include <apefooter.h>
#include <tbytevector.h>

#include <algorithm>
#include <limits>
#include <optional>
#include <stdexcept>

namespace {
using TagLib::ByteVector;
using TagLib::offset_t;

constexpr unsigned int apeFooterSize = 32;
constexpr unsigned int maxApeSize = 64 * 1024 * 1024;
constexpr unsigned int maxMetadataBlocks = 4096;

ByteVector readAt(TagLib::File &file, offset_t position, size_t size) {
  file.seek(position);
  auto bytes = file.readBlock(size);
  if(bytes.size() != size) throw std::runtime_error("Truncated TAK file");
  return bytes;
}

// TAK uses little-endian, least-significant-bit-first packed fields in these
// metadata blocks. Container layout cross-checked against FFmpeg's TAK
// demuxer and stream-info reader. Nothing here decodes audio.
uint64_t bitsAt(const ByteVector &bytes, unsigned int offset, unsigned int count) {
  uint64_t value = 0;
  for(unsigned int i = 0; i < count; ++i) {
    const unsigned int bit = offset + i;
    const auto byte = static_cast<unsigned char>(bytes[bit / 8]);
    value |= static_cast<uint64_t>((byte >> (bit % 8)) & 1) << i;
  }
  return value;
}

bool validMetadataChecksum(const ByteVector &bytes) {
  uint32_t crc = 0xb704ce;
  const auto payloadSize = bytes.size() - 3;
  for(unsigned int i = 0; i < payloadSize; ++i) {
    crc ^= static_cast<uint32_t>(static_cast<unsigned char>(bytes[i])) << 16;
    for(unsigned int bit = 0; bit < 8; ++bit)
      crc = ((crc << 1) ^ ((crc & 0x800000) ? 0x864cfb : 0)) & 0xffffff;
  }
  return crc == bitsAt(bytes, payloadSize * 8, 24);
}

struct StreamInfo {
  uint64_t samples;
  int rate;
  int bits;
  int channels;
};

StreamInfo readStreamInfo(const ByteVector &bytes) {
  if(bytes.size() < 13 || bytes.size() > 28 || !validMetadataChecksum(bytes))
    throw std::runtime_error("Invalid TAK stream information block");
  const auto codec = bitsAt(bytes, 0, 6);
  const auto frameType = bitsAt(bytes, 10, 4);
  const auto dataType = bitsAt(bytes, 49, 3);
  if((codec != 2 && codec != 4) || frameType > 9 || dataType != 0)
    throw std::runtime_error("Unsupported TAK audio stream");
  StreamInfo info{
    bitsAt(bytes, 14, 35),
    6000 + static_cast<int>(bitsAt(bytes, 52, 18)),
    8 + static_cast<int>(bitsAt(bytes, 70, 5)),
    1 + static_cast<int>(bitsAt(bytes, 75, 4))
  };
  if(info.samples == 0) throw std::runtime_error("TAK stream has no audio samples");
  return info;
}

int asInt(uint64_t value) {
  return static_cast<int>(std::min(value, static_cast<uint64_t>(std::numeric_limits<int>::max())));
}
}

namespace riffden {

TakProperties::TakProperties(uint64_t samples, uint64_t byteCount, int sampleRate, int sampleBits,
                             int channels) :
  AudioProperties(Average),
  milliseconds(asInt(samples * 1000 / sampleRate)),
  bitRate(static_cast<int>(std::min(
      static_cast<long double>(byteCount) * 8 * sampleRate / (static_cast<long double>(samples) * 1000),
      static_cast<long double>(std::numeric_limits<int>::max())))),
  rate(sampleRate),
  bits(sampleBits),
  channelCount(channels) {}

TakFile::TakFile(TagLib::FileName name) : TagLib::File(name) {
  if(!isOpen()) throw std::runtime_error("Cannot open TAK audio");
  if(length() < 4 || readAt(*this, 0, 4) != "tBaK")
    throw std::runtime_error("Invalid TAK signature");

  auto fileEnd = length();
  // At a complete APEv2 size of 131 bytes the "TAG" inside the header
  // starts exactly 128 bytes from EOF. Never truncate the search first.
  const bool atEnd = fileEnd >= apeFooterSize &&
    readAt(*this, fileEnd - apeFooterSize, 8) == "APETAGEX";
  if(!atEnd && fileEnd >= 128 && readAt(*this, fileEnd - 128, 3) == "TAG") {
    legacy = true;
    fileEnd -= 128;
  }
  tagStart = fileEnd;
  if(fileEnd >= apeFooterSize) {
    const auto footerOffset = fileEnd - apeFooterSize;
    const auto data = readAt(*this, footerOffset, apeFooterSize);
    if(data.startsWith("APETAGEX")) {
      const TagLib::APE::Footer footer(data);
      const auto size = footer.tagSize();
      if(data.toUInt(8, false) != 2000 || footer.isHeader() || size < apeFooterSize
          || size > maxApeSize || footer.completeTagSize() > fileEnd
          || footer.itemCount() > (size - apeFooterSize) / 11)
        throw std::runtime_error("Invalid APEv2 footer in TAK file");
      tagSize = footer.completeTagSize();
      tagStart = fileEnd - static_cast<offset_t>(tagSize);
      if(footer.headerPresent()) {
        const auto header = readAt(*this, tagStart, apeFooterSize);
        if(!header.startsWith("APETAGEX") || !TagLib::APE::Footer(header).isHeader()
            || header.mid(8, 12) != data.mid(8, 12))
          throw std::runtime_error("Invalid APEv2 header in TAK file");
      }
      ape = std::make_unique<TagLib::APE::Tag>(this, footerOffset);
      if(ape->itemListMap().size() != footer.itemCount())
        throw std::runtime_error("Incomplete or duplicate APEv2 items in TAK file");
    }
  }
  if(!ape) ape = std::make_unique<TagLib::APE::Tag>();

  offset_t marker = 4;
  std::optional<StreamInfo> stream;
  std::optional<uint64_t> streamBytes;
  for(unsigned int i = 0; i < maxMetadataBlocks && tagStart - marker >= 4; ++i) {
    const auto header = readAt(*this, marker, 4);
    const auto kind = static_cast<unsigned char>(header[0]) & 0x7f;
    const auto size = static_cast<unsigned int>(bitsAt(header, 8, 24));
    const auto start = marker + 4;
    if(size > tagStart - start) throw std::runtime_error("Truncated TAK metadata block");
    if(kind == 0) {
      const auto available = static_cast<uint64_t>(tagStart - start);
      if(size != 0 || !stream || available < 8
          || readAt(*this, start, 2) != ByteVector("\xff\xa0", 2))
        throw std::runtime_error("Missing TAK audio frames");
      if(streamBytes && (*streamBytes > available || *streamBytes < 8))
        throw std::runtime_error("Truncated TAK audio stream");
      audio = std::make_unique<TakProperties>(
        stream->samples, streamBytes.value_or(available), stream->rate, stream->bits, stream->channels);
      return;
    }
    if(kind == 1) {
      if(stream || size < 13 || size > 28)
        throw std::runtime_error("Invalid TAK stream information block");
      stream = readStreamInfo(readAt(*this, start, size));
    }
    if(kind == 7) {
      if(streamBytes || size != 11) throw std::runtime_error("Invalid TAK last frame block");
      const auto bytes = readAt(*this, start, size);
      if(!validMetadataChecksum(bytes) || bitsAt(bytes, 40, 24) == 0)
        throw std::runtime_error("Invalid TAK last frame block");
      streamBytes = bitsAt(bytes, 0, 40) + bitsAt(bytes, 40, 24);
    }
    marker = start + size;
  }
  throw std::runtime_error("Missing TAK metadata terminator");
}

bool TakFile::save() {
  if(readOnly() || !isValid()) return false;
  if(stripLegacy && legacy) {
    if(length() < 128 || readAt(*this, length() - 128, 3) != "TAG")
      throw std::runtime_error("TAK legacy suffix changed before clearing");
    const auto end = length() - 128;
    removeBlock(end, 128);
    if(length() != end) return false;
    legacy = false;
  }
  const auto sizeBefore = length();
  const auto oldTagSize = tagSize;
  if(ape->isEmpty()) {
    if(oldTagSize != 0) removeBlock(tagStart, oldTagSize);
    tagSize = 0;
  }
  else {
    const auto bytes = ape->render();
    if(bytes.size() > maxApeSize) return false;
    insert(bytes, tagStart, oldTagSize);
    tagSize = bytes.size();
  }
  return length() == sizeBefore - static_cast<offset_t>(oldTagSize) + static_cast<offset_t>(tagSize);
}
}
