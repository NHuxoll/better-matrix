//! Themes: the colours the app paints with, one set for light mode and one for dark. A theme is
//! a preset (Default, Claude, T3 Chat, Vercel), the desktop's own on Omarchy, or one the user
//! made. Each mode picks its theme on its own (`Settings::light_theme`, `Settings::dark_theme`).
//!
//! Colours are given as design tokens, the CSS custom properties shadcn and tweakcn write
//! (`--background`, `--primary`, `--sidebar-accent`, …), plus a few of the app's own for roles
//! those don't name (`--bubble-own`, `--rail`). The presets are written that way, and a theme's
//! CSS pasted into the editor goes through the same reading.

use std::sync::LazyLock;

use rune::{Color, oklch, oklcha, oklcha_mapped};
use serde::{Deserialize, Serialize};

use crate::i18n::t;

/// A colour the app paints with: a field in the theme editor, a token in CSS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Background,
    Text,
    Accent,
    Sidebar,
    OwnBubble,
    Surface,
    TextMuted,
    Divider,
    Hover,
    Bubble,
    BubbleMeta,
    OnAccent,
    Mention,
    Danger,
    Success,
    Warning,
    Rail,
    SidebarText,
    SidebarTextMuted,
    SidebarHover,
    SidebarSelected,
    SidebarSelectedText,
    SidebarUnread,
    SidebarDivider,
}

impl Role {
    pub const COUNT: usize = 24;

    pub const ALL: [Role; Role::COUNT] = [
        Role::Background,
        Role::Text,
        Role::Accent,
        Role::Sidebar,
        Role::OwnBubble,
        Role::Surface,
        Role::TextMuted,
        Role::Divider,
        Role::Hover,
        Role::Bubble,
        Role::BubbleMeta,
        Role::OnAccent,
        Role::Mention,
        Role::Danger,
        Role::Success,
        Role::Warning,
        Role::Rail,
        Role::SidebarText,
        Role::SidebarTextMuted,
        Role::SidebarHover,
        Role::SidebarSelected,
        Role::SidebarSelectedText,
        Role::SidebarUnread,
        Role::SidebarDivider,
    ];

    /// The roles the editor shows until Advanced shows them all.
    pub const BASIC: [Role; 5] = [Role::Background, Role::Text, Role::Accent, Role::Sidebar, Role::OwnBubble];

    fn index(self) -> usize {
        self as usize
    }

    /// Its CSS custom property, without the dashes: shadcn's name where shadcn has the role,
    /// the app's own otherwise. Stable: custom themes are saved by it.
    pub fn token(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::Text => "foreground",
            Self::Accent => "primary",
            Self::Sidebar => "sidebar",
            Self::OwnBubble => "bubble-own",
            Self::Surface => "card",
            Self::TextMuted => "muted-foreground",
            Self::Divider => "border",
            Self::Hover => "hover",
            Self::Bubble => "muted",
            Self::BubbleMeta => "bubble-meta",
            Self::OnAccent => "primary-foreground",
            Self::Mention => "mention",
            Self::Danger => "destructive",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Rail => "rail",
            Self::SidebarText => "sidebar-foreground",
            Self::SidebarTextMuted => "sidebar-muted-foreground",
            Self::SidebarHover => "sidebar-hover",
            Self::SidebarSelected => "sidebar-accent",
            Self::SidebarSelectedText => "sidebar-accent-foreground",
            Self::SidebarUnread => "sidebar-unread",
            Self::SidebarDivider => "sidebar-divider",
        }
    }

    /// The role a token names: its own, or shadcn's older `--sidebar-background`.
    pub fn from_token(token: &str) -> Option<Role> {
        let token = if token == "sidebar-background" { "sidebar" } else { token };
        Self::ALL.into_iter().find(|role| role.token() == token)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Background => t!("theme.role.background"),
            Self::Text => t!("theme.role.text"),
            Self::Accent => t!("theme.role.accent"),
            Self::Sidebar => t!("theme.role.sidebar"),
            Self::OwnBubble => t!("theme.role.own_bubble"),
            Self::Surface => t!("theme.role.surface"),
            Self::TextMuted => t!("theme.role.text_muted"),
            Self::Divider => t!("theme.role.divider"),
            Self::Hover => t!("theme.role.hover"),
            Self::Bubble => t!("theme.role.bubble"),
            Self::BubbleMeta => t!("theme.role.bubble_meta"),
            Self::OnAccent => t!("theme.role.on_accent"),
            Self::Mention => t!("theme.role.mention"),
            Self::Danger => t!("theme.role.danger"),
            Self::Success => t!("theme.role.success"),
            Self::Warning => t!("theme.role.warning"),
            Self::Rail => t!("theme.role.rail"),
            Self::SidebarText => t!("theme.role.sidebar_text"),
            Self::SidebarTextMuted => t!("theme.role.sidebar_text_muted"),
            Self::SidebarHover => t!("theme.role.sidebar_hover"),
            Self::SidebarSelected => t!("theme.role.sidebar_selected"),
            Self::SidebarSelectedText => t!("theme.role.sidebar_selected_text"),
            Self::SidebarUnread => t!("theme.role.sidebar_unread"),
            Self::SidebarDivider => t!("theme.role.sidebar_divider"),
        }
    }

    /// What this role follows when a theme sets the roles it comes from but not it: the
    /// sources, and how it is made from them. shadcn has no token for these (or one that
    /// themes set carelessly, as tweakcn's `--sidebar-border`).
    fn derived(self) -> Option<(&'static [Role], Derive)> {
        Some(match self {
            Self::Hover => (&[Role::Text], |c, dark| c[Role::Text].alpha(if dark { 0.05 } else { 0.04 })),
            Self::OwnBubble => (&[Role::Background, Role::Accent], |c, dark| {
                mix(c[Role::Background], c[Role::Accent], if dark { 0.2 } else { 0.12 })
            }),
            Self::BubbleMeta => (&[Role::TextMuted], |c, _| c[Role::TextMuted]),
            Self::Mention => (&[Role::Danger], |c, _| c[Role::Danger]),
            Self::Rail => (&[Role::Sidebar], |c, dark| shade(c[Role::Sidebar], if dark { -0.035 } else { -0.018 })),
            Self::SidebarTextMuted => (&[Role::TextMuted], |c, _| c[Role::TextMuted]),
            Self::SidebarHover => {
                (&[Role::SidebarText], |c, dark| c[Role::SidebarText].alpha(if dark { 0.06 } else { 0.05 }))
            }
            Self::SidebarUnread => (&[Role::Accent], |c, dark| c[Role::Accent].alpha(if dark { 0.18 } else { 0.12 })),
            Self::SidebarDivider => (&[Role::Divider], |c, _| c[Role::Divider]),
            _ => return None,
        })
    }
}

/// How a role is made from the colours it follows, in a light or dark (`true`) theme.
type Derive = fn(&Colors, bool) -> Color;

/// `t` of the way from `a` to `b` in Oklab, where equal steps look equal.
fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_oklab(), b.to_oklab());
    Color::from_oklab(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t))
}

/// `color` lighter (or darker, for a negative `by`) in Oklab lightness.
fn shade(color: Color, by: f32) -> Color {
    let [l, a, b, alpha] = color.to_oklab();
    Color::from_oklab([(l + by).clamp(0.0, 1.0), a, b, alpha])
}

