//! Where the mouse is over the window: the shared window frame (`chrome`)
//! hands the button's release back to the interface at that place after
//! the system has moved or resized the window.

use std::cell::Cell;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::event::WindowEvent;

thread_local! {
    static CURSOR: Cell<Option<(f32, f32)>> = const { Cell::new(None) };
}

/// Follow the mouse over `window`.
pub fn track(window: &slint::Window) {
    window.on_winit_window_event(|_, e| {
        match e {
            WindowEvent::CursorMoved { position, .. } => CURSOR.set(Some((position.x as f32, position.y as f32))),
            WindowEvent::CursorLeft { .. } => CURSOR.set(None),
            _ => {}
        }
        slint::winit_030::EventResult::Propagate
    });
}

/// Where the mouse is, in physical pixels of the window.
pub fn cursor() -> Option<(f32, f32)> {
    CURSOR.get()
}
