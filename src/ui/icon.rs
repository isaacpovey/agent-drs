use std::borrow::Cow;

use gpui::{
    App, AssetSource, IntoElement, Pixels, RenderOnce, SharedString, Styled, Window, px, svg,
};

macro_rules! icons {
    ($($name:ident => $file:literal,)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum IconName { $($name,)* }

        impl IconName {

            fn path(self) -> &'static str {
                match self { $(Self::$name => concat!("icons/", $file, ".svg"),)* }
            }
        }

        const ICON_FILES: &[(&str, &[u8])] = &[$((
            concat!("icons/", $file, ".svg"),
            include_bytes!(concat!("../../assets/icons/", $file, ".svg")),
        ),)*];
    };
}

icons! {
    Check => "check",
    Close => "close",
    Eye => "eye",
    Folder => "folder",
    Inbox => "inbox",
    Settings => "settings",
}

/// An outline icon in the colour of the text around it.
#[derive(Debug, Clone, Copy, PartialEq, IntoElement)]
pub struct Icon {
    name: IconName,
    size: Pixels,
}

impl From<IconName> for Icon {
    fn from(name: IconName) -> Self {
        Self {
            name,
            size: px(16.),
        }
    }
}

impl Icon {
    pub fn size(self, size: Pixels) -> Self {
        Self { size, ..self }
    }
}

impl RenderOnce for Icon {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        svg()
            .path(self.name.path())
            .size(self.size)
            .flex_none()
            .text_color(window.text_style().color)
    }
}

/// Serves the icons in this app to GPUI.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        let file = ICON_FILES.iter().find(|(name, _)| *name == path);
        Ok(file.map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, prefix: &str) -> gpui::Result<Vec<SharedString>> {
        let names = ICON_FILES.iter().map(|(name, _)| *name);
        let names = names.filter(|name| name.starts_with(prefix));
        Ok(names.map(SharedString::from).collect())
    }
}