/// A colour for every role: a theme's colours in one mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colors([Color; Role::COUNT]);

impl std::ops::Index<Role> for Colors {
    type Output = Color;
    fn index(&self, role: Role) -> &Color {
        &self.0[role.index()]
    }
}

impl std::ops::IndexMut<Role> for Colors {
    fn index_mut(&mut self, role: Role) -> &mut Color {
        &mut self.0[role.index()]
    }
}

impl Colors {
    /// Whether these are dark colours, by the background: what the app's own drawing (code,
    /// the sign-in backdrop, scroll bars) goes by, whichever mode shows them.
    pub fn dark(&self) -> bool {
        self[Role::Background].to_oklab()[0] < 0.6
    }

    /// These colours with `tokens` (CSS custom property names without the dashes) set, and the
    /// roles that follow a set one ([`Role::derived`]) following it unless set themselves.
    /// Tokens the app doesn't paint with are left out; how many were used comes back.
    pub fn with_tokens(mut self, tokens: &[(String, Color)], dark: bool) -> (Colors, usize) {
        let mut set = [false; Role::COUNT];
        let mut used = 0;
        for (token, color) in tokens {
            if let Some(role) = Role::from_token(token) {
                self[role] = *color;
                set[role.index()] = true;
                used += 1;
            }
        }
        for role in Role::ALL {
            if set[role.index()] {
                continue;
            }
            if let Some((sources, derive)) = role.derived()
                && sources.iter().any(|source| set[source.index()])
            {
                self[role] = derive(&self, dark);
            }
        }
        (self, used)
    }

    /// The colours' identity: equal for equal colours, and all but surely different otherwise.
    /// A memo that paints with the palette keys on it.
    pub fn identity(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        for color in self.0 {
            [color.r, color.g, color.b, color.a].map(f32::to_bits).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// A whole theme from its main colours, the rest made from them as Omarchy's own apps make
    /// them (the text over the background at a few strengths); status colours stay `base`'s.
    pub fn from_main(base: &Colors, background: Color, text: Color, accent: Color, sidebar: Color) -> Colors {
        let mut c = *base;
        c[Role::Background] = background;
        c[Role::Text] = text;
        c[Role::Accent] = accent;
        c[Role::Sidebar] = sidebar;
        let dark = c.dark();
        let over = |strength: f32| mix(background, text, strength);
        c[Role::Surface] = over(0.04);
        c[Role::Bubble] = over(0.08);
        c[Role::Divider] = over(0.12);
        c[Role::TextMuted] = over(0.6);
        c[Role::OnAccent] = if accent.to_oklab()[0] > 0.65 { oklch(0.15, 0.0, 0.0) } else { oklch(1.0, 0.0, 0.0) };
        c[Role::SidebarText] = readable(sidebar, text);
        c[Role::SidebarSelected] = mix(sidebar, accent, if dark { 0.3 } else { 0.15 });
        c[Role::SidebarSelectedText] = readable(c[Role::SidebarSelected], text);
        for role in Role::ALL {
            if let Some((_, derive)) = role.derived() {
                c[role] = derive(&c, dark);
            }
        }
        // Room names are muted sidebar text: made on the sidebar, which can be far from the
        // page's background.
        c[Role::SidebarTextMuted] = mix(sidebar, c[Role::SidebarText], 0.6);
        c
    }

    /// These colours in another accent: the accent and the text on it, and the colours made
    /// from the accent (the selected room and its name, the unread tint, the user's own bubble)
    /// turned to its hue, each keeping its lightness and taking the accent's chroma in
    /// proportion, so a grey accent makes them grey and the theme's lightness steps stay.
    #[must_use]
    pub fn with_accent(&self, accent: Color) -> Colors {
        let mut c = *self;
        let chroma_of = |color: Color| {
            let [_, a, b, _] = color.to_oklab();
            (a.hypot(b), b.atan2(a))
        };
        let ((chroma, hue), (was, _)) = (chroma_of(accent), chroma_of(self[Role::Accent]));
        let scale = if was > 0.02 { (chroma / was).min(1.5) } else { 1.0 };
        for role in [Role::SidebarSelected, Role::SidebarSelectedText, Role::SidebarUnread, Role::OwnBubble] {
            let [l, a, b, alpha] = c[role].to_oklab();
            // Another hue at the same chroma can leave the screen's colours: less chroma, then.
            c[role] = oklcha_mapped(l, a.hypot(b) * scale, hue.to_degrees(), alpha);
        }
        c[Role::Accent] = accent;
        c[Role::OnAccent] = if accent.to_oklab()[0] > 0.65 { oklch(0.15, 0.0, 0.0) } else { oklch(1.0, 0.0, 0.0) };
        c
    }

    /// These colours with more contrast, as the system asks: muted text, the time in a bubble
    /// and the dividers drawn closer to the text they sit by.
    #[must_use]
    pub fn with_more_contrast(&self) -> Colors {
        let mut c = *self;
        c[Role::TextMuted] = mix(c[Role::TextMuted], c[Role::Text], 0.5);
        c[Role::BubbleMeta] = mix(c[Role::BubbleMeta], c[Role::Text], 0.5);
        c[Role::SidebarTextMuted] = mix(c[Role::SidebarTextMuted], c[Role::SidebarText], 0.5);
        c[Role::Divider] = mix(c[Role::Divider], c[Role::Text], 0.25);
        c[Role::SidebarDivider] = mix(c[Role::SidebarDivider], c[Role::SidebarText], 0.25);
        c
    }
}

/// What the system asks of the app's look, read from the window as it draws (`Cx`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SystemLook {
    /// The accent colour the user chose in the system's settings, when it has one of its own
    /// (macOS, Windows, the XDG portal's `accent-color` on GNOME and KDE). The Default theme
    /// takes it while [`Settings::system_accent`](super::Settings::system_accent) is on.
    pub accent: Option<Color>,
    /// The system asks for more contrast (macOS's Increase Contrast, a Windows contrast theme,
    /// GNOME's High Contrast): every theme draws [`Colors::with_more_contrast`].
    pub more_contrast: bool,
    /// The system's text size (Windows' Text size, GNOME's text scaling factor), `1.0` by
    /// default: the interface size is scaled by it.
    pub text_scale: f32,
}

impl Default for SystemLook {
    fn default() -> Self {
        Self { accent: None, more_contrast: false, text_scale: 1.0 }
    }
}

/// `text` when it reads on `fill`; else near black or near white, whichever stands further off: a sidebar the
/// user made dark under a light theme's dark text.
fn readable(fill: Color, text: Color) -> Color {
    let lightness = |color: Color| color.to_oklab()[0];
    if (lightness(fill) - lightness(text)).abs() >= 0.45 {
        text
    } else if lightness(fill) > 0.58 {
        oklch(0.2, 0.0, 0.0)
    } else {
        oklch(0.96, 0.0, 0.0)
    }
}

/// The app's own colours, the Default theme's: light or dark.
pub fn default_colors(dark: bool) -> Colors {
    let primary = oklch(0.6231, 0.1880, 259.8145);
    let destructive = oklch(0.6368, 0.2078, 25.3313);
    let mut c = Colors([Color::TRANSPARENT; Role::COUNT]);
    c[Role::Accent] = primary;
    c[Role::OnAccent] = oklch(1.0, 0.0, 0.0);
    c[Role::Mention] = destructive;
    c[Role::Danger] = destructive;
    c[Role::Success] = oklch(0.68, 0.15, 150.0);
    c[Role::Warning] = oklch(0.78, 0.15, 75.0);
    if dark {
        c[Role::Rail] = oklch(0.17, 0.0, 0.0);
        c[Role::Sidebar] = oklch(0.2046, 0.0, 0.0);
        c[Role::SidebarText] = oklch(0.9219, 0.0, 0.0);
        c[Role::SidebarTextMuted] = oklch(0.7155, 0.0, 0.0);
        c[Role::SidebarHover] = oklcha(1.0, 0.0, 0.0, 0.06);
        c[Role::SidebarSelected] = oklch(0.3791, 0.1378, 265.5222);
        c[Role::SidebarUnread] = oklcha(0.6231, 0.1880, 259.8145, 0.18);
        c[Role::SidebarSelectedText] = oklch(0.8823, 0.0571, 254.1284);
        c[Role::SidebarDivider] = oklch(0.3715, 0.0, 0.0);
        c[Role::Background] = oklch(0.2046, 0.0, 0.0);
        c[Role::Surface] = oklch(0.2686, 0.0, 0.0);
        c[Role::Text] = oklch(0.9219, 0.0, 0.0);
        c[Role::TextMuted] = oklch(0.7155, 0.0, 0.0);
        c[Role::Divider] = oklch(0.3715, 0.0, 0.0);
        c[Role::Hover] = oklcha(1.0, 0.0, 0.0, 0.05);
        c[Role::Bubble] = oklch(0.2840, 0.0, 0.0);
        c[Role::OwnBubble] = oklch(0.2700, 0.0400, 262.0);
        c[Role::BubbleMeta] = oklch(0.7155, 0.0, 0.0);
    } else {
        c[Role::Rail] = oklch(0.9670, 0.0029, 264.5419);
        c[Role::Sidebar] = oklch(0.9846, 0.0017, 247.8389);
        c[Role::SidebarText] = oklch(0.3211, 0.0, 0.0);
        c[Role::SidebarTextMuted] = oklch(0.5510, 0.0234, 264.3637);
        c[Role::SidebarHover] = oklcha(0.0, 0.0, 0.0, 0.05);
        c[Role::SidebarSelected] = oklch(0.9514, 0.0250, 236.8242);
        c[Role::SidebarUnread] = oklcha(0.6231, 0.1880, 259.8145, 0.12);
        c[Role::SidebarSelectedText] = oklch(0.3791, 0.1378, 265.5222);
        c[Role::SidebarDivider] = oklch(0.9276, 0.0058, 264.5313);
        c[Role::Background] = oklch(1.0, 0.0, 0.0);
        c[Role::Surface] = oklch(0.9846, 0.0017, 247.8389);
        c[Role::Text] = oklch(0.3211, 0.0, 0.0);
        c[Role::TextMuted] = oklch(0.5510, 0.0234, 264.3637);
        c[Role::Divider] = oklch(0.9276, 0.0058, 264.5313);
        c[Role::Hover] = oklcha(0.0, 0.0, 0.0, 0.04);
        c[Role::Bubble] = oklch(0.9550, 0.0040, 264.0);
        c[Role::OwnBubble] = oklch(0.9300, 0.0350, 255.0);
        c[Role::BubbleMeta] = oklch(0.4500, 0.0250, 264.0);
    }
    c
}

/// A theme the app comes with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Default,
    Claude,
    T3Chat,
    Vercel,
}

