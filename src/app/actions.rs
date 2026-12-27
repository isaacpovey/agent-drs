use gpui::{App, KeyBinding, Menu, MenuItem, OsAction, actions};
use gpui_component::input::{Copy, Cut, Paste, SelectAll, Undo};

actions!(
    agent_drs,
    [
        Quit,
        CloseWindow,
        Hide,
        SelectNext,
        SelectPrevious,
        Uphold,
        UpholdAll,
        Overturn,
        UmpiresCall,
        OpenThread,
    ]
);

/// Where the keys for decisions work.
pub const CONTEXT: &str = "Reviews";

pub fn init(cx: &mut App) {
    let page = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("down", SelectNext, page),
        KeyBinding::new("up", SelectPrevious, page),
        KeyBinding::new("cmd-enter", Uphold, page),
        KeyBinding::new("shift-cmd-enter", UpholdAll, page),
        KeyBinding::new("cmd-backspace", Overturn, page),
        KeyBinding::new("cmd-u", UmpiresCall, page),
        KeyBinding::new("cmd-o", OpenThread, page),
    ]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.set_menus(vec![
        Menu::new("Agent DRS").items([
            MenuItem::action("Hide Agent DRS", Hide),
            MenuItem::separator(),
            MenuItem::action("Quit Agent DRS", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Decision").items([
            MenuItem::action("Uphold", Uphold),
            MenuItem::action("Uphold All", UpholdAll),
            MenuItem::action("Overturn", Overturn),
            MenuItem::action("Umpire’s Call", UmpiresCall),
            MenuItem::separator(),
            MenuItem::action("Open Thread", OpenThread),
        ]),
        Menu::new("Window").items([MenuItem::action("Close Window", CloseWindow)]),
    ]);
}
