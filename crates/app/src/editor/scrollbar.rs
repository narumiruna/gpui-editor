use gpui::{
    AnyElement, App, Bounds, Context, CursorStyle, DispatchPhase, Entity, MouseButton,
    MouseMoveEvent, MouseUpEvent, Pixels, Window, div, point, prelude::*, px, size,
};

use super::Editor;
use crate::theme::Theme;

const WIDTH: Pixels = px(12.);
const INSET: Pixels = px(2.);
const MIN_THUMB: Pixels = px(24.);

#[derive(Clone, Copy)]
struct Geometry {
    track: Bounds<Pixels>,
    thumb_top: Pixels,
    thumb_height: Pixels,
    limit: Pixels,
}

impl Geometry {
    fn new(editor: &Editor) -> Option<Self> {
        let scroll = &editor.scroll;
        let bounds = scroll.bounds();
        let height = bounds.size.height - 2. * INSET;
        let limit = scroll.max_offset().height;
        if !editor.show_scrollbar
            || limit <= px(0.)
            || height <= px(1.)
            || bounds.size.width < WIDTH
        {
            return None;
        }
        let track = Bounds::new(
            point(bounds.right() - WIDTH, bounds.top() + INSET),
            size(WIDTH, height),
        );
        let thumb_height = (height * (bounds.size.height / (bounds.size.height + limit)))
            .max(MIN_THUMB.min(height / 2.));
        let thumb_top = (height - thumb_height) * (-scroll.offset().y / limit).clamp(0., 1.);
        Some(Self {
            track,
            thumb_top,
            thumb_height,
            limit,
        })
    }

    fn scroll_to(self, y: Pixels, grab: Pixels, editor: &Editor, cx: &mut Context<Editor>) {
        let travel = self.track.size.height - self.thumb_height;
        if travel <= px(0.) {
            return;
        }
        let mut offset = editor.scroll.offset();
        let next = -self.limit * ((y - self.track.top() - grab) / travel).clamp(0., 1.);
        if next != offset.y {
            offset.y = next;
            editor.scroll.set_offset(offset);
            cx.notify();
        }
    }
}

#[cfg(test)]
impl Editor {
    pub(crate) fn test_scrollbar_is_visible(&self) -> bool {
        Geometry::new(self).is_some()
    }
}

pub(super) struct Scrollbar {
    geometry: Geometry,
    track: AnyElement,
}

impl Scrollbar {
    pub(super) fn prepaint(
        editor: &Entity<Editor>,
        theme: Theme,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Self> {
        let state = editor.read(cx);
        let Some(geometry) = Geometry::new(state) else {
            if state.scrollbar_grab.is_some() {
                editor.update(cx, |editor, _| editor.scrollbar_grab = None);
            }
            return None;
        };
        let editor = editor.clone();
        let mut track = div()
            .id("document-scrollbar")
            .debug_selector(|| "document-scrollbar".into())
            .size_full()
            .rounded_md()
            .bg(theme.panel)
            .cursor(CursorStyle::Arrow)
            .block_mouse_except_scroll()
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                editor.update(cx, |editor, cx| {
                    let y = event.position.y - geometry.track.top();
                    let grab = if y >= geometry.thumb_top
                        && y < geometry.thumb_top + geometry.thumb_height
                    {
                        y - geometry.thumb_top
                    } else {
                        let grab = geometry.thumb_height / 2.;
                        geometry.scroll_to(event.position.y, grab, editor, cx);
                        grab
                    };
                    editor.scrollbar_grab = Some(grab);
                });
                window.prevent_default();
                cx.stop_propagation();
            })
            .child(
                div()
                    .debug_selector(|| "document-scrollbar-thumb".into())
                    .absolute()
                    .top(geometry.thumb_top)
                    .left(INSET)
                    .right(INSET)
                    .h(geometry.thumb_height)
                    .rounded_full()
                    .bg(gpui::Hsla::from(theme.muted).opacity(0.7)),
            )
            .into_any_element();
        track.prepaint_as_root(
            geometry.track.origin,
            geometry.track.size.into(),
            window,
            cx,
        );
        Some(Self { geometry, track })
    }

    pub(super) fn paint(mut self, editor: Entity<Editor>, window: &mut Window, cx: &mut App) {
        self.track.paint(window, cx);
        let geometry = self.geometry;
        let weak = editor.downgrade();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && let Some(editor) = weak.upgrade()
                && let Some(grab) = editor.read(cx).scrollbar_grab
            {
                editor.update(cx, |editor, cx| {
                    if event.pressed_button == Some(MouseButton::Left) {
                        geometry.scroll_to(event.position.y, grab, editor, cx);
                        cx.stop_propagation();
                    } else {
                        editor.scrollbar_grab = None;
                    }
                });
            }
        });
        let weak = editor.downgrade();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture
                && event.button == MouseButton::Left
                && let Some(editor) = weak.upgrade()
                && editor.read(cx).scrollbar_grab.is_some()
            {
                editor.update(cx, |editor, _| editor.scrollbar_grab = None);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase};

    use super::*;

    #[gpui::test]
    fn scrollbar_tracks_overflow_wheel_and_drag_without_editing(cx: &mut TestAppContext) {
        let source = "paragraph\n\n".repeat(20);
        let (editor, cx) = cx.add_window_view(|window, cx| Editor::new(source.clone(), window, cx));
        cx.simulate_resize(size(px(380.), px(1400.)));
        cx.run_until_parked();
        cx.update(|_, cx| assert!(!editor.read(cx).test_scrollbar_is_visible()));
        cx.simulate_resize(size(px(380.), px(200.)));
        cx.run_until_parked();
        let track = cx.debug_bounds("document-scrollbar").unwrap();
        let thumb = cx.debug_bounds("document-scrollbar-thumb").unwrap();
        cx.simulate_event(ScrollWheelEvent {
            position: track.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-60.))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
        });
        cx.run_until_parked();
        let scrolled_thumb = cx.debug_bounds("document-scrollbar-thumb").unwrap();
        assert!(scrolled_thumb.top() > thumb.top());
        assert_eq!(cx.debug_bounds("document-scrollbar").unwrap(), track);

        // Drag the thumb even after the pointer leaves the scrollbar.
        let bottom = point(track.center().x - px(30.), track.bottom());
        cx.simulate_mouse_down(
            scrolled_thumb.center(),
            MouseButton::Left,
            Modifiers::none(),
        );
        cx.simulate_mouse_move(bottom, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(bottom, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        cx.update(|_, cx| {
            let editor = editor.read(cx);
            assert_eq!(editor.scroll.offset().y, -editor.scroll.max_offset().height);
            assert!(editor.scrollbar_grab.is_none());
            assert_eq!(editor.selection(), 0..0);
            assert_eq!(editor.source(), source);
            assert!(!editor.view.can_undo());
        });

        let top = point(track.center().x, track.top() + px(2.));
        cx.simulate_click(top, Modifiers::none());
        cx.update(|_, cx| assert_eq!(editor.read(cx).scroll.offset().y, px(0.)));
    }
}
