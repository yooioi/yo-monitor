use serde::{Deserialize, Serialize};
use std::{io, path::Path};
use winreg::{enums::*, RegKey};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE: &str = "yo-monitor";
const LEGACY: &str = "DesktopMonitor";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Normal,
    Silent,
}

fn command(exe: &Path, mode: Mode) -> io::Result<String> {
    let path = exe.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    let suffix = if mode == Mode::Silent {
        " --silent"
    } else {
        ""
    };
    let value = format!("\"{path}\"{suffix}");
    if value.encode_utf16().count() >= 260 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(value)
}

fn read(key: &RegKey, exe: &Path) -> io::Result<Mode> {
    read_named(key, exe, VALUE)
}

fn read_named(key: &RegKey, exe: &Path, name: &str) -> io::Result<Mode> {
    let value: String = match key.get_value(name) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Mode::Off),
        other => other?,
    };
    for mode in [Mode::Normal, Mode::Silent] {
        if command(exe, mode).is_ok_and(|s| s.eq_ignore_ascii_case(&value)) {
            return Ok(mode);
        }
    }
    Ok(Mode::Off)
}

pub fn current() -> io::Result<Mode> {
    match RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Mode::Off),
        key => read(&key?, &std::env::current_exe()?),
    }
}

fn save(key: &RegKey, exe: &Path, mode: Mode) -> io::Result<()> {
    if mode == Mode::Off {
        if read(key, exe)? != Mode::Off {
            key.delete_value(VALUE)?;
        }
    } else {
        key.set_value(VALUE, &command(exe, mode)?)?;
    }
    if read(key, exe)? != mode {
        return Err(io::Error::other("Startup setting did not persist"));
    }
    Ok(())
}

// Only migrate a previous installation in this same directory.
fn migrate(key: &RegKey, exe: &Path) -> io::Result<()> {
    let mode = read_named(key, &exe.with_file_name("desktop-monitor.exe"), LEGACY)?;
    if mode == Mode::Off {
        return Ok(());
    }
    match key.get_raw_value(VALUE) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => save(key, exe, mode)?,
        Err(err) => return Err(err),
        Ok(_) if read(key, exe)? != mode => return Ok(()),
        Ok(_) => {}
    }
    key.delete_value(LEGACY)
}

pub fn migrate_startup() -> io::Result<()> {
    use winreg::enums::{KEY_QUERY_VALUE, KEY_SET_VALUE};
    let exe = std::env::current_exe()?;
    if exe.file_name() != Some(std::ffi::OsStr::new("yo-monitor.exe")) {
        return Ok(());
    }
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_SET_VALUE)?;
    migrate(&key, &exe)
}

pub fn set(mode: Mode) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
    save(&key, &std::env::current_exe()?, mode)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_round_trip_without_changing_startup() {
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let name = format!(r"Software\YoMonitorTest-{}", std::process::id());
        let (key, _) = root.create_subkey(&name).unwrap();
        let path = Path::new(r"C:\应用 程序\yo-monitor.exe");
        for mode in [Mode::Normal, Mode::Silent, Mode::Off] {
            save(&key, path, mode).unwrap();
            assert_eq!(read(&key, path).unwrap(), mode);
        }
        assert_eq!(
            command(path, Mode::Silent).unwrap(),
            r#""C:\应用 程序\yo-monitor.exe" --silent"#
        );
        let old = path.with_file_name("desktop-monitor.exe");
        key.set_value(LEGACY, &command(&old, Mode::Silent).unwrap())
            .unwrap();
        migrate(&key, path).unwrap();
        assert_eq!(read(&key, path).unwrap(), Mode::Silent);
        assert!(key.get_raw_value(LEGACY).is_err());
        drop(key);
        root.delete_subkey(name).unwrap();
    }
}
