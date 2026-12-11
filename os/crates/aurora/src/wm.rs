//! Window manager for the bare-metal desktop.
//!
//! The manager owns window identity, z-order, focus, minimize/restore,
//! maximize/restore, and keyboard move/resize. It is pure model code: the
//! compositor in `desktop` paints whatever this module returns, so the window
//! rules are testable on the host.
//!
//! One window is "focused". The kernel paints live document content only for
//! that window; the others keep their chrome and a static app card. This is a
//! deliberate memory bound, not hidden content: the mode is visible in the
//! status strip.

use crate::desktop::{DesktopApp, Rect};
use alloc::vec::Vec;

/// Smallest window that still shows a title bar and one content row.
pub const MIN_WIDTH: i32 = 320;
pub const MIN_HEIGHT: i32 = 220;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub id: u32,
    pub app: DesktopApp,
    pub rect: Rect,
    /// Bounds saved by `toggle_maximize`, so the restore is exact.
    pub restore: Option<Rect>,
    pub minimized: bool,
    pub maximized: bool,
    pub z: u32,
}

impl Window {
    /// Content area below the title bar and address row.
    ///
    /// The compositor owns this geometry, so the window model cannot drift
    /// from the painted rectangle.
    pub fn content_rect(&self) -> Rect {
        crate::desktop::content_rect(self.rect)
    }
}

#[derive(Debug, Clone)]
pub struct WindowManager {
    windows: Vec<Window>,
    focused: Option<u32>,
    next_id: u32,
    next_z: u32,
    bounds: Rect,
}

impl WindowManager {
    pub fn new(bounds: Rect) -> Self {
        WindowManager {
            windows: Vec::new(),
            focused: None,
            next_id: 1,
            next_z: 1,
            bounds,
        }
    }

    pub fn bounds(&self) -> Rect {
        self.bounds
    }

    /// Keep every window inside a resized screen.
    pub fn set_bounds(&mut self, bounds: Rect) {
        self.bounds = bounds;
        for index in 0..self.windows.len() {
            let rect = self.windows[index].rect;
            let clamped = clamp_rect(rect, bounds);
            self.windows[index].rect = clamped;
        }
        if let Some(focused) = self.focused {
            if self.windows.iter().any(|w| w.id == focused && w.maximized) {
                if let Some(window) = self.windows.iter_mut().find(|w| w.id == focused) {
                    window.rect = bounds;
                }
            }
        }
    }

    pub fn windows(&self) -> &[Window] {
        &self.windows
    }

    pub fn focused_id(&self) -> Option<u32> {
        self.focused
    }

    pub fn focused(&self) -> Option<&Window> {
        let id = self.focused?;
        self.windows.iter().find(|w| w.id == id)
    }

    pub fn focused_app(&self) -> Option<DesktopApp> {
        self.focused().map(|w| w.app)
    }

    /// Drop focus without closing anything, used when the wallpaper is clicked.
    pub fn blur(&mut self) {
        self.focused = None;
    }

    /// Replace a window rectangle from a pointer drag or corner resize. The
    /// result stays inside the screen and above the minimum size.
    pub fn set_rect(&mut self, id: u32, rect: Rect) -> bool {
        let bounds = self.bounds;
        let Some(window) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        window.rect = clamp_rect(rect, bounds);
        window.maximized = false;
        true
    }

    pub fn count(&self) -> usize {
        self.windows.len()
    }

    /// Open an app, or focus its existing window. Returns the window id.
    pub fn open(&mut self, app: DesktopApp) -> u32 {
        if let Some(window) = self.windows.iter().find(|w| w.app == app) {
            self.focus(window.id);
            return self.focused.unwrap_or(0);
        }
        // Every window opens at four fifths of the screen and cascades, so the
        // wallpaper, the strip, and the window edges stay visible. A maximized
        // window still covers the screen after Ctrl+Space.
        let index = self.windows.len() as i32;
        let width = (self.bounds.width * 4 / 5).max(MIN_WIDTH);
        let height = (self.bounds.height * 4 / 5).max(MIN_HEIGHT);
        let cascade = (index % 6) * 24;
        let x = self.bounds.x + (self.bounds.width - width) / 2 + cascade;
        let y = self.bounds.y + (self.bounds.height - height) / 2 + cascade / 2;
        let rect = clamp_rect(
            Rect {
                x,
                y,
                width,
                height,
            },
            self.bounds,
        );
        let id = self.next_id;
        self.next_id += 1;
        self.next_z += 1;
        self.windows.push(Window {
            id,
            app,
            rect,
            restore: None,
            minimized: false,
            maximized: false,
            z: self.next_z,
        });
        self.focused = Some(id);
        id
    }

