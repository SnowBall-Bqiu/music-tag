namespace MusicTag.WinUI;

public sealed partial class MainViewModel
{
    private object?[] _statusArguments = [];
    private readonly List<(string Key, object?[] Args)> _statusSuffixes = [];
    private string? _errorCode;
    private string? _errorTemplate;
    private object?[] _errorArguments = [];

    private string RenderStatus() => (_statusArguments.Length == 0 ? L10n.T(_status) : L10n.F(_status, _statusArguments))
        + string.Concat(_statusSuffixes.Select(part => part.Args.Length == 0 ? L10n.T(part.Key) : L10n.F(part.Key, part.Args)));
    private void SetStatus(string key, params object?[] arguments)
    {
        _status = key; _statusArguments = arguments; _statusSuffixes.Clear();
        OnPropertyChanged(nameof(Status));
    }
    private void AppendStatus(string key, params object?[] arguments)
    {
        _statusSuffixes.Add((key, arguments)); OnPropertyChanged(nameof(Status));
    }
    private void SetError(string key, params object?[] arguments)
    {
        _errorTemplate = key; _errorArguments = arguments; _errorCode = null; _error = key;
        OnPropertyChanged(nameof(Error)); OnPropertyChanged(nameof(HasError));
    }
    public void ShowError(Exception exception)
    {
        _errorTemplate = null;
        _errorCode = (exception as CoreException)?.Code;
        _error = exception is CoreException core ? core.TechnicalMessage : exception.Message;
        OnPropertyChanged(nameof(Error)); OnPropertyChanged(nameof(HasError));
    }
    private string RenderError() => _errorTemplate is not null ? L10n.F(_errorTemplate, _errorArguments)
        : _errorCode is not null ? L10n.CoreError(_errorCode, _error) : L10n.Message(_error);
}
