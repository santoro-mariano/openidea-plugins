use crate::upload::Provider;
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub type Devices = BTreeMap<String, String>;
pub fn entries(path: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
}
pub fn ports() -> Devices {
    let ids: BTreeMap<_, _> = entries(Path::new("/dev/serial/by-id"))
        .filter_map(|p| Some((p.canonicalize().ok()?, p.file_name()?.to_str()?.to_owned())))
        .collect();
    entries(Path::new("/dev"))
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?;
            if !(name.starts_with("ttyACM") || name.starts_with("ttyUSB"))
                || !p.symlink_metadata().ok()?.file_type().is_char_device()
            {
                return None;
            }
            Some((p.to_str()?.into(), ids.get(&p).cloned().unwrap_or_default()))
        })
        .collect()
}
pub fn unique(ports: Devices, id: &str) -> Option<String> {
    let mut matches = ports
        .into_iter()
        .filter(|(_, uid)| !id.is_empty() && uid == id);
    let entry = matches.next()?;
    matches.next().is_none().then_some(entry.0)
}
fn attr(p: &Path, key: &str) -> Option<String> {
    Some(fs::read_to_string(p.join(key)).ok()?.trim().to_owned())
}
fn usb(root: &Path, provider: Provider) -> Devices {
    entries(root)
        .filter_map(|p| {
            let vid = attr(&p, "idVendor")?;
            let pid = attr(&p, "idProduct")?;
            let bus = attr(&p, "busnum")?.parse::<u16>().ok()?;
            let address = attr(&p, "devnum")?.parse::<u16>().ok()?;
            let key = p.file_name()?.to_str()?;
            let serial = attr(&p, "serial").unwrap_or_else(|| key.into());
            let usb = format!("{bus}:{address}");
            match provider {
                Provider::Pico if vid == "2e8a" => {
                    let chip = match pid.as_str() {
                        "0003" => "RP2040",
                        "000f" => "RP2350",
                        _ => return None,
                    };
                    Some((usb.clone(), format!("{chip} · USB {usb} · {serial}")))
                }
                Provider::Dfu
                    if entries(&p).any(|i| {
                        i.file_name().is_some_and(|name| {
                            name.to_string_lossy().starts_with(&format!("{key}:"))
                        }) && attr(&i, "bInterfaceClass")
                            .is_some_and(|c| c.eq_ignore_ascii_case("fe"))
                            && attr(&i, "bInterfaceSubClass").as_deref() == Some("01")
                            && attr(&i, "bInterfaceProtocol").as_deref() == Some("02")
                    }) =>
                {
                    Some((key.into(), format!("{vid}:{pid} · USB {usb} · {serial}")))
                }
                _ => None,
            }
        })
        .collect()
}
pub fn list(provider: Provider) -> Devices {
    match provider {
        Provider::Pico | Provider::Dfu => usb(Path::new("/sys/bus/usb/devices"), provider),
        _ => ports()
            .into_iter()
            .filter_map(|(path, id)| {
                let m = fs::symlink_metadata(&path).ok()?;
                let label = if id.is_empty() { "USB serial" } else { &id };
                let stamp = format!("{}.{:09}", m.ctime(), m.ctime_nsec());
                Some((path.clone(), format!("{path} · {label} · {stamp}")))
            })
            .collect(),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boot_modes() {
        let dir = crate::linux::fixture();
        for (addr, pid, mode) in [
            ("1", "0003", "01"),
            ("2", "000f", "01"),
            ("3", "0009", "02"),
        ] {
            let p = dir.path().join(addr);
            let i = p.join(format!("{addr}:1.0"));
            fs::create_dir_all(&i).unwrap();
            for (k, v) in [
                ("idVendor", "2e8a"),
                ("idProduct", pid),
                ("busnum", "1"),
                ("devnum", addr),
            ] {
                fs::write(p.join(k), v).unwrap();
            }
            for (k, v) in [
                ("bInterfaceClass", "fe"),
                ("bInterfaceSubClass", "01"),
                ("bInterfaceProtocol", mode),
            ] {
                fs::write(i.join(k), v).unwrap();
            }
        }
        let pico = usb(dir.path(), Provider::Pico);
        assert_eq!(pico.len(), 2);
        assert!(pico["1:1"].contains("RP2040") && pico["1:2"].contains("RP2350"));
        assert_eq!(
            usb(dir.path(), Provider::Dfu).keys().collect::<Vec<_>>(),
            ["3"]
        );
    }
    #[test]
    fn reconnect_only_by_unique_id() {
        let ports = Devices::from([
            ("a".into(), "id".into()),
            ("b".into(), "id".into()),
            ("c".into(), "other".into()),
        ]);
        assert_eq!(unique(ports.clone(), "id"), None);
        assert_eq!(unique(ports.clone(), ""), None);
        assert_eq!(unique(ports, "other"), Some("c".into()));
    }
}
