use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_lite::stream;
use nusb::hotplug::HotplugEvent;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader, Lines, Stdin};

const MODEL: &str = "claude-sonnet-5-5";
const IDS: &[u8] = include_bytes!("../usb.ids");

const SYSTEM: &str = "you are octoport, running on the user's mac. \
hardware gets plugged into this mac and your job is to make it do whatever the user asks. \
every message comes with the list of usb devices plugged in right now. \
for anything that isn't usb (displays, audio, bluetooth) look it up yourself, e.g. with system_profiler. \
use the run tool to write and run bash or python3 scripts. keep them short. \
scripts that need to keep going (a window, a loop) are fine: after 15 seconds they're left running in the background and you get the output so far. \
if something fails, read the error and fix it. \
when you're done, reply in one or two short sentences.";

type Devices = Arc<Mutex<HashMap<nusb::DeviceId, String>>>;
type Displays = Arc<Mutex<Vec<String>>>;
type Input = Lines<BufReader<Stdin>>;

struct UsbIds {
    vendors: HashMap<u16, String>,
    products: HashMap<(u16, u16), String>,
}

#[tokio::main]
async fn main() {
    let key = std::fs::read_to_string("api.txt").expect("put your api key in api.txt").trim().to_string();
    let auto = std::env::args().any(|arg| arg == "--auto");
    let ids = load_ids();
    let devices: Devices = Arc::new(Mutex::new(HashMap::new()));

    // scan
    for dev in nusb::list_devices().await.unwrap() {
        let name = describe(&dev, &ids);
        println!("  {}", name);
        devices.lock().unwrap().insert(dev.id(), name);
    }

    let displays: Displays = Arc::new(Mutex::new(list_displays()));
    for name in displays.lock().unwrap().iter() {
        println!("  display: {}", name);
    }

    // watch
    let watched = devices.clone();
    std::thread::spawn(move || watch(watched, ids));
    let watched = displays.clone();
    std::thread::spawn(move || watch_displays(watched));

    let client = reqwest::Client::new();
    let mut history: Vec<Value> = Vec::new();
    let mut input = BufReader::new(tokio::io::stdin()).lines();

    println!("\noctoport is watching. plug stuff in and tell me what to do.");
    if auto {
        println!("auto mode: scripts run without asking, unless they look risky.");
    }
    println!();

    loop {
        prompt("> ");
        let Some(line) = input.next_line().await.unwrap() else { break };
        if line.trim().is_empty() {
            continue;
        }

        let plugged: Vec<String> = devices.lock().unwrap().values().cloned().collect();
        let screens = displays.lock().unwrap().join("\n");
        let message = format!(
            "usb devices plugged in:\n{}\n\ndisplays connected:\n{}\n\n{}",
            plugged.join("\n"),
            screens,
            line
        );
        history.push(json!({ "role": "user", "content": message }));

        // agent
        for _ in 0..10 {
            let reply = ask(&client, &key, &history).await;

            if let Some(err) = reply.get("error") {
                println!("api error: {}", err["message"]);
                history.clear();
                break;
            }

            let content = reply["content"].clone();
            history.push(json!({ "role": "assistant", "content": content }));

            let mut results = Vec::new();
            for block in content.as_array().unwrap() {
                match block["type"].as_str() {
                    Some("text") => println!("\n{}\n", block["text"].as_str().unwrap_or("")),
                    Some("tool_use") => {
                        let output = run(&block["input"], &mut input, auto).await;
                        results.push(json!({
                            "type": "tool_result",
                            "tool_use_id": block["id"],
                            "content": output,
                        }));
                    }
                    _ => {}
                }
            }

            if results.is_empty() {
                break;
            }
            history.push(json!({ "role": "user", "content": results }));
        }
    }
}