    /// Focus a window and raise it. Minimized windows are restored.
    pub fn focus(&mut self, id: u32) -> bool {
        if !self.windows.iter().any(|w| w.id == id) {
            return false;
        }
        self.next_z += 1;
        let z = self.next_z;
        if let Some(window) = self.windows.iter_mut().find(|w| w.id == id) {
            window.z = z;
            window.minimized = false;
        }
        self.focused = Some(id);
        true
    }

    pub fn close(&mut self, id: u32) -> bool {
        let Some(index) = self.windows.iter().position(|w| w.id == id) else {
            return false;
        };
        self.windows.remove(index);
        if self.focused == Some(id) {
            self.focused = None;
            self.focus_top_visible();
        }
        true
    }

    pub fn close_focused(&mut self) -> bool {
        match self.focused {
            Some(id) => self.close(id),
            None => false,
        }
    }

    pub fn minimize(&mut self, id: u32) -> bool {
        let Some(window) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        window.minimized = true;
        if self.focused == Some(id) {
            self.focused = None;
            self.focus_top_visible();
        }
        true
    }

    pub fn minimize_focused(&mut self) -> bool {
        match self.focused {
            Some(id) => self.minimize(id),
            None => false,
        }
    }

    pub fn toggle_maximize(&mut self, id: u32) -> bool {
        let bounds = self.bounds;
        let Some(window) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        if window.maximized {
            if let Some(restore) = window.restore.take() {
                window.rect = clamp_rect(restore, bounds);
            }
            window.maximized = false;
        } else {
            window.restore = Some(window.rect);
            window.rect = bounds;
            window.maximized = true;
        }
        true
    }

    pub fn toggle_maximize_focused(&mut self) -> bool {
        match self.focused {
            Some(id) => self.toggle_maximize(id),
            None => false,
        }
    }

    /// Focus the next visible window in z-order (Alt+Tab style).
    pub fn cycle(&mut self) -> Option<u32> {
        let mut order: Vec<&Window> = self.windows.iter().filter(|w| !w.minimized).collect();
        if order.is_empty() {
            return None;
        }
        order.sort_by_key(|w| w.z);
        let next = match self.focused {
            Some(id) => {
                let index = order
                    .iter()
                    .position(|w| w.id == id)
                    .unwrap_or(order.len() - 1);
                order[(index + 1) % order.len()].id
            }
            None => order[order.len() - 1].id,
        };
        self.focus(next);
        Some(next)
    }

    /// Move the focused window. Keeps the title bar reachable.
    pub fn move_focused(&mut self, dx: i32, dy: i32) -> bool {
        let bounds = self.bounds;
        let Some(id) = self.focused else {
            return false;
        };
        let Some(window) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        if window.maximized {
            window.restore = Some(window.rect);
            window.maximized = false;
            window.rect.width = (window.rect.width * 4 / 5).max(MIN_WIDTH);
            window.rect.height = (window.rect.height * 4 / 5).max(MIN_HEIGHT);
        }
        let moved = Rect {
            x: window.rect.x + dx,
            y: window.rect.y + dy,
            width: window.rect.width,
            height: window.rect.height,
        };
        window.rect = clamp_rect(moved, bounds);
        true
    }

    /// Resize the focused window, bounded by the screen and the minimum size.
    pub fn resize_focused(&mut self, dw: i32, dh: i32) -> bool {
        let bounds = self.bounds;
        let Some(id) = self.focused else {
            return false;
        };
        let Some(window) = self.windows.iter_mut().find(|w| w.id == id) else {
            return false;
        };
        window.maximized = false;
        window.rect.width = (window.rect.width + dw).clamp(
            MIN_WIDTH,
            (bounds.x + bounds.width - window.rect.x).max(MIN_WIDTH),
        );
        window.rect.height = (window.rect.height + dh).clamp(
            MIN_HEIGHT,
            (bounds.y + bounds.height - window.rect.y).max(MIN_HEIGHT),
        );
        true
    }

    fn focus_top_visible(&mut self) {
        let top = self
            .windows
            .iter()
            .filter(|w| !w.minimized)
            .max_by_key(|w| w.z)
            .map(|w| w.id);
        self.focused = top;
    }
}

