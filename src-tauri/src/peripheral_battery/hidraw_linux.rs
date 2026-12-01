//! Bateria de headsets HyperX no Linux via `/dev/hidraw*` (feature reports).
//!
//! O kernel não expõe bateria desses dongles em `power_supply`, então o Pulse
//! fala o mesmo protocolo do Windows (`hid_protocol`) direto no hidraw. Abrir o
//! nó exige permissão: o pacote `.deb` instala uma regra udev (`uaccess`) que
//! libera o acesso ao usuário da sessão sem root.

use super::{
    hid_protocol::{
        build_stinger_core_batt_feature, build_stinger_core_conn_feature,
        hyperx_accepts_collection, lookup_hyperx_model, parse_stinger_core_batt_response,
        parse_stinger_core_conn_response, HidBatteryReading, HyperXProtocol,
    },
    PeripheralBatteryDevice, PeripheralKind, PeripheralTransport,
};
use std::{
    fs::{self, File, OpenOptions},
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::Path,
    thread,
    time::Duration,
};

const HIDRAW_CLASS_DIR: &str = "/sys/class/hidraw";
/// Tamanho do feature report (id + 62 bytes) declarado no descritor do dongle.
const STINGER_FEATURE_LEN: usize = 63;

const IOC_WRITE_READ: u64 = 3;

/// `_IOC(_IOC_WRITE | _IOC_READ, 'H', nr, len)` de `linux/hidraw.h`.
const fn hid_ioctl(nr: u64, len: usize) -> u64 {
    (IOC_WRITE_READ << 30) | ((len as u64) << 16) | ((b'H' as u64) << 8) | nr
}

fn set_feature(file: &File, report: &[u8]) -> bool {
    let req = hid_ioctl(0x06, report.len());
    // SAFETY: `report` é um buffer válido de `report.len()` bytes, lido pelo kernel.
    unsafe { libc::ioctl(file.as_raw_fd(), req as _, report.as_ptr()) >= 0 }
}

fn get_feature(file: &File, report_id: u8, len: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; len];
    buf[0] = report_id;
    let req = hid_ioctl(0x07, buf.len());
    // SAFETY: `buf` é um buffer válido de `len` bytes, escrito pelo kernel.
    let rc = unsafe { libc::ioctl(file.as_raw_fd(), req as _, buf.as_mut_ptr()) };
    (rc >= 0).then_some(buf)
}

struct HidrawNode {
    node: String,
    vid: u16,
    pid: u16,
    product: String,
}

/// `HID_ID=0003:000003F0:00000A8E` → (vid, pid).
fn parse_hid_id(value: &str) -> Option<(u16, u16)> {
    let mut parts = value.trim().split(':');
    let _bus = parts.next()?;
    let vid = u32::from_str_radix(parts.next()?, 16).ok()?;
    let pid = u32::from_str_radix(parts.next()?, 16).ok()?;
    Some((u16::try_from(vid).ok()?, u16::try_from(pid).ok()?))
}

fn list_hidraw_nodes() -> Vec<HidrawNode> {
    let Ok(entries) = fs::read_dir(HIDRAW_CLASS_DIR) else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let uevent = entry.path().join("device/uevent");
        let Ok(text) = fs::read_to_string(&uevent) else {
            continue;
        };
        let mut ids = None;
        let mut product = String::new();
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("HID_ID=") {
                ids = parse_hid_id(v);
            } else if let Some(v) = line.strip_prefix("HID_NAME=") {
                product = v.trim().to_owned();
            }
        }
        if let Some((vid, pid)) = ids {
            nodes.push(HidrawNode {
                node: format!("/dev/{name}"),
                vid,
                pid,
                product,
            });
        }
    }
    nodes.sort_by(|a, b| a.node.cmp(&b.node));
    nodes
}

fn open_rw(path: &str) -> Result<File, std::io::Error> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(Path::new(path))
}

