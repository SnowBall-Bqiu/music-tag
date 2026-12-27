use serde_json::{Map, Value, json};
use std::{fs, io, path};

mod commands;
use commands::COMMANDS;

pub(super) enum Parsed {
    Declined,
    Help(String),
    Schema(Value),
    Run { command: String, args: Value },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Texts,
    Boolean,
    Integer,
    Integers,
    Number,
    Path,
    Paths,
    Object,
    Array,
    Candidate,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Text => "string",
            Self::Texts => "string[]",
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Integers => "integer[]",
            Self::Number => "number",
            Self::Path => "path",
            Self::Paths => "path[]",
            Self::Object => "object",
            Self::Array => "array",
            Self::Candidate => "candidate ID or object",
        }
    }

    fn repeated(self) -> bool {
        matches!(self, Self::Texts | Self::Paths | Self::Integers)
    }

    fn parse(self, raw: &str, source: &str) -> Result<Value, String> {
        let invalid = || format!("{source} expects {}", self.name());
        match self {
            Self::Text | Self::Path => Ok(Value::String(raw.to_owned())),
            Self::Paths => Ok(json!([raw])),
            Self::Texts => Ok(json!(raw.split(',').map(str::trim).collect::<Vec<_>>())),
            Self::Boolean => raw.parse::<bool>().map(Value::Bool).map_err(|_| invalid()),
            Self::Integer => raw.parse::<i64>().map(Value::from).map_err(|_| invalid()),
            Self::Integers => raw
                .split(',')
                .map(|item| {
                    item.trim()
                        .parse::<u64>()
                        .map(Value::from)
                        .map_err(|_| invalid())
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array),
            Self::Number => {
                let number = raw.parse::<f64>().map_err(|_| invalid())?;
                serde_json::Number::from_f64(number)
                    .map(Value::Number)
                    .ok_or_else(invalid)
            }
            Self::Candidate if !raw.trim_start().starts_with('{') => {
                Ok(Value::String(raw.to_owned()))
            }
            Self::Object | Self::Array | Self::Candidate => {
                let parsed: Value =
                    serde_json::from_str(raw).map_err(|error| format!("{source}: {error}"))?;
                match self {
                    Self::Array if parsed.is_array() => Ok(parsed),
                    Self::Object | Self::Candidate if parsed.is_object() => Ok(parsed),
                    _ => Err(invalid()),
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Argument {
    name: &'static str,
    kind: Kind,
    description: &'static str,
    default: Option<&'static str>,
    positional: bool,
}

impl Argument {
    const fn positional(mut self) -> Self {
        self.positional = true;
        self
    }

    const fn default(mut self, value: &'static str) -> Self {
        self.default = Some(value);
        self
    }

    fn flag(&self) -> String {
        format!("--{}", self.name.replace('_', "-"))
    }

    fn schema(&self, required: bool, values: Option<Value>) -> Value {
        let mut schema = json!({
            "name": self.name,
            "type": self.kind.name(),
            "flag": self.flag(),
            "description": self.description,
            "required": required,
            "positional": self.positional,
            "repeatable": self.kind.repeated(),
        });
        match self.default {
            Some("settings") => schema["default_source"] = json!("application settings"),
            Some(value) => schema["default"] = serde_json::from_str(value).unwrap_or(json!(value)),
            None => {}
        }
        if let Some(values) = values {
            schema["values"] = values;
        }
        schema
    }
}

#[derive(Clone, Copy)]
enum Effect {
    Read,
    Network,
    Preview,
    Write,
    Settings,
    Desktop,
}

impl Effect {
    fn name(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Network => "network",
            Self::Preview => "preview",
            Self::Write => "file_write",
            Self::Settings => "settings_or_history_write",
            Self::Desktop => "desktop_state",
        }
    }
}

struct Command {
    name: &'static str,
    operation: &'static str,
    effect: Effect,
    summary: &'static str,
    example: &'static str,
    fields: &'static [Argument],
}

// Keep the common catalog discoverable on Linux while identifying the parts
// which need the Windows desktop or Recycle Bin.
pub(super) fn linux_unavailable(operation: &str) -> Option<&'static str> {
    match operation {
        "recycle" => Some("The Windows Recycle Bin is unavailable on Linux."),
        _ if requires_desktop(operation) => Some("This command requires the Windows desktop."),
        _ => None,
    }
}

impl Command {
    fn desktop_only(&self) -> bool {
        matches!(self.effect, Effect::Desktop) && !self.operation.starts_with("task_")
    }

    fn selection(&self) -> bool {
        !self.desktop_only()
            && self.fields.iter().any(|field| {
                field.name == "paths"
                    || (field.name == "path"
                        && matches!(self.operation, "read" | "history" | "undo"))
            })
    }

    fn tag_updates(&self) -> bool {
        matches!(self.operation, "save" | "save_preview" | "editor_set")
    }

    fn unavailable(&self) -> Option<&'static str> {
        if cfg!(target_os = "linux") {
            linux_unavailable(self.operation)
        } else {
            None
        }
    }

    fn example(&self) -> &'static str {
        if cfg!(target_os = "linux") {
            return match self.operation {
                "scan" => "scan ./Music --recursive",
                "organize_preview" => {
                    r#"organize preview song.flac --destination ./Music --pattern "{artist}/{title}""#
                }
                "batch_match" => "match preview song.flac",
                "batch_apply" => "match apply --input matches.json",
                "migration_import" => r#"migration import "./MusicTag v1""#,
                _ => self.example,
            };
        }
        self.example
    }

    fn schema(&self) -> Value {
        let required = commands::required(self.operation);
        let mut arguments: Vec<Value> = self
            .fields
            .iter()
            .map(|field| {
                field.schema(
                    required.contains(&field.name),
                    commands::choices(self.operation, field.name),
                )
            })
            .collect();
        if self.selection() {
            arguments.push(json!({
                "name": "selected", "type": "boolean", "flag": "--selected",
                "required": false, "execution_modes": ["desktop"],
                "description": "Use the current desktop file selection."
            }));
        }
        if self.tag_updates() {
            if self.name != "tags clear" {
                arguments.push(json!({
                    "name": "set", "type": "KEY=VALUE", "flag": "--set", "repeatable": true,
                    "description": "Append a value to a tag in this update. Repeat the same key for multiple values."
                }));
            }
            arguments.push(
                json!({"name":"clear","type":"KEY","flag":"--clear","repeatable":true,
                "description":"Alias for --untag KEY. Use --clear-all for the entire file."}),
            );
            arguments.push(json!({
                "name": "untag", "type": "KEY", "flag": "--untag", "repeatable": true,
                "description": "Remove the named tag. For tags clear, --tag is an alias."
            }));
        }
        let execution_modes = if self.desktop_only() {
            json!(["auto", "desktop"])
        } else {
            json!(["auto", "desktop", "headless"])
        };
        let side_effects = match self.operation {
            "editor_save" => vec!["desktop_state", "file_write"],
            "editor_cover" | "editor_lyrics" => vec!["desktop_state", "file_write_on_export"],
            "window_folder" => vec!["desktop_state", "open_explorer"],
            "source_merge_preview" | "online_preview" | "batch_match" => vec!["preview", "network"],
            "batch_apply" => vec!["file_write", "network"],
            "online_stage" | "match_stage" | "review_open" | "review_source" => {
                vec!["desktop_state", "network"]
            }
            "task_begin" | "task_end" | "task_cancel" | "task_status" => vec!["task_state"],
            _ => vec![self.effect.name()],
        };
        let mut schema = json!({
            "command": self.name,
            "operation": self.operation,
            "description": self.summary,
            "execution_modes": execution_modes,
            "side_effects": side_effects,
            "arguments": arguments,
            "requirements": self.requirements(),
            "input": {
                "flag": "--input",
                "type": "object",
                "source": "UTF-8 JSON file or - for stdin",
                "precedence": "Explicit arguments override JSON values.",
                "example": commands::input_example(self.operation)
            },
            "result": commands::result(self.operation),
            "example": format!("music-tag-cli {}", self.example()),
        });
        schema["linux_headless"] = json!(linux_unavailable(self.operation).is_none());
        schema["available"] = json!(true);
        schema["available_modes"] = schema["execution_modes"].clone();
        if cfg!(target_os = "linux") {
            let reason = self.unavailable();
            schema["available"] = json!(reason.is_none());
            if let Some(reason) = reason {
                schema["available_modes"] = json!([]);
                schema["unavailable_reason"] = json!(reason);
            } else {
                schema["available_modes"] = json!(["auto", "headless"]);
            }
        }
        schema
    }

    fn requirements(&self) -> Vec<Value> {
        let mut rules = commands::conditional_requirements(self.operation);
        if self.selection() {
            let key = if matches!(self.operation, "history" | "undo" | "read") {
                "path"
            } else {
                "paths"
            };
            rules.push(json!({"when":{"resolved_mode":"headless"},"required":[key]}));
            let mut choices = vec![
                json!({"required":[key]}),
                json!({"equals":{"selected":true}}),
            ];
            if self.operation == "batch_match" {
                choices.push(json!({"absent":[key],"session":"current selection"}));
            }
            let key = if self.operation == "batch_match" {
                "any_of"
            } else {
                "one_of"
            };
            let mut desktop = json!({"when":{"resolved_mode":"desktop"}});
            desktop[key] = json!(choices);
            rules.push(desktop);
        }
        rules
    }
}

pub(super) fn requires_desktop(operation: &str) -> bool {
    COMMANDS
        .iter()
        .any(|command| command.operation == operation && command.desktop_only())
}

pub(super) fn parse(args: &[String], before_run: impl FnOnce() -> bool) -> Result<Parsed, String> {
    if args.is_empty() {
        return Ok(Parsed::Help(help(&[])?));
    }
    match args[0].as_str() {
        "help" | "--help" | "-h" => return Ok(Parsed::Help(help(&args[1..])?)),
        "schema" | "--schema" => return Ok(Parsed::Schema(schema(&args[1..])?)),
        _ => {}
    }
    if let Some((last, selector)) = args.split_last()
        && matches!(last.as_str(), "--help" | "-h")
        && !selector.iter().any(|word| word == "--")
    {
        return Ok(Parsed::Help(help(selector)?));
    }
    let (command, consumed) = find_command(args).ok_or_else(|| {
        let phrase = args
            .iter()
            .take_while(|arg| !arg.starts_with('-'))
            .cloned()
            .collect::<Vec<_>>()
            .join(" ");
        if phrase.is_empty() {
            format!("Unknown command: {}", args[0])
        } else {
            format!("Unknown command: {phrase}. Run music-tag-cli --help.")
        }
    })?;
    if !before_run() {
        return Ok(Parsed::Declined);
    }
    Ok(Parsed::Run {
        command: command.operation.to_owned(),
        args: Value::Object(parse_arguments(command, &args[consumed..])?),
    })
}

fn find_command(args: &[String]) -> Option<(&'static Command, usize)> {
    if let [group, subcommand, ..] = args {
        let name = format!("{group} {subcommand}");
        if let Some(command) = command_by_name(&name) {
            return Some((command, 2));
        }
    }
    let first = args.first()?.as_str();
    let alias = match first {
        "read" => "tags read",
        "write" => "tags set",
        "history" => "tags history",
        "undo" => "tags undo",
        "recycle" => "files recycle",
        _ => first,
    };
    command_by_name(alias)
        .or_else(|| COMMANDS.iter().find(|command| command.operation == first))
        .map(|command| (command, 1))
}

fn command_by_name(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|command| command.name == name)
}

