// Offline Windows integration fixtures. No recording and no user media.
// Send a few brief noise bursts through the system encoders and decoders,
// then measure their time positions before testing the desktop lyric display.
using System.Text;
using Windows.Media.MediaProperties;
using Windows.Media.Transcoding;
using Windows.Storage;

const int rate = 48000;
const int durationSeconds = 8;
int[] markers = [500, 1600, 3050, 5200, 6710];
if (args.Length != 1 || Directory.Exists(args[0]) || File.Exists(args[0]))
    throw new ArgumentException("Supply a new fixture directory.");
var folder = Directory.CreateDirectory(Path.GetFullPath(args[0]));
var wav = Path.Combine(folder.FullName, "sync.wav");
using (var file = new FileStream(wav, FileMode.CreateNew))
using (var output = new BinaryWriter(file, Encoding.ASCII))
{
    int length = rate * durationSeconds * 4;
    output.Write("RIFF"u8);
    output.Write(length + 36);
    output.Write("WAVEfmt "u8);
    output.Write(16);
    output.Write((short)1);
    output.Write((short)2);
    output.Write(rate);
    output.Write(rate * 4);
    output.Write((short)4);
    output.Write((short)16);
    output.Write("data"u8);
    output.Write(length);
    var random = new Random(17);
    for (int i = 0; i < length / 4; i++)
    {
        int ms = i / (rate / 1000);
        short level = 0;
        foreach (int marker in markers)
            if (ms >= marker && ms < marker + 40)
                level = (short)random.Next(-5400, 5401);
        output.Write(level);
        output.Write(level);
    }
}
CheckMarkers("wav", wav);
foreach (var (ext, profile) in new[] {
    ("mp3", MediaEncodingProfile.CreateMp3(AudioEncodingQuality.High)),
    ("m4a", MediaEncodingProfile.CreateM4a(AudioEncodingQuality.High)),
    ("flac", MediaEncodingProfile.CreateFlac(AudioEncodingQuality.High)),
    ("wma", MediaEncodingProfile.CreateWma(AudioEncodingQuality.High))
})
{
    string encoded = await Transcode(wav, "sync." + ext, profile);
    var pcm = MediaEncodingProfile.CreateWav(AudioEncodingQuality.High);
    pcm.Audio = AudioEncodingProperties.CreatePcm(rate, 2, 16);
    string decoded = await Transcode(encoded, $"check-{ext}.wav", pcm);
    CheckMarkers(ext, decoded);
}

async Task<string> Transcode(string source, string name, MediaEncodingProfile profile)
{
    var input = await StorageFile.GetFileFromPathAsync(source);
    var destination = await StorageFolder.GetFolderFromPathAsync(folder.FullName);
    var target = await destination.CreateFileAsync(name, CreationCollisionOption.FailIfExists);
    var transform = new MediaTranscoder { AlwaysReencode = true };
    var prepared = await transform.PrepareFileTranscodeAsync(input, target, profile);
    if (!prepared.CanTranscode) throw new InvalidOperationException($"{name} {prepared.FailureReason}");
    await prepared.TranscodeAsync();
    return target.Path;
}

void CheckMarkers(string codec, string path)
{
    using var reader = new BinaryReader(File.OpenRead(path), Encoding.ASCII);
    var stream = reader.BaseStream;
    if (!reader.ReadBytes(4).AsSpan().SequenceEqual("RIFF"u8)) throw new InvalidDataException("Invalid RIFF");
    stream.Position = 12;
    int bytesPerFrame = 0;
    while (stream.Position + 8 <= stream.Length)
    {
        var chunk = Encoding.ASCII.GetString(reader.ReadBytes(4));
        int bytes = checked((int)reader.ReadUInt32());
        long end = stream.Position + bytes;
        if (end > stream.Length) throw new InvalidDataException("Truncated PCM chunk");
        if (chunk == "fmt ")
        {
            int format = reader.ReadUInt16();
            int channels = reader.ReadUInt16();
            int sampleRate = reader.ReadInt32();
            reader.ReadInt32();
            bytesPerFrame = reader.ReadUInt16();
            if (format is not (1 or 65534) || sampleRate != rate || channels != 2 ||
                bytesPerFrame != 4 || reader.ReadUInt16() != 16)
                throw new InvalidDataException("Expected 48 kHz 16-bit stereo PCM");
        }
        if (chunk == "data" && bytesPerFrame == 4)
        {
            int ms = bytes / bytesPerFrame / (rate / 1000);
            var detected = new List<int>();
            int last = -1000;
            for (int n = 0; n < ms; n++)
            {
                long energy = 0;
                for (int sample = 0; sample < rate / 1000 * 2; sample++)
                {
                    int value = reader.ReadInt16();
                    energy += value * value;
                }
                if (energy < 96L * 500 * 500) continue;
                if (n - last > 100) detected.Add(n);
                last = n;
            }
            var offsets = detected.Zip(markers, (n, expected) => n - expected).ToArray();
            Console.WriteLine($"PCM {codec} duration_ms={ms} markers={detected.Count} offsets_ms={string.Join(',', offsets)}");
            if (Math.Abs(ms - durationSeconds * 1000) > 160 || detected.Count != markers.Length ||
                offsets.Any(offset => Math.Abs(offset) > 100))
                throw new InvalidDataException($"Unexpected decoded timing for {codec}");
            return;
        }
        stream.Position = end + (bytes & 1);
    }
    throw new InvalidDataException("Missing PCM samples");
}
