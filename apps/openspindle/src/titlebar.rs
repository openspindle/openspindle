//! macOS: the window's content runs under a transparent title bar, and its stoplight buttons sit
//! inline in the app's header, centred in its height, as an overlay title bar does. AppKit puts
//! them back where it keeps them on a resize, a fullscreen change or the window becoming key, so
//! `place` is called every frame; it only moves them when they are elsewhere.
//!
//! The one module allowed `unsafe` code (the workspace denies it): the binding marks
//! `NSView::superview` unsafe because a view's superview may be any NSView subclass; the code only
//! reads and sets its frame, which every NSView has, on the main thread.
#![allow(unsafe_code)]

use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSWindowButton};
use objc2_foundation::NSRect;

/// Where the close button's left edge is, from the window's left, pt.
const LEADING: f64 = 16.0;
/// What the header leaves at its start for the three buttons, pt.
pub const INSET: f32 = 78.0;

/// Every frame, on the main thread: the app's window's title bar `height` pt tall (the
/// header's), its buttons centred in it.
pub fn place(height: f64) {
    let Some(main) = MainThreadMarker::new() else { return };
    // The app has one window.
    let Some(window) = NSApplication::sharedApplication(main).windows().firstObject() else { return };
    let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) else { return };
    let buttons =
        [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton]
            .map(|kind| window.standardWindowButton(kind));
    // The buttons' view, and the title bar's container above it.
    // SAFETY: on the main thread (`main`); only the views' frames are read and set.
    let Some(container) = (unsafe { close.superview().and_then(|view| view.superview()) }) else { return };
    let size = close.frame().size;
    let mut bar: NSRect = container.frame();
    let top = window.frame().size.height;
    if (bar.size.height - height).abs() > 0.5 || (bar.origin.y - (top - height)).abs() > 0.5 {
        bar.size.height = height;
        bar.origin.y = top - height;
        container.setFrame(bar);
    }
    let gap = buttons[1].as_ref().map_or(20.0, |next| next.frame().origin.x - close.frame().origin.x);
    let y = (height - size.height) / 2.0;
    for (index, button) in buttons.iter().enumerate() {
        let Some(button) = button else { continue };
        let mut at = button.frame();
        let x = LEADING + gap * index as f64;
        if (at.origin.x - x).abs() > 0.5 || (at.origin.y - y).abs() > 0.5 {
            at.origin.x = x;
            at.origin.y = y;
            button.setFrame(at);
        }
    }
}
