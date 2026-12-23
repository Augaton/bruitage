// The registry, for the few things the app keeps there: the entry of the list of installed
// applications (installation) and the entry that starts it with Windows. Always the current
// user's own part of it (HKEY_CURRENT_USER): nothing here needs administrator rights.
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegDeleteTreeW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::core::HSTRING;

fn set(key: &str, name: &str, kind: u32, data: &[u8]) -> Result<(), String> {
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            kind,
            Some(data.as_ptr().cast()),
            data.len() as u32,
        )
    }
    .ok()
    .map_err(|e| e.message())
}

pub fn set_string(key: &str, name: &str, value: &str) -> Result<(), String> {
    // The value as the registry holds a string: UTF-16, with its terminating zero.
    let units = value.encode_utf16().chain([0]);
    let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
    set(key, name, REG_SZ.0, &bytes)
}

pub fn set_number(key: &str, name: &str, value: u32) -> Result<(), String> {
    set(key, name, REG_DWORD.0, &value.to_le_bytes())
}

/// A string value; None when it is not there (or not a string, or longer than 1024 units).
pub fn string(key: &str, name: &str) -> Option<String> {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            &HSTRING::from(key),
            &HSTRING::from(name),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let text = String::from_utf16_lossy(&buf[..size as usize / 2]);
    Some(text.trim_end_matches('\0').to_string())
}

pub fn delete_value(key: &str, name: &str) -> Result<(), String> {
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) }
        .ok()
        .map_err(|e| e.message())
}

/// A key and everything under it.
pub fn delete_tree(key: &str) {
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key)) };
}
