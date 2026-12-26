use gpui_kit::component::{ActiveTheme, Theme, ThemeMode};
use gpui_kit::{App, Background, Pixels, Styled, Window, WindowBackgroundAppearance, px, rgb};

thread_local! {
    static UI_SCALE: std::cell::Cell<f32> = const { std::cell::Cell::new(1.) };
}

pub(crate) fn scaled_px(value: f32) -> Pixels {
    px(value * UI_SCALE.get())
}

/// Root font size in DIP. GPUI Kit derives `rem` (and therefore every component's `text_sm`
/// label / placeholder size and default control height) from it, so 15 keeps button labels and
/// input hints at ~13 DIP — level with the 12/14 DIP caption and body tiers around them.
const ROOT_FONT: f32 = 15.;

pub(crate) fn apply_typography(options: &crate::task_options::DesktopOptions, cx: &mut App) {
    UI_SCALE.set(f32::from(options.scale) / 100.);
    Theme::update(cx, |theme| {
        theme.font_size = scaled_px(ROOT_FONT);
        theme.mono_font_size = scaled_px(13.);
        theme.font_family = if options.font.is_empty() {
            ".SystemUIFont".into()
        } else {
            options.font.clone().into()
        };
    });
}

pub(crate) struct Space;

impl Space {
    // Expressed against the 15 DIP root so spacing stays exactly 3/4/8/12/16/18 DIP.
    pub const INSET: gpui_kit::Rems = gpui_kit::rems(3. / ROOT_FONT);
    pub const TIGHT: gpui_kit::Rems = gpui_kit::rems(4. / ROOT_FONT);
    pub const CONTROL: gpui_kit::Rems = gpui_kit::rems(8. / ROOT_FONT);
    pub const CARD: gpui_kit::Rems = gpui_kit::rems(12. / ROOT_FONT);
    pub const SECTION: gpui_kit::Rems = gpui_kit::rems(16. / ROOT_FONT);
    pub const PANEL: gpui_kit::Rems = gpui_kit::rems(18. / ROOT_FONT);
}

pub(crate) struct Radius;

impl Radius {
    pub const CONTROL: Pixels = px(7.);
    pub const TRACK: Pixels = px(8.);
    pub const PANEL: Pixels = px(10.);
}

pub(crate) trait WorkspaceText: Styled + Sized {
    fn caption(self) -> Self {
        self.text_size(scaled_px(12.)).line_height(scaled_px(16.))
    }
    fn body_text(self) -> Self {
        self.text_size(scaled_px(14.)).line_height(scaled_px(20.))
    }
    fn heading(self) -> Self {
        self.text_size(scaled_px(18.)).line_height(scaled_px(24.))
    }
    fn panel_heading(self) -> Self {
        self.heading().font_weight(gpui_kit::FontWeight::SEMIBOLD)
    }
}

impl<T: Styled> WorkspaceText for T {}

