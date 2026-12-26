# Synthetic TAK fixture

`synthetic.tak` contains 4,410 original stereo PCM samples at 44,100 Hz,
with signed 16-bit samples. The fixture is generated from the formula below
and contributed under the crate's MIT terms. It has no third-party audio or
embedded metadata. Tagged variants are created and removed during tests.

```python
import struct
import wave

with wave.open("synthetic.wav", "wb") as stream:
    stream.setparams((2, 2, 44100, 0, "NONE", "not compressed"))
    stream.writeframes(b"".join(
        struct.pack("<hh", (index % 127 - 63) * 256, (index % 191 - 95) * 128)
        for index in range(4410)
    ))
```

Encode with Thomas Becker's TAK 2.3.3 reference utility:
`Takc.exe -e -p0 synthetic.wav synthetic.tak`. The utility is required only to
regenerate the fixture. Riffden and its tests do not ship or invoke it.

`synthetic.tak` SHA-256 is
`EE7B2AA03736943D30CFC38BB098F3EB018117949E4B8A4A9D5D53E17F70E353`.
