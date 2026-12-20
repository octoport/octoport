use std::collections::HashMap;
use futures_lite::StreamExt;
use nusb::hotplug::HotplugEvent;

struct UsbIds {
    vendors: HashMap<u16, String>,
    products: HashMap<(u16, u16), String>,
}

#[tokio::main]
async fn main() {
    let ids = load_ids("usb.ids");
    let mut plugged: HashMap<nusb::DeviceId, String> = HashMap::new();

    for dev in nusb::list_devices().await.unwrap() {
        let name = describe(&dev, &ids);
        println!("already here: {}", name);
        plugged.insert(dev.id(), name);
    }

    let mut watch = nusb::watch_devices().unwrap();

    while let Some(event) = watch.next().await {
        match event {
            HotplugEvent::Connected(dev) => {
                let name = describe(&dev, &ids);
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

fn load_ids(path: &str) -> UsbIds {
    let bytes = std::fs::read(path).unwrap();
    let text = String::from_utf8_lossy(&bytes);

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