impl Preset {
    pub const ALL: [Preset; 4] = [Preset::Default, Preset::Claude, Preset::T3Chat, Preset::Vercel];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Claude => "claude",
            Self::T3Chat => "t3-chat",
            Self::Vercel => "vercel",
        }
    }

    /// Its name: the brands' own as they spell them, and Default in the user's language.
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => t!("theme.default"),
            Self::Claude => t!("theme.claude"),
            Self::T3Chat => t!("theme.t3_chat"),
            Self::Vercel => t!("theme.vercel"),
        }
    }

    /// Its colours in light or dark mode, read once from its CSS.
    pub fn colors(self, dark: bool) -> Colors {
        static READ: LazyLock<Vec<(Preset, Colors, Colors)>> = LazyLock::new(|| {
            Preset::ALL
                .into_iter()
                .map(|preset| {
                    let (light, dark) = match preset.css() {
                        Some(css) => read_css(css, default_colors(false), default_colors(true)),
                        None => (default_colors(false), default_colors(true)),
                    };
                    (preset, light, dark)
                })
                .collect()
        });
        READ.iter()
            .find(|(preset, ..)| *preset == self)
            .map_or_else(|| default_colors(dark), |(_, light, night)| if dark { *night } else { *light })
    }

    /// Its tokens as tweakcn publishes the theme (light under `:root`, dark under `.dark`),
    /// trimmed to the ones the app paints with. Default is the app's own and has none.
    fn css(self) -> Option<&'static str> {
        match self {
            Self::Default => None,
            Self::Claude => Some(CLAUDE_CSS),
            Self::T3Chat => Some(T3_CHAT_CSS),
            Self::Vercel => Some(VERCEL_CSS),
        }
    }
}

/// tweakcn's "Claude +" (tweakcn.com/themes/cmdght103000n04lh3e2ae93r). Its dark
/// `--sidebar-border` is near white; the app's sidebar divider follows `--border` instead. Its
/// light `--destructive` is near black, a fill for white text; the app writes errors and mentions
/// in that colour, so light mode keeps the Default theme's red.
const CLAUDE_CSS: &str = "
:root {
  --background: oklch(0.9818 0.0054 95.0986);
  --foreground: oklch(0.3438 0.0269 95.7226);
  --card: oklch(0.9665 0.0067 97.3521);
  --primary: oklch(0.6171 0.1375 39.0427);
  --primary-foreground: oklch(1.0000 0 0);
  --muted: oklch(0.9341 0.0153 90.2390);
  --muted-foreground: oklch(0.5341 0.0078 97.4503);
  --border: oklch(0.8847 0.0069 97.3627);
  --sidebar: oklch(0.9663 0.0080 98.8792);
  --sidebar-foreground: oklch(0.3590 0.0051 106.6524);
  --sidebar-accent: oklch(0.9245 0.0138 92.9892);
  --sidebar-accent-foreground: oklch(0.3250 0 0);
}
.dark {
  --background: oklch(0.2679 0.0036 106.6427);
  --foreground: oklch(0.9576 0.0027 106.4494);
  --card: oklch(0.2928 0.0018 106.5092);
  --primary: oklch(0.6724 0.1308 38.7559);
  --primary-foreground: oklch(0.1908 0.0020 106.5859);
  --muted: oklch(0.2213 0.0038 106.7070);
  --muted-foreground: oklch(0.7713 0.0169 99.0657);
  --destructive: oklch(0.6368 0.2078 25.3313);
  --border: oklch(0.3618 0.0101 106.8928);
  --sidebar: oklch(0.2357 0.0024 67.7077);
  --sidebar-foreground: oklch(0.8074 0.0142 93.0137);
  --sidebar-accent: oklch(0.1680 0.0020 106.6177);
  --sidebar-accent-foreground: oklch(0.8074 0.0142 93.0137);
}";

