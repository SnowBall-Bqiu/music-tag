#pragma once

#include <apetag.h>
#include <audioproperties.h>
#include <tfile.h>

#include <cstdint>
#include <memory>

namespace riffden {

class TakProperties final : public TagLib::AudioProperties {
public:
  TakProperties(uint64_t samples, uint64_t byteCount, int sampleRate, int bits, int channels);
  int lengthInMilliseconds() const override { return milliseconds; }
  int bitrate() const override { return bitRate; }
  int sampleRate() const override { return rate; }
  int channels() const override { return channelCount; }
  int bitsPerSample() const { return bits; }

private:
  int milliseconds;
  int bitRate;
  int rate;
  int bits;
  int channelCount;
};

// Only metadata and stream properties are read. APEv2 data is always kept
// outside the encoded TAK stream and edited through TagLib.
class TakFile final : public TagLib::File {
public:
  explicit TakFile(TagLib::FileName name);
  TagLib::APE::Tag *tag() const override { return ape.get(); }
  TakProperties *audioProperties() const override { return audio.get(); }
  bool hasApeTag() const { return tagSize != 0; }
  bool hasLegacyTag() const { return legacy; }
  void clearLegacyTag() { stripLegacy = true; }
  bool save() override;

private:
  TagLib::offset_t tagStart = 0;
  size_t tagSize = 0;
  bool legacy = false;
  bool stripLegacy = false;
  std::unique_ptr<TagLib::APE::Tag> ape;
  std::unique_ptr<TakProperties> audio;
};

}
