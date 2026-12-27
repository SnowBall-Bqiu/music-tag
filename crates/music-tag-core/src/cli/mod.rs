mod catalog;
mod desktop;
mod local;
mod outcome;

use catalog::Parsed;
use music_tag_core::error::{Error, Result};
use serde_json::{Value, json};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
extern "C" fn interrupt(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::Relaxed);
}

#[cfg(windows)]
unsafe extern "system" fn interrupt(signal: u32) -> i32 {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if matches!(signal, CTRL_BREAK_EVENT | CTRL_C_EVENT) {
        INTERRUPTED.store(true, Ordering::Relaxed);
        return 1;
    }
    0
}

#[derive(Default)]
struct Options {
    root: PathBuf,
    mode: String,
    instance: Option<String>,
    task: Option<String>,
    request: String,
    progress: bool,
    compact_pictures: bool,
    desktop_idle_ms: u64,
    cancel_wait_ms: u64,
}

fn usage(message: impl Into<String>) -> Error {
    Error::new("usage", message)
}

impl Options {
    fn parse(&mut self, argv: &[String]) -> Result<Vec<String>> {
        let mut args = argv.iter().cloned().peekable();
        let mut command = Vec::new();
        self.mode = "auto".to_owned();
        self.request = music_tag_core::unique_id();
        self.desktop_idle_ms = 300_000;
        self.cancel_wait_ms = 5_000;
        let mut directory = None;
        while let Some(arg) = args.next() {
            if arg == "--" {
                command.push(arg);
                command.extend(args);
                break;
            }
            let (flag, inline) = arg
                .split_once('=')
                .map_or((arg.as_str(), None), |(flag, value)| (flag, Some(value)));
            let routing = matches!(
                inline.or_else(|| args.peek().map(String::as_str)),
                Some("auto" | "desktop" | "headless")
            );
            let mut value = || {
                inline
                    .map(str::to_owned)
                    .or_else(|| args.next())
                    .filter(|v| !v.is_empty() && !v.starts_with("--"))
                    .ok_or_else(|| usage(format!("{flag} needs a value")))
            };
            match flag {
                "--mode" if routing => {
                    self.mode = value()?;
                }
                "--data-dir" => directory = Some(PathBuf::from(value()?)),
                "--instance" => self.instance = Some(value()?),
                "--task" => self.task = Some(value()?),
                "--request-id" => self.request = value()?,
                "--desktop-idle-ms" | "--cancel-wait-ms" => {
                    let n = value()?
                        .parse::<u64>()
                        .ok()
                        .filter(|n| (100..=86_400_000).contains(n))
                        .ok_or_else(|| {
                            usage(format!("{flag} must be 100 to 86400000 milliseconds"))
                        })?;
                    if flag == "--desktop-idle-ms" {
                        self.desktop_idle_ms = n;
                    } else {
                        self.cancel_wait_ms = n;
                    }
                }
                "--progress" if inline.is_none() => self.progress = true,
                "--compact-pictures" if inline.is_none() => self.compact_pictures = true,
                "--json" if inline.is_none() => {}
                _ => command.push(arg),
            }
        }
        if self.request.len() > 128 || self.request.chars().any(char::is_control) {
            return Err(usage("Invalid request ID"));
        }
        self.root = match directory {
            Some(path) => std::path::absolute(path)?,
            None => std::env::current_exe()?
                .parent()
                .ok_or_else(|| usage("No program directory"))?
                .to_owned(),
        };
        Ok(command)
    }

