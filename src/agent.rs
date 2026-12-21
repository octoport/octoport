use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::io::{BufReader, Lines, Stdin};

use crate::setup::Config;

pub type Input = Lines<BufReader<Stdin>>;

static NO_THINKING: AtomicBool = AtomicBool::new(false);

fn system(config: &Config) -> String {
    let os = match std::env::consts::OS {
        "macos" => "macos",
        "linux" => "linux",
        other => other,
    };

    // hints
    let hints = match os {
        "macos" => "for things that aren't usb (displays, audio, bluetooth) use system_profiler. serial ports are /dev/cu.*",
        "linux" => "for things that aren't usb (displays, audio, disks) look in /sys, or use lsblk, aplay -l, or v4l2-ctl. serial ports are /dev/ttyUSB* and /dev/ttyACM*",
        _ => "",
    };

    format!(
        "you are octoport. octoport is an open source program that lets an ai control the hardware plugged into a computer. you are that ai. under the hood you're {model}, through {provider}.

you're running on {os} ({arch}). the user talks to you in a terminal. here's what this computer has, checked just now:
{profile}

all the normal commands work. some devices say which program or python package they need and whether it's installed. if something you need isn't installed, don't try to use it: tell the user the install command (with the package manager above, or pip3 for python packages) and ask if they want you to run it.

every user message starts with the usb devices plugged in right now and the serial ports. octoport made that list, so trust it. don't run scripts to look for usb devices. if it says none, nothing is plugged in over usb. some devices come with a note in brackets saying what they are and how to talk to them, follow it.

only use the run tool when the user wants something done on the computer or with a device. for greetings, chat, or questions about you, just answer in words, no tools.

when you do use it, write short bash or python3 scripts. {hints}. scripts that keep going (a window, a loop) are fine: after 15 seconds they keep running in the background and you get the output so far. if something fails, read the error and fix it.

if asked what you are or what you can do: you're octoport, you can see what's plugged in and write code to control it, like showing things on a screen, reading a sensor, or talking to a board over serial.

keep replies to one or two short sentences.",
        arch = std::env::consts::ARCH,
        profile = crate::profile::get().details,
        model = config.model,
        provider = config.provider,
    )
}

const TOOL_DESCRIPTION: &str = "run a bash or python3 script on this computer and get back what it printed";

fn tool_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "language": { "type": "string", "enum": ["bash", "python"] },
            "code": { "type": "string" }
        },
        "required": ["language", "code"]
    })
}

// round
pub async fn step(client: &reqwest::Client, config: &Config, history: &mut Vec<Value>, input: &mut Input) -> bool {
    if config.provider == "anthropic" {
        anthropic_step(client, config, history, input).await
    } else {
        openai_step(client, config, history, input).await
    }
}

async fn anthropic_step(client: &reqwest::Client, config: &Config, history: &mut Vec<Value>, input: &mut Input) -> bool {
    let body = json!({
        "model": config.model,
        "max_tokens": 16000,
        "stream": true,
        "system": system(config),
        "tools": [{
            "name": "run",
            "description": TOOL_DESCRIPTION,
            "input_schema": tool_schema(),
        }],
        "messages": history,
    });

    // thinking
    let mut body = body;
    if !NO_THINKING.load(Ordering::Relaxed) {
        body["thinking"] = json!({ "type": "adaptive", "display": "summarized" });
    }

    let request = client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", &config.key)
        .header("anthropic-version", "2023-06-01")
        .json(&body);

    let mut blocks: Vec<Value> = Vec::new();
    let mut partial: Vec<String> = Vec::new();
    let mut stop_reason = String::new();
    let mut error = None;

    let result = stream(request, |event| match event["type"].as_str() {
        Some("content_block_start") => {
            let block = event["content_block"].clone();
            if block["type"] == "text" {
                println!();
            }
            if block["type"] == "thinking" {
                show("\n\x1b[2m");
            }
            blocks.push(block);
            partial.push(String::new());
        }
        Some("content_block_delta") => {
            let i = event["index"].as_u64().unwrap_or(0) as usize;
            let delta = &event["delta"];
            if let Some(text) = delta["text"].as_str() {
                if let Some(block) = blocks.get_mut(i) {
                    let old = block["text"].as_str().unwrap_or("").to_string();
                    // trim
                    let text = if old.is_empty() { text.trim_start() } else { text };
                    show(text);
                    block["text"] = json!(old + text);
                }
            }
            // thinking
            if let Some(thought) = delta["thinking"].as_str() {
                show(thought);
                if let Some(block) = blocks.get_mut(i) {
                    append(block, "thinking", thought);
                }
            }
            if let Some(signature) = delta["signature"].as_str() {
                if let Some(block) = blocks.get_mut(i) {
                    append(block, "signature", signature);
                }
            }
            if let Some(json_part) = delta["partial_json"].as_str() {
                if let Some(text) = partial.get_mut(i) {
                    text.push_str(json_part);
                }
            }
        }
        Some("content_block_stop") => {
            let i = event["index"].as_u64().unwrap_or(0) as usize;
            if let Some(block) = blocks.get_mut(i) {
                match block["type"].as_str() {
                    Some("tool_use") => block["input"] = serde_json::from_str(&partial[i]).unwrap_or(json!({})),
                    Some("thinking") => show("\x1b[0m\n"),
                    Some("text") => println!("\n"),
                    _ => {}
                }
            }
        }
        Some("message_delta") => {
            stop_reason = event["delta"]["stop_reason"].as_str().unwrap_or("").to_string();
        }
        Some("error") => {
            error = Some(event["error"]["message"].as_str().unwrap_or("unknown error").to_string());
        }
        _ => {}
    })
    .await;

    if let Some(err) = result.err().or(error) {
        // fallback
        if err.contains("thinking") && !NO_THINKING.swap(true, Ordering::Relaxed) {
            return true;
        }
        println!("api error: {}", err);
        history.clear();
        return false;
    }

    if stop_reason == "max_tokens" {
        println!("[reply got cut off: max_tokens]");
    }

    // unsigned
    blocks.retain(|block| block["type"] != "thinking" || !block["signature"].as_str().unwrap_or("").is_empty());
    history.push(json!({ "role": "assistant", "content": blocks }));

    let mut results = Vec::new();
    for block in &blocks {
        if block["type"] == "tool_use" {
            let output = run(&block["input"], input).await;
            results.push(json!({
                "type": "tool_result",
                "tool_use_id": block["id"],
                "content": output,
            }));
        }
    }

    if results.is_empty() {
        return false;
    }
    history.push(json!({ "role": "user", "content": results }));
    true
}

