// The "push to talk" key of the other applications (a game, Discord), held down while a sound goes
// out to the others: without it, a microphone that only opens on a key sends nothing.
use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetMessageExtraInfo, MSG, WM_KEYFIRST, WM_KEYLAST,
};

/// How often the key is looked at while sounds play.
pub const TICK: Duration = Duration::from_millis(20);
/// How long it stays down after the last sound: "stop everything" fades over a third of a second,
/// and what was sent is still on its way.
const HOLD_AFTER: Duration = Duration::from_millis(400);
/// How long the key waits for the fingers to leave Ctrl, Alt or Windows: with them, it would be a
/// shortcut of the application in front (« Ctrl + V » pastes). Not longer: in a game, Ctrl may be
/// held to crouch.
const COMMAND_WAIT: Duration = Duration::from_millis(300);
/// Goes with each key sent, for `is_ours`.
const MARK: usize = 0x4252_5549;
/// Not pressed again sooner than this: a key that Windows refuses (a game run as administrator)
/// would be sent at every look.
const PRESS_AGAIN: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Press {
    Down(u32),
    Up(u32),
}

/// The keys that turn another one into a command (paste, close the tab...): Ctrl, Alt, Windows.
const COMMAND_KEYS: [u32; 4] = [17, 18, 91, 92];

/// The key Bruitage holds, by its virtual-key code.
#[derive(Default)]
pub struct Talk {
    held: Option<u32>,
    seen: isize,              // the window in front when it was last seen down
    asked: Option<Instant>,   // since when a sound waits for it to be pressed
    wanted: Option<Instant>,  // when a sound last needed it
    pressed: Option<Instant>, // when it was last pressed
    closed: bool,             // Bruitage is closing: nothing is pressed any more
}

impl Talk {
    pub fn holding(&self) -> bool {
        self.held.is_some()
    }

    /// What to do now with `key`, the one to hold (None: nothing plays for the others). `front` is
    /// the window in front; `down` says whether a key is held, by Bruitage or by a finger. One
    /// that the person holds already is left to them; one that they let go of while a sound still
    /// plays is pressed again.
    fn step(
        &mut self,
        key: Option<u32>,
        now: Instant,
        front: isize,
        down: impl Fn(u32) -> bool,
    ) -> Option<Press> {
        if self.held.is_some_and(&down) {
            self.seen = front;
        }
        if key.is_none() {
            self.asked = None;
        } else if key == self.held {
            self.wanted = Some(now);
        }
        let since = |at: Option<Instant>| at.map_or(Duration::MAX, |at| now.duration_since(at));
        match (self.held, key) {
            (Some(held), Some(key)) if held != key => self.release(front, down),
            (Some(_), None) if since(self.wanted) >= HOLD_AFTER => self.release(front, down),
            (held, Some(key)) if !self.closed && !down(key) => {
                if held.is_some() && since(self.pressed) < PRESS_AGAIN {
                    return None;
                }
                // The finger that pressed « Ctrl + 1 » is still on Ctrl.
                let asked = *self.asked.get_or_insert(now);
                if COMMAND_KEYS.into_iter().any(&down) && since(Some(asked)) < COMMAND_WAIT {
                    return None;
                }
                if held.is_none() {
                    self.seen = front;
                }
                (self.held, self.asked) = (Some(key), None);
                (self.wanted, self.pressed) = (Some(now), Some(now));
                Some(Press::Down(key))
            }
            _ => None,
        }
    }

    /// Lets go of the key, for as long as it takes: while an elevated window or the lock screen is
    /// in front, Windows drops what Bruitage sends, and may hide which keys are down. So a key is
    /// only believed to be up in the window where it was seen down.
    fn release(&mut self, front: isize, down: impl Fn(u32) -> bool) -> Option<Press> {
        let held = self.held?;
        if down(held) {
            return Some(Press::Up(held));
        }
        if front == self.seen {
            self.held = None;
        }
        None
    }

    /// Looks at what plays, and presses or lets go of the key.
    pub fn tick(&mut self, key: Option<u32>) {
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        let Some(press) = self.step(key, Instant::now(), front, is_down) else {
            return;
        };
        send(press);
        // At once: at the next look, a finger on the key may have it down again.
        if let Press::Up(vk) = press
            && !is_down(vk)
        {
            self.held = None;
        }
    }