pub(crate) fn apply(mode: ThemeMode, window: &mut Window, cx: &mut App) {
    window.set_background_appearance(WindowBackgroundAppearance::Opaque);
    Theme::change(mode, Some(window), cx);
    Theme::update(cx, |theme| {
        let dark = mode.is_dark();
        let tone = |dark_hex, light_hex| rgb(if dark { dark_hex } else { light_hex }).into();
        let c = &mut theme.colors;
        // Precision Studio neutral slate hierarchy (unified two-column sidebar + focused main stage):
        // Left 2 columns (Mode Rail + File Queue) share `sidebar` (`Surface::Chrome`),
        // while the right Main Workbench stands out cleanly on `list` (`Surface::Files` / MainStage).
        c.background = tone(0x16181d, 0xe8edf4);
        c.foreground = tone(0xf0f2f7, 0x171b24);
        c.sidebar = tone(0x21242c, 0xf1f4f9);
        c.title_bar = c.sidebar;
        c.border = tone(0xd8e2f5, 0x1f2d47);
        c.border = c.border.opacity(if dark { 0.11 } else { 0.12 });
        c.title_bar_border = tone(0xd8e2f5, 0x1f2d47);
        c.title_bar_border = c.title_bar_border.opacity(if dark { 0.09 } else { 0.10 });
        c.status_bar_border = c.title_bar_border;
        c.input = tone(0xd8e2f5, 0x1f2d47);
        c.input = c.input.opacity(if dark { 0.16 } else { 0.18 });
        c.overlay = tone(0x090b10, 0x121826);
        c.overlay = c.overlay.opacity(if dark { 0.54 } else { 0.26 });
        c.muted_foreground = tone(0x9aa3b2, 0x556070);
        c.muted = tone(0x2a2f3a, 0xe4e9f2);
        c.list = tone(0x181b21, 0xffffff);
        c.tab_bar_segmented = tone(0x13161b, 0xe6ebf3);
        c.tab_active = tone(0x2d3340, 0xffffff);
        c.sidebar_primary_foreground = tone(0x8ec0ff, 0x144ea8);
        c.ring = tone(0x68a8ff, 0x1d63d0);
        c.primary = tone(0x2b6fe8, 0x1d63d0);
        c.primary_hover = tone(0x387bf0, 0x1856ba);
        c.primary_active = tone(0x215cc9, 0x14499e);
        c.primary_foreground = rgb(0xffffff).into();
        c.button_primary = c.primary;
        c.button_primary_hover = c.primary_hover;
        c.button_primary_active = c.primary_active;
        c.button_primary_foreground = c.primary_foreground;
        c.button = tone(0x2b303b, 0xf7f9fc);
        c.button_hover = tone(0x343a47, 0xedf1f7);
        c.button_active = tone(0x242933, 0xe2e8f2);
        c.button_secondary = c.button;
        c.button_secondary_hover = c.button_hover;
        c.button_secondary_active = c.button_active;
        c.button_secondary_foreground = c.foreground;
        c.secondary_foreground = c.foreground;
        c.button_success = tone(0x197a52, 0x17754b);
        c.button_success_hover = tone(0x1f8c5f, 0x146641);
        c.button_success_active = tone(0x146342, 0x105536);
        c.button_success_foreground = gpui_kit::white();
        c.button_danger = tone(0xc93845, 0xc4313d);
        c.button_danger_foreground = gpui_kit::white();
        c.button_danger_hover = tone(0xd94451, 0xb02934);
        c.button_danger_active = tone(0xa92d38, 0x99222c);
        c.danger = tone(0xef6b73, 0xc4313d);
        c.danger_foreground = tone(0x28090c, 0xffffff);
        c.danger_hover = tone(0xf58289, 0xb02934);
        c.danger_active = tone(0xd94451, 0x99222c);
        c.button_warning = tone(0xe89b38, 0xe69229);
        c.button_warning_foreground = rgb(0x2b1b08).into();
        c.button_warning_hover = tone(0xf2aa49, 0xd4821e);
        c.button_warning_active = tone(0xd18626, 0xbd7217);
        for (token, color) in [
            (&mut theme.tokens.button_secondary, c.button_secondary),
            (&mut theme.tokens.button_primary, c.button_primary),
            (&mut theme.tokens.button_success, c.button_success),
            (
                &mut theme.tokens.button_success_hover,
                c.button_success_hover,
            ),
            (
                &mut theme.tokens.button_success_active,
                c.button_success_active,
            ),
            (&mut theme.tokens.button_danger, c.button_danger),
            (&mut theme.tokens.danger, c.danger),
            (&mut theme.tokens.danger_hover, c.danger_hover),
            (&mut theme.tokens.danger_active, c.danger_active),
            (&mut theme.tokens.button_warning, c.button_warning),
        ] {
            token.color = color;
            token.background = color.into();
        }
        theme.tokens.background.color = c.background;
        theme.tokens.background.background = c.background.into();
        theme.radius = Radius::CONTROL;
        theme.radius_lg = Radius::PANEL;
    });
}

pub(crate) enum Surface {
    Canvas,
    Chrome,
    Sheet,
    Stage,
    Files,
    QueueWell,
    Command,
}

impl Surface {
    pub(crate) fn background(self, cx: &App) -> Background {
        let theme = cx.theme();
        let dark = theme.mode.is_dark();
        match self {
            Self::Canvas => theme.background.into(),
            Self::Chrome => theme.sidebar.into(),
            Self::Sheet => (if dark { rgb(0x1f232b) } else { rgb(0xffffff) }).into(),
            Self::Stage => (if dark { rgb(0x14171c) } else { rgb(0xf3f6fb) }).into(),
            Self::Files => (if dark { rgb(0x1c2028) } else { rgb(0xffffff) }).into(),
            Self::QueueWell => (if dark { rgb(0x1b1e25) } else { rgb(0xe9eef6) }).into(),
            Self::Command => theme.tab_bar_segmented.into(),
        }
    }
}
