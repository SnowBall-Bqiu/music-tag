using System.Buffers.Binary;
using System.Security.Cryptography;
using System.Text;

namespace MusicTag.WinUI;

// Session-scoped deduplication. Only a fixed table of bucket offsets stays in
// memory. The scratch file holds no request contents, paths or raw IDs and
// disappears when the desktop process closes, including after a crash.
internal sealed class AgentRequestLedger : IDisposable
{
    private readonly long[] _heads = new long[8192];
    private const int RecordSize = 40;
    private FileStream? _stream;
    private static int Bucket(ReadOnlySpan<byte> hash) => BinaryPrimitives.ReadUInt16LittleEndian(hash) & 8191;

    internal bool Contains(string id)
    {
        if (_stream is null) return false;
        byte[] hash = SHA256.HashData(Encoding.UTF8.GetBytes(id));
        long offset = _heads[Bucket(hash)];
        Span<byte> record = stackalloc byte[RecordSize];
        while (offset != 0)
        {
            _stream.Position = offset - 1;
            _stream.ReadExactly(record);
            if (record[8..].SequenceEqual(hash)) return true;
            offset = BinaryPrimitives.ReadInt64LittleEndian(record);
        }
        return false;
    }

    internal void Add(string id)
    {
        _stream ??= new FileStream(Path.Combine(Path.GetTempPath(), $"riffden-session-{Guid.NewGuid():N}.tmp"),
            FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None, 4096, FileOptions.DeleteOnClose | FileOptions.RandomAccess);
        Span<byte> record = stackalloc byte[RecordSize];
        SHA256.HashData(Encoding.UTF8.GetBytes(id), record[8..]);
        int bucket = Bucket(record[8..]);
        BinaryPrimitives.WriteInt64LittleEndian(record, _heads[bucket]);
        long offset = _stream.Length;
        _stream.Position = offset;
        _stream.Write(record);
        _heads[bucket] = offset + 1;
    }
    public void Dispose() => _stream?.Dispose();
}
