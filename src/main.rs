use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

mod agent;
mod devices;
mod profile;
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
                let device = usb::describe(&dev, &ids);
                println!("  {}", device.name);
                devices.lock().unwrap().insert(dev.id(), device);
            }
        }
        Err(err) => println!("  can't read usb devices ({})", err),
    }

    // watch
    let (plug_tx, mut plug_rx) = tokio::sync::mpsc::unbounded_channel();
    let watched = devices.clone();
    std::thread::spawn(move || usb::watch(watched, ids, plug_tx));

    let client = reqwest::Client::new();
    let mut history: Vec<Value> = Vec::new();
    let mut input = BufReader::new(tokio::io::stdin()).lines();

    println!("\noctoport is watching. plug stuff in and tell me what to do.\n");

    loop {
        agent::prompt("> ");

        let message = tokio::select! {
            line = input.next_line() => {
                let Some(line) = line.unwrap() else { break };
                if line.trim().chars().all(|c| c.is_control()) {
                    continue;
                }
                format!("{}\n\nuser:\n{}", context(&devices), line)
            }
            Some(first) = plug_rx.recv() => {
                // settle
                tokio::time::sleep(Duration::from_millis(1500)).await;
                let mut new = vec![first.line()];
                while let Ok(more) = plug_rx.try_recv() {
                    new.push(more.line());
                }
                format!(
                    "{}\n\njust plugged in (octoport noticed this, the user didn't type anything):\n{}\n\n\
                    in one short sentence, say what it is and suggest one useful or fun thing to do with it. \
                    ask before doing it. don't run any tools yet.",
                    context(&devices),
                    new.join("\n")
                )
            }
        };

        profile::refresh();
        history.push(json!({ "role": "user", "content": message }));

        // agent
        for _ in 0..10 {
            if !agent::step(&client, &config, &mut history, &mut input).await {
                break;
            }
        }
    }
}

fn context(devices: &usb::Devices) -> String {
    let plugged: Vec<String> = devices.lock().unwrap().values().map(|device| device.line()).collect();
    let list = if plugged.is_empty() { "none".to_string() } else { plugged.join("\n") };
    let ports = profile::serial_ports();
    let ports = if ports.is_empty() { "none".to_string() } else { ports.join(", ") };
    format!("usb devices plugged in:\n{}\n\nserial ports: {}", list, ports)
}
