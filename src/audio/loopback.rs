// Another application's sound, taken as Windows plays it ("process loopback", Windows 10 2004
// and later): only that application and its child processes, whatever output it uses.
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, S_OK};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, AudioSessionStateExpired,
    DEVICE_STATE_ACTIVE, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl,
    IAudioCaptureClient, IAudioClient, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, MMDeviceEnumerator, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX, eRender,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{CreateEventW, SetEvent, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HRESULT, IUnknown, Interface, PCWSTR, Ref, implement};

use super::decode::RATE;

/// An application running now.
#[derive(Clone, PartialEq, Debug)]
pub struct AppSource {
    pub exe: String,   // "chrome.exe"
    pub pid: u32,      // the root of its process tree
    pub heard: bool,   // it has played sound
    pub title: String, // the title of one of its windows, "" if it has none
    /// It started this app (a browser that ran the downloaded exe, say): its tree holds this
    /// app, so replaying it would take this app's own sounds along. Shown, but not offered.
    pub launcher: bool,
}

impl AppSource {
    pub fn label(&self) -> String {
        label(&self.exe)
    }
}

/// Programs whose exe is not what they are called.
const NAMES: [(&str, &str); 6] = [
    ("ms-teams", "Teams"),
    ("msedge", "Edge"),
    ("msedgewebview2", "Edge WebView2"),
    ("obs64", "OBS Studio"),
    ("steamwebhelper", "Steam"),
    ("vlc", "VLC"),
];

/// "chrome.exe" -> "Chrome", "ms-teams.exe" -> "Teams".
pub fn label(exe: &str) -> String {
    let stem = match exe.len().checked_sub(4).and_then(|i| exe.get(i..)) {
        Some(ext) if ext.eq_ignore_ascii_case(".exe") => &exe[..exe.len() - 4],
        _ => exe,
    };
    if let Some((_, name)) = NAMES.iter().find(|(s, _)| s.eq_ignore_ascii_case(stem)) {
        return (*name).to_string();
    }
    let mut chars = stem.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

type Processes = HashMap<u32, (u32, String)>; // pid -> (parent pid, exe)

/// Programs that play from a helper of another name: the two are one tile, not two. The tile is
/// the helper's, which is what gets captured: the program's own tree would hold the games it
/// started as well.
const HELPERS: [(&str, &str); 1] = [("steamwebhelper.exe", "steam.exe")];

/// The exe a tile is counted under, in lower case.
fn family(exe: &str) -> String {
    let lower = exe.to_ascii_lowercase();
    match HELPERS.iter().find(|(helper, _)| *helper == lower) {
        Some((_, program)) => (*program).to_string(),
        None => lower,
    }
}

/// Browsers play from a child process: climbs to the oldest ancestor with the same exe, whose
/// tree holds every one of them.
fn tree_root(processes: &Processes, mut pid: u32) -> u32 {
    // Bounded: Windows reuses process ids, so parents can form a loop.
    for _ in 0..64 {
        let Some((parent, exe)) = processes.get(&pid) else {
            break;
        };
        match processes.get(parent) {
            Some((_, p)) if p.eq_ignore_ascii_case(exe) => pid = *parent,
            _ => break,
        }
    }
    pid
}

/// The process and those that started it: capturing one of their trees would take this app's
/// own sounds with it.
fn lineage(processes: &Processes, mut pid: u32) -> Vec<u32> {
    let mut line = vec![pid];
    while let Some((parent, _)) = processes.get(&pid) {
        if *parent == 0 || line.contains(parent) {
            break;
        }
        pid = *parent;
        line.push(pid);
    }
    line
}

pub(crate) fn processes() -> Processes {
    let mut map = Processes::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return map;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found = Process32FirstW(snapshot, &mut entry);
        while found.is_ok() {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let exe = String::from_utf16_lossy(&entry.szExeFile[..len]);
            map.insert(entry.th32ProcessID, (entry.th32ParentProcessID, exe));
            found = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
    }
    map
}

/// The processes holding an audio session on any output.
fn session_pids() -> windows::core::Result<Vec<u32>> {
    let mut pids = Vec::new();
    unsafe {
        // Already initialized (the window's thread) is fine.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for d in 0..devices.GetCount()? {
            // One output that will not answer must not empty the whole list.
            let Ok(sessions) = devices
                .Item(d)
                .and_then(|x| x.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
                .and_then(|m| m.GetSessionEnumerator())
            else {
                continue;
            };
            for s in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions
                    .GetSession(s)
                    .and_then(|x| x.cast::<IAudioSessionControl2>())
                else {
                    continue;
                };
                if session.IsSystemSoundsSession() == S_OK
                    || session
                        .GetState()
                        .is_ok_and(|x| x == AudioSessionStateExpired)
                {
                    continue;
                }
                if let Ok(pid) = session.GetProcessId() {
                    pids.push(pid);
                }
            }
        }
    }
    Ok(pids)
}

