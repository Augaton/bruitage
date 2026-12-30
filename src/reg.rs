// The registry, for the few things the app keeps there: the entry of the list of installed
// applications (installation) and the entry that starts it with Windows. It only ever writes in the
// current user's own part of it (HKEY_CURRENT_USER): nothing here needs administrator rights.
// `Key` reads anywhere, for the state of the microphone filter.
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, REG_DWORD, REG_ROUTINE_FLAGS, REG_SZ, RRF_RT_ANY,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey, RegDeleteKeyValueW, RegDeleteTreeW,
    RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, RegQueryInfoKeyW, RegSetKeyValueW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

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
    Key::open(HKEY_CURRENT_USER, key).ok()?.string(name)
}

pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    pub fn open(root: HKEY, path: &str) -> Result<Key, String> {
        let mut key = HKEY::default();
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ, &mut key) }
            .ok()
            .map_err(|e| e.message())?;
        Ok(Key(key))
    }

    pub fn child(&self, path: &str) -> Option<Key> {
        Key::open(self.0, path).ok()
    }

    pub fn children(&self) -> Vec<String> {
        (0..)
            .map_while(|i| {
                let mut name = [0u16; 256];
                let mut len = name.len() as u32;
                unsafe {
                    RegEnumKeyExW(
                        self.0,
                        i,
                        Some(PWSTR(name.as_mut_ptr())),
                        &mut len,
                        None,
                        None,
                        None,
                        None,
                    )
                }
                .ok()
                .ok()?;
                Some(String::from_utf16_lossy(&name[..len as usize]))
            })
            .collect()
    }

    pub fn has_values(&self) -> bool {
        let mut values = 0;
        unsafe {
            RegQueryInfoKeyW(
                self.0,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(&mut values),
                None,
                None,
                None,
                None,
            )
        }
        .is_ok()
            && values > 0
    }

    fn get(&self, name: &str, kind: REG_ROUTINE_FLAGS, buf: &mut [u8]) -> Option<usize> {
        let mut size = buf.len() as u32;
        unsafe {
            RegGetValueW(
                self.0,
                PCWSTR::null(),
                &HSTRING::from(name),
                kind,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        Some(size as usize)
    }

    pub fn string(&self, name: &str) -> Option<String> {
        let mut buf = [0u8; 2048];
        let size = self.get(name, RRF_RT_REG_SZ, &mut buf)?;
        let units: Vec<u16> = buf[..size]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        let text = String::from_utf16_lossy(&units);
        Some(text.trim_end_matches('\0').to_string())
    }

    pub fn number(&self, name: &str) -> Option<u32> {
        let mut buf = [0u8; 4];
        self.get(name, RRF_RT_REG_DWORD, &mut buf)?;
        Some(u32::from_le_bytes(buf))
    }

    pub fn filled(&self, name: &str) -> bool {
        let mut size = 0;
        let found = unsafe {
            RegGetValueW(
                self.0,
                PCWSTR::null(),
                &HSTRING::from(name),
                RRF_RT_ANY,
                None,
                None,
                Some(&mut size),
            )
        };
        if found.is_err() {
            return false;
        }
        let mut buf = vec![0u8; size as usize];
        self.get(name, RRF_RT_ANY, &mut buf)
            .is_none_or(|size| buf[..size].iter().any(|&b| b != 0))
    }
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