/// tweakcn's T3 Chat (tweakcn.com/editor/theme?theme=t3-chat). Its dark `--destructive` is as
/// dark as the background, a fill for light text; dark mode keeps the Default theme's red, which
/// the app writes errors and mentions in.
const T3_CHAT_CSS: &str = "
:root {
  --background: oklch(0.9754 0.0084 325.6414);
  --foreground: oklch(0.3257 0.1161 325.0372);
  --card: oklch(0.9754 0.0084 325.6414);
  --primary: oklch(0.5316 0.1409 355.1999);
  --primary-foreground: oklch(1.0000 0 0);
  --muted: oklch(0.9395 0.0260 331.5454);
  --muted-foreground: oklch(0.4924 0.1244 324.4523);
  --destructive: oklch(0.5248 0.1368 20.8317);
  --border: oklch(0.8568 0.0829 328.9110);
  --sidebar: oklch(0.9360 0.0288 320.5788);
  --sidebar-foreground: oklch(0.4948 0.1909 354.5435);
  --sidebar-accent: oklch(0.9789 0.0013 106.4235);
  --sidebar-accent-foreground: oklch(0.3963 0.0251 285.1962);
}
.dark {
  --background: oklch(0.2409 0.0201 307.5346);
  --foreground: oklch(0.8398 0.0387 309.5391);
  --card: oklch(0.2803 0.0232 307.5413);
  --primary: oklch(0.4607 0.1853 4.0994);
  --primary-foreground: oklch(0.8560 0.0618 346.3684);
  --muted: oklch(0.2634 0.0219 309.4748);
  --muted-foreground: oklch(0.7940 0.0372 307.1032);
  --border: oklch(0.3286 0.0154 343.4461);
  --sidebar: oklch(0.1893 0.0163 331.0475);
  --sidebar-foreground: oklch(0.8607 0.0293 343.6612);
  --sidebar-accent: oklch(0.2337 0.0261 338.1961);
  --sidebar-accent-foreground: oklch(0.9674 0.0013 286.3752);
}";

/// tweakcn's Vercel (tweakcn.com/editor/theme?theme=vercel).
const VERCEL_CSS: &str = "
:root {
  --background: oklch(0.9900 0 0);
  --foreground: oklch(0 0 0);
  --card: oklch(1 0 0);
  --primary: oklch(0 0 0);
  --primary-foreground: oklch(1 0 0);
  --muted: oklch(0.9700 0 0);
  --muted-foreground: oklch(0.4400 0 0);
  --destructive: oklch(0.6300 0.1900 23.0300);
  --border: oklch(0.9200 0 0);
  --sidebar: oklch(0.9900 0 0);
  --sidebar-foreground: oklch(0 0 0);
  --sidebar-accent: oklch(0.9400 0 0);
  --sidebar-accent-foreground: oklch(0 0 0);
}
.dark {
  --background: oklch(0 0 0);
  --foreground: oklch(1 0 0);
  --card: oklch(0.1400 0 0);
  --primary: oklch(1 0 0);
  --primary-foreground: oklch(0 0 0);
  --muted: oklch(0.2300 0 0);
  --muted-foreground: oklch(0.7200 0 0);
  --destructive: oklch(0.6900 0.2000 23.9100);
  --border: oklch(0.2600 0 0);
  --sidebar: oklch(0.1800 0 0);
  --sidebar-foreground: oklch(1 0 0);
  --sidebar-accent: oklch(0.3200 0 0);
  --sidebar-accent-foreground: oklch(1 0 0);
}";

/// A theme to choose for a mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId {
    Preset(Preset),
    /// The Omarchy desktop's current theme, followed as it changes.
    Omarchy,
    /// One the user made, by [`CustomTheme::id`].
    Custom(u64),
}

impl Default for ThemeId {
    fn default() -> Self {
        Self::Preset(Preset::Default)
    }
}

impl ThemeId {
    /// How it is saved, and the stable part of its element keys.
    pub fn id(self) -> String {
        match self {
            Self::Preset(preset) => preset.id().to_owned(),
            Self::Omarchy => "omarchy".to_owned(),
            Self::Custom(id) => format!("custom-{id}"),
        }
    }

    /// A saved id; anything unknown is the Default theme.
    pub fn from_id(id: &str) -> Self {
        if id == "omarchy" {
            return Self::Omarchy;
        }
        if let Some(custom) = id.strip_prefix("custom-").and_then(|n| n.parse().ok()) {
            return Self::Custom(custom);
        }
        Preset::ALL.into_iter().find(|preset| preset.id() == id).map_or_else(Self::default, Self::Preset)
    }
}

/// A theme the user made: its name and colours in each mode.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomTheme {
    pub id: u64,
    pub name: String,
    pub light: Colors,
    pub dark: Colors,
    /// The colours the user set themselves ([`ThemeEditor::hand_set`]): they stay when the
    /// theme is reopened and a main colour changes.
    pub hand_set: Vec<(EditMode, Role)>,
}

/// A [`CustomTheme`] as it is saved: every colour by its token, as `#rrggbb[aa]`, and the
/// tokens set by hand in each mode.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedTheme {
    pub id: u64,
    pub name: String,
    pub light: Vec<(String, String)>,
    pub dark: Vec<(String, String)>,
    #[serde(default)]
    pub light_by_hand: Vec<String>,
    #[serde(default)]
    pub dark_by_hand: Vec<String>,
}

impl CustomTheme {
    pub fn saved(&self) -> SavedTheme {
        let colors = |c: &Colors| Role::ALL.map(|role| (role.token().to_owned(), format_color(c[role]))).to_vec();
        let by_hand = |mode: EditMode| {
            self.hand_set.iter().filter(|(m, _)| *m == mode).map(|(_, role)| role.token().to_owned()).collect()
        };
        SavedTheme {
            id: self.id,
            name: self.name.clone(),
            light: colors(&self.light),
            dark: colors(&self.dark),
            light_by_hand: by_hand(EditMode::Light),
            dark_by_hand: by_hand(EditMode::Dark),
        }
    }

    /// A saved theme; a colour missing or unreadable is the Default theme's.
    pub fn from_saved(saved: &SavedTheme) -> Self {
        let colors = |tokens: &[(String, String)], dark: bool| {
            let mut c = default_colors(dark);
            for (token, value) in tokens {
                if let (Some(role), Some(color)) = (Role::from_token(token), parse_color(value)) {
                    c[role] = color;
                }
            }
            c
        };
        let by_hand = |mode: EditMode, tokens: &[String]| {
            tokens.iter().filter_map(|token| Role::from_token(token)).map(move |role| (mode, role)).collect::<Vec<_>>()
        };
        Self {
            id: saved.id,
            name: saved.name.clone(),
            light: colors(&saved.light, false),
            dark: colors(&saved.dark, true),
            hand_set: [by_hand(EditMode::Light, &saved.light_by_hand), by_hand(EditMode::Dark, &saved.dark_by_hand)]
                .concat(),
        }
    }
}

