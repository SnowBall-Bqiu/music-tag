use std::{
    io::{Read, Write},
    path::PathBuf,
};

mod cli;

fn main() {
    std::process::exit(cli::run());
}

fn legacy(args: Vec<String>) -> i32 {
    let mut root = None;
    let mut request = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" | "--request" => {
                let Some(value) = args.next() else {
                    eprintln!("{arg} needs a value");
                    return 2;
                };
                if arg == "--data-dir" {
                    root = Some(PathBuf::from(value));
                } else {
                    match std::fs::read_to_string(value) {
                        Ok(text) => request = Some(text),
                        Err(error) => {
                            eprintln!("{error}");
                            return 2;
                        }
                    }
                }
            }
            _ => {
                eprintln!("Unknown argument: {arg}");
                return 2;
            }
        }
    }
    let request = request.unwrap_or_else(|| {
        let mut input = String::new();
        let _ = std::io::stdin().read_to_string(&mut input);
        input
    });
    let response = match music_tag_core::Application::new(root) {
        Ok(app) => app.execute_json(&request),
        Err(error) => serde_json::json!({"ok":false,"error":error}).to_string(),
    };
    let _ = std::io::stdout().write_all(response.as_bytes());
    if serde_json::from_str::<serde_json::Value>(&response)
        .ok()
        .and_then(|v| v["ok"].as_bool())
        != Some(true)
    {
        return 1;
    }
    0
}
