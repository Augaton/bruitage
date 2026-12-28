// Starting the app: the one instance, the installer's commands, and the window.
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, SW_RESTORE, SW_SHOWNORMAL, SetForegroundWindow, ShowWindow,
};
use windows::core::{HSTRING, w};

pub const TITLE: &str = "Bruitage";
/// The name of the mutex an instance holds, in the session of the user.
pub const INSTANCE: &str = "Local\\BruitageInstance";

pub fn open_url(url: &str) {
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// A second instance would fight the first one over the hotkeys: it brings the first one up,
/// through its notification-area icon (the window may be hidden there).
/// A test profile (SPI_USER_DATA) runs beside the everyday one.
fn instance_name() -> HSTRING {
    let mut name = INSTANCE.to_string();
    if let Some(dir) = std::env::var_os("SPI_USER_DATA") {
        use std::hash::{BuildHasher, BuildHasherDefault};
        let hash = BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default()
            .hash_one(dir);
        name += &format!("-{hash:x}");
    }
    name.into()
}

fn already_running() -> bool {
    let name = instance_name();
    let mutex = unsafe { CreateMutexW(None, false, &name) };
    if mutex.is_err() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        std::mem::forget(mutex); // held until the process exits
        return false;
    }
    if crate::ui::wake_running() {
        return true;
    }
    if let Ok(hwnd) = unsafe { FindWindowW(None, w!("Bruitage")) } {
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }
    true
}

pub fn run() -> eframe::Result {
    use winit::platform::windows::EventLoopBuilderExtWindows;
    if std::env::args().any(|a| a == crate::installer::UNINSTALL) {
        crate::installer::uninstall();
        return Ok(());
    }
    // Started again by an instance that is closing (an update, an installation): let it close
    // first, or it would be woken instead of replaced.
    crate::relaunch::wait_for_previous(&instance_name());
    if already_running() {
        return Ok(());
    }
    crate::journal::start(crate::store::data_dir().join("journal.txt"));
    crate::journal::note(format!(
        "Bruitage {} démarre, {}",
        crate::state::VERSION.unwrap_or("compilé depuis les sources"),
        crate::winutil::windows_version()
    ));
    let hidden = std::env::args().any(|a| a == crate::autostart::HIDDEN);
    let core = crate::state::Core::new();
    let wizard = crate::ui::App::wants_wizard(&core, hidden);
    let options = eframe::NativeOptions {
        viewport: crate::ui::App::window(wizard, core.read(|l| l.settings.window)),
        // The "push to talk" key, which Bruitage presses for the other applications.
        event_loop_builder: Some(Box::new(|events| {
            events.with_msg_hook(|msg| unsafe { crate::talk::is_ours(msg) });
        })),
        ..Default::default()
    };
    eframe::run_native(
        TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(crate::ui::App::new(cc, core, hidden, wizard)))),
    )
}