fn selected_commands(selector: &[String]) -> Result<Vec<&'static Command>, String> {
    if selector.is_empty() {
        return Ok(COMMANDS.iter().collect());
    }
    let phrase = selector.join(" ");
    if let Some(command) = command_by_name(&phrase) {
        return Ok(vec![command]);
    }
    let prefix = format!("{phrase} ");
    let commands: Vec<_> = COMMANDS
        .iter()
        .filter(|command| command.name.starts_with(&prefix))
        .collect();
    if !commands.is_empty() {
        return Ok(commands);
    }
    if let Some((command, count)) = find_command(selector)
        && count == selector.len()
    {
        return Ok(vec![command]);
    }
    Err(format!("Unknown command or command group: {phrase}"))
}

fn schema(selector: &[String]) -> Result<Value, String> {
    Ok(json!({
        "schema_version": 1,
        "program": "music-tag-cli",
        "capabilities": music_tag_core::capabilities(),
        "output": "JSON",
        "global_arguments": [
            {"flag":"--mode","values":["auto","desktop","headless"],"default":"auto"},
            {"flag":"--data-dir","type":"path","description":"Use a specific application data directory."},
            {"flag":"--instance","type":"string","description":"Target a desktop instance."},
            {"flag":"--task","type":"string","description":"Associate the command with an AI task ID."},
            {"flag":"--compact-pictures","type":"boolean","description":"Return Base64 instead of numeric picture arrays. Inputs support either form."},
            {"flag":"--desktop-idle-ms","type":"integer","default":300000,"description":"Desktop idle timeout. Only changed progress extends it."},
            {"flag":"--cancel-wait-ms","type":"integer","default":5000,"description":"Maximum wait for cancellation and final receipt."},
            {"flag":"--request-id","type":"string","description":"Identify an individual command request."},
            {"flag":"--progress","type":"boolean","description":"Emit progress as separate JSON lines on stderr."}
        ],
        "argument_requirements": {
            "required": "This argument is required in every supported execution mode.",
            "when": "Apply the rule only for the given resolved mode, argument values, or presence of named arguments.",
            "any_of": "Supply any listed input or meet a listed session condition.",
            "one_of": "Use only one of the listed inputs.",
            "required_flags": "These options are accepted in place of JSON fields."
        },
        "response": {
            "content_type": "application/json",
            "stream": "stdout",
            "fields": {
                "version": "Response envelope version",
                "ok": "True on complete success",
                "status": "Machine-readable status from exit_codes",
                "command": "Core or desktop operation name",
                "mode": "Resolved execution mode when execution starts",
                "request_id": "Identifier of this request",
                "task_id": "Task identifier, or null",
                "instance": "Desktop instance identifier when available",
                "data": "Operation result, including partial or cancelled results when available",
                "error": "Failure object with code and message when available"
            }
        },
        "exit_codes": [
            {"code":0,"status":"success","description":"The operation completed successfully."},
            {"code":1,"status":"failed","description":"The operation failed."},
            {"code":2,"status":"invalid","description":"The command or its arguments are invalid."},
            {"code":3,"status":"partial","description":"Some changes completed or some sidecar outputs failed. Inspect data before retrying."},
            {"code":4,"status":"unavailable","description":"A session, task, or resource was unavailable, busy, or in conflict."},
            {"code":5,"status":"uncertain","description":"The write state is uncertain. Inspect the file or recovery state before retrying."},
            {"code":130,"status":"cancelled","description":"Execution stopped. Already completed changes may be present in data."}
        ],
        "legacy_json": {
            "usage":"music-tag-cli [--data-dir DIRECTORY] [--request FILE]",
            "input":"One UTF-8 JSON request from FILE or from redirected stdin when no command is given.",
            "request_example":{"command":"info","args":{}},
            "request_optional_fields":["args","request_id"],
            "response":{"success":{"ok":true,"data":{}},"failure":{"ok":false,"error":{"code":"unknown_command","message":"Unknown command"}}},
            "exit_codes":{"0":"Core returned ok=true","1":"Core returned ok=false","2":"Invalid CLI flags or unreadable request file"},
            "execution_mode":"headless"
        },
        "commands": selected_commands(selector)?.into_iter().map(Command::schema).collect::<Vec<_>>(),
    }))
}