    fn route(&mut self, command: &str, args: &Value) -> Result<Value> {
        if command == "desktop_instances" {
            return Ok(json!({"ok":true,"data":{"instances":desktop::instances(&self.root)?}}));
        }
        if matches!(command, "task_cancel" | "task_end" | "task_status") {
            if let Some(id) = args["id"].as_str() {
                if self.task.as_deref().is_some_and(|other| other != id) {
                    return Err(usage("Conflicting task IDs"));
                }
                self.task = Some(id.to_owned());
            }
            if self.task.is_none() {
                return Err(usage("Supply a task ID"));
            }
        }
        if command == "task_begin" && self.task.is_some() {
            return Err(usage("task begin creates a new ID"));
        }
        // A task never migrates to a different instance, even when the original
        // desktop closes between the preview and commit commands.
        if let Some(id) = &self.task {
            if let Some((owner, _)) = id.split_once('.') {
                if self.mode == "headless" || self.instance.as_ref().is_some_and(|v| v != owner) {
                    return Err(usage("Desktop task belongs to a different instance"));
                }
                self.instance = Some(owner.to_owned());
            } else if id.starts_with("h-") && self.mode != "desktop" {
                self.mode = "headless".to_owned();
            } else {
                return Err(usage("Use the task_id returned by task begin"));
            }
        }
        if self.mode == "headless" && self.instance.is_some() {
            return Err(usage("An instance requires desktop mode"));
        }
        if self.mode != "headless" {
            let mut instances = desktop::instances(&self.root)?;
            if let Some(id) = &self.instance {
                instances.retain(|item| &item.instance == id);
            }
            if instances.len() > 1 {
                return Err(Error::new(
                    "ambiguous_instance",
                    "Multiple desktops. Use desktop instances and --instance ID",
                ));
            }
            if let Some(instance) = instances.pop() {
                self.mode = "desktop".to_owned();
                self.instance = Some(instance.instance.clone());
                return desktop::execute(self, &instance, command, args);
            }
            if self.mode == "desktop" || self.instance.is_some() {
                return Err(Error::new(
                    "desktop_unavailable",
                    if cfg!(windows) {
                        "The requested Riffden session is unavailable"
                    } else {
                        "Riffden desktop requires Windows. Use --mode headless with explicit files."
                    },
                ));
            }
        }
        self.mode = "headless".to_owned();
        if catalog::requires_desktop(command)
            || args["selected"] == true
            || (command == "batch_apply" && args["preview"].is_string())
        {
            return Err(Error::new(
                "desktop_required",
                if cfg!(windows) {
                    "Open Riffden to use this session command, or pass explicit files and data"
                } else {
                    "This command or selection requires the Windows desktop. Use headless commands with explicit files and data."
                },
            ));
        }
        #[cfg(target_os = "linux")]
        if let Some(reason) = catalog::linux_unavailable(command) {
            return Err(Error::new("platform", reason));
        }
        local::execute(self, command, args)
    }
}

fn is_legacy(argv: &[String]) -> bool {
    let mut args = argv.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--request" => return true,
            "--data-dir" => {
                args.next();
            }
            _ => return false,
        }
    }
    !std::io::stdin().is_terminal()
}

fn confirm_terminal(root: &std::path::Path) -> bool {
    use std::io::{self, Write};

    // Pipes carry structured data for automation. Never consume JSON as a reply.
    // A stored local choice is enforced by the core for every caller.
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() || !io::stderr().is_terminal() {
        return true;
    }
    match music_tag_core::network_choice(root) {
        Ok(choice) if matches!(choice.as_str(), "local" | "online") => return true,
        Ok(_) => (),
        Err(error) => {
            eprintln!("{error}");
            return false;
        }
    }
    let mut err = io::stderr().lock();
    let Some(choice) = read_terminal_notice(&mut io::stdin().lock(), &mut err)
        .ok()
        .flatten()
    else {
        return false;
    };
    match music_tag_core::save_network_choice(root, choice) {
        Ok(()) => true,
        Err(error) => {
            let _ = writeln!(err, "{error}");
            false
        }
    }
}

fn chinese_terminal() -> bool {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(locale) = std::env::var(key)
            && !locale.is_empty()
        {
            return locale.to_ascii_lowercase().starts_with("zh");
        }
    }
    #[cfg(windows)]
    {
        // SAFETY: This read-only query takes no arguments and returns a LANGID.
        let language = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
        language & 0x03ff == 0x04
    }
    #[cfg(not(windows))]
    false
}

fn read_terminal_notice(
    input: &mut impl std::io::BufRead,
    output: &mut impl std::io::Write,
) -> std::io::Result<Option<&'static str>> {
    // Use the same documents as the desktop prompt and the release packages.
    let notice = if chinese_terminal() {
        include_str!("../../../../COPYRIGHT.md")
    } else {
        include_str!("../../../../COPYRIGHT.en.md")
    };
    let mut reply = String::new();
    let mut rows = 0;
    for line in notice.lines() {
        // Keep paragraphs together, reserving space for the prompt on an 80x24 terminal.
        let width: usize = line.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
        let height = width.div_ceil(72).max(1);
        if rows > 0 && rows + height > 16 {
            write!(output, "\n退出 / Quit [q] · 下一页 / Next [Enter] ")?;
            output.flush()?;
            reply.clear();
            if input.read_line(&mut reply)? == 0 || !reply.trim().is_empty() {
                return Ok(None);
            }
            rows = 0;
        }
        writeln!(output, "{line}")?;
        rows += height;
    }
    writeln!(
        output,
        "在线查询会发送搜索词、作品标识或图片请求。仅本地模式会阻止在线资料、封面和更新请求。\n\
         Online queries send search terms, IDs or image requests. Local mode blocks lookups, downloads and update checks.\n\
         保存选择后不再提醒。 / Your choice is saved in this data directory and you won't be prompted again."
    )?;
    write!(
        output,
        "确认并继续 / Continue [y] · 仅本地 / Local [l] · 退出 / Exit [Enter] "
    )?;
    output.flush()?;
    reply.clear();
    input.read_line(&mut reply)?;
    Ok(terminal_choice(&reply))
}

