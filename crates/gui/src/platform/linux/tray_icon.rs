//! The tray icon with StatusNotifierItem over D-Bus (G-101).
//! Doc: docs/gui/system/platforms.md

use std::sync::mpsc;

use ksni::blocking::TrayMethods;
use ksni::menu::StandardItem;

use crate::platform::tray::{self, MenuCmd, Shown};

/// The content of the icon. `ksni` calls it on its own thread, so a click goes to GPUI on a channel.
struct Tray {
    shown: Shown,
    /// The icon without and with the dot.
    icons: [Vec<ksni::Icon>; 2],
    commands: async_channel::Sender<MenuCmd>,
}

impl Tray {
    fn item(&self, label: &str, cmd: Option<MenuCmd>) -> ksni::MenuItem<Self> {
        StandardItem {
            // One underscore marks an access key. Two show one underscore.
            label: label.replace('_', "__"),
            enabled: cmd.is_some(),
            activate: Box::new(move |tray: &mut Self| {
                if let Some(cmd) = &cmd {
                    let _ = tray.commands.try_send(cmd.clone());
                }
            }),
            ..Default::default()
        }
        .into()
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "kartaro".into()
    }

    fn title(&self) -> String {
        "Kartaro".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        self.icons[usize::from(self.shown.waits())].clone()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "Kartaro".into(), description: self.shown.tooltip(), ..Default::default() }
    }

    /// A left click shows the board window.
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.commands.try_send(MenuCmd::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        let mut menu: Vec<_> = self.shown.lines().into_iter().map(|(text, cmd)| self.item(&text, cmd)).collect();
        menu.push(ksni::MenuItem::Separator);
        menu.push(self.item("Show Kartaro", Some(MenuCmd::Show)));
        menu.push(self.item("Quit Kartaro", Some(MenuCmd::Quit)));
        menu
    }
}

/// The icon without and with the dot, in the ARGB order of `ksni`.
fn icons() -> [Vec<ksni::Icon>; 2] {
    let Some(images) = tray::icons() else { return Default::default() };
    images.map(|image| {
        let data = image.pixels().flat_map(|p| [p[3], p[0], p[1], p[2]]).collect();
        vec![ksni::Icon { width: image.width() as i32, height: image.height() as i32, data }]
    })
}

/// Shows the tray icon on its own thread, because D-Bus calls can block. The thread ends when the
/// app drops the sender. Without D-Bus there is no icon.
pub(crate) struct TrayIcon(mpsc::Sender<Shown>);

impl TrayIcon {
    pub(in crate::platform) fn start(commands: async_channel::Sender<MenuCmd>) -> Self {
        let (tx, rx) = mpsc::channel::<Shown>();
        std::thread::spawn(move || {
            let tray = Tray { shown: Shown::default(), icons: icons(), commands };
            // The icon shows also when the tray of the desktop starts after Kartaro.
            let handle = match tray.assume_sni_available(true).spawn() {
                Ok(handle) => handle,
                Err(e) => return eprintln!("kartaro: no tray icon: {e}"),
            };
            while let Ok(shown) = rx.recv() {
                handle.update(|tray| tray.shown = shown);
            }
        });
        Self(tx)
    }

    pub(in crate::platform) fn set(&self, shown: Shown) {
        let _ = self.0.send(shown);
    }

    /// The desktop removes the icon when the process ends.
    pub(in crate::platform) fn remove(&self) {}
}
