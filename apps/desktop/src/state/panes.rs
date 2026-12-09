//! Session-local pane widths, constrained to leave room for the conversation.

use rune::{Drag, Phase};
use rune_kit::headless::split_drag::{SplitDragConfig, SplitDragEffect, SplitDragEvent, SplitDragState};

const ROOM_MIN: f32 = 320.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Sidebar,
    SidePanel,
    Thread,
}

impl Pane {
    fn limits(self) -> (f32, f32) {
        match self {
            Self::Sidebar => (220.0, 420.0),
            Self::SidePanel | Self::Thread => (300.0, 640.0),
        }
    }

    /// How its edge drags: the sidebar's right edge widens it moving right, a right-hand
    /// panel's left edge moving left.
    fn drag_config(self) -> SplitDragConfig {
        SplitDragConfig::points().reversed(self != Self::Sidebar)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PaneSize {
    pub width: f32,
    pub min: f32,
    pub max: f32,
}

impl PaneSize {
    fn new(pane: Pane, preferred: f32, available: f32) -> Self {
        let (min, max) = pane.limits();
        let max = available.clamp(0.0, max);
        let min = min.min(max);
        Self { width: preferred.clamp(min, max), min, max }
    }

    pub fn clamp(self, width: f32) -> f32 {
        width.clamp(self.min, self.max)
    }
}

pub struct PaneLayout {
    pub sidebar: Option<PaneSize>,
    /// Whether there is room to show the sidebar, independently of the call's preference.
    pub sidebar_available: bool,
    pub right: Option<(Pane, PaneSize)>,
}

/// A pane's edge being dragged: Rune's clamped splitter machine for the width shown, and which
/// pane it is, the width it showed and its preferred width from before. A drag that ends where
/// it began (a click, a drag against a limit, a cancel) keeps that preferred width rather than
/// the clamped one shown.
#[derive(Debug, Default)]
struct Resize {
    held: Option<Held>,
    drag: SplitDragState,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    pane: Pane,
    start: f32,
    previous: f32,
}

#[derive(Debug)]
pub struct PaneWidths {
    sidebar: f32,
    side: f32,
    thread: f32,
    resize: Resize,
}

impl Default for PaneWidths {
    fn default() -> Self {
        Self { sidebar: 260.0, side: 320.0, thread: 420.0, resize: Resize::default() }
    }
}

impl PaneWidths {
    /// `available` excludes the fixed rail. The sidebar yields in narrow windows while a
    /// right-hand panel is open; preferred widths return when there is room again.
    pub fn layout(&self, available: f32, sidebar: bool, right: Option<Pane>) -> PaneLayout {
        let available = available.max(0.0);
        let sidebar_min = Pane::Sidebar.limits().0;
        let right_min = right.map_or(0.0, |pane| pane.limits().0);
        let sidebar_available = right.is_none() || available >= sidebar_min + right_min + ROOM_MIN;
        let sidebar = (sidebar && sidebar_available).then(|| {
            PaneSize::new(
                Pane::Sidebar,
                self.sidebar,
                (available - right_min - ROOM_MIN).max(sidebar_min).min(available),
            )
        });
        // Keep the panel readable even when zoom leaves too little space for ROOM_MIN.
        let right = right.map(|pane| {
            let space = (available - sidebar.map_or(0.0, |size| size.width) - ROOM_MIN).max(right_min).min(available);
            (pane, PaneSize::new(pane, self.preferred(pane), space))
        });
        PaneLayout { sidebar, sidebar_available, right }
    }

    fn preferred(&self, pane: Pane) -> f32 {
        match pane {
            Pane::Sidebar => self.sidebar,
            Pane::SidePanel => self.side,
            Pane::Thread => self.thread,
        }
    }

    pub fn set(&mut self, pane: Pane, width: f32) {
        let (min, max) = pane.limits();
        let width = width.clamp(min, max);
        match pane {
            Pane::Sidebar => self.sidebar = width,
            Pane::SidePanel => self.side = width,
            Pane::Thread => self.thread = width,
        }
    }

    pub fn drag(&mut self, pane: Pane, size: PaneSize, drag: &Drag) {
        let config = pane.drag_config();
        if drag.phase == Phase::Down {
            self.resize.held = Some(Held { pane, start: size.width, previous: self.preferred(pane) });
            self.resize.drag.step(SplitDragEvent::press(0.0, size.width, size.min, size.max), &config);
            return;
        }
        let Some(Held { pane, start, previous }) = self.resize.held.filter(|held| held.pane == pane) else { return };
        let moved = self.resize.drag.step(SplitDragEvent::Moved { position: drag.dx }, &config).effect;
        let ended = (drag.phase == Phase::Up).then(|| {
            self.resize.held = None;
            let end = if drag.cancelled() { SplitDragEvent::Cancel } else { SplitDragEvent::Release };
            self.resize.drag.step(end, &config).effect
        });
        for effect in [moved, ended.flatten()].into_iter().flatten() {
            let width = match effect {
                SplitDragEffect::UpdateLive(width) | SplitDragEffect::Commit { value: width, .. } if width != start => {
                    width
                }
                _ => previous,
            };
            self.set(pane, width);
        }
    }
}

#[cfg(test)]
mod tests;