/// Whether the process is still there: a paused application may drop its audio session.
pub fn is_running(exe: &str, pid: u32) -> bool {
    processes()
        .get(&pid)
        .is_some_and(|(_, e)| e.eq_ignore_ascii_case(exe))
}

/// A window title as it can be shown: without control characters, invisible ones (the marks
/// that set the direction of the text, a zero-width space), those of the private use areas
/// (the icon font would draw an icon) and the replacement mark; blanks collapsed.
fn clean_title(raw: &str) -> String {
    let shown = |c: &char| {
        !c.is_control()
            && !matches!(
                *c,
                '\u{AD}'
                    | '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{206F}'
                    | '\u{E000}'..='\u{F8FF}'
                    | '\u{FE00}'..='\u{FE0F}'
                    | '\u{FEFF}'
                    | '\u{FFF9}'..='\u{FFFD}'
                    | '\u{E0000}'..='\u{E007F}'
                    | '\u{F0000}'..='\u{10FFFF}'
            )
    };
    raw.chars()
        .filter(shown)
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// The windows in the taskbar, with the process of each and its title: applications that have
/// not played anything yet, and what to tell several of the same name apart by.
fn open_windows() -> Vec<(u32, String)> {
    unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            // Asking our own window for its title waits for the interface thread, which on
            // quit is itself waiting for the caller.
            if pid == std::process::id() {
                return true.into();
            }
            let mut cloaked = 0u32; // hidden by Windows though "visible"
            let _ = DwmGetWindowAttribute(
                window,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            );
            let tool = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            let length = GetWindowTextLengthW(window);
            if IsWindowVisible(window).as_bool() && length > 0 && cloaked == 0 && !tool {
                // Titles can change between the two calls: the text read is what counts.
                let mut text = vec![0u16; length as usize + 1];
                let read = GetWindowTextW(window, &mut text).max(0) as usize;
                let title = clean_title(&String::from_utf16_lossy(&text[..read]));
                (*(found.0 as *mut Vec<(u32, String)>)).push((pid, title));
            }
        }
        true.into()
    }
    let mut windows = Vec::new();
    // `visit` only runs during this call, while `windows` is borrowed for it alone.
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut windows) as isize)) };
    windows
}

/// One entry per application, those that have played first, each group by name. `lineage` is
/// this app, then whatever launched it, then what launched that: this app is left out, and the
/// others are marked `launcher`, since capturing their tree would loop its own sounds.
fn gather(
    processes: &Processes,
    heard: &[u32],
    windows: &[(u32, String)],
    lineage: &[u32],
) -> Vec<AppSource> {
    // The desktop and the frame around Store apps: not applications to replay. The desktop's
    // tree would hold nearly everything.
    const SHELL: [&str; 2] = ["explorer.exe", "applicationframehost.exe"];
    // This app's own name, whatever its pid: a copy of it that started this one is no app either.
    let me = lineage
        .first()
        .and_then(|p| processes.get(p))
        .map(|(_, exe)| exe.as_str());
    let entry = |pid: u32, heard: bool, title: &str| {
        let pid = tree_root(processes, pid);
        let exe = processes.get(&pid)?.1.clone();
        let shell = SHELL.iter().any(|s| exe.eq_ignore_ascii_case(s));
        let own = lineage.first() == Some(&pid) || me.is_some_and(|m| m.eq_ignore_ascii_case(&exe));
        (pid != 0 && !shell && !own).then(|| AppSource {
            launcher: lineage.contains(&pid),
            exe,
            pid,
            heard,
            title: title.to_string(),
        })
    };
    let mut apps: Vec<AppSource> = heard
        .iter()
        .filter_map(|&pid| entry(pid, true, ""))
        .chain(
            windows
                .iter()
                .filter_map(|(pid, title)| entry(*pid, false, title)),
        )
        .collect();
    // One tile per name: of two instances, the one that can be captured is the one kept.
    apps.sort_by_key(|a| (family(&a.exe), a.launcher, !a.heard, a.pid));
    // The entry kept is the one that played, which has no window of its own: it takes the title
    // of the first window of the name (the topmost: the sort is stable).
    apps.dedup_by(|dup, kept| {
        let same = family(&dup.exe) == family(&kept.exe);
        if same && kept.title.is_empty() {
            kept.title = std::mem::take(&mut dup.title);
        }
        same
    });
    apps.sort_by_key(|a| !a.heard); // stable: the names stay in order
    apps
}

