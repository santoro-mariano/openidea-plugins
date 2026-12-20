use crate::catalog::PicoSettings;
use openidea_plugin::{Error, host};
use serde_json::{Value, json};

pub fn prepare(request: &str, project: &host::Project) -> Result<String, Error> {
    let mut msg: Value =
        serde_json::from_str(request).map_err(|_| Error::Invalid("Invalid request".into()))?;
    if msg["op"] != "flash" || msg["provider"] != "pico" {
        return Ok(request.to_owned());
    }
    let target = msg["target"].as_str().ok_or("Missing Pico target")?;
    if !target.contains(':') && target.to_ascii_lowercase().ends_with(".uf2") {
        if let Some(fields) = msg.as_object_mut() {
            fields.remove("picoSettings");
        }
    } else {
        msg["picoSettings"] = json!(settings(project)?);
    }
    Ok(msg.to_string())
}

fn settings(project: &host::Project) -> Result<PicoSettings, Error> {
    let defaults = PicoSettings {
        verify: true,
        execute: true,
        ..Default::default()
    };
    let bytes = match project.read_bytes(".cargo/config.toml") {
        Ok(bytes) => bytes,
        Err(Error::NotFound(_)) => return Ok(defaults),
        Err(e) => return Err(e),
    };
    let config = std::str::from_utf8(&bytes)
        .map_err(|_| "Invalid UTF-8 in .cargo/config.toml")?
        .parse::<toml_edit::DocumentMut>()
        .map_err(|_| "Invalid .cargo/config.toml")?;
    let target = config
        .get("build")
        .and_then(|b| b.get("target"))
        .and_then(|v| v.as_str());
    let Some(value) = config
        .get("target")
        .and_then(|t| {
            target
                .and_then(|key| t.get(key))
                .or_else(|| t.get(r#"cfg(all(target_arch = "arm", target_os = "none"))"#))
        })
        .and_then(|t| t.get("runner"))
    else {
        return Ok(defaults);
    };
    let cmd = if let Some(text) = value.as_str() {
        shlex::split(text).ok_or("Invalid runner")?
    } else {
        value
            .as_array()
            .ok_or("Invalid runner")?
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or("Invalid runner")?
    };

    let invalid = "Expected a picotool load ELF runner in .cargo/config.toml";
    let mut words = cmd.iter().map(String::as_str);
    if words.next() != Some("picotool") || words.next() != Some("load") {
        return Err(invalid.into());
    }
    let mut settings = PicoSettings::default();
    while let Some(flag) = words.next() {
        match flag {
            "-u" | "--update" => settings.update = true,
            "-v" | "--verify" => settings.verify = true,
            "-x" | "--execute" => settings.execute = true,
            "-t" if words.next() == Some("elf") => settings.elf = true,
            _ => return Err(invalid.into()),
        }
    }
    Ok(settings)
}