fn help(selector: &[String]) -> Result<String, String> {
    let commands = selected_commands(selector)?;
    if commands.len() == 1 && !selector.is_empty() {
        let command = commands[0];
        let mut output = format!(
            "music-tag-cli {} [OPTIONS]\n\n{}\n",
            command.name, command.summary
        );
        if let Some(reason) = command.unavailable() {
            output.push_str(&format!("{reason}\n"));
        }
        output.push_str("\nOptions:\n");
        for field in command.schema()["arguments"]
            .as_array()
            .into_iter()
            .flatten()
        {
            let flag = field["flag"].as_str().unwrap_or_default();
            let kind = field["type"].as_str().unwrap_or_default();
            let description = field["description"].as_str().unwrap_or_default();
            let position = if field["positional"].as_bool() == Some(true) {
                " (also positional)"
            } else {
                ""
            };
            let required = if field["required"] == true {
                " (required)"
            } else {
                ""
            };
            let values = field["values"]
                .as_array()
                .map(|values| {
                    let values: Vec<_> = values
                        .iter()
                        .map(|value| {
                            value
                                .as_str()
                                .map_or_else(|| value.to_string(), str::to_owned)
                        })
                        .collect();
                    format!(" [{}]", values.join(", "))
                })
                .unwrap_or_default();
            let label = if kind == "boolean" {
                flag.to_owned()
            } else {
                format!("{flag} <{kind}>")
            };
            output.push_str(&format!(
                "  {label}  {description}{position}{required}{values}\n"
            ));
        }
        output.push_str(&format!("  --input FILE|-  Read an argument object from JSON.\n\nExample:\n  music-tag-cli {}\n", command.example()));
        return Ok(output);
    }
    let modes = if cfg!(target_os = "linux") {
        "auto|headless"
    } else {
        "auto|desktop|headless"
    };
    let mut output = format!(
        "MusicTag CLI\n\nUsage:\n  music-tag-cli [--mode {modes}] [--task ID] COMMAND [OPTIONS]\n  music-tag-cli help [COMMAND]\n  music-tag-cli schema [COMMAND]\n  music-tag-cli [--data-dir DIRECTORY] --request FILE\n",
    );
    if cfg!(target_os = "linux") {
        output
            .push_str("\nLinux runs headless. Supply explicit file paths instead of --selected.\n");
    }
    output.push_str("\nCommands:\n");
    for command in commands {
        let marker = if command.unavailable().is_some() {
            "[Windows only] "
        } else {
            ""
        };
        output.push_str(&format!(
            "  {:<22} {marker}{}\n",
            command.name, command.summary
        ));
    }
    Ok(output)
}