/// The process to capture for the application named `exe`: the one that has played, and that
/// did not start this app. The only place that turns a name back into a process, so what the
/// picker dims is also what the engine refuses: capturing the launcher loops this app's sound.
pub fn playing(apps: &[AppSource], exe: &str) -> Option<u32> {
    apps.iter()
        .find(|a| a.heard && !a.launcher && a.exe.eq_ignore_ascii_case(exe))
        .map(|a| a.pid)
}

/// The applications running: those that have played sound, then the other open ones.
pub fn list() -> Vec<AppSource> {
    let heard = session_pids().unwrap_or_default();
    let processes = processes();
    let own = lineage(&processes, std::process::id());
    gather(&processes, &heard, &open_windows(), &own)
}

// ---------- Capture ----------

/// Runs until dropped.
pub struct Capture {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Hands `push` what the process tree of `pid` plays, as 48 kHz stereo. Returns once the capture
/// runs or has failed to start; `failed` is raised if it breaks later.
pub fn start(
    pid: u32,
    mut push: impl FnMut(&[f32]) + Send + 'static,
    failed: Arc<AtomicBool>,
) -> Result<Capture, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let quit = stop.clone();
    let (ready, started) = mpsc::channel();
    let thread = thread::Builder::new()
        .name("capture appli".into())
        .spawn(move || {
            crate::winutil::audio_priority();
            let mut ready = Some(ready); // taken once the capture runs
            // A panic would end this thread with `failed` never raised: the application would
            // stay sent with nothing coming in, and nothing would rebuild the capture.
            let outcome = catch_unwind(AssertUnwindSafe(|| unsafe {
                run(pid, &mut push, &quit, &mut ready)
            }));
            let error = match outcome {
                Ok(Ok(())) => return,
                Ok(Err(e)) => e.message(),
                Err(_) => "erreur inattendue".to_string(),
            };
            // A failure to start is told to `start` alone: raising `failed` too would
            // have the audio thread try again, and fail again, every two seconds.
            match ready {
                Some(r) => drop(r.send(Err(error))),
                None => failed.store(true, Ordering::Relaxed),
            }
        })
        .map_err(|e| e.to_string())?;
    match started.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(Capture {
            stop,
            thread: Some(thread),
        }),
        Ok(Err(e)) => Err(e),
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err("Windows ne répond pas".into())
        }
    }
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(HANDLE);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _: Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        unsafe { SetEvent(self.0) }
    }
}

struct Event(HANDLE);

impl Event {
    fn new() -> windows::core::Result<Event> {
        unsafe { CreateEventW(None, false, false, PCWSTR::null()).map(Event) }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

unsafe fn activate(pid: u32) -> windows::core::Result<IAudioClient> {
    unsafe {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };
        // Never dropped: dropping a PROPVARIANT frees its blob, which here is on the stack.
        let mut variant = ManuallyDrop::new(PROPVARIANT::default());
        {
            let inner = &mut *variant.Anonymous.Anonymous;
            inner.vt = VT_BLOB;
            inner.Anonymous.blob = BLOB {
                cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                pBlobData: (&raw mut params).cast(),
            };
        }
        // Left open if Windows never answers: the handler may still signal it.
        let done = Event::new()?;
        let handler: IActivateAudioInterfaceCompletionHandler = Activated(done.0).into();
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&raw const *variant),
            &handler,
        )?;
        if WaitForSingleObject(done.0, 3000).0 != 0 {
            std::mem::forget(done);
            return Err(windows::core::Error::from_hresult(HRESULT(
                0x8000_4004_u32 as i32,
            )));
        }
        let mut result = HRESULT(0);
        let mut client: Option<IUnknown> = None;
        operation.GetActivateResult(&mut result, &mut client)?;
        result.ok()?;
        client
            .ok_or_else(windows::core::Error::empty)?
            .cast::<IAudioClient>()
    }
}