// openai
async fn openai_step(client: &reqwest::Client, config: &Config, history: &mut Vec<Value>, input: &mut Input) -> bool {
    let mut messages = vec![json!({ "role": "system", "content": system(config) })];
    messages.extend(history.iter().cloned());

    let body = json!({
        "model": config.model,
        "max_tokens": 16000,
        "stream": true,
        "messages": messages,
        "tools": [{
            "type": "function",
            "function": {
                "name": "run",
                "description": TOOL_DESCRIPTION,
                "parameters": tool_schema(),
            }
        }],
    });

    let request = if config.provider == "ollama" {
        client.post("http://localhost:11434/v1/chat/completions")
    } else {
        client
            .post("https://openrouter.ai/api/v1/chat/completions")
            .bearer_auth(&config.key)
    };

    let mut text = String::new();
    let mut calls: Vec<Value> = Vec::new();
    let mut finish = String::new();
    let mut thinking = false;
    let mut tagged = false;
    let mut error = None;

    let result = stream(request.json(&body), |event| {
        if let Some(err) = event.get("error") {
            error = Some(err["message"].as_str().or(err.as_str()).unwrap_or("unknown error").to_string());
            return;
        }

        let choice = &event["choices"][0];
        let delta = &choice["delta"];

        // thinking
        let reasoning = delta["reasoning"].as_str().or(delta["reasoning_content"].as_str());
        if let Some(thought) = reasoning.filter(|thought| !thought.is_empty()) {
            if !thinking {
                show("\n\x1b[2m");
                thinking = true;
            }
            show(thought);
        }

        if let Some(piece) = delta["content"].as_str().filter(|piece| !piece.is_empty()) {
            let mut piece = piece.to_string();

            // tags
            if piece.contains("<think>") {
                piece = piece.replace("<think>", "");
                tagged = true;
                if !thinking {
                    show("\n\x1b[2m");
                    thinking = true;
                }
            }
            if tagged {
                match piece.find("</think>") {
                    Some(end) => {
                        show(&piece[..end]);
                        piece = piece[end + "</think>".len()..].to_string();
                        tagged = false;
                    }
                    None => {
                        show(&piece);
                        piece.clear();
                    }
                }
            }
            if text.is_empty() {
                piece = piece.trim_start().to_string();
            }

            if !piece.is_empty() {
                if thinking {
                    print!("\x1b[0m\n");
                    thinking = false;
                }
                if text.is_empty() {
                    println!();
                }
                show(&piece);
                text.push_str(&piece);
            }
        }

        // calls
        for part in delta["tool_calls"].as_array().cloned().unwrap_or_default() {
            let i = part["index"].as_u64().unwrap_or(calls.len() as u64) as usize;
            while calls.len() <= i {
                calls.push(json!({ "id": "", "type": "function", "function": { "name": "", "arguments": "" } }));
            }
            let call = &mut calls[i];
            if let Some(id) = part["id"].as_str() {
                call["id"] = json!(id);
            }
            if let Some(name) = part["function"]["name"].as_str() {
                call["function"]["name"] = json!(name);
            }
            let args = &part["function"]["arguments"];
            let piece = match args.as_str() {
                Some(s) => s.to_string(),
                None if args.is_object() => args.to_string(),
                None => String::new(),
            };
            let old = call["function"]["arguments"].as_str().unwrap_or("").to_string();
            call["function"]["arguments"] = json!(old + &piece);
        }

        if let Some(reason) = choice["finish_reason"].as_str() {
            finish = reason.to_string();
        }
    })
    .await;

    if thinking {
        print!("\x1b[0m\n");
    }
    if !text.is_empty() {
        println!("\n");
    }

    if let Some(err) = result.err().or(error) {
        println!("api error: {}", err);
        history.clear();
        return false;
    }

    if finish == "length" {
        println!("[reply got cut off: max_tokens]");
    }

    // clean
    let mut saved = json!({ "role": "assistant", "content": if text.is_empty() { Value::Null } else { json!(text) } });
    if !calls.is_empty() {
        saved["tool_calls"] = json!(calls);
    }
    history.push(saved);

    for call in &calls {
        let raw = call["function"]["arguments"].as_str().unwrap_or("{}");
        let args: Value = serde_json::from_str(raw).unwrap_or_default();

        let output = run(&args, input).await;
        history.push(json!({
            "role": "tool",
            "tool_call_id": call["id"],
            "content": output,
        }));
    }

    !calls.is_empty()
}

