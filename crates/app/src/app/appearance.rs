use std::{io, io::Read as _, path::PathBuf};

use gpui::Context;
use serde::{Deserialize, Serialize};

use super::{Shell, state_file};

#[derive(Deserialize, Serialize)]
#[serde(default)]
pub(super) struct Appearance {
    pub(super) show_scrollbar: bool,
    #[serde(skip)]
    path: Option<PathBuf>,
    #[serde(skip)]
    pub(super) saving: bool,
    #[serde(skip)]
    pub(super) notice: Option<&'static str>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            show_scrollbar: true,
            path: None,
            saving: false,
            notice: None,
        }
    }
}

impl Appearance {
    pub(super) fn load(path: Option<PathBuf>) -> Self {
        let mut appearance: Self = path
            .as_deref()
            .and_then(|path| match state_file::open(path) {
                Ok(Some(file)) => serde_json::from_reader(file.take(1024)).ok(),
                Ok(None) | Err(_) => None,
            })
            .unwrap_or_default();
        appearance.path = path;
        appearance
    }
}

impl Shell {
    pub(super) fn toggle_scrollbar(&mut self, cx: &mut Context<Self>) {
        if self.appearance.saving {
            return;
        }
        let show_scrollbar = !self.appearance.show_scrollbar;
        let Some(path) = self.appearance.path.clone() else {
            self.apply_scrollbar_visibility(show_scrollbar, cx);
            return;
        };
        self.appearance.saving = true;
        self.appearance.notice = None;
        cx.notify();
        cx.spawn(async move |shell, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    state_file::write_atomically(&path, |file| {
                        serde_json::to_writer(
                            file,
                            &Appearance {
                                show_scrollbar,
                                ..Appearance::default()
                            },
                        )
                        .map_err(io::Error::other)
                    })
                })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                shell.appearance.saving = false;
                if result.is_ok() {
                    shell.apply_scrollbar_visibility(show_scrollbar, cx);
                } else {
                    shell.appearance.notice =
                        Some("Could not save appearance settings. No changes were applied.");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply_scrollbar_visibility(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.appearance.show_scrollbar = visible;
        for tab in &self.tabs {
            tab.editor
                .update(cx, |editor, cx| editor.set_scrollbar_visible(visible, cx));
        }
        cx.notify();
    }
}
