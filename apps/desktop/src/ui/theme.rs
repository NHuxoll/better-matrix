//! Semantic colours for the whole app. Views read roles (`sidebar_text`, `unread`, …), never
//! raw colours; the theme chosen for the mode showing fills them ([`Palette::new`]).

use rune::{Color, oklch};

use crate::state::{Colors, Role};

/// Every colour role the UI paints with.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Which colours these are ([`Colors::identity`]), for a memo's version.
    pub identity: u64,
    pub dark: bool,
    pub rail_bg: Color,
    pub sidebar_bg: Color,
    pub sidebar_text: Color,
    pub sidebar_text_muted: Color,
    pub sidebar_hover: Color,
    pub sidebar_selected: Color,
    pub sidebar_selected_text: Color,
    /// Behind a room or direct chat with something new in it.
    pub sidebar_unread: Color,
    pub sidebar_divider: Color,
    pub bg: Color,
    pub surface: Color,
    pub text: Color,
    pub text_muted: Color,
    pub divider: Color,
    pub hover: Color,
    /// Behind other people's messages in chat bubbles.
    pub bubble: Color,
    /// Behind the user's own messages in chat bubbles.
    pub bubble_own: Color,
    /// The time and status inside a bubble: muted, yet clear on either bubble.
    pub bubble_meta: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub mention: Color,
    pub danger: Color,
    pub success: Color,
    pub warning: Color,
    /// The colours of code in a known language, by kind of token.
    pub syntax: rune_kit::syntax::SyntaxTheme,
}

impl Palette {
    /// The roles views paint with, from a theme's colours ([`crate::state::themes`]). Whether
    /// it is dark goes by the background, so a dark theme chosen for light mode still draws
    /// code and the sign-in backdrop for a dark background.
    pub fn new(c: &Colors) -> Palette {
        let dark = c.dark();
        Palette {
            identity: c.identity(),
            dark,
            syntax: rune_kit::syntax::SyntaxTheme::neutral(dark),
            rail_bg: c[Role::Rail],
            sidebar_bg: c[Role::Sidebar],
            sidebar_text: c[Role::SidebarText],
            sidebar_text_muted: c[Role::SidebarTextMuted],
            sidebar_hover: c[Role::SidebarHover],
            sidebar_selected: c[Role::SidebarSelected],
            sidebar_unread: c[Role::SidebarUnread],
            sidebar_selected_text: c[Role::SidebarSelectedText],
            sidebar_divider: c[Role::SidebarDivider],
            bg: c[Role::Background],
            surface: c[Role::Surface],
            text: c[Role::Text],
            text_muted: c[Role::TextMuted],
            divider: c[Role::Divider],
            hover: c[Role::Hover],
            bubble: c[Role::Bubble],
            bubble_own: c[Role::OwnBubble],
            bubble_meta: c[Role::BubbleMeta],
            accent: c[Role::Accent],
            on_accent: c[Role::OnAccent],
            mention: c[Role::Mention],
            danger: c[Role::Danger],
            success: c[Role::Success],
            warning: c[Role::Warning],
        }
    }
}

/// The Default theme's palette, light or dark.
#[cfg(test)]
pub fn palette(dark: bool) -> Palette {
    Palette::new(&crate::state::default_colors(dark))
}

/// A stable colour per Matrix ID, for avatars and sender names.
pub fn identity_color(id: &str) -> Color {
    // FNV-1a: stable across runs and platforms, unlike `DefaultHasher`.
    let hash = id.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    let hue = (hash % 360) as f32;
    oklch(0.62, 0.13, hue)
}

/// Type scale.
/// The height of every pane's header (sidebar, room, thread, overview), so their dividers meet
/// in one line across the window.
pub const HEADER_HEIGHT: f32 = 56.0;

pub mod font {
    use rune::TextStyle;

    pub const WORKSPACE: TextStyle = TextStyle::new(17.0, 700.0);
    pub const HEADER: TextStyle = TextStyle::new(16.0, 700.0);
    pub const BODY: TextStyle = TextStyle::new(15.0, 400.0).lh(22.0);
    pub const BODY_STRONG: TextStyle = TextStyle::new(15.0, 700.0);
    pub const NAV: TextStyle = TextStyle::new(15.0, 400.0);
    pub const NAV_STRONG: TextStyle = TextStyle::new(15.0, 700.0);
    pub const SECTION: TextStyle = TextStyle::new(13.0, 600.0);
    /// A section title with something new in it.
    pub const SECTION_STRONG: TextStyle = TextStyle::new(13.0, 700.0);
    pub const META: TextStyle = TextStyle::new(12.0, 400.0);
    pub const BADGE: TextStyle = TextStyle::new(11.0, 700.0);
    /// A tag beside a name, such as the space a room on Home comes from.
    pub const TAG: TextStyle = TextStyle::new(11.0, 500.0);
    pub const TITLE: TextStyle = TextStyle::new(28.0, 700.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_color_should_be_stable_per_id() {
        assert_eq!(identity_color("@a:example.org"), identity_color("@a:example.org"));
    }

    #[test]
    fn identity_color_should_differ_between_ids() {
        assert_ne!(identity_color("@a:example.org"), identity_color("@b:example.org"));
    }
}