/// The colours `id` paints with in light or dark mode, given the Omarchy theme (when on
/// Omarchy) and the user's themes. A theme that's gone (deleted, Omarchy not running) is the
/// Default theme. Omarchy's single set serves both modes.
pub fn colors_of(id: ThemeId, dark: bool, omarchy: Option<&Colors>, custom: &[CustomTheme]) -> Colors {
    match id {
        ThemeId::Preset(preset) => preset.colors(dark),
        ThemeId::Omarchy => omarchy.copied().unwrap_or_else(|| default_colors(dark)),
        ThemeId::Custom(id) => custom
            .iter()
            .find(|theme| theme.id == id)
            .map_or_else(|| default_colors(dark), |theme| if dark { theme.dark } else { theme.light }),
    }
}

// ----- colours as CSS writes them ---------------------------------------------------------------

/// A CSS colour: `#rgb`, `#rrggbb`, `#rrggbbaa`, `rgb()`, `hsl()`, `oklch()` (with or without
/// commas and an alpha), shadcn's bare `H S% L%`, `white`, `black` or `transparent`.
pub fn parse_color(value: &str) -> Option<Color> {
    let value = value.trim().trim_end_matches(';').trim();
    let lower = value.to_ascii_lowercase();
    match lower.as_str() {
        "white" => return Some(Color::WHITE),
        "black" => return Some(Color::BLACK),
        "transparent" => return Some(Color::TRANSPARENT),
        _ => {}
    }
    if let Some(digits) = lower.strip_prefix('#') {
        // Rune's reader slices by byte: only hand it hex digits, so a typed `#é` can't split one.
        let whole = matches!(digits.len(), 3 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit());
        return whole.then(|| rune::color::hex(&lower)).flatten();
    }
    let (function, args) = match lower.split_once('(') {
        Some((function, rest)) => (function.trim(), rest.strip_suffix(')')?),
        None => ("hsl", lower.as_str()),
    };
    let (channels, alpha) = arguments(args)?;
    let alpha = alpha.map_or(Some(1.0), |a| number(a, 1.0))?.clamp(0.0, 1.0);
    let [x, y, z] = channels;
    match function {
        "oklch" => Some(oklcha(number(x, 1.0)?, number(y, 0.4)?, hue(z)?, alpha)),
        "hsl" | "hsla" => {
            let [r, g, b] = hsl_to_srgb(hue(x)?, number(y, 1.0)?, number(z, 1.0)?);
            Some(srgb(r, g, b, alpha))
        }
        "rgb" | "rgba" => {
            Some(srgb(number(x, 255.0)? / 255.0, number(y, 255.0)? / 255.0, number(z, 255.0)? / 255.0, alpha))
        }
        _ => None,
    }
}

/// A colour function's three channels and its alpha, if any: `a b c / d` or `a, b, c, d`.
fn arguments(args: &str) -> Option<([&str; 3], Option<&str>)> {
    let (channels, alpha) = match args.split_once('/') {
        Some((channels, alpha)) => (channels, Some(alpha.trim())),
        None => (args, None),
    };
    let parts: Vec<&str> = channels.split([',', ' ']).map(str::trim).filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        [x, y, z] => Some(([x, y, z], alpha)),
        [x, y, z, a] if alpha.is_none() => Some(([x, y, z], Some(a))),
        _ => None,
    }
}

/// A number, or a percentage of `full`.
fn number(text: &str, full: f32) -> Option<f32> {
    let value = match text.strip_suffix('%') {
        Some(percent) => percent.parse::<f32>().ok()? / 100.0 * full,
        None => text.parse::<f32>().ok()?,
    };
    value.is_finite().then_some(value)
}

/// An angle in degrees: a bare number or `deg`.
fn hue(text: &str) -> Option<f32> {
    let degrees = text.strip_suffix("deg").unwrap_or(text).parse::<f32>().ok()?;
    degrees.is_finite().then_some(degrees.rem_euclid(360.0))
}

fn hsl_to_srgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [f(0.0), f(8.0), f(4.0)]
}

/// A colour from sRGB channels in `0..=1`.
fn srgb(r: f32, g: f32, b: f32, a: f32) -> Color {
    let decode = |c: f32| rune::color::srgb_decode(c.clamp(0.0, 1.0));
    Color { r: decode(r), g: decode(g), b: decode(b), a }
}

/// `#rrggbb`, or `#rrggbbaa` when it isn't opaque: how the editor shows a colour.
pub fn format_color(color: Color) -> String {
    let hex = color.hex();
    if hex.ends_with("ff") { hex[..7].to_owned() } else { hex }
}

/// The colour tokens in a theme's CSS, by the block each sits in: `:root` is light, `.dark`
/// dark, and those outside any block belong to the mode being edited (`loose`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CssTokens {
    pub light: Vec<(String, Color)>,
    pub dark: Vec<(String, Color)>,
    pub loose: Vec<(String, Color)>,
}

/// Every `--token: colour;` in `css` that is a colour, by block. Anything else (fonts, radii,
/// shadows, `var()` references, `@theme` blocks) is passed over.
pub fn read_tokens(css: &str) -> CssTokens {
    let mut tokens = CssTokens::default();
    // What each open brace started, outermost first.
    let mut blocks: Vec<Block> = Vec::new();
    let mut piece = String::new();
    for c in without_comments(css).chars() {
        match c {
            '{' => {
                blocks.push(Block::open(piece.trim(), &blocks));
                piece.clear();
            }
            '}' | ';' => {
                declaration(&piece, blocks.last().copied(), &mut tokens);
                if c == '}' {
                    blocks.pop();
                }
                piece.clear();
            }
            _ => piece.push(c),
        }
    }
    declaration(&piece, blocks.last().copied(), &mut tokens);
    tokens
}

/// What an open brace in a theme's CSS started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Block {
    /// A theme's rule, setting light mode, dark mode or both (`:root, .dark`).
    Theme { light: bool, dark: bool },
    /// `@media (prefers-color-scheme: dark)`: the theme rules in it are dark mode's.
    DarkMedia,
    /// `@layer base`, as shadcn wraps its variables: the rules in it count as if it weren't there.
    Layer,
    /// Anything else (a component's rule, `@media print`, `@theme`): nothing in it counts.
    Other,
}

impl Block {
    /// The block `selector {` opens inside `outer`.
    fn open(selector: &str, outer: &[Block]) -> Block {
        if outer.iter().any(|block| matches!(block, Block::Theme { .. } | Block::Other)) {
            return Block::Other;
        }
        if let Some(rule) = selector.strip_prefix('@') {
            let end = rule.find(|c: char| !c.is_ascii_alphanumeric() && c != '-').unwrap_or(rule.len());
            let (keyword, query) = rule.split_at(end);
            return match keyword {
                "layer" => Block::Layer,
                // Only the query for dark mode alone, spaced or minified: `print and (…: dark)`
                // isn't the desktop's.
                "media" if query.split_whitespace().collect::<String>() == "(prefers-color-scheme:dark)" => {
                    Block::DarkMedia
                }
                _ => Block::Other,
            };
        }
        // Each part of the list a theme's: `:root`, `html`, `.light` light; `.dark`, `:root.dark`
        // dark. Naming anything else (`.dark .button`, `.dark-preview`) makes it a component's.
        let (mut light, mut dark) = (false, false);
        for part in selector.split(',').map(str::trim) {
            match part {
                ":root" | "html" | ".light" | ":root.light" | "html.light" => light = true,
                ".dark" | ":root.dark" | "html.dark" => dark = true,
                _ => return Block::Other,
            }
        }
        // A light rule inside `@media (prefers-color-scheme: dark)` is dark mode's.
        if outer.contains(&Block::DarkMedia) {
            (light, dark) = (false, light || dark);
        }
        Block::Theme { light, dark }
    }
}

