use std::rc::Rc;

use gpui::{
    Context, Div, FocusHandle, ScrollHandle, Stateful, Subscription, Window, div, prelude::*, px,
};

use super::navigation::{list, row};
use super::{Picker, Shell, Theme, View, sidebar_hint, toolbar};
use crate::{app::TabId, document::Heading};

pub(super) struct Outline {
    focus: FocusHandle,
    scroll: ScrollHandle,
    index: usize,
    _focus_subscription: Subscription,
}

impl Outline {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let focus = cx.focus_handle().tab_index(0).tab_stop(true);
        let subscription = cx.on_focus(&focus, window, |shell, _, cx| {
            let outline = &mut shell.sidebar.outline;
            outline.index = outline.scroll.top_item();
            outline.scroll.scroll_to_item(outline.index);
            cx.notify();
        });
        Self {
            focus,
            scroll: ScrollHandle::new(),
            index: 0,
            _focus_subscription: subscription,
        }
    }

    pub(super) fn reset(&mut self) {
        self.scroll = ScrollHandle::new();
        self.index = 0;
    }

    fn row_is_visible(&self, index: usize) -> bool {
        let viewport = self.scroll.bounds();
        let offset = self.scroll.offset().y;
        self.scroll.bounds_for_item(index).is_some_and(|row| {
            (viewport.top()..viewport.bottom()).contains(&(row.center().y + offset))
        })
    }
}

impl Shell {
    fn can_use_outline(&self, id: TabId, cx: &gpui::App) -> bool {
        self.selected == Some(id)
            && self.sidebar.visible
            && self.sidebar.view == View::Outline
            && !self.restoring
            && !cx.has_active_drag()
            && self.can_change_sidebar(cx)
    }

    fn activate_outline_heading(
        &mut self,
        id: TabId,
        index: usize,
        heading: &Heading,
        require_visible: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_use_outline(id, cx) {
            return false;
        }
        let Some(tab) = self.current() else {
            return false;
        };
        let editor = tab.editor.clone();
        if editor.read(cx).headings().get(index) != Some(heading) {
            return false;
        }
        let outline = &self.sidebar.outline;
        if require_visible && !outline.row_is_visible(index) {
            // A wheel scroll can hide the selected row. Show it before jumping.
            outline.scroll.scroll_to_item(index);
            cx.notify();
            return true;
        }
        self.focus_document(window, cx);
        editor.update(cx, |editor, cx| editor.reveal_source(heading.offset, cx));
        true
    }

    pub(super) fn sidebar_outline(
        &self,
        theme: Theme,
        picker: Option<&Picker>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let outline = &self.sidebar.outline;
        let el = list("document-outline", &outline.scroll);
        let Some(tab) = self.current() else {
            return el.child(sidebar_hint("Open a document to see its outline.", theme));
        };
        let editor = tab.editor.read(cx);
        if !editor.is_markdown() {
            return el.child(sidebar_hint(
                "Outline is available for Markdown files.",
                theme,
            ));
        }
        let headings: Rc<[Heading]> = editor.headings().into();
        if headings.is_empty() {
            return el.child(
                sidebar_hint("This document has no headings.", theme)
                    .debug_selector(|| "outline-no-headings".into()),
            );
        }
        let id = tab.id;
        let last = headings.len() - 1;
        let focused = outline.focus.is_focused(window);
        let index = outline.index.min(last);
        let targets = headings.clone();
        el.track_focus(&outline.focus)
            .on_key_down(
                cx.listener(move |shell, event: &gpui::KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    if !matches!(key.key.as_str(), "up" | "down" | "enter" | "space")
                        || key.modifiers.modified()
                        || window.default_prevented()
                        || !shell.sidebar.outline.focus.is_focused(window)
                        || !shell.can_use_outline(id, cx)
                    {
                        return;
                    }
                    let outline = &mut shell.sidebar.outline;
                    let index = outline.index.min(last);
                    let next = match key.key.as_str() {
                        "up" => Some(index.saturating_sub(1)),
                        "down" => Some((index + 1).min(last)),
                        // Keep focus in the list until release. Repeats must not reach the editor.
                        _ => None,
                    };
                    if let Some(next) = next {
                        outline.index = next;
                        outline.scroll.scroll_to_item(next);
                        cx.notify();
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_key_up(
                cx.listener(move |shell, event: &gpui::KeyUpEvent, window, cx| {
                    if !window.default_prevented()
                        && !event.keystroke.modifiers.modified()
                        && matches!(event.keystroke.key.as_str(), "enter" | "space")
                        && shell.sidebar.outline.focus.is_focused(window)
                    {
                        let index = shell.sidebar.outline.index.min(last);
                        if shell.activate_outline_heading(
                            id,
                            index,
                            &targets[index],
                            true,
                            window,
                            cx,
                        ) {
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }
                }),
            )
            .children(
                headings
                    .iter()
                    .cloned()
                    .enumerate()
                    .map(|(row_index, heading)| {
                        let name = if heading.label.is_empty() {
                            "Untitled heading".to_owned()
                        } else {
                            heading.label.clone()
                        };
                        let tip = name.clone();
                        Picker::mark(
                            picker,
                            row(theme, focused && row_index == index)
                                .id(row_index)
                                .debug_selector(move || format!("outline-heading-{row_index}"))
                                .pl(px(4. + 12. * f32::from(heading.level.saturating_sub(1))))
                                .child(div().min_w_0().truncate().child(name))
                                .tooltip(move |_, cx| {
                                    cx.new(|_| toolbar::TextTooltip(tip.clone().into())).into()
                                })
                                .on_click(cx.listener(move |shell, _, window, cx| {
                                    shell.activate_outline_heading(
                                        id, row_index, &heading, false, window, cx,
                                    );
                                })),
                            "sidebar.heading",
                            "Document heading row",
                        )
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use gpui::{EntityInputHandler, Focusable, KeyUpEvent, Keystroke, TestAppContext};

    use super::*;
    use crate::app::{
        Intent,
        tests::{replace_current, start},
    };

    #[gpui::test]
    fn outline_blocks_stale_targets_and_composition(cx: &mut TestAppContext) {
        let (shell, cx) = cx.add_window_view(Shell::new);
        start(cx, &shell, Intent::New);
        let (id, editor) = replace_current(cx, &shell, "# Before\n\nDescription");
        let old_heading = cx.update(|_, cx| editor.read(cx).headings().remove(0));
        replace_current(cx, &shell, "# Updated\n\nDescription");
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.sidebar.view = View::Outline;
                window.focus(&shell.sidebar.outline.focus);
                cx.notify();
                assert!(!shell.activate_outline_heading(id, 0, &old_heading, false, window, cx));
            });
            editor.update(cx, |editor, cx| {
                editor.replace_and_mark_text_in_range(Some(12..12), "組字", None, window, cx);
                assert!(editor.is_composing());
            });
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        });
        cx.update(|window, cx| {
            assert!(shell.read(cx).sidebar.outline.focus.is_focused(window));
            editor.update(cx, |editor, cx| {
                assert!(editor.is_composing());
                editor.unmark_text(window, cx);
            });
        });
        cx.simulate_keystrokes("escape");
        cx.update(|window, cx| {
            let editor = editor.read(cx);
            assert!(editor.focus_handle(cx).is_focused(window));
            assert_eq!(editor.vertical_scroll_offset(), px(0.));
            assert_eq!(editor.source(), "# Updated\n\nD組字escription");
        });
    }
}
