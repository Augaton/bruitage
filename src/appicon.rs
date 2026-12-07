// The icon of a running application, for the list where one is picked: read from its exe.
use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits,
    GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::ExtractIconExW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
use windows::core::{PCWSTR, PWSTR};

/// An icon larger than this is not one to trust.
const MAX_SIDE: i32 = 256;

/// Width, height and RGBA pixels of the large icon of the program that runs as `pid`. None when
/// it cannot be read (a program that runs elevated, or without an icon): the caller draws
/// something else.
pub fn of_process(pid: u32) -> Option<([usize; 2], Vec<u8>)> {
    let mut path = process_path(pid)?;
    path.push(0);
    let mut icon = HICON::default();
    // SAFETY: `path` ends with a zero and outlives the call; `icon` is one slot, as asked.
    let found = unsafe { ExtractIconExW(PCWSTR(path.as_ptr()), 0, Some(&mut icon), None, 1) };
    if found == 0 || icon.is_invalid() {
        return None;
    }
    let pixels = pixels(icon);
    // SAFETY: the icon was made by the call above and is not used any more.
    let _ = unsafe { DestroyIcon(icon) };
    pixels
}

fn process_path(pid: u32) -> Option<Vec<u16>> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = vec![0u16; 1024];
        let mut length = buffer.len() as u32;
        let read = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        );
        close(process);
        read.ok()?;
        buffer.truncate(length as usize);
        Some(buffer)
    }
}

fn close(handle: HANDLE) {
    // SAFETY: an open handle of ours, closed once.
    let _ = unsafe { CloseHandle(handle) };
}

/// The bits of a bitmap as 32-bit rows from the top, blue first.
fn bits(bitmap: HBITMAP, width: i32, height: i32) -> Option<Vec<u8>> {
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // from the top
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut out = vec![0u8; width as usize * height as usize * 4];
    unsafe {
        let screen = GetDC(None);
        let lines = GetDIBits(
            screen,
            bitmap,
            0,
            height as u32,
            Some(out.as_mut_ptr().cast::<c_void>()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        (lines == height).then_some(out)
    }
}

fn pixels(icon: HICON) -> Option<([usize; 2], Vec<u8>)> {
    let mut info = ICONINFO::default();
    // SAFETY: `info` is the structure asked for; the two bitmaps it receives are ours to delete.
    unsafe { GetIconInfo(icon, &mut info).ok()? };
    let picture = (|| {
        if info.hbmColor.is_invalid() {
            return None; // a black and white icon: too old to bother
        }
        let mut bitmap = BITMAP::default();
        // SAFETY: `bitmap` is the structure asked for, of the size given.
        let got = unsafe {
            GetObjectW(
                info.hbmColor.into(),
                size_of::<BITMAP>() as i32,
                Some((&raw mut bitmap).cast::<c_void>()),
            )
        };
        let (width, height) = (bitmap.bmWidth, bitmap.bmHeight);
        if got == 0 || !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
            return None;
        }
        let mut rgba = bits(info.hbmColor, width, height)?;
        let mask = bits(info.hbmMask, width, height);
        to_rgba(&mut rgba, mask.as_deref());
        Some(([width as usize, height as usize], rgba))
    })();
    // SAFETY: both were made by `GetIconInfo`, and a null one is refused without harm.
    unsafe {
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
    }
    picture
}

/// Blue, green, red, alpha -> red, green, blue, alpha. Older icons carry no alpha at all: it
/// comes from their mask then, where black is the shape.
fn to_rgba(pixels: &mut [u8], mask: Option<&[u8]>) {
    let (pixels, _) = pixels.as_chunks_mut::<4>();
    let opaque = pixels.iter().any(|p| p[3] != 0);
    for (i, p) in pixels.iter_mut().enumerate() {
        p.swap(0, 2);
        if !opaque {
            p[3] = match mask {
                Some(m) if m[i * 4] != 0 => 0,
                _ => 255,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_turned_around_and_old_icons_get_their_shape_from_the_mask() {
        // With an alpha channel: only the order changes.
        let mut modern = [10, 20, 30, 200, 1, 2, 3, 0];
        to_rgba(&mut modern, None);
        assert_eq!(modern, [30, 20, 10, 200, 3, 2, 1, 0]);
        // Without: the first pixel is inside the shape (black in the mask), the second outside.
        let mut old = [10, 20, 30, 0, 1, 2, 3, 0];
        to_rgba(&mut old, Some(&[0, 0, 0, 0, 255, 255, 255, 0]));
        assert_eq!(old, [30, 20, 10, 255, 3, 2, 1, 0]);
        // No mask to tell: better a square icon than none.
        let mut bare = [10, 20, 30, 0];
        to_rgba(&mut bare, None);
        assert_eq!(bare, [30, 20, 10, 255]);
    }
}