/// `css` without its `/* … */` comments.
fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        rest = rest[start + 2..].split_once("*/").map_or("", |(_, after)| after);
    }
    out.push_str(rest);
    out
}

/// One `--token: value` into the block it sits in: loose outside any brace, light and or dark
/// in a theme's rule, nowhere in any other.
fn declaration(text: &str, block: Option<Block>, tokens: &mut CssTokens) {
    let Some((name, value)) = text.trim().split_once(':') else { return };
    let Some(name) = name.trim().strip_prefix("--") else { return };
    let Some(color) = parse_color(value) else { return };
    let entry = (name.to_owned(), color);
    match block {
        None => tokens.loose.push(entry),
        Some(Block::Theme { light, dark }) => {
            if light {
                tokens.light.push(entry.clone());
            }
            if dark {
                tokens.dark.push(entry);
            }
        }
        Some(Block::DarkMedia | Block::Layer | Block::Other) => {}
    }
}

/// `light` and `dark` with a theme's CSS applied: `:root` to light, `.dark` to dark.
fn read_css(css: &str, light: Colors, dark: Colors) -> (Colors, Colors) {
    let tokens = read_tokens(css);
    (light.with_tokens(&tokens.light, false).0, dark.with_tokens(&tokens.dark, true).0)
}

// ----- Omarchy ---------------------------------------------------------------------------------

/// The colours of an Omarchy theme, from its `colors.toml`: `background`, `foreground`,
/// `accent`, `selection`, `red` and the darker backgrounds, with the rest made from them as
/// Omarchy's own apps make them (the foreground over the background at a few strengths). None
/// when it has no background or foreground.
pub fn omarchy_colors(toml: &str) -> Option<Colors> {
    let mut values = std::collections::HashMap::new();
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        // Quoted or bare, maybe with a trailing comment: `"#222222" # grey`, `#222222 # grey`.
        let value = value.trim();
        let value = match value.strip_prefix('"').or_else(|| value.strip_prefix('\'')) {
            Some(quoted) => quoted.split(['"', '\'']).next().unwrap_or_default(),
            None => value.split_whitespace().next().unwrap_or_default(),
        };
        values.insert(key.trim().to_owned(), value.to_owned());
    }
    let color = |key: &str| values.get(key).and_then(|value| parse_color(value));
    let (background, foreground) = (color("background")?, color("foreground")?);
    let dark = match values.get("mode").map(String::as_str) {
        Some("light") => false,
        Some("dark") => true,
        _ => background.to_oklab()[0] < 0.6,
    };
    let base = default_colors(dark);
    let accent = color("accent").unwrap_or(foreground);
    let sidebar = color("dark_background").unwrap_or(background);
    let mut c = Colors::from_main(&base, background, foreground, accent, sidebar);
    if let Some(selection) = color("selection") {
        c[Role::SidebarSelected] = selection;
    }
    for (role, key) in [(Role::Danger, "red"), (Role::Success, "green"), (Role::Warning, "yellow")] {
        if let Some(color) = color(key) {
            c[role] = color;
        }
    }
    c[Role::Mention] = c[Role::Danger];
    Some(c)
}

// ----- the editor ------------------------------------------------------------------------------

/// The colours the rest of a theme is made from ([`Colors::from_main`]).
const MAIN: [Role; 4] = [Role::Background, Role::Text, Role::Accent, Role::Sidebar];

/// The mode whose colours the editor shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditMode {
    #[default]
    Light,
    Dark,
}

impl EditMode {
    pub fn dark(self) -> bool {
        self == Self::Dark
    }
}

/// A text field in the theme editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeField {
    Name,
    Css,
    Color(Role),
}

/// Making a theme, or changing one the user made: its name, what it starts from, and a field
/// per colour in each mode, until Save keeps them.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeEditor {
    /// The theme being changed; None for a new one.
    pub editing: Option<u64>,
    pub name: rune::TextEdit,
    /// The theme the colours were last filled from.
    pub base: ThemeId,
    pub mode: EditMode,
    pub light: Vec<rune::TextEdit>,
    pub dark: Vec<rune::TextEdit>,
    /// Every role shows, not only [`Role::BASIC`].
    pub advanced: bool,
    /// The CSS section is open.
    pub css_open: bool,
    pub css: rune::TextEdit,
    /// How the last CSS applied went: how many colours it set, or that it had none.
    pub css_applied: Option<usize>,
    /// The colours the user set themselves (typed, or from CSS), in each mode: a change to a
    /// main colour leaves them, and makes the rest again from the main colours.
    pub hand_set: Vec<(EditMode, Role)>,
}

impl ThemeEditor {
    /// A new theme starting from `base`'s colours, named `name`.
    pub fn new(name: &str, base: ThemeId, light: &Colors, dark: &Colors) -> Self {
        let mut editor = Self {
            editing: None,
            name: rune::TextEdit::new(name),
            base,
            mode: EditMode::Light,
            light: Vec::new(),
            dark: Vec::new(),
            advanced: false,
            css_open: false,
            css: rune::TextEdit::default(),
            css_applied: None,
            hand_set: Vec::new(),
        };
        editor.fill(base, light, dark);
        editor
    }

    /// Every colour field from `light` and `dark`, now based on `base`.
    pub fn fill(&mut self, base: ThemeId, light: &Colors, dark: &Colors) {
        self.base = base;
        self.hand_set.clear();
        let fields = |c: &Colors| Role::ALL.map(|role| rune::TextEdit::new(format_color(c[role]))).to_vec();
        self.light = fields(light);
        self.dark = fields(dark);
    }

    pub fn fields(&self, mode: EditMode) -> &[rune::TextEdit] {
        if mode.dark() { &self.dark } else { &self.light }
    }

    pub fn field(&self, mode: EditMode, role: Role) -> Option<&rune::TextEdit> {
        self.fields(mode).get(role.index())
    }

    pub fn field_mut(&mut self, field: ThemeField) -> Option<&mut rune::TextEdit> {
        match field {
            ThemeField::Name => Some(&mut self.name),
            ThemeField::Css => Some(&mut self.css),
            ThemeField::Color(role) => {
                let fields = if self.mode.dark() { &mut self.dark } else { &mut self.light };
                fields.get_mut(role.index())
            }
        }
    }

    /// The colour a field holds, if it is one.
    pub fn color(&self, mode: EditMode, role: Role) -> Option<Color> {
        self.field(mode, role).and_then(|field| parse_color(&field.text))
    }

    /// The colours of a mode, if every field holds one.
    pub fn colors(&self, mode: EditMode) -> Option<Colors> {
        let mut colors = default_colors(mode.dark());
        for role in Role::ALL {
            colors[role] = self.color(mode, role)?;
        }
        Some(colors)
    }