fn parse_arguments(command: &Command, args: &[String]) -> Result<Map<String, Value>, String> {
    let mut input = None;
    let mut explicit = Map::new();
    let mut tags = Map::new();
    let mut positionals = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        index += 1;
        if arg == "--" {
            positionals.extend(args[index..].iter().map(String::as_str));
            break;
        }
        let Some(raw) = arg.strip_prefix("--") else {
            positionals.push(arg.as_str());
            continue;
        };
        let (flag, inline) = raw
            .split_once('=')
            .map_or((raw, None), |(name, value)| (name, Some(value)));
        match flag {
            "input" => {
                if input.is_some() {
                    return Err("--input may be used once".into());
                }
                input = Some(read_input(option_value(args, &mut index, flag, inline)?)?);
            }
            "json" if inline.is_none() => {}
            "tag" | "set" | "clear" | "untag" | "remove-tag" if command.tag_updates() => {
                let value = option_value(args, &mut index, flag, inline)?;
                edit_tag(command, &mut tags, flag, value)?;
            }
            _ => parse_argument(command, &mut explicit, args, &mut index, flag, inline)?,
        }
    }
    let mut fields = command.fields.iter().filter(|field| field.positional);
    let mut field = fields.next();
    for raw in positionals {
        while field.is_some_and(|field| !field.kind.repeated() && explicit.contains_key(field.name))
        {
            field = fields.next();
        }
        let positional =
            field.ok_or_else(|| format!("Unexpected argument for {}: {raw}", command.name))?;
        let value = positional.kind.parse(raw, positional.name)?;
        insert_argument(&mut explicit, positional, value);
        if !positional.kind.repeated() {
            field = fields.next();
        }
    }
    let mut result = input.unwrap_or_default();
    result.extend(explicit);
    if command.tag_updates() {
        finalize_tags(command, &mut result, tags)?;
    }
    normalize_paths(command, &mut result)?;
    Ok(result)
}

