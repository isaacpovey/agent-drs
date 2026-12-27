use std::{borrow::Cow, rc::Rc, sync::Arc};

use gpui::{
    AnyView, App, AppContext, Div, Entity, FontFeatures, FontWeight, Global, Hsla, ParentElement,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, accesskit::Action, div, px,
};
use gpui_component::{Colorize, Root, Theme, ThemeConfig, ThemeConfigColors, ThemeMode};
use rusqlite::{
    ToSql,
    types::{Assign, FromSql, FromSqlError, FromSqlResult, ValueRef},
};
use thiserror::Error;

use super::tokens::{ActiveTokens, CONTROL_RADIUS, Tokens};

const UI_FONT: &str = "Inter";

/// gpui-component sizes its text at 14/16 of this, which makes it 13 px.
const REM_SIZE: f32 = 13. * 16. / 14.;

const FONTS: &[&[u8]] = &[
    include_bytes!("../../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
];

#[derive(Debug, Error)]
pub enum UiError {
    #[error("the bundled fonts could not be loaded: {reason}")]
    Fonts { reason: String },
}

/// Loads the fonts and themes. Call once, before the first window.
pub fn init(cx: &mut App) -> Result<(), UiError> {
    let dark = widget_theme(ThemeMode::Dark, &Tokens::dark());
    let light = widget_theme(ThemeMode::Light, &Tokens::light());
    cx.text_system()
        .add_fonts(FONTS.iter().map(|font| Cow::Borrowed(*font)).collect())
        .map_err(|error| UiError::Fonts {
            reason: error.to_string(),
        })?;
    gpui_component::init(cx);
    let theme = Theme::global_mut(cx);
    theme.dark_theme = Rc::new(dark);
    theme.light_theme = Rc::new(light);
    // A tinted border instead, as in the mock-ups. Lists would cut a ring off.
    theme.focus_ring = false;
    Appearance::default().choose(cx);
    Ok(())
}

fn widget_theme(mode: ThemeMode, tokens: &Tokens) -> ThemeConfig {
    let mut theme = ThemeConfig::default();
    theme.name = match mode {
        ThemeMode::Dark => "Agent DRS Dark".into(),
        ThemeMode::Light => "Agent DRS Light".into(),
    };
    theme.mode = mode;
    theme.font_size = Some(REM_SIZE);
    theme.font_family = Some(UI_FONT.into());
    theme.radius = Some(CONTROL_RADIUS.into());
    theme.radius_lg = Some(9);
    theme.colors = widget_colors(tokens);
    theme
}

/// gpui-component derives every colour left out here from these.
fn widget_colors(tokens: &Tokens) -> ThemeConfigColors {
    let hex = |color: Hsla| Some(SharedString::from(color.to_hex()));
    let mut colors = ThemeConfigColors::default();
    colors.background = hex(tokens.background);
    colors.foreground = hex(tokens.text);
    colors.border = hex(tokens.line);
    colors.input = hex(tokens.strong_line);
    colors.muted = hex(tokens.raised);
    colors.muted_foreground = hex(tokens.muted);
    colors.primary = hex(tokens.text);
    colors.primary_foreground = hex(tokens.background);
    colors.secondary = hex(tokens.raised);
    colors.secondary_hover = hex(tokens.hover);
    colors.secondary_active = hex(tokens.selected);
    colors.accent = hex(tokens.selected);
    colors.popover = hex(tokens.popover);
    colors.sidebar = hex(tokens.sidebar);
    colors.ring = hex(tokens.accent);
    colors.caret = hex(tokens.accent);
    colors.link = hex(tokens.accent);
    colors.drag_border = hex(tokens.accent);
    colors.selection = hex(tokens.accent_background);
    colors.list_active = hex(tokens.selected);
    colors.list_hover = hex(tokens.hover);
    colors.tab_foreground = hex(tokens.muted);
    colors.tab_active = hex(tokens.selected);
    colors.danger = hex(tokens.red);
    colors.warning = hex(tokens.amber);
    colors.success = hex(tokens.green);
    colors.info = hex(tokens.accent);
    colors
}

/// The theme of every window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Dark or light, as macOS is now.
    #[default]
    System,
    Light,
    Dark,
}

impl Global for Appearance {}

impl ToSql for Appearance {
    fn to_sql(&self, assign: Assign<'_>) -> rusqlite::Result<()> {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
        .to_sql(assign)
    }
}

impl FromSql for Appearance {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "system" => Ok(Self::System),
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            _ => Err(FromSqlError::InvalidType),
        }
    }
}

impl Appearance {
    pub fn current(cx: &App) -> Self {
        *cx.global::<Self>()
    }

    /// Changes every open window at once, and the ones that open later.
    pub fn choose(self, cx: &mut App) {
        cx.set_global(self);
        self.show(None, cx);
    }

    fn show(self, window: Option<&mut Window>, cx: &mut App) {
        match self {
            Self::System => Theme::sync_system_appearance(window, cx),
            Self::Light => Theme::change(ThemeMode::Light, window, cx),
            Self::Dark => Theme::change(ThemeMode::Dark, window, cx),
        }
    }
}

/// The first view of every window. The system's dark or light setting may have changed while no
/// window was open.
pub fn window_root(view: impl Into<AnyView>, window: &mut Window, cx: &mut App) -> Entity<Root> {
    Appearance::current(cx).show(Some(window), cx);
    window
        .observe_window_appearance(|window, cx| Appearance::current(cx).show(Some(window), cx))
        .detach();
    cx.new(|cx| Root::new(view, window, cx))
}

pub fn window_surface(cx: &App) -> Div {
    let tokens = cx.tokens();
    div()
        .size_full()
        .bg(tokens.background)
        .text_color(tokens.text)
        .font_family(UI_FONT)
        .font_features(interface_features())
        .text_size(px(13.))
        .line_height(px(20.))
}

/// Inter's l with a tail and round quotes, which keep l, I and 1 apart.
fn interface_features() -> FontFeatures {
    FontFeatures(Arc::new(vec![("cv05".into(), 1), ("ss03".into(), 1)]))
}

/// For what can be scrolled out of view. When a screen reader presses something, GPUI clicks where
/// its middle would be, and out of view that is something else, such as a button that approves.
pub fn on_press(
    element: Stateful<Div>,
    act: impl Fn(&(), &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let act = Rc::new(act);
    let press = Rc::clone(&act);
    element
        .on_click(move |_, window, cx| act(&(), window, cx))
        .on_a11y_action(Action::Click, move |_, window, cx| press(&(), window, cx))
}

pub fn title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(18.))
        .line_height(px(26.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}
