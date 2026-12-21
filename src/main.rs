use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

mod agent;
mod setup;
mod usb;

#[tokio::main]
async fn main() {
    // brain
    let wants_setup = std::env::args().any(|arg| arg == "setup");
    let config = match setup::load() {
        Some(config) if !wants_setup => config,
        _ => setup::run().await,
    };

    if config.provider != "anthropic" {
        println!("{} isn't wired up yet, that's the next step. run `octoport setup` and pick anthropic for now.", config.provider);
        return;
    }

    // scan
    let ids = usb::load_ids();
    let devices: usb::Devices = Arc::new(Mutex::new(HashMap::new()));
    for dev in nusb::list_devices().await.unwrap() {
        let name = usb::describe(&dev, &ids);
        println!("  {}", name);
        devices.lock().unwrap().insert(dev.id(), name);
    }

    // watch
    let watched = devices.clone();
    std::thread::spawn(move || usb::watch(watched, ids));

    let client = reqwest::Client::new();
    let mut history: Vec<Value> = Vec::new();
    let mut input = BufReader::new(tokio::io::stdin()).lines();

    println!("\noctoport is watching. plug stuff in and tell me what to do.\n");

    loop {
        agent::prompt("> ");
        let Some(line) = input.next_line().await.unwrap() else { break };
        if line.trim().is_empty() {
            continue;
        }

        let plugged: Vec<String> = devices.lock().unwrap().values().cloned().collect();
        let message = format!("usb devices plugged in:\n{}\n\n{}", plugged.join("\n"), line);
        history.push(json!({ "role": "user", "content": message }));

        // agent
        for _ in 0..10 {
            let reply = agent::ask(&client, &config, &history).await;

            if reply["stop_reason"] == "max_tokens" {
                println!("[reply got cut off: max_tokens]");
            }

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
                        let output = agent::run(&block["input"], &mut input).await;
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