fn option_value<'a>(
    args: &'a [String],
    index: &mut usize,
    flag: &str,
    inline: Option<&'a str>,
) -> Result<&'a str, String> {
    if let Some(value) = inline {
        return Ok(value);
    }
    let value = args
        .get(*index)
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| format!("--{flag} requires a value"))?;
    *index += 1;
    Ok(value)
}

fn read_input(source: &str) -> Result<Map<String, Value>, String> {
    let contents = if source == "-" {
        io::read_to_string(io::stdin().lock())
    } else {
        fs::read_to_string(source)
    }
    .map_err(|error| format!("Cannot read --input {source}: {error}"))?;
    serde_json::from_str(contents.trim_start_matches('\u{feff}'))
        .map_err(|error| format!("--input {source} must contain a JSON object: {error}"))
}

const DESKTOP_SELECTION: Argument = Argument {
    name: "selected",
    kind: Kind::Boolean,
    description: "Use the current selection.",
    default: None,
    positional: false,
};

fn parse_argument(
    command: &Command,
    explicit: &mut Map<String, Value>,
    args: &[String],
    index: &mut usize,
    flag: &str,
    inline: Option<&str>,
) -> Result<(), String> {
    let (name, negated) = flag
        .strip_prefix("no-")
        .map_or((flag, false), |name| (name, true));
    let key = match name {
        "provider" if command.fields.iter().any(|field| field.name == "providers") => {
            "providers".into()
        }
        "field" => "fields".into(),
        "path" | "file"
            if command
                .fields
                .iter()
                .any(|field| field.name == "paths" && field.positional) =>
        {
            "paths".into()
        }
        "file" => "path".into(),
        "line" | "lines" if command.operation == "lyrics_replace_lines" => {
            "selected_indices".into()
        }
        "line" | "lines" => "indices".into(),
        "candidates" if command.operation == "source_merge_preview" => "selected".into(),
        _ => name.replace('-', "_"),
    };
    let field = command
        .fields
        .iter()
        .find(|field| field.name == key)
        .or_else(|| (key == "selected" && command.selection()).then_some(&DESKTOP_SELECTION))
        .ok_or_else(|| format!("Unknown option for {}: --{flag}", command.name))?;
    let source = format!("--{flag}");
    let value = match (field.kind, negated, inline) {
        (Kind::Boolean, true, None) => Value::Bool(false),
        (Kind::Boolean, false, None) => Value::Bool(true),
        (_, true, _) => return Err(format!("{source} is not a negatable flag")),
        (kind, false, inline) => kind.parse(option_value(args, index, flag, inline)?, &source)?,
    };
    insert_argument(explicit, field, value);
    Ok(())
}

