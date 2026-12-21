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
    let wants_setup = std::env::args().any(|arg| arg == "setup" || arg == "--setup");
    let config = match setup::load() {
        Some(config) if !wants_setup => config,
        _ => setup::run().await,
    };

    if config.provider == "ollama" {
        setup::warm(&config.model).await;
    }

    // scan
    let ids = usb::load_ids();
    let devices: usb::Devices = Arc::new(Mutex::new(HashMap::new()));
    match nusb::list_devices().await {
        Ok(list) => {
            for dev in list {
                let name = usb::describe(&dev, &ids);
                println!("  {}", name);
                devices.lock().unwrap().insert(dev.id(), name);
            }
        }
        Err(err) => println!("  can't read usb devices ({})", err),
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
        let list = if plugged.is_empty() { "none".to_string() } else { plugged.join("\n") };
        let message = format!("usb devices plugged in:\n{}\n\nuser:\n{}", list, line);
        history.push(json!({ "role": "user", "content": message }));

        // agent
        for _ in 0..10 {
            if !agent::step(&client, &config, &mut history, &mut input).await {
                break;
            }
        }
    }
}
