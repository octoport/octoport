use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_lite::stream;
use nusb::hotplug::HotplugEvent;
use tokio::sync::mpsc::UnboundedSender;

use crate::devices;

const IDS: &[u8] = include_bytes!("../usb.ids");

pub type Devices = Arc<Mutex<HashMap<nusb::DeviceId, Device>>>;

#[derive(Clone)]
pub struct Device {
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub kinds: Vec<&'static str>,
    pub boring: bool,
}

impl Device {
    pub fn line(&self) -> String {
        match devices::hint(self.vid, self.pid, &self.kinds) {
            Some(hint) => format!("{} ({})", self.name, hint),
            None => self.name.clone(),
        }
    }
}

pub struct UsbIds {
    vendors: HashMap<u16, String>,
    products: HashMap<(u16, u16), String>,
}

pub fn watch(devices: Devices, ids: UsbIds, plugged: UnboundedSender<Device>) {
    let Ok(watcher) = nusb::watch_devices() else {
        println!("  can't watch for usb changes");
        return;
    };

    for event in stream::block_on(watcher) {
        match event {
            HotplugEvent::Connected(dev) => {
                let device = describe(&dev, &ids);
                println!("\n+ {}", device.name);
                devices.lock().unwrap().insert(dev.id(), device.clone());
                if device.boring {
                    crate::agent::prompt("> ");
                } else {
                    let _ = plugged.send(device);
                }
            }
            HotplugEvent::Disconnected(id) => {
                if let Some(device) = devices.lock().unwrap().remove(&id) {
                    println!("\n- {}", device.name);
                    crate::agent::prompt("> ");
                }
            }
        }
    }
}

pub fn describe(dev: &nusb::DeviceInfo, ids: &UsbIds) -> Device {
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

    let kinds = kinds(dev);
    Device {
        name: format!("{:04x}:{:04x} {} - {} [{}]", vid, pid, maker, product, kinds.join(", ")),
        vid,
        pid,
        boring: devices::boring(&kinds),
        kinds,
    }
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