fn query_stinger_core(
    file: &File,
    strict_hp_header: bool,
    label: &str,
    diagnostics: &mut Vec<String>,
) -> Option<HidBatteryReading> {
    if !set_feature(file, &build_stinger_core_conn_feature(STINGER_FEATURE_LEN)) {
        diagnostics.push(format!("{label}: SetFeature(conn) falhou"));
        return None;
    }
    thread::sleep(Duration::from_millis(20));
    let conn = get_feature(file, 0xFF, STINGER_FEATURE_LEN)?;
    match parse_stinger_core_conn_response(&conn) {
        Some(true) => {}
        Some(false) => {
            return Some(HidBatteryReading::disconnected(
                "Headset desligado ou fora do alcance do dongle USB.",
            ));
        }
        None => return None,
    }

    if !set_feature(file, &build_stinger_core_batt_feature(STINGER_FEATURE_LEN)) {
        diagnostics.push(format!("{label}: SetFeature(batt) falhou"));
        return Some(HidBatteryReading::unavailable(
            None,
            "Não foi possível solicitar leitura de bateria ao dongle HyperX.",
        ));
    }
    for _ in 0..10 {
        thread::sleep(Duration::from_millis(20));
        let Some(resp) = get_feature(file, 0xFF, STINGER_FEATURE_LEN) else {
            continue;
        };
        if let Some(reading) = parse_stinger_core_batt_response(&resp, strict_hp_header) {
            return Some(reading);
        }
        if !strict_hp_header {
            break;
        }
    }
    Some(HidBatteryReading::unavailable(
        None,
        "O dongle HyperX não concluiu a telemetria de bateria a tempo.",
    ))
}

/// Lê os headsets HyperX suportados. Hoje só a família Stinger Core (a mesma
/// do Windows); os demais protocolos entram quando houver aparelho para validar.
pub fn collect_hyperx(diagnostics: &mut Vec<String>) -> Vec<PeripheralBatteryDevice> {
    let mut devices = Vec::new();
    for node in list_hidraw_nodes() {
        let Some(spec) = lookup_hyperx_model(node.vid, node.pid) else {
            continue;
        };
        let strict = match spec.protocol {
            HyperXProtocol::StingerCoreHp => true,
            HyperXProtocol::StingerCoreKingston => false,
            _ => continue,
        };
        if !hyperx_accepts_collection(spec, 0xFF00, 0x0001, 0, 0, STINGER_FEATURE_LEN as u16) {
            continue;
        }
        let id = format!("hyperx-{:04x}-{:04x}", node.vid, node.pid);
        if devices.iter().any(|d: &PeripheralBatteryDevice| d.id == id) {
            continue;
        }
        let label = format!("HyperX {:04X}:{:04X} ({})", node.vid, node.pid, node.node);
        let file = match open_rw(&node.node) {
            Ok(f) => f,
            Err(err) => {
                diagnostics.push(format!("{label}: sem acesso ao hidraw ({err})"));
                continue;
            }
        };
        // Cada interface do dongle é um nó; só a de telemetria (0xFF00) responde.
        let Some(reading) = query_stinger_core(&file, strict, &label, diagnostics) else {
            continue;
        };
        let name = if node.product.is_empty() {
            spec.name.to_owned()
        } else {
            node.product.clone()
        };
        let source = match reading.discrete_note {
            Some(note) => format!("HyperX HID via hidraw ({note})"),
            None => "HyperX HID via hidraw".to_owned(),
        };
        let (connected, charging, battery_percent) = reading.into_capability();
        devices.push(PeripheralBatteryDevice {
            id,
            name,
            hardware_name: None,
            custom_name: None,
            kind: PeripheralKind::Headset,
            transport: PeripheralTransport::UsbHid,
            connected,
            charging,
            battery_percent,
            source,
        });
    }
    devices
}

/// Há dispositivo suportado cujo hidraw não pode ser aberto (falta a regra udev)?
pub fn has_inaccessible_supported_device() -> bool {
    list_hidraw_nodes()
        .iter()
        .any(|n| lookup_hyperx_model(n.vid, n.pid).is_some() && open_rw(&n.node).is_err())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_numbers_match_linux_hidraw_header() {
        // HIDIOCSFEATURE(63) / HIDIOCGFEATURE(63) em x86_64/aarch64.
        assert_eq!(hid_ioctl(0x06, 63), 0xC03F_4806);
        assert_eq!(hid_ioctl(0x07, 63), 0xC03F_4807);
    }

    #[test]
    fn parses_hid_id() {
        assert_eq!(
            parse_hid_id("0003:000003F0:00000A8E"),
            Some((0x03F0, 0x0A8E))
        );
        assert_eq!(parse_hid_id("lixo"), None);
    }
}
