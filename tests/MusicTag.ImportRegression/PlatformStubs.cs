// These types isolate platform rendering only. Import/refresh/editor state comes
// from linked production code; no real native core, GUI, or audio file is opened.
namespace Microsoft.UI.Xaml.Media.Imaging
{
    public sealed class BitmapImage
    {
        public Task SetSourceAsync(Windows.Storage.Streams.InMemoryRandomAccessStream stream) => Task.CompletedTask;
    }
}

namespace Windows.Storage.Streams
{
    public sealed class InMemoryRandomAccessStream : IDisposable
    {
        public object GetOutputStreamAt(ulong position) => this;
        public void Seek(ulong position) { }
        public void Dispose() { }
    }
    public sealed class DataWriter(object stream) : IDisposable
    {
        private readonly object _stream = stream;
        public void WriteBytes(byte[] data) => GC.KeepAlive(_stream);
        public Task<uint> StoreAsync() => Task.FromResult(0u);
        public void Dispose() { }
    }
}

namespace MusicTag.WinUI
{
    public sealed partial class MainViewModel
    {
        // The production progress subscription needs WinUI's UI dispatcher.
        // Rendering progress is outside this call-layer regression's scope.
        private static void InitializeProgress() { }
        public string ProgressText => "";
    }

    public static class L10n
    {
        public static string T(string value) => value;
        public static string F(string value, params object?[] args) => string.Format(value, args);
        public static string Message(string value) => value;
        public static string CoreError(string code, string value) => value;
        public static string ExceptionMessage(Exception exception) => exception.Message;
        public static string Key(string value) => value;
        public static void SetLanguage(string language) { }
    }
}