fn insert_argument(target: &mut Map<String, Value>, field: &Argument, value: Value) {
    match (target.get_mut(field.name), value) {
        (Some(Value::Array(existing)), Value::Array(mut new)) if field.kind.repeated() => {
            existing.append(&mut new)
        }
        (_, value) => {
            target.insert(field.name.to_owned(), value);
        }
    }
}

fn edit_tag(
    command: &Command,
    tags: &mut Map<String, Value>,
    flag: &str,
    raw: &str,
) -> Result<(), String> {
    let assigning = match flag {
        "tag" => command.name != "tags clear",
        "set" if command.name == "tags clear" => {
            return Err("tags clear cannot assign values".into());
        }
        "set" => true,
        _ => false,
    };
    let (key, value) = if assigning {
        let (key, value) = raw
            .split_once('=')
            .ok_or_else(|| format!("--{flag} expects KEY=VALUE"))?;
        (key, Some(value))
    } else {
        (raw, None)
    };
    if key.is_empty() || key.trim() != key || key.contains('=') || key.chars().any(char::is_control)
    {
        return Err(format!("Invalid tag key: {key:?}"));
    }
    let key = key.to_uppercase();
    if let Some(value) = value {
        let values = tags.entry(key).or_insert(Value::Array(Vec::new()));
        if !values.is_array() {
            *values = Value::Array(Vec::new());
        }
        if let Some(values) = values.as_array_mut() {
            values.push(Value::String(value.to_owned()));
        }
    } else {
        tags.insert(key, Value::Null);
    }
    Ok(())
}

fn finalize_tags(
    command: &Command,
    args: &mut Map<String, Value>,
    tags: Map<String, Value>,
) -> Result<(), String> {
    if !tags.is_empty() {
        args.entry("updates")
            .or_insert_with(|| Value::Object(Map::new()))
            .as_object_mut()
            .ok_or_else(|| "updates must be an object".to_owned())?
            .extend(tags);
    }
    if let Some(flag) = args.remove("clear_all") {
        if !flag.is_boolean() || args.get("clear").is_some_and(|v| v != &flag) {
            return Err("Conflicting or invalid clear flags".into());
        }
        args.insert("clear".to_owned(), flag);
    }
    if args.get("clear").is_some_and(|flag| !flag.is_boolean()) {
        return Err("clear must be a boolean".into());
    }
    if args.get("clear") == Some(&Value::Bool(true))
        && (args.contains_key("updates") || args.contains_key("pictures"))
    {
        return Err("Cannot combine clear-all with updates, named keys or pictures".into());
    }
    if args.get("clear") == Some(&Value::Bool(true)) && command.operation == "editor_set" {
        return Err("Use editor set --clear KEY to clear a specific field".into());
    }
    if command.name == "tags clear" || args.get("clear") == Some(&Value::Bool(true)) {
        for key in args.keys() {
            if !matches!(
                key.as_str(),
                "clear"
                    | "selected"
                    | "paths"
                    | "updates"
                    | "draft"
                    | "keep_modified_time"
                    | "id3v2_version"
                    | "mp3_layers"
                    | "skip_hardlinks"
                    | "source_versions"
                    | "preview_id"
            ) {
                return Err(format!("Unknown or incompatible tags clear input: {key}"));
            }
        }
        if let Some(updates) = args.get("updates") {
            let edits = updates.as_object().ok_or("updates must be an object")?;
            if edits.is_empty()
                || edits
                    .iter()
                    .any(|(k, v)| k.trim().is_empty() || !v.is_null())
            {
                return Err(
                    "Specify at least one tag with a null value for a selective clear".into(),
                );
            }
            args.remove("clear");
        } else if args.get("clear") == Some(&Value::Bool(false)) {
            return Err("Specify which tags to clear".into());
        } else {
            args.insert("clear".into(), Value::Bool(true));
        }
    }
    Ok(())
}