unsafe fn run(
    pid: u32,
    push: &mut impl FnMut(&[f32]),
    quit: &AtomicBool,
    ready: &mut Option<Sender<Result<(), String>>>,
) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let client = activate(pid)?;
        let format = WAVEFORMATEX {
            wFormatTag: 3, // IEEE float
            nChannels: 2,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
            200_000, // 20 ms, in 100 ns units
            0,
            &format,
            None,
        )?;
        let event = Event::new()?;
        client.SetEventHandle(event.0)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        if let Some(r) = ready.take() {
            let _ = r.send(Ok(()));
        }
        let silence = [0f32; 960]; // pushed as many times as it takes
        while !quit.load(Ordering::Relaxed) {
            // A silent application sends nothing: the timeout only serves to see `quit`.
            WaitForSingleObject(event.0, 100);
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let samples = frames as usize * 2;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    let mut left = samples;
                    while left > 0 {
                        let n = left.min(silence.len());
                        push(&silence[..n]);
                        left -= n;
                    }
                } else {
                    push(std::slice::from_raw_parts(data.cast::<f32>(), samples));
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
        let _ = client.Stop();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_open_applications_come_after_the_ones_heard() {
        let processes: Processes = [
            (1, "explorer.exe"),
            (2, "vlc.exe"),
            (3, "firefox.exe"),
            (4, "notepad.exe"),
            (5, "bruitage.exe"),
        ]
        .map(|(pid, exe)| (pid, (0, exe.to_string())))
        .into();
        let windows: Vec<_> = [1, 2, 3, 4, 5]
            .map(|pid| (pid, format!("fenêtre {pid}")))
            .into();
        let apps = gather(&processes, &[2, 1], &windows, &[5]); // the desktop made a sound too
        let seen: Vec<_> = apps.iter().map(|a| (a.exe.as_str(), a.heard)).collect();
        assert_eq!(
            seen,
            [
                ("vlc.exe", true),
                ("firefox.exe", false),
                ("notepad.exe", false)
            ]
        );
    }

    #[test]
    fn the_application_that_played_keeps_the_title_of_its_window() {
        // Chrome plays from a child process and shows its windows from the root; two of them.
        let processes: Processes = [
            (1, (0, "explorer.exe")),
            (2, (1, "chrome.exe")),
            (3, (2, "chrome.exe")),
        ]
        .map(|(pid, (parent, exe))| (pid, (parent, exe.to_string())))
        .into();
        let windows = [(2, "YouTube".to_string()), (2, "Mail".to_string())];
        let apps = gather(&processes, &[3], &windows, &[]);
        assert_eq!(
            apps,
            [AppSource {
                exe: "chrome.exe".into(),
                pid: 2,
                heard: true,
                title: "YouTube".into(),
                launcher: false,
            }]
        );
    }

    #[test]
    fn the_app_that_launched_this_one_is_shown_but_marked() {
        // Waterfox ran the downloaded exe: Bruitage (4) is a child of its main process (2),
        // which also holds the audio session. A second Waterfox (6) is not in the line.
        let processes: Processes = [
            (1, (0, "explorer.exe")),
            (2, (1, "waterfox.exe")),
            (3, (2, "waterfox.exe")),
            (4, (2, "bruitage.exe")),
            (6, (1, "waterfox.exe")),
            (7, (1, "vlc.exe")),
        ]
        .map(|(pid, (parent, exe))| (pid, (parent, exe.to_string())))
        .into();
        let line = lineage(&processes, 4);
        assert_eq!(line, [4, 2, 1]);
        let windows = [(2, "Release".to_string()), (7, "Film".to_string())];
        let apps = gather(&processes, &[3, 4, 7], &windows, &line);
        let seen: Vec<_> = apps
            .iter()
            .map(|a| (a.exe.as_str(), a.pid, a.heard, a.launcher))
            .collect();
        // This app and the desktop are gone; Waterfox is there, marked, and still told apart.
        assert_eq!(
            seen,
            [("vlc.exe", 7, true, false), ("waterfox.exe", 2, true, true)]
        );
        assert_eq!(apps[1].title, "Release");
        // With a second Waterfox the one that can be captured is the one offered.
        let windows = [(2, "Release".to_string()), (6, "Autre".to_string())];
        let apps = gather(&processes, &[3, 6], &windows, &line);
        let seen: Vec<_> = apps
            .iter()
            .map(|a| (a.exe.as_str(), a.pid, a.launcher))
            .collect();
        assert_eq!(seen, [("waterfox.exe", 6, false)]);
        // Started by a copy of itself: that copy is not an app to replay either.
        let copy: Processes = [
            (1, (0, "explorer.exe")),
            (2, (1, "Bruitage-0.10.exe")),
            (3, (2, "Bruitage-0.10.exe")),
        ]
        .map(|(pid, (parent, exe))| (pid, (parent, exe.to_string())))
        .into();
        let apps = gather(
            &copy,
            &[2, 3],
            &[(2, "Bruitage".to_string())],
            &lineage(&copy, 3),
        );
        assert!(apps.is_empty(), "{apps:?}");
    }

    #[test]
    fn the_launcher_is_never_the_process_to_capture() {
        let app = |pid, heard, launcher| AppSource {
            exe: "waterfox.exe".into(),
            pid,
            heard,
            title: String::new(),
            launcher,
        };
        // Only the launcher plays: nothing to capture, whatever the case of the name.
        assert_eq!(playing(&[app(2, true, true)], "Waterfox.exe"), None);
        // A silent one is not captured before it plays.
        assert_eq!(playing(&[app(6, false, false)], "waterfox.exe"), None);
        assert_eq!(playing(&[app(6, true, false)], "WATERFOX.EXE"), Some(6));
        assert_eq!(playing(&[], "waterfox.exe"), None);
    }

    #[test]
    fn a_browser_is_captured_from_its_root_process() {
        let p: Processes = [
            (1, (0, "explorer.exe")),
            (2, (1, "chrome.exe")),
            (3, (2, "Chrome.exe")),
            (4, (3, "chrome.exe")),
            (7, (8, "loop.exe")),
            (8, (7, "loop.exe")),
        ]
        .into_iter()
        .map(|(pid, (parent, exe))| (pid, (parent, exe.to_string())))
        .collect();
        assert_eq!(tree_root(&p, 4), 2);
        assert_eq!(tree_root(&p, 2), 2);
        assert_eq!(tree_root(&p, 99), 99);
        assert!([7, 8].contains(&tree_root(&p, 7)), "a loop ends");
        assert_eq!(lineage(&p, 4), [4, 3, 2, 1]);
        assert_eq!(lineage(&p, 7), [7, 8]);
    }

    #[test]
    fn labels_drop_the_extension() {
        assert_eq!(label("chrome.exe"), "Chrome");
        assert_eq!(label("VLC.EXE"), "VLC");
        assert_eq!(label("é"), "é".to_uppercase());
    }

    #[test]
    fn a_program_and_its_helper_are_one_tile_that_captures_the_helper() {
        // Steam plays from steamwebhelper, a child of steam.exe that has children of its own; its
        // windows belong to steam.exe, which also started a game.
        let processes: Processes = [
            (1, (0, "explorer.exe")),
            (2, (1, "steam.exe")),
            (3, (2, "steamwebhelper.exe")),
            (4, (3, "steamwebhelper.exe")),
            (5, (2, "game.exe")),
        ]
        .map(|(pid, (parent, exe))| (pid, (parent, exe.to_string())))
        .into();
        let apps = gather(&processes, &[4], &[(2, "Steam".to_string())], &[]);
        let seen: Vec<_> = apps
            .iter()
            .map(|a| (a.exe.as_str(), a.pid, a.heard))
            .collect();
        // One tile, titled by the window of steam.exe; the capture is the helper's tree (3), which
        // holds neither steam.exe nor the game.
        assert_eq!(seen, [("steamwebhelper.exe", 3, true)]);
        assert_eq!(apps[0].title, "Steam");
        assert_eq!(playing(&apps, "steamwebhelper.exe"), Some(3));
        // Silent, only its window shows: steam.exe, which cannot be captured yet.
        let silent = gather(&processes, &[], &[(2, "Steam".to_string())], &[]);
        assert_eq!(silent.len(), 1);
        assert_eq!(playing(&silent, "steam.exe"), None);
    }

    #[test]
    fn programs_are_called_by_their_name() {
        assert_eq!(label("ms-teams.exe"), "Teams");
        assert_eq!(label("MSEDGE.EXE"), "Edge");
        assert_eq!(label("chrome.exe"), "Chrome");
        assert_eq!(label("some-tool"), "Some-tool");
    }

    #[test]
    fn a_window_title_loses_what_cannot_be_drawn() {
        assert_eq!(
            clean_title("\u{200E}Film \u{200B}en  cours\u{0}\n"),
            "Film en cours"
        );
        assert_eq!(clean_title("\u{E700} Réglages \u{FFFD}"), "Réglages");
        assert_eq!(clean_title("日本語 – player ♪"), "日本語 – player ♪");
    }
}
