use std::collections::HashMap;
use futures_lite::StreamExt;
use nusb::hotplug::HotplugEvent;

#[tokio::main]
async fn main() {
    let mut plugged: HashMap<nusb::DeviceId, String> = HashMap::new();

    for dev in nusb::list_devices().await.unwrap() {
        let name = dev.product_string().unwrap_or("unknown").to_string();
        println!("already here: {}", name);
        plugged.insert(dev.id(), name);
    }

    let mut watch = nusb::watch_devices().unwrap();

    while let Some(event) = watch.next().await {
        match event {
            HotplugEvent::Connected(dev) => {
                let name = dev.product_string().unwrap_or("unknown").to_string();
                println!("+ {}", name);
                plugged.insert(dev.id(), name);
            }
            HotplugEvent::Disconnected(id) => {
                if let Some(name) = plugged.remove(&id) {
                    println!("- {}", name);
                }
            }
        }
    }
}