    /// The user typed into `role`'s field in the mode showing. A main colour (background, text,
    /// accent, sidebar) that reads makes every colour the user hasn't set again from the main
    /// ones, so a theme made from the five fields alone stays readable.
    pub fn typed(&mut self, role: Role) {
        let mode = self.mode;
        self.set_by_hand(mode, role);
        if MAIN.contains(&role) {
            self.remake(mode);
        } else if let Some(mut colors) = self.colors(mode) {
            // A sidebar colour under Advanced (its text, the selection) moves the text on it.
            self.settle(mode, &mut colors);
            let fields = if mode.dark() { &mut self.dark } else { &mut self.light };
            for role in [Role::SidebarTextMuted, Role::SidebarSelectedText] {
                if let Some(field) = fields.get_mut(role.index())
                    && parse_color(&field.text) != Some(colors[role])
                {
                    field.replace_text(format_color(colors[role]));
                }
            }
        }
    }

    /// Every colour of `mode` the user hasn't set, made again from its main colours when they
    /// all read.
    fn remake(&mut self, mode: EditMode) {
        let [Some(background), Some(text), Some(accent), Some(sidebar)] = MAIN.map(|main| self.color(mode, main))
        else {
            return;
        };
        let mut base = default_colors(mode.dark());
        for role in Role::ALL {
            if let Some(color) = self.color(mode, role) {
                base[role] = color;
            }
        }
        // The colours set by hand go back over what the main ones made, and what follows them
        // (dividers on the sidebar, a message's time) follows them, not what they replaced.
        let own: Vec<(String, Color)> = Role::ALL
            .into_iter()
            .filter(|role| self.hand_set.contains(&(mode, *role)))
            .filter_map(|role| Some((role.token().to_owned(), self.color(mode, role)?)))
            .collect();
        let made = Colors::from_main(&base, background, text, accent, sidebar);
        let (mut made, _) = made.with_tokens(&own, made.dark());
        self.settle(mode, &mut made);
        let fields = if mode.dark() { &mut self.dark } else { &mut self.light };
        for role in Role::ALL {
            if self.hand_set.contains(&(mode, role)) || MAIN.contains(&role) {
                continue;
            }
            if let Some(field) = fields.get_mut(role.index()) {
                field.replace_text(format_color(made[role]));
            }
        }
    }

    /// The sidebar's own text made again on its final colours, unless set by hand: room names
    /// on the sidebar, the selected room's name on its fill. A sidebar or selection set apart
    /// from the page (typed, or from CSS) then can't swallow them.
    fn settle(&self, mode: EditMode, c: &mut Colors) {
        if !self.hand_set.contains(&(mode, Role::SidebarTextMuted)) {
            c[Role::SidebarTextMuted] = mix(c[Role::Sidebar], c[Role::SidebarText], 0.6);
        }
        if !self.hand_set.contains(&(mode, Role::SidebarSelectedText)) {
            // A translucent selection is seen over the sidebar, blended as Rune paints it: in
            // gamma-encoded sRGB.
            let (fill, under) = (c[Role::SidebarSelected], c[Role::Sidebar]);
            let blend = |top: f32, bottom: f32| {
                use rune::color::{srgb_decode, srgb_encode};
                srgb_decode(srgb_encode(bottom) + (srgb_encode(top) - srgb_encode(bottom)) * fill.a)
            };
            let seen =
                Color { r: blend(fill.r, under.r), g: blend(fill.g, under.g), b: blend(fill.b, under.b), a: 1.0 };
            c[Role::SidebarSelectedText] = readable(seen, c[Role::SidebarText]);
        }
    }

    fn set_by_hand(&mut self, mode: EditMode, role: Role) {
        if !self.hand_set.contains(&(mode, role)) {
            self.hand_set.push((mode, role));
        }
    }

    /// The first mode with a field that holds no colour, which keeps Save from saving.
    pub fn unreadable(&self) -> Option<EditMode> {
        [EditMode::Light, EditMode::Dark].into_iter().find(|mode| self.colors(*mode).is_none())
    }

    /// Whether Save can keep what the fields hold: a name, and a colour in every field.
    pub fn valid(&self) -> bool {
        !self.name.text.trim().is_empty()
            && self.colors(EditMode::Light).is_some()
            && self.colors(EditMode::Dark).is_some()
    }

    /// The CSS field's colours into the colour fields: `:root` into light, `.dark` into dark,
    /// tokens outside a block into the mode showing. Fields that don't hold a colour start from
    /// the base's; colours set by hand that the CSS doesn't name stay; a main colour named
    /// makes the rest as typing it would. Returns how many tokens were used.
    pub fn apply_css(&mut self, light_base: &Colors, dark_base: &Colors) -> usize {
        let tokens = read_tokens(&self.css.text);
        let mut used = 0;
        for mode in [EditMode::Light, EditMode::Dark] {
            let mut own = if mode.dark() { tokens.dark.clone() } else { tokens.light.clone() };
            if mode == self.mode {
                own.extend(tokens.loose.iter().cloned());
            }
            if own.is_empty() {
                continue;
            }
            let base = if mode.dark() { dark_base } else { light_base };
            let mut start = *base;
            for role in Role::ALL {
                if let Some(color) = self.color(mode, role) {
                    start[role] = color;
                }
            }
            let (mut colors, count) = start.with_tokens(&own, mode.dark());
            used += count;
            // What the user set before keeps, unless the CSS names it.
            let kept: Vec<Role> = Role::ALL.into_iter().filter(|role| self.hand_set.contains(&(mode, *role))).collect();
            for role in own.iter().filter_map(|(token, _)| Role::from_token(token)) {
                self.set_by_hand(mode, role);
            }
            self.settle(mode, &mut colors);
            let named = |role: Role| own.iter().any(|(token, _)| Role::from_token(token) == Some(role));
            let fields = if mode.dark() { &mut self.dark } else { &mut self.light };
            let mut refilled = Vec::new();
            for role in Role::ALL {
                let Some(field) = fields.get_mut(role.index()) else { continue };
                let reads = parse_color(&field.text);
                if kept.contains(&role) && !named(role) {
                    if reads.is_some() {
                        continue;
                    }
                    // Set by hand but not a colour: refilled, it's the base's again, not the user's.
                    refilled.push(role);
                }
                if reads != Some(colors[role]) {
                    field.replace_text(format_color(colors[role]));
                }
            }
            self.hand_set.retain(|(m, role)| *m != mode || !refilled.contains(role));
            if MAIN.iter().any(|role| named(*role)) {
                self.remake(mode);
            }
        }
        self.css_applied = Some(used);
        used
    }
}

#[cfg(test)]
mod tests;

// ----- actions ---------------------------------------------------------------------------------

impl super::State {
    /// Light or dark mode paints with `id` from now on.
    pub fn set_theme(&mut self, dark: bool, id: ThemeId) {
        if dark {
            self.settings.dark_theme = id;
        } else {
            self.settings.light_theme = id;
        }
        self.shell.save_settings(self.settings.clone());
    }

    /// A theme's name as the themes show it.
    pub fn theme_name(&self, id: ThemeId) -> String {
        match id {
            ThemeId::Preset(preset) => preset.name().to_owned(),
            ThemeId::Omarchy => t!("theme.omarchy").to_owned(),
            ThemeId::Custom(custom) => self
                .settings
                .themes
                .iter()
                .find(|theme| theme.id == custom)
                .map_or_else(|| Preset::Default.name().to_owned(), |theme| theme.name.clone()),
        }
    }