fn terminal_choice(reply: &str) -> Option<&'static str> {
    match reply.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" | "确认" => Some("online"),
        "l" | "local" | "本地" => Some("local"),
        _ => None,
    }
}

pub(super) fn run() -> i32 {
    let Ok(argv) = std::env::args_os()
        .skip(1)
        .map(|arg| arg.into_string())
        .collect::<std::result::Result<Vec<_>, _>>()
    else {
        return outcome::print(
            &Options::default(),
            "",
            &Value::Null,
            Err(usage("Arguments and file paths must be valid UTF-8")),
        );
    };
    let mut options = Options::default();
    if is_legacy(&argv) {
        // Keep legacy stdin and request-file automation entirely non-interactive.
        if std::io::stdin().is_terminal()
            && std::io::stdout().is_terminal()
            && std::io::stderr().is_terminal()
        {
            if let Err(e) = options.parse(&argv) {
                eprintln!("{e}");
                return 2;
            }
            if !confirm_terminal(&options.root) {
                return 130;
            }
        }
        return crate::legacy(argv);
    }
    let parsed = options
        .parse(&argv)
        .and_then(|args| catalog::parse(&args, || confirm_terminal(&options.root)).map_err(usage));
    let (command, mut args) = match parsed {
        Ok(Parsed::Declined) => return 130,
        Ok(Parsed::Help(help)) => {
            println!("{help}");
            return 0;
        }
        Ok(Parsed::Schema(schema)) => {
            println!("{schema}");
            return 0;
        }
        Ok(Parsed::Run { command, args }) => (command, args),
        Err(error) => return outcome::print(&options, "", &Value::Null, Err(error)),
    };
    // The handler only sets a flag. All IO and cancellation run outside it.
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(interrupt), 1);
    }
    #[cfg(target_os = "linux")]
    {
        // SAFETY: the handler has C linkage, static lifetime and only sets an atomic.
        let previous =
            unsafe { libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t) };
        if previous == libc::SIG_ERR {
            return outcome::print(
                &options,
                &command,
                &args,
                Err(std::io::Error::last_os_error().into()),
            );
        }
    }
    if matches!(
        command.as_str(),
        "rename_preview"
            | "organize_preview"
            | "filename_transform_preview"
            | "filename_tags_preview"
            | "tags_transform_preview"
            | "tags_redecode_preview"
    ) {
        args["versioned_preview"] = Value::Bool(true);
    }
    let response = options.route(&command, &args);
    outcome::print(&options, &command, &args, response)
}

#[cfg(test)]
mod notice_tests {
    use super::{Parsed, catalog, read_terminal_notice, terminal_choice};

    #[test]
    fn require_an_explicit_terminal_confirmation() {
        for input in ["Y\r\n", " yes ", "确认"] {
            assert_eq!(terminal_choice(input), Some("online"));
        }
        for input in ["L\r\n", "local", "本地"] {
            assert_eq!(terminal_choice(input), Some("local"));
        }
        for input in ["", "\n", "N", "同意吗", "yes please", "{\"accepted\":true}"] {
            assert_eq!(terminal_choice(input), None);
        }
    }

    #[test]
    fn notice_rejects_early_choices_and_requires_all_pages() {
        for early in ["", "q\n", "y\n", "l\n", "\n\ny\n"] {
            let mut output = Vec::new();
            assert_eq!(
                read_terminal_notice(&mut early.as_bytes(), &mut output).unwrap(),
                None
            );
            let text = String::from_utf8(output).unwrap();
            assert!(text.contains("Next [Enter]"));
            assert!(!text.contains("Continue [y]"));
        }
        let mut pages = Vec::new();
        let replies = "\n".repeat(64);
        assert_eq!(
            read_terminal_notice(&mut replies.as_bytes(), &mut pages).unwrap(),
            None
        );
        let text = String::from_utf8(pages).unwrap();
        let count = text.matches("Next [Enter]").count();
        assert!(count > 2);
        let tail = text.rfind("API").unwrap();
        assert!(tail < text.find("Continue [y]").unwrap());
        for (response, expected) in [("y", "online"), ("l", "local")] {
            let replies = format!("{}{response}\n", "\n".repeat(count));
            let mut output = Vec::new();
            assert_eq!(
                read_terminal_notice(&mut replies.as_bytes(), &mut output).unwrap(),
                Some(expected)
            );
            assert_eq!(String::from_utf8(output).unwrap(), text);
        }
    }

    #[test]
    fn notice_is_before_input_and_never_blocks_documentation() {
        let args = ["settings", "set", "--input", "missing-usage-test.json"].map(String::from);
        assert!(matches!(
            catalog::parse(&args, || false),
            Ok(Parsed::Declined)
        ));
        for flag in ["--help", "schema"] {
            assert!(catalog::parse(&[flag.into()], || panic!("Unexpected prompt")).is_ok());
        }
    }
}
