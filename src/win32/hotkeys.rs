use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_C, VK_LCONTROL, VK_LSHIFT, VK_LWIN, VK_RSHIFT, VK_RWIN, VK_T,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, MSG, SetWindowsHookExW,
    TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    ColorPicker,
    TextExtractor,
    FindMyMouse,
}

/// Pure functional state machine for detecting a clean double-tap of Left Ctrl.
#[derive(Debug, Clone, Copy, Default)]
pub struct DoubleTapDetector {
    ctrl_is_down: bool,
    interrupted: bool,
    last_release: Option<Instant>,
}

impl DoubleTapDetector {
    pub fn on_key(
        self,
        vk: u32,
        is_down: bool,
        now: Instant,
        window: Duration,
    ) -> (Self, bool) {
        let is_lctrl = vk == VK_LCONTROL.0 as u32;
        if is_lctrl {
            if is_down {
                if self.ctrl_is_down {
                    return (self, false); // key repeat
                }
                return (
                    Self {
                        ctrl_is_down: true,
                        interrupted: false,
                        last_release: self.last_release,
                    },
                    false,
                );
            } else {
                // key up
                if !self.ctrl_is_down {
                    return (self, false);
                }
                if self.interrupted {
                    return (
                        Self {
                            ctrl_is_down: false,
                            interrupted: false,
                            last_release: None,
                        },
                        false,
                    );
                }
                let triggered = self
                    .last_release
                    .map(|prev| now.duration_since(prev) <= window)
                    .unwrap_or(false);
                return (
                    Self {
                        ctrl_is_down: false,
                        interrupted: false,
                        last_release: if triggered { None } else { Some(now) },
                    },
                    triggered,
                );
            }
        } else if is_down {
            // Any other key pressed breaks a Ctrl double-tap sequence (e.g. Ctrl+C).
            return (
                Self {
                    ctrl_is_down: self.ctrl_is_down,
                    interrupted: true,
                    last_release: None,
                },
                false,
            );
        }
        (self, false)
    }
}

struct HookState {
    tx: mpsc::Sender<HotkeyEvent>,
    double_tap: DoubleTapDetector,
}

static HOOK_STATE: OnceLock<Mutex<HookState>> = OnceLock::new();
static COLOR_PICKER_ENABLED: AtomicBool = AtomicBool::new(true);
static TEXT_EXTRACTOR_ENABLED: AtomicBool = AtomicBool::new(true);
static FIND_MY_MOUSE_ENABLED: AtomicBool = AtomicBool::new(true);
static DOUBLE_TAP_MS: AtomicU64 = AtomicU64::new(400);

pub fn sync_flags(
    color_picker: bool,
    text_extractor: bool,
    find_my_mouse: bool,
    double_tap_ms: u64,
) {
    COLOR_PICKER_ENABLED.store(color_picker, Ordering::Relaxed);
    TEXT_EXTRACTOR_ENABLED.store(text_extractor, Ordering::Relaxed);
    FIND_MY_MOUSE_ENABLED.store(find_my_mouse, Ordering::Relaxed);
    DOUBLE_TAP_MS.store(double_tap_ms.clamp(150, 1000), Ordering::Relaxed);
}

fn is_key_down(vk: u16) -> bool {
    unsafe { (GetAsyncKeyState(vk as i32) as u16 & 0x8000) != 0 }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let kb = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP;
        let vk = kb.vkCode;

        if let Some(state_lock) = HOOK_STATE.get() {
            if let Ok(mut st) = state_lock.try_lock() {
                if is_down {
                    let win_down = is_key_down(VK_LWIN.0) || is_key_down(VK_RWIN.0);
                    let shift_down = is_key_down(VK_LSHIFT.0) || is_key_down(VK_RSHIFT.0);

                    if win_down && shift_down && vk == VK_C.0 as u32
                        && COLOR_PICKER_ENABLED.load(Ordering::Relaxed)
                    {
                        let _ = st.tx.send(HotkeyEvent::ColorPicker);
                        return LRESULT(1); // swallow so Windows doesn't beep
                    }
                    if win_down && shift_down && vk == VK_T.0 as u32
                        && TEXT_EXTRACTOR_ENABLED.load(Ordering::Relaxed)
                    {
                        let _ = st.tx.send(HotkeyEvent::TextExtractor);
                        return LRESULT(1);
                    }
                }

                if (is_down || is_up) && FIND_MY_MOUSE_ENABLED.load(Ordering::Relaxed) {
                    let window = Duration::from_millis(DOUBLE_TAP_MS.load(Ordering::Relaxed));
                    let (next, triggered) =
                        st.double_tap.on_key(vk, is_down, Instant::now(), window);
                    st.double_tap = next;
                    if triggered {
                        let _ = st.tx.send(HotkeyEvent::FindMyMouse);
                    }
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Spawns the background Win32 low-level keyboard hook thread.
pub fn spawn_hotkey_listener() -> mpsc::Receiver<HotkeyEvent> {
    let (tx, rx) = mpsc::channel();
    let _ = HOOK_STATE.set(Mutex::new(HookState {
        tx,
        double_tap: DoubleTapDetector::default(),
    }));

    thread::spawn(|| unsafe {
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), None, 0);
        if let Ok(h) = hook {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(h);
        }
    });

    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_tap_triggers_only_on_clean_ctrl_pair() {
        let t0 = Instant::now();
        let w = Duration::from_millis(400);
        let d = DoubleTapDetector::default();
        let (d, trig) = d.on_key(VK_LCONTROL.0 as u32, true, t0, w);
        assert!(!trig);
        let (d, trig) = d.on_key(VK_LCONTROL.0 as u32, false, t0 + Duration::from_millis(50), w);
        assert!(!trig);
        let (d, trig) = d.on_key(VK_LCONTROL.0 as u32, true, t0 + Duration::from_millis(150), w);
        assert!(!trig);
        let (_, trig) = d.on_key(VK_LCONTROL.0 as u32, false, t0 + Duration::from_millis(200), w);
        assert!(trig);
    }

    #[test]
    fn ctrl_c_does_not_trigger_find_my_mouse() {
        let t0 = Instant::now();
        let w = Duration::from_millis(400);
        let d = DoubleTapDetector::default();
        let (d, _) = d.on_key(VK_LCONTROL.0 as u32, true, t0, w);
        let (d, _) = d.on_key(VK_C.0 as u32, true, t0 + Duration::from_millis(20), w);
        let (d, trig) = d.on_key(VK_LCONTROL.0 as u32, false, t0 + Duration::from_millis(40), w);
        assert!(!trig);
        let (d, _) = d.on_key(VK_LCONTROL.0 as u32, true, t0 + Duration::from_millis(100), w);
        let (_, trig) = d.on_key(VK_LCONTROL.0 as u32, false, t0 + Duration::from_millis(140), w);
        assert!(!trig);
    }
}