// sse
async fn stream(request: reqwest::RequestBuilder, mut on_event: impl FnMut(Value)) -> Result<(), String> {
    let mut res = request
        .send()
        .await
        .map_err(|err| format!("couldn't reach the model ({})", err))?;

    if !res.status().is_success() {
        let status = res.status();
        let body: Value = res.json().await.unwrap_or_default();
        let err = &body["error"];
        let text = err["message"].as_str().or(err.as_str()).unwrap_or("no details");
        return Err(format!("{} ({})", text, status));
    }

    let mut buffer: Vec<u8> = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(|err| format!("stream broke ({})", err))? {
        buffer.extend_from_slice(&chunk);

        while let Some(end) = buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buffer.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let Some(data) = line.trim().strip_prefix("data:") else { continue };
            let data = data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            if let Ok(event) = serde_json::from_str::<Value>(data) {
                on_event(event);
            }
        }
    }

    Ok(())
}

fn append(block: &mut Value, field: &str, more: &str) {
    let old = block[field].as_str().unwrap_or("").to_string();
    block[field] = json!(old + more);
}

fn show(text: &str) {
    print!("{}", text);
    std::io::stdout().flush().unwrap();
}

pub async fn run(input: &Value, lines: &mut Input) -> String {
    let language = input["language"].as_str().unwrap_or("bash");
    let code = input["code"].as_str().unwrap_or("");

    println!("--- {} ---\n{}\n---", language, code);

    // risky
    if risky(code) {
        prompt("run it? [enter = yes, n = no] ");
        let answer = lines.next_line().await.unwrap().unwrap_or_default();
        if answer.trim().to_lowercase().starts_with('n') {
            return "the user said no to running this".to_string();
        }
    }

    // files
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
    let ext = if language == "python" { "py" } else { "sh" };
    let script = std::env::temp_dir().join(format!("octoport-{}.{}", stamp, ext));
    let log = std::env::temp_dir().join(format!("octoport-{}.log", stamp));
    std::fs::write(&script, code).unwrap();
    let out = std::fs::File::create(&log).unwrap();

    let program = if language == "python" { "python3" } else { "bash" };
    let mut child = tokio::process::Command::new(program)
        .arg(&script)
        .env("PYTHONUNBUFFERED", "1")
        .stdout(out.try_clone().unwrap())
        .stderr(out)
        .spawn()
        .unwrap();

    let status = match tokio::time::timeout(Duration::from_secs(15), child.wait()).await {
        Ok(Ok(status)) => format!("finished ({})", status),
        _ => format!("still running in the background (pid {})", child.id().unwrap_or(0)),
    };

    let printed = std::fs::read_to_string(&log).unwrap_or_default();
    let printed = last_chars(&printed, 4000);
    println!("[{}]\n{}", status, printed);

    format!("{}\noutput:\n{}", status, printed)
}

fn risky(code: &str) -> bool {
    let words = [
        "sudo", "rm -r", "rm -f", "diskutil", "mkfs", "dd if", "reboot", "shutdown",
        "wipe", "factory", "pm uninstall", "pm clear", "flash", ".octoport", "api.txt",
    ];
    words.iter().any(|word| code.contains(word))
}

fn last_chars(text: &str, n: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(n);
    chars[start..].iter().collect()
}

pub fn prompt(text: &str) {
    print!("{}", text);
    std::io::stdout().flush().unwrap();
}
