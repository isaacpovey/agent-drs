use gpui::{
    App, AppContext, Bounds, Context, Entity, Global, IntoElement, ParentElement, Render, Styled,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div, point, px, size,
};
use gpui_component::Root;
use time::UtcOffset;

use super::{desk::Desk, page::Page};
use crate::ui::{ErrorState, window_root, window_surface};

struct MainWindow(WindowHandle<Root>);

impl Global for MainWindow {}

/// Brings the window to the front, opening it first if needed.
pub fn open((desk, offset): (Entity<Desk>, UtcOffset), cx: &mut App) {
    cx.activate(true);
    let open = cx.try_global::<MainWindow>().map(|window| window.0);
    let is_open = open.is_some_and(|window| {
        let shown = window.update(cx, |_, window, _| window.activate_window());
        shown.is_ok()
    });
    if is_open {
        return;
    }
    let opening = cx.open_window(options(cx), move |window, cx| {
        let page = cx.new(|cx| Page::new((desk, offset), window, cx));
        window_root(page, window, cx)
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(window) => cx.update(|cx| cx.set_global(MainWindow(window))),
        // Without a window there is nobody to tell.
        Err(_) => cx.update(|cx| cx.quit()),
    })
    .detach();
}

struct Problem(String);

impl Render for Problem {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = ErrorState::new("Agent DRS could not start", self.0.clone());
        window_surface(cx).child(div().p(px(24.)).pt(px(56.)).child(state))
    }
}

/// Shows why the app could not start.
pub fn open_problem(problem: String, cx: &mut App) {
    cx.activate(true);
    cx.open_window(options(cx), |window, cx| {
        let problem = cx.new(|_| Problem(problem));
        window_root(problem, window, cx)
    })
    .detach();
}

fn options(cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(None, size(px(1180.), px(820.)), cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(860.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some("Agent DRS".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(15.))),
        }),
        app_owns_titlebar_drag: true,
        ..WindowOptions::default()
    }
}