    /// Every theme to choose from: the presets, Omarchy's when on Omarchy, then the user's.
    pub fn themes(&self) -> Vec<ThemeId> {
        let mut themes: Vec<ThemeId> = Preset::ALL.map(ThemeId::Preset).to_vec();
        if self.omarchy.is_some() {
            themes.push(ThemeId::Omarchy);
        }
        themes.extend(self.settings.themes.iter().map(|theme| ThemeId::Custom(theme.id)));
        themes
    }

    /// A new theme, starting from the one light mode uses.
    pub fn create_theme(&mut self) {
        let base = self.settings.light_theme;
        self.open_theme_editor(t!("theme.new_name"), base);
    }

    /// A new theme with `id`'s colours, named as its copy.
    pub fn duplicate_theme(&mut self, id: ThemeId) {
        let name = crate::i18n::tf!("theme.copy_name", name = self.theme_name(id));
        self.open_theme_editor(&name, id);
        // A copy of the user's own theme keeps which of its colours were set by hand.
        let hand_set = self
            .settings
            .themes
            .iter()
            .find(|theme| ThemeId::Custom(theme.id) == id)
            .map(|theme| theme.hand_set.clone());
        if let (Some(hand_set), Some(editor)) = (hand_set, self.theme_editor_mut()) {
            editor.hand_set = hand_set;
        }
    }

    /// A new theme from CSS the user pastes (tweakcn's, shadcn's): the editor with its CSS open.
    pub fn import_theme(&mut self) {
        self.open_theme_editor(t!("theme.imported_name"), ThemeId::default());
        if let Some(super::Modal::Theme(editor)) = &mut self.modal {
            editor.css_open = true;
        }
    }

    /// Changing a theme the user made.
    pub fn edit_theme(&mut self, id: u64) {
        let Some(theme) = self.settings.themes.iter().find(|theme| theme.id == id) else { return };
        let mut editor = ThemeEditor::new(&theme.name, ThemeId::Custom(id), &theme.light, &theme.dark);
        editor.editing = Some(id);
        editor.hand_set.clone_from(&theme.hand_set);
        self.popover = None;
        self.modal = Some(super::Modal::Theme(Box::new(editor)));
    }

    fn open_theme_editor(&mut self, name: &str, base: ThemeId) {
        let (light, dark) = (self.colors_of(base, false), self.colors_of(base, true));
        self.popover = None;
        self.modal = Some(super::Modal::Theme(Box::new(ThemeEditor::new(name, base, &light, &dark))));
    }

    /// The open theme editor.
    pub fn theme_editor(&self) -> Option<&ThemeEditor> {
        match &self.modal {
            Some(super::Modal::Theme(editor)) => Some(editor),
            _ => None,
        }
    }

    fn theme_editor_mut(&mut self) -> Option<&mut ThemeEditor> {
        match &mut self.modal {
            Some(super::Modal::Theme(editor)) => Some(editor),
            _ => None,
        }
    }

    /// A theme editor's text field, for its input's `on_edit`.
    pub fn theme_field(&mut self, field: ThemeField) -> &mut rune::TextEdit {
        match &mut self.modal {
            Some(super::Modal::Theme(editor)) => match editor.field_mut(field) {
                Some(edit) => edit,
                None => &mut self.scratch,
            },
            _ => &mut self.scratch,
        }
    }

    /// The editor's colours start again from `base`'s.
    pub fn choose_theme_base(&mut self, base: ThemeId) {
        self.popover = None;
        let (light, dark) = (self.colors_of(base, false), self.colors_of(base, true));
        if let Some(editor) = self.theme_editor_mut() {
            editor.fill(base, &light, &dark);
        }
    }

    /// The user typed into a colour field of the editor.
    pub fn theme_color_typed(&mut self, role: Role) {
        if let Some(editor) = self.theme_editor_mut() {
            editor.typed(role);
        }
    }

    /// Asks before deleting the theme the editor changes; Cancel goes back to the editor.
    pub fn ask_delete_theme(&mut self) {
        let Some(super::Modal::Theme(editor)) = self.modal.take() else { return };
        // The name saved, not one half typed: that is the theme going.
        let saved = self.settings.themes.iter().find(|theme| Some(theme.id) == editor.editing);
        let name = saved.map_or_else(|| editor.name.text.trim().to_owned(), |theme| theme.name.clone());
        self.modal = Some(super::Modal::Confirm(super::Confirm::DeleteTheme { name, editor }));
    }

    /// The editor shows light or dark mode's colours.
    pub fn set_theme_edit_mode(&mut self, mode: EditMode) {
        if let Some(editor) = self.theme_editor_mut() {
            editor.mode = mode;
        }
    }

    /// Every colour shows in the editor, or only the main ones.
    pub fn toggle_theme_advanced(&mut self) {
        if let Some(editor) = self.theme_editor_mut() {
            editor.advanced = !editor.advanced;
        }
    }

    /// The editor's CSS section opens or closes.
    pub fn toggle_theme_css(&mut self) {
        if let Some(editor) = self.theme_editor_mut() {
            editor.css_open = !editor.css_open;
        }
    }

    /// The CSS pasted into the editor fills its colour fields.
    pub fn apply_theme_css(&mut self) {
        let Some(base) = self.theme_editor().map(|editor| editor.base) else { return };
        let (light, dark) = (self.colors_of(base, false), self.colors_of(base, true));
        if let Some(editor) = self.theme_editor_mut() {
            editor.apply_css(&light, &dark);
        }
    }

    /// Keeps the theme the editor holds, if it is whole, and goes back to the themes. A new
    /// theme is chosen for both modes at once.
    pub fn save_theme(&mut self) {
        let Some(editor) = self.theme_editor() else { return };
        let (Some(light), Some(dark)) = (editor.colors(EditMode::Light), editor.colors(EditMode::Dark)) else {
            return;
        };
        let name = editor.name.text.trim().to_owned();
        if name.is_empty() {
            return;
        }
        let hand_set = editor.hand_set.clone();
        match editor.editing {
            Some(id) => {
                if let Some(theme) = self.settings.themes.iter_mut().find(|theme| theme.id == id) {
                    *theme = CustomTheme { id, name, light, dark, hand_set };
                }
            }
            None => {
                let id = self.settings.themes.iter().map(|theme| theme.id).max().map_or(1, |id| id + 1);
                self.settings.themes.push(CustomTheme { id, name, light, dark, hand_set });
                self.settings.light_theme = ThemeId::Custom(id);
                self.settings.dark_theme = ThemeId::Custom(id);
            }
        }
        self.shell.save_settings(self.settings.clone());
        self.modal = Some(super::Modal::Settings(super::SettingsSection::Appearance));
    }

    /// Deletes a theme the user made; a mode that used it goes back to the Default theme.
    pub fn delete_theme(&mut self, id: u64) {
        self.settings.themes.retain(|theme| theme.id != id);
        for chosen in [&mut self.settings.light_theme, &mut self.settings.dark_theme] {
            if *chosen == ThemeId::Custom(id) {
                *chosen = ThemeId::default();
            }
        }
        self.shell.save_settings(self.settings.clone());
        self.modal = Some(super::Modal::Settings(super::SettingsSection::Appearance));
    }

    /// The Omarchy theme as just read: None when it couldn't be (Omarchy gone, a file being
    /// replaced mid-switch), which keeps the colours last read.
    pub fn omarchy_theme_read(&mut self, colors: Option<Colors>) {
        if colors.is_some() {
            self.omarchy = colors;
        }
    }
}
