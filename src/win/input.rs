//! Mouse and keyboard output via SendInput / SetCursorPos.
use std::time::{Duration, Instant};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MapVirtualKeyW, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MAPVK_VK_TO_VSC_EX, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, MOUSE_EVENT_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos};

fn flags(button: &str) -> (MOUSE_EVENT_FLAGS, MOUSE_EVENT_FLAGS) {
    match button {
        "right" => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        "middle" => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        _ => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    }
}

/// Tags every click we send, so the recording hook can skip exactly our own input.
pub const OUR_INPUT: usize = 0x41_43_4C_4B; // "ACLK"

fn mouse_input(flag: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flag, dwExtraInfo: OUR_INPUT, ..Default::default() } },
    }
}

fn send(inputs: &[INPUT]) {
    unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
}

/// Hold timing: sleep through most of it, busy-wait the last 2 ms where sleep is too coarse.
fn spin(d: Duration) {
    let end = Instant::now() + d;
    if d > Duration::from_millis(3) {
        std::thread::sleep(d - Duration::from_millis(2));
    }
    while Instant::now() < end {
        std::hint::spin_loop();
    }
}

/// `clicks` clicks of `button`; `hold_ms` > 0 holds the button down that long (used by macros for reliability).
pub fn send_click(button: &str, clicks: u32, hold_ms: u64) {
    let (down, up) = flags(button);
    for i in 0..clicks {
        if hold_ms > 0 {
            send(&[mouse_input(down)]);
            spin(Duration::from_millis(hold_ms));
            send(&[mouse_input(up)]);
        } else {
            send(&[mouse_input(down), mouse_input(up)]);
        }
        if i + 1 < clicks {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Press or release one key. Sent as a scan code (with the extended flag when needed) because many
/// games read the physical key and ignore virtual-key-only input; keys without a scan code
/// (some media keys) fall back to the virtual key.
pub fn send_key(vk: u32, down: bool) {
    let scan = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC_EX) };
    let mut ki = KEYBDINPUT { dwExtraInfo: OUR_INPUT, ..Default::default() };
    if scan == 0 {
        ki.wVk = windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY(vk as u16);
    } else {
        ki.wScan = (scan & 0xFF) as u16;
        ki.dwFlags = KEYEVENTF_SCANCODE;
        if scan & 0xFF00 == 0xE000 {
            ki.dwFlags |= KEYEVENTF_EXTENDEDKEY;
        }
    }
    if !down {
        ki.dwFlags |= KEYEVENTF_KEYUP;
    }
    send(&[INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }]);
}

/// Taps a key or combo: keys go down in order and come up in reverse (ctrl+c = ctrl, c, c up, ctrl up).
pub fn send_keys(vks: &[u32], hold_ms: u64) {
    vks.iter().for_each(|vk| send_key(*vk, true));
    spin(Duration::from_millis(hold_ms));
    vks.iter().rev().for_each(|vk| send_key(*vk, false));
}

/// Press or release only, for hold-to-drag.
pub fn send_button(button: &str, down: bool) {
    let (d, u) = flags(button);
    send(&[mouse_input(if down { d } else { u })]);
}

pub fn move_cursor(x: i32, y: i32) {
    unsafe {
        let _ = SetCursorPos(x, y);
    }
}

pub fn cursor_pos() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}