fn absolute_path(value: &mut Value) -> Result<(), String> {
    if let Some(raw) = value.as_str().filter(|raw| !raw.is_empty()) {
        let absolute =
            path::absolute(raw).map_err(|error| format!("Cannot resolve path {raw:?}: {error}"))?;
        let absolute = absolute
            .into_os_string()
            .into_string()
            .map_err(|_| format!("Path is not valid UTF-8: {raw:?}"))?;
        *value = Value::String(absolute);
    }
    Ok(())
}

fn normalize_paths(command: &Command, args: &mut Map<String, Value>) -> Result<(), String> {
    for field in command.fields {
        let Some(value) = args.get_mut(field.name) else {
            continue;
        };
        match field.kind {
            Kind::Path => absolute_path(value)?,
            Kind::Paths => {
                if let Some(paths) = value.as_array_mut() {
                    for path in paths {
                        absolute_path(path)?;
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(versions) = args
        .get_mut("source_versions")
        .and_then(Value::as_object_mut)
    {
        for (raw, version) in std::mem::take(versions) {
            let mut path = Value::String(raw);
            absolute_path(&mut path)?;
            if versions
                .insert(path.as_str().unwrap().to_owned(), version)
                .is_some()
            {
                return Err("Duplicate source_versions path".into());
            }
        }
    }
    for collection in ["items", "matches"] {
        if let Some(items) = args.get_mut(collection).and_then(Value::as_array_mut) {
            for item in items.iter_mut().filter_map(Value::as_object_mut) {
                for field in ["path", "from", "to"] {
                    if let Some(value) = item.get_mut(field) {
                        absolute_path(value)?;
                    }
                }
            }
        }
    }
    if let Some(directory) = args
        .get_mut("settings")
        .and_then(|settings| settings.get_mut("lyrics_directory"))
    {
        absolute_path(directory)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> (String, Value) {
        let args: Vec<String> = args.iter().map(ToString::to_string).collect();
        match parse(&args, || true).unwrap() {
            Parsed::Run { command, args } => (command, args),
            _ => panic!("expected an executable command"),
        }
    }

    #[test]
    fn tag_flags_keep_value_boundaries_and_distinguish_removal() {
        let (command, args) = run(&[
            "tags",
            "set",
            "--selected",
            "--set",
            "ARTIST=One;Two",
            "--set=ARTIST=Three=Four",
            "--untag",
            "comment",
        ]);
        assert_eq!(command, "save");
        assert_eq!(
            args,
            json!({"selected":true,"updates":{"ARTIST":["One;Two","Three=Four"],"COMMENT":null}})
        );

        let (_, args) = run(&["tags", "clear", "song.flac", "--tag", "COMMENT"]);
        assert_eq!(args["updates"], json!({"COMMENT":null}));
        assert!(args.get("clear").is_none());
        assert!(path::Path::new(args["paths"][0].as_str().unwrap()).is_absolute());

        let (_, args) = run(&["tags", "clear", "song.flac"]);
        assert_eq!(args["clear"], true);
    }

    #[test]
    fn desktop_workflow_arguments_map_to_the_shared_commands() {
        let (command, args) = run(&["review", "open", "--preview", "P", "--track", "S"]);
        assert_eq!(command, "review_open");
        assert_eq!(args, json!({"preview":"P","track":"S"}));
        assert_eq!(
            run(&["review", "source", "--candidate", "C"]).1,
            json!({"candidate":"C"})
        );
        assert_eq!(
            run(&["review", "replace", "--lines", "3,7"]).1,
            json!({"indices":[3,7]})
        );
        assert_eq!(
            run(&["match", "apply", "--preview", "P"]).1,
            json!({"preview":"P"})
        );
        assert_eq!(
            run(&["task", "end", "T"]),
            ("task_end".into(), json!({"id":"T"}))
        );
        assert!(requires_desktop("review_open"));
        assert!(!requires_desktop("batch_apply"));
        assert!(!requires_desktop("task_end"));
    }

    #[test]
    fn json_input_paths_are_based_on_the_invoking_directory() {
        let input_path = std::env::temp_dir().join(format!(
            "music-tag-catalog-{}.json",
            music_tag_core::unique_id()
        ));
        fs::write(&input_path, "\u{feff}{\"items\":[{\"from\":\"old.flac\",\"to\":\"出力/new.flac\"}],\"include_sidecars\":true}").unwrap();
        let (command, args) = run(&[
            "organize",
            "apply",
            "--input",
            input_path.to_str().unwrap(),
            "--no-include-sidecars",
        ]);
        fs::remove_file(input_path).unwrap();
        assert_eq!(command, "organize_apply");
        assert_eq!(
            args["items"][0]["from"],
            path::absolute("old.flac").unwrap().to_str().unwrap()
        );
        assert_eq!(
            args["items"][0]["to"],
            path::absolute("出力/new.flac").unwrap().to_str().unwrap()
        );
        assert_eq!(args["include_sidecars"], false);
    }

    #[test]
    fn schema_exposes_the_commands_and_modes_without_opening_the_core() {
        let value = schema(&[]).unwrap();
        let commands = value["commands"].as_array().unwrap();
        let names: std::collections::HashSet<_> = commands
            .iter()
            .map(|command| command["command"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), commands.len());
        let preview = commands
            .iter()
            .find(|command| command["command"] == "match preview")
            .unwrap();
        assert_eq!(preview["operation"], "batch_match");
        assert!(
            preview["arguments"]
                .as_array()
                .unwrap()
                .iter()
                .any(|arg| arg["flag"] == "--selected")
        );
        assert_eq!(
            schema(&["review".into(), "open".into()]).unwrap()["commands"][0]["execution_modes"],
            json!(["auto", "desktop"])
        );
        let review = schema(&["review".into(), "open".into()]).unwrap();
        let review = &review["commands"][0];
        assert_eq!(review["requirements"][0]["forbidden"], json!(["preview"]));
        assert_eq!(
            review["input"]["example"]["candidate"]["provider"],
            "itunes"
        );
        let remap = schema(&["lyrics".into(), "transform".into()]).unwrap();
        let arguments = remap["commands"][0]["arguments"].as_array().unwrap();
        let operation = arguments
            .iter()
            .find(|arg| arg["name"] == "operation")
            .unwrap();
        assert_eq!(operation["required"], true);
        assert!(
            operation["values"]
                .as_array()
                .unwrap()
                .contains(&json!("shift"))
        );
        assert_eq!(value["legacy_json"]["request_example"]["command"], "info");
        assert!(
            value["exit_codes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|status| status["code"] == 130)
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_discovery_distinguishes_headless_commands_from_windows_features() {
        let value = schema(&[]).unwrap();
        let command = |name: &str| {
            value["commands"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["command"] == name)
                .unwrap()
        };
        for name in ["list selected", "review open", "files recycle"] {
            assert_eq!(command(name)["available"], false);
            assert_eq!(command(name)["available_modes"], json!([]));
            assert!(command(name)["unavailable_reason"].is_string());
        }
        for name in [
            "task begin",
            "rename preview",
            "rename transform",
            "tags transform",
            "match preview",
        ] {
            assert_eq!(command(name)["available"], true);
            assert_eq!(
                command(name)["available_modes"],
                json!(["auto", "headless"])
            );
        }
        assert!(
            !command("match preview")["example"]
                .as_str()
                .unwrap()
                .contains("--selected")
        );
        assert!(linux_unavailable("tags_transform_preview").is_none());
    }
}
