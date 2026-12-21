use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::io::{BufReader, Lines, Stdin};

use crate::setup::Config;

pub type Input = Lines<BufReader<Stdin>>;

const SYSTEM: &str = "you are octoport, running on the user's mac. \
hardware gets plugged into this mac and your job is to make it do whatever the user asks. \
every message comes with the list of usb devices plugged in right now. \
for anything that isn't usb (displays, audio, bluetooth) look it up yourself, e.g. with system_profiler. \
use the run tool to write and run bash or python3 scripts. keep them short. \
scripts that need to keep going (a window, a loop) are fine: after 15 seconds they're left running in the background and you get the output so far. \
if something fails, read the error and fix it. \
when you're done, reply in one or two short sentences.";

pub async fn ask(client: &reqwest::Client, config: &Config, history: &[Value]) -> Value {
    let body = json!({
        "model": config.model,
        "max_tokens": 16000,
        "system": SYSTEM,
        "tools": [{
            "name": "run",
            "description": "run a bash or python3 script on this mac and get back what it printed",
            "input_schema": {
                "type": "object",
                "properties": {
                    "language": { "type": "string", "enum": ["bash", "python"] },
                    "code": { "type": "string" }
                },
                "required": ["language", "code"]
            }
        }],
        "messages": history,
    });

    client
        .post("https://api.anthropic.com/v1/messages")
        .header("x-api-key", &config.key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

pub async fn run(input: &Value, lines: &mut Input) -> String {
    let language = input["language"].as_str().unwrap_or("bash");
    let code = input["code"].as_str().unwrap_or("");

    println!("--- {} ---\n{}\n---", language, code);

    // risky
    if risky(code) {
        prompt("run it? [enter = yes, n = no] ");
        let answer = lines.next_line().await.unwrap().unwrap_or_default();
        if answer.trim() == "n" {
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
