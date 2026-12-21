use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_lite::stream;
use nusb::hotplug::HotplugEvent;

const IDS: &[u8] = include_bytes!("../usb.ids");

pub type Devices = Arc<Mutex<HashMap<nusb::DeviceId, String>>>;

pub struct UsbIds {
    vendors: HashMap<u16, String>,
    products: HashMap<(u16, u16), String>,
}

pub fn watch(devices: Devices, ids: UsbIds) {
    let Ok(watcher) = nusb::watch_devices() else {
        println!("  can't watch for usb changes");
        return;
    };

    for event in stream::block_on(watcher) {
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

pub fn describe(dev: &nusb::DeviceInfo, ids: &UsbIds) -> String {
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

pub fn load_ids() -> UsbIds {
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