    /// Lets go of the key for good: left down, it would keep the microphone open.
    pub fn close(&mut self) {
        self.closed = true;
        if let Some(vk) = self.held.take() {
            send(Press::Up(vk));
        }
    }
}

/// Whether a message of the window's thread, just read, is a key that `send` pressed. The window
/// must not see it: with Bruitage in front, it would be typed in the search.
///
/// # Safety
/// `msg` points to the MSG that this thread has just read.
pub unsafe fn is_ours(msg: *const c_void) -> bool {
    let message = unsafe { (*msg.cast::<MSG>()).message };
    (WM_KEYFIRST..=WM_KEYLAST).contains(&message)
        && unsafe { GetMessageExtraInfo() }.0 == MARK as isize
}

fn is_down(vk: u32) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16) & 0x8000 != 0
}

/// Presses a key or lets go of it, by its place on the keyboard: games read that, not its name.
fn send(press: Press) {
    let (vk, up) = match press {
        Press::Down(vk) => (vk, false),
        Press::Up(vk) => (vk, true),
    };
    let scan = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
    let mut key = KEYBDINPUT {
        dwExtraInfo: MARK,
        ..Default::default()
    };
    if scan == 0 || scan >> 8 == 0xe1 {
        key.wVk = VIRTUAL_KEY(vk as u16); // Pause, or a key this keyboard does not have
    } else {
        key.wScan = scan as u16 & 0xff;
        key.dwFlags |= KEYEVENTF_SCANCODE;
        if scan >> 8 == 0xe0 {
            key.dwFlags |= KEYEVENTF_EXTENDEDKEY;
        }
    }
    if up {
        key.dwFlags |= KEYEVENTF_KEYUP;
    }
    let input = INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: key },
    };
    unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const V: u32 = 86;
    const B: u32 = 66;
    const CTRL: u32 = 17;
    const GAME: isize = 1;
    const ELEVATED: isize = 2;

    /// Bruitage, a keyboard and Windows: `sent` is the key Bruitage pressed, `finger` those the
    /// person holds. An elevated window in front drops what is sent, and shows every key as up.
    struct Bench {
        talk: Talk,
        start: Instant,
        sent: Option<u32>,
        finger: Vec<u32>,
        front: isize,
    }

    impl Bench {
        fn new() -> Bench {
            Bench {
                talk: Talk::default(),
                start: Instant::now(),
                sent: None,
                finger: Vec::new(),
                front: GAME,
            }
        }

        fn at(&mut self, ms: u64, key: Option<u32>) -> Option<Press> {
            let blind = self.front == ELEVATED;
            let (sent, finger) = (self.sent, self.finger.clone());
            let down = |vk| !blind && (sent == Some(vk) || finger.contains(&vk));
            let now = self.start + Duration::from_millis(ms);
            let press = self.talk.step(key, now, self.front, down);
            match press {
                _ if blind => {}
                Some(Press::Down(vk)) => self.sent = Some(vk),
                Some(Press::Up(_)) => self.sent = None,
                None => {}
            }
            press
        }
    }

    #[test]
    fn the_key_is_held_while_a_sound_plays_and_a_little_after() {
        let mut b = Bench::new();
        assert_eq!(b.at(0, None), None);
        assert_eq!(b.at(20, Some(V)), Some(Press::Down(V)));
        assert_eq!(b.at(40, Some(V)), None);
        assert_eq!(b.at(1000, Some(V)), None);
        assert_eq!(b.at(1380, None), None, "its end is still on its way");
        // Another sound before the key is let go: it stays down.
        assert_eq!(b.at(1390, Some(V)), None);
        assert_eq!(b.at(1780, None), None);
        assert_eq!(b.at(1790, None), Some(Press::Up(V)));
        assert_eq!(b.at(1810, None), None);
        assert!(!b.talk.holding());
    }

    #[test]
    fn a_key_that_windows_would_not_let_go_is_let_go_later() {
        let mut b = Bench::new();
        b.at(0, Some(V));
        b.at(20, Some(V));
        // The task manager comes in front, and the sound ends.
        b.front = ELEVATED;
        for ms in (40..5000).step_by(20) {
            b.at(ms, (ms < 1000).then_some(V));
        }
        assert_eq!(b.sent, Some(V), "still down for Windows");
        assert!(b.talk.holding(), "and not forgotten");
        // Any other window: another one than the game will do.
        b.front = 3;
        assert_eq!(b.at(5000, None), Some(Press::Up(V)));
        assert_eq!(b.at(5020, None), None);
        assert!(!b.talk.holding());
    }

    #[test]
    fn a_key_the_person_let_go_of_is_not_waited_for() {
        let mut b = Bench::new();
        b.at(0, Some(V));
        b.at(20, Some(V));
        b.sent = None; // a finger pressed it too, and came up, just before the end
        b.at(40, None);
        assert_eq!(b.at(440, None), None);
        assert!(!b.talk.holding());
    }

    #[test]
    fn the_key_waits_for_the_modifiers_of_a_hotkey_but_not_for_long() {
        let mut b = Bench::new();
        b.finger = vec![CTRL];
        assert_eq!(b.at(0, Some(V)), None, "it would paste");
        assert_eq!(b.at(100, Some(V)), None);
        b.finger.clear();
        assert_eq!(b.at(120, Some(V)), Some(Press::Down(V)));
        // In a game, Ctrl is held to crouch.
        let mut b = Bench::new();
        b.finger = vec![CTRL];
        assert_eq!(b.at(0, Some(V)), None);
        assert_eq!(b.at(280, Some(V)), None);
        assert_eq!(b.at(300, Some(V)), Some(Press::Down(V)));
        // The wait starts again for a later sound.
        assert_eq!(b.at(1000, None), Some(Press::Up(V)));
        assert_eq!(b.at(1020, None), None);
        assert_eq!(b.at(2000, Some(V)), None);
    }

    #[test]
    fn a_key_the_person_holds_is_left_to_them() {
        let mut b = Bench::new();
        b.finger = vec![V];
        assert_eq!(b.at(0, Some(V)), None);
        assert_eq!(b.at(500, None), None, "nor let go for them");
        // Let go of while the sound still plays, it is taken over.
        assert_eq!(b.at(1000, Some(V)), None);
        b.finger.clear();
        assert_eq!(b.at(1020, Some(V)), Some(Press::Down(V)));
    }

    #[test]
    fn a_key_let_go_during_a_sound_is_pressed_again_but_not_at_every_look() {
        let mut b = Bench::new();
        b.at(0, Some(V));
        b.sent = None; // a finger pressed it too, and came up
        assert_eq!(b.at(100, Some(V)), None);
        assert_eq!(b.at(250, Some(V)), Some(Press::Down(V)));
        b.sent = None;
        assert_eq!(b.at(270, Some(V)), None);
    }

    #[test]
    fn another_key_chosen_lets_go_of_the_first_one() {
        let mut b = Bench::new();
        b.at(0, Some(V));
        assert_eq!(b.at(20, Some(B)), Some(Press::Up(V)));
        assert_eq!(b.at(40, Some(B)), None);
        assert_eq!(b.at(60, Some(B)), Some(Press::Down(B)));
    }

    /// The real thing, on a key that no keyboard has and nothing listens to.
    #[test]
    fn windows_sees_the_key_go_down_and_up() {
        const F24: u32 = 135;
        let becomes = |down: bool| {
            (0..50).any(|_| {
                std::thread::sleep(Duration::from_millis(10));
                is_down(F24) == down
            })
        };
        send(Press::Down(F24));
        let pressed = becomes(true);
        send(Press::Up(F24));
        assert!(pressed && becomes(false));
    }

    /// A window of ours in front gets the key, and tells it from one that a finger presses.
    #[test]
    fn a_key_sent_to_our_own_window_is_recognized() {
        use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows::Win32::UI::WindowsAndMessaging::*;
        use windows::core::w;
        const F23: u32 = 134;
        unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("touche"),
                WS_POPUP | WS_VISIBLE,
                0,
                0,
                50,
                50,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = SetForegroundWindow(window);
            let _ = SetFocus(Some(window));
            send(Press::Down(F23));
            send(Press::Up(F23));
            let mut ours = Vec::new();
            for _ in 0..100 {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.wParam.0 == F23 as usize {
                        ours.push((msg.message, is_ours((&raw const msg).cast())));
                    }
                    // Without it the window is never painted, and WM_PAINT comes back forever.
                    DispatchMessageW(&msg);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = DestroyWindow(window);
            assert_eq!(ours, [(WM_KEYDOWN, true), (WM_KEYUP, true)]);
        }
    }

    #[test]
    fn nothing_is_pressed_once_closed() {
        let mut b = Bench::new();
        b.talk.closed = true;
        assert_eq!(b.at(0, Some(V)), None);
        assert_eq!(b.at(1000, Some(V)), None);
    }
}