async fn ask(client: &reqwest::Client, key: &str, history: &[Value]) -> Value {
    let body = json!({
        "model": MODEL,
        "max_tokens": 4096,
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
        .header("x-api-key", key)
        .header("anthropic-version", "2023-06-01")
        .json(&body)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap()
}

async fn run(input: &Value, lines: &mut Input, auto: bool) -> String {
    let language = input["language"].as_str().unwrap_or("bash");
    let code = input["code"].as_str().unwrap_or("");

    println!("--- {} ---\n{}\n---", language, code);

    // confirm
    if !auto || risky(code) {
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
        "wipe", "factory", "pm uninstall", "pm clear", "flash",
    ];
    words.iter().any(|word| code.contains(word))
}

fn watch(devices: Devices, ids: UsbIds) {
    for event in stream::block_on(nusb::watch_devices().unwrap()) {
        match event {
            HotplugEvent::Connected(dev) => {
                let name = describe(&dev, &ids);
                println!("\n+ {}", name);
                devices.lock().unwrap().insert(dev.id(), name);
            }
            HotplugEvent::Disconnected(id) => {
                if let Some(name) = devices.lock().unwrap().remove(&id) {
                    println!("\n- {}", name);
                }
            }
        }
    }
}

fn watch_displays(displays: Displays) {
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let now = list_displays();

        let mut known = displays.lock().unwrap();
        for name in &now {
            if !known.contains(name) {
                println!("\n+ display: {}", name);
            }
        }
        for name in known.iter() {
            if !now.contains(name) {
                println!("\n- display: {}", name);
            }
        }
        *known = now;
    }
}

fn list_displays() -> Vec<String> {
    let Ok(out) = std::process::Command::new("system_profiler")
        .args(["SPDisplaysDataType", "-json"])
        .output()
    else {
        return Vec::new();
    };

    let info: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let mut names = Vec::new();

    for gpu in info["SPDisplaysDataType"].as_array().into_iter().flatten() {
        for screen in gpu["spdisplays_ndrvs"].as_array().into_iter().flatten() {
            if let Some(name) = screen["_name"].as_str() {
                names.push(name.to_string());
            }
        }
    }

    names
}

fn describe(dev: &nusb::DeviceInfo, ids: &UsbIds) -> String {
    let vid = dev.vendor_id();
    let pid = dev.product_id();

    let maker = match ids.vendors.get(&vid) {
        Some(name) => name.as_str(),
        None => dev.manufacturer_string().unwrap_or("unknown maker"),
    };

    let product = match dev.product_string() {
        Some(name) => name,
        None => match ids.products.get(&(vid, pid)) {
            Some(name) => name.as_str(),
            None => "unknown device",
        },
    };

    format!("{:04x}:{:04x} {} - {} [{}]", vid, pid, maker, product, kinds(dev).join(", "))
}

fn kinds(dev: &nusb::DeviceInfo) -> Vec<&'static str> {
    let mut found = Vec::new();

    for iface in dev.interfaces() {
        let k = kind(iface.class(), iface.protocol());
        if !found.contains(&k) {
            found.push(k);
        }
    }

    // fallback
    if found.is_empty() {
        found.push(kind(dev.class(), dev.protocol()));
    }

    found
}

fn kind(class: u8, protocol: u8) -> &'static str {
    match (class, protocol) {
        (0x03, 1) => "keyboard",
        (0x03, 2) => "mouse",
        (0x03, _) => "input",
        (0x01, _) => "audio",
        (0x02, _) | (0x0a, _) => "serial",
        (0x06, _) => "media",
        (0x08, _) => "storage",
        (0x09, _) => "hub",
        (0x0e, _) => "camera",
        (0x11, _) => "display adapter",
        (0xe0, _) => "wireless",
        (0xff, _) => "custom",
        _ => "unknown",
    }
}

fn load_ids() -> UsbIds {
    let text = String::from_utf8_lossy(IDS);

    let mut ids = UsbIds {
        vendors: HashMap::new(),
        products: HashMap::new(),
    };
    let mut vendor = 0;

    for line in text.lines() {
        // classes
        if line.starts_with("C ") {
            break;
        }
        if line.starts_with('#') || line.trim().is_empty() || line.starts_with("\t\t") {
            continue;
        }

        if let Some(rest) = line.strip_prefix('\t') {
            if let Some((id, name)) = parse_line(rest) {
                ids.products.insert((vendor, id), name);
            }
        } else if let Some((id, name)) = parse_line(line) {
            vendor = id;
            ids.vendors.insert(id, name);
        }
    }

    ids
}

fn parse_line(line: &str) -> Option<(u16, String)> {
    let (id, name) = line.split_once("  ")?;
    let id = u16::from_str_radix(id, 16).ok()?;
    Some((id, name.trim().to_string()))
}

fn last_chars(text: &str, n: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = chars.len().saturating_sub(n);
    chars[start..].iter().collect()
}

fn prompt(text: &str) {
    print!("{}", text);
    std::io::stdout().flush().unwrap();
}