use std::process::Command;

use crate::profile::has;

enum Need {
    Nothing,
    Program(&'static str),
    Python(&'static str, &'static str),
}

use Need::*;

// known
const KNOWN: &[(u16, u16, &str, Need)] = &[
    (0x303a, 0, "esp32 board (espressif native usb). flash with esptool at 115200 baud, or mpremote if it runs micropython", Program("esptool")),
    (0x10c4, 0xea60, "cp210x usb-serial chip, usually an esp32 or esp8266 dev board. check with `esptool chip_id`, serial at 115200", Program("esptool")),
    (0x1a86, 0x7523, "ch340 usb-serial chip, usually an arduino clone or esp board. try `esptool chip_id`", Program("esptool")),
    (0x1a86, 0x55d4, "ch9102 usb-serial chip, usually an esp32 dev board. check with `esptool chip_id`, serial at 115200", Program("esptool")),
    (0x0403, 0x6001, "ftdi usb-serial adapter. talk to it with pyserial, ask the user the baud rate if unsure", Python("serial", "pyserial")),
    (0x0403, 0x6015, "ftdi usb-serial adapter. talk to it with pyserial, ask the user the baud rate if unsure", Python("serial", "pyserial")),
    (0x2341, 0, "arduino. use arduino-cli: board list, then compile and upload a sketch", Program("arduino-cli")),
    (0x2a03, 0, "arduino. use arduino-cli: board list, then compile and upload a sketch", Program("arduino-cli")),
    (0x2e8a, 0x0003, "raspberry pi pico in bootsel mode. it shows up as a drive called RPI-RP2, copy a .uf2 file onto it to flash", Nothing),
    (0x2e8a, 0x0005, "raspberry pi pico running micropython. use mpremote (exec, cp, run)", Program("mpremote")),
    (0x2e8a, 0, "raspberry pi pico / rp2040 board. if it runs micropython use mpremote", Program("mpremote")),
    (0x239a, 0, "adafruit board, likely circuitpython. it shows up as a drive called CIRCUITPY, edit code.py on it", Nothing),
    (0x16c0, 0x0483, "teensy. flash with teensy_loader_cli", Program("teensy_loader_cli")),
    (0x0483, 0x374b, "st-link programmer for stm32 boards. use st-flash", Program("st-flash")),
    (0x0483, 0x3748, "st-link programmer for stm32 boards. use st-flash", Program("st-flash")),
    (0x0483, 0xdf11, "stm32 in dfu mode. flash with dfu-util", Program("dfu-util")),
    (0x18d1, 0, "android phone (google). control it with adb, the user may need to allow usb debugging on the phone", Program("adb")),
    (0x04e8, 0x6860, "samsung android phone. control it with adb, the user may need to allow usb debugging on the phone", Program("adb")),
    (0x2717, 0, "xiaomi android phone. control it with adb, the user may need to allow usb debugging on the phone", Program("adb")),
    (0x22b8, 0, "motorola android phone. control it with adb, the user may need to allow usb debugging on the phone", Program("adb")),
    (0x05ac, 0x12a8, "iphone. apple locks it down, only libimobiledevice tools like ideviceinfo work", Program("ideviceinfo")),
    (0x2c7c, 0, "quectel 4g/lte modem. talk to it with AT commands over its serial port", Python("serial", "pyserial")),
];

pub fn hint(vid: u16, pid: u16, kinds: &[&str]) -> Option<String> {
    let exact = KNOWN.iter().find(|(v, p, _, _)| *v == vid && *p == pid);
    let any = KNOWN.iter().find(|(v, p, _, _)| *v == vid && *p == 0);

    let (about, need) = match exact.or(any) {
        Some((_, _, about, need)) => (about.to_string(), need),
        None => kinds.iter().find_map(|kind| by_kind(kind))?,
    };

    Some(format!("{}{}", about, status(need)))
}

fn by_kind(kind: &str) -> Option<(String, &'static Need)> {
    let mac = cfg!(target_os = "macos");
    let (about, need) = match kind {
        "camera" if mac => ("webcam. capture with `ffmpeg -f avfoundation` or opencv", &Program("ffmpeg")),
        "camera" => ("webcam. it's a /dev/video* device, capture with `ffmpeg -f v4l2` or opencv", &Program("ffmpeg")),
        "storage" if mac => ("usb drive. it's mounted under /Volumes", &Nothing),
        "storage" => ("usb drive. find it with lsblk, it's usually mounted under /media", &Nothing),
        "audio" if mac => ("usb audio device. list it with `system_profiler SPAudioDataType`, play with afplay", &Nothing),
        "audio" => ("usb audio device. list it with `aplay -l`, play with aplay", &Nothing),
        "serial" => ("usb serial device. find its port in the serial ports list and talk to it with pyserial", &Python("serial", "pyserial")),
        _ => return None,
    };
    Some((about.to_string(), need))
}

fn status(need: &Need) -> String {
    match need {
        Nothing => String::new(),
        Program(name) => {
            let found = has(name) || has(&format!("{}.py", name));
            format!(". needs {}: {}", name, if found { "installed" } else { "not installed" })
        }
        Python(module, pip) => {
            let check = format!("import importlib.util, sys; sys.exit(0 if importlib.util.find_spec('{}') else 1)", module);
            let found = Command::new("python3").args(["-c", &check]).status().is_ok_and(|s| s.success());
            if found {
                format!(". needs python package {}: installed", pip)
            } else {
                format!(". needs python package {}: not installed", pip)
            }
        }
    }
}

// skip
pub fn boring(kinds: &[&str]) -> bool {
    kinds.iter().all(|kind| matches!(*kind, "hub" | "keyboard" | "mouse" | "input" | "unknown"))
}
