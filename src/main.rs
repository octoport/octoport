use std::collections::HashMap;
use futures_lite::StreamExt;
use nusb::hotplug::HotplugEvent;

#[tokio::main]
async fn main() {
    let mut plugged: HashMap<nusb::DeviceId, String> = HashMap::new();

    for dev in nusb::list_devices().await.unwrap() {
        let name = describe(&dev);
        println!("already here: {}", name);
        plugged.insert(dev.id(), name);
    }

    let mut watch = nusb::watch_devices().unwrap();

    while let Some(event) = watch.next().await {
        match event {
            HotplugEvent::Connected(dev) => {
                let name = describe(&dev);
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

fn describe(dev: &nusb::DeviceInfo) -> String {
    format!(
        "{:04x}:{:04x} {} [{}]",
        dev.vendor_id(),
        dev.product_id(),
        dev.product_string().unwrap_or("unknown"),
        kind(dev)
    )
}

fn kind(dev: &nusb::DeviceInfo) -> &'static str {
    let mut class = dev.class();
    if class == 0x00 || class == 0xef {
        if let Some(iface) = dev.interfaces().next() {
            class = iface.class();
        }
    }
    match class {
        0x01 => "audio",
        0x02 | 0x0a => "serial",
        0x03 => "input",
        0x08 => "storage",
        0x09 => "hub",
        0x0e => "camera",
        0xe0 => "wireless",
        0xff => "custom",
        _ => "unknown",
    }
}