/// Keep a window inside `bounds` and above the minimum size.
pub fn clamp_rect(rect: Rect, bounds: Rect) -> Rect {
    let max_width = bounds.width.max(1);
    let max_height = bounds.height.max(1);
    let width = rect.width.clamp(MIN_WIDTH.min(max_width), max_width);
    let height = rect.height.clamp(MIN_HEIGHT.min(max_height), max_height);
    let max_x = (bounds.x + bounds.width - 48).max(bounds.x);
    let max_y = (bounds.y + bounds.height - 24).max(bounds.y);
    Rect {
        x: rect.x.clamp(bounds.x - width + 160, max_x),
        y: rect.y.clamp(bounds.y, max_y),
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Rect {
        Rect {
            x: 16,
            y: 56,
            width: 992,
            height: 600,
        }
    }

    #[test]
    fn first_window_is_centered_and_focused() {
        let mut wm = WindowManager::new(bounds());
        let id = wm.open(DesktopApp::Overview);
        assert_eq!(wm.count(), 1);
        assert_eq!(wm.focused_id(), Some(id));
        assert_eq!(wm.focused_app(), Some(DesktopApp::Overview));
        let window = wm.focused().unwrap();
        assert!(!window.maximized);
        assert!(window.rect.width < bounds().width);
        assert!(window.rect.height < bounds().height);
        assert_eq!(
            window.content_rect(),
            crate::desktop::content_rect(window.rect)
        );
    }

    #[test]
    fn reopening_an_app_focuses_instead_of_duplicating() {
        let mut wm = WindowManager::new(bounds());
        let first = wm.open(DesktopApp::Terminal);
        let second = wm.open(DesktopApp::Browser);
        assert_ne!(first, second);
        assert_eq!(wm.open(DesktopApp::Terminal), first);
        assert_eq!(wm.count(), 2);
        assert_eq!(wm.focused_id(), Some(first));
    }

    #[test]
    fn second_window_is_cascaded_and_smaller() {
        let mut wm = WindowManager::new(bounds());
        wm.open(DesktopApp::Overview);
        wm.open(DesktopApp::Terminal);
        let terminal = wm
            .windows()
            .iter()
            .find(|w| w.app == DesktopApp::Terminal)
            .unwrap();
        assert!(terminal.rect.width < bounds().width);
        assert!(terminal.rect.height < bounds().height);
        assert!(!terminal.maximized);
        let content = terminal.content_rect();
        assert!(content.x > terminal.rect.x);
        assert!(content.y > terminal.rect.y);
        assert!(content.x + content.width <= terminal.rect.x + terminal.rect.width);
    }

    #[test]
    fn minimize_moves_focus_and_close_stays_sound() {
        let mut wm = WindowManager::new(bounds());
        let a = wm.open(DesktopApp::Overview);
        let b = wm.open(DesktopApp::Terminal);
        assert_eq!(wm.focused_id(), Some(b));
        assert!(wm.minimize(b));
        assert_eq!(wm.focused_id(), Some(a));
        assert!(wm.windows().iter().any(|w| w.id == b && w.minimized));
        assert!(wm.close(b));
        assert_eq!(wm.count(), 1);
        assert!(wm.close(a));
        assert_eq!(wm.focused_id(), None);
        assert_eq!(wm.cycle(), None);
    }

    #[test]
    fn maximize_restores_exact_bounds() {
        let mut wm = WindowManager::new(bounds());
        wm.open(DesktopApp::Overview);
        wm.open(DesktopApp::Terminal);
        let id = wm.focused_id().unwrap();
        let original = wm.focused().unwrap().rect;
        assert!(wm.toggle_maximize(id));
        assert_eq!(wm.focused().unwrap().rect, bounds());
        assert!(wm.toggle_maximize(id));
        assert_eq!(wm.focused().unwrap().rect, original);
    }

    #[test]
    fn move_and_resize_stay_on_screen() {
        let mut wm = WindowManager::new(bounds());
        wm.open(DesktopApp::Overview);
        wm.open(DesktopApp::Terminal);
        assert!(wm.move_focused(-10_000, -10_000));
        let moved = wm.focused().unwrap().rect;
        assert!(moved.x + moved.width > bounds().x);
        assert!(moved.y >= bounds().y);
        assert!(wm.resize_focused(10_000, 10_000));
        let resized = wm.focused().unwrap().rect;
        assert!(resized.x + resized.width <= bounds().x + bounds().width);
        assert!(resized.width >= MIN_WIDTH);
    }

    #[test]
    fn cycle_visits_visible_windows_in_z_order() {
        let mut wm = WindowManager::new(bounds());
        let a = wm.open(DesktopApp::Overview);
        let b = wm.open(DesktopApp::Terminal);
        let c = wm.open(DesktopApp::Browser);
        assert_eq!(wm.cycle(), Some(a));
        assert_eq!(wm.cycle(), Some(b));
        assert_eq!(wm.cycle(), Some(c));
        wm.minimize(b);
        assert_eq!(wm.cycle(), Some(a));
    }
}
