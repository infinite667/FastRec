//! Listen only while our window is choosing a shortcut. Keep the first press
//! until the next frame, including keys egui does not know about.

use std::cell::RefCell;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, MSG, WM_INPUT, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use fastrec::win_ffi::{shortcut_message, ESC_HOTKEY};
use crate::state::FastRecUiState;

#[derive(Default)]
struct Choice {
    ctx: Option<egui::Context>,
    pressed: Option<String>,
    unpaired: Unpaired,
}

/// Windows can reserve a registered shortcut before WM_KEYDOWN reaches
/// the window. winit also receives foreground WM_INPUT on its helper window.
/// Use that pair only if no ordinary press (including a repeat) arrived.
#[derive(Default)]
struct Unpaired(Option<(u32, String)>);

impl Unpaired {
    fn press(&mut self, vk: u32, name: String) {
        if self.0.is_none() {
            self.0 = Some((vk, name));
        }
    }

    fn release(&mut self, vk: u32) -> Option<String> {
        self.0.take_if(|(key, _)| *key == vk).map(|(_, name)| name)
    }

    fn input(&mut self, msg: &MSG) -> Option<String> {
        use windows::Win32::UI::Input::{
            GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTHEADER, RID_INPUT, RIM_TYPEKEYBOARD,
        };
        // RIM_INPUT only. Never take background input, even if winit changes
        // its registration. The main window must still be in front.
        if msg.wParam.0 != 0 {
            return None;
        }
        let mut input = RAWINPUT::default();
        let mut bytes = size_of::<RAWINPUT>() as u32;
        // SAFETY: the hook is inside the dispatch of this WM_INPUT. The
        // buffer is aligned, and the union is read only for a keyboard.
        let key = unsafe {
            let read = GetRawInputData(HRAWINPUT(msg.lParam.0 as *mut _), RID_INPUT,
                Some(std::ptr::from_mut(&mut input).cast()), &mut bytes, size_of::<RAWINPUTHEADER>() as u32);
            if read == u32::MAX || input.header.dwType != RIM_TYPEKEYBOARD.0 {
                return None;
            }
            input.data.keyboard
        };
        if !fastrec::win_ffi::own_window_is_foreground() {
            return None;
        }
        let vk = u32::from(key.VKey);
        if matches!(key.Message, WM_KEYUP | WM_SYSKEYUP) {
            return self.release(vk);
        }
        if let Some(name) = shortcut_message(key.Message, vk, 0) {
            self.press(vk, name);
        }
        None
    }
}

thread_local! {
    static CHOICE: RefCell<Choice> = RefCell::default();
}

pub(super) fn listen(ctx: &egui::Context, waiting: bool) {
    CHOICE.with_borrow_mut(|choice| {
        if !waiting || !ctx.input(|i| i.focused) {
            *choice = Choice::default();
        } else if choice.ctx.is_none() {
            choice.ctx = Some(ctx.clone());
        }
    });
}

pub(crate) fn message(msg: &MSG) {
    if !matches!(msg.message, WM_INPUT | WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP) {
        return;
    }
    CHOICE.with_borrow_mut(|choice| {
        let Some(ctx) = &choice.ctx else { return };
        if choice.pressed.is_some() {
            return;
        }
        if msg.message == WM_INPUT {
            choice.pressed = choice.unpaired.input(msg);
        } else if msg.hwnd == unsafe { GetForegroundWindow() } {
            let vk = msg.wParam.0 as u32;
            if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                choice.unpaired.release(vk);
            }
            choice.pressed = shortcut_message(msg.message, vk, msg.lParam.0);
        }
        if choice.pressed.is_some() {
            ctx.request_repaint();
        }
    });
}

/// True also in the frame that ends selection, so Esc cannot exit fullscreen.
pub fn run(ctx: &egui::Context, state: &mut FastRecUiState, now: f64) -> bool {
    if state.settings.rebind.is_none() {
        return false;
    }
    let combo = CHOICE.with_borrow_mut(|choice| choice.pressed.take());
    match combo {
        Some(combo) if combo == ESC_HOTKEY => state.escape_rebind(now),
        Some(combo) => state.apply_rebind(combo, now),
        None if ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key {
            key: egui::Key::Escape, pressed: true, repeat: false, ..
        }))) => state.escape_rebind(now),
        None => {}
    }
    true
}

#[test]
fn a_reserved_key_needs_a_fresh_pair_and_counts_once() {
    let mut keys = Unpaired::default();
    assert_eq!(keys.release(0x79), None);
    keys.press(0x79, "Ctrl+F10".into());
    keys.press(0x79, "F10".into());
    assert_eq!(keys.release(0x11), None);
    assert_eq!(keys.release(0x79).as_deref(), Some("Ctrl+F10"));
    assert_eq!(keys.release(0x79), None);
}
