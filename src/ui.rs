use gpui::prelude::*;
use gpui::{
    App, ClickEvent, Div, ElementId, Entity, FontWeight, SharedString, Stateful, Window, div,
    linear_color_stop, linear_gradient, px, rgba,
};

use crate::text_input::TextInput;
use crate::theme::t;

#[derive(Clone, Copy)]
pub(crate) enum ButtonKind {
    Primary,
    Secondary,
    Danger,
}

pub(crate) fn button(
    id: &'static str,
    label: &'static str,
    kind: ButtonKind,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .debug_selector(move || id.to_string())
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .gap_2()
        .px(px(18.0))
        .py(px(9.0))
        .rounded_xl()
        .border_1()
        .text_sm()
        .font_weight(FontWeight::BOLD)
        .child(label);

    let theme = t();
    let styled = match (kind, enabled) {
        (ButtonKind::Primary, true) => base
            .bg(linear_gradient(
                180.0,
                linear_color_stop(rgba(theme.accent_top), 0.0),
                linear_color_stop(rgba(theme.accent_bottom), 1.0),
            ))
            .border_color(rgba(theme.accent_border))
            .text_color(rgba(theme.accent_fg))
            .shadow_md()
            .cursor_pointer()
            .hover(|s| {
                s.bg(linear_gradient(
                    180.0,
                    linear_color_stop(rgba(theme.accent_hover_top), 0.0),
                    linear_color_stop(rgba(theme.accent_hover_bottom), 1.0),
                ))
            }),
        (ButtonKind::Primary, false) => base
            .bg(rgba(theme.accent_disabled))
            .border_color(rgba(theme.border))
            .text_color(rgba(theme.dim)),
        (ButtonKind::Secondary, true) => base
            .bg(rgba(theme.panel))
            .border_color(rgba(theme.border))
            .text_color(rgba(theme.text))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(theme.panel_hover))),
        (ButtonKind::Secondary, false) => base
            .bg(rgba(theme.panel))
            .border_color(rgba(theme.border))
            .text_color(rgba(theme.dim)),
        (ButtonKind::Danger, true) => base
            .bg(rgba(theme.red_bg))
            .border_color(rgba(theme.red_border))
            .text_color(rgba(theme.red))
            .cursor_pointer()
            .hover(|s| s.bg(rgba(theme.red_hover_bg))),
        (ButtonKind::Danger, false) => base
            .bg(rgba(theme.panel))
            .border_color(rgba(theme.border))
            .text_color(rgba(theme.dim)),
    };

    if enabled { styled.on_click(on_click) } else { styled }
}

/// A small selectable pill used for option lists.
pub(crate) fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let theme = t();
    let label: String = label.into().to_string();
    let base = div()
        .id(id)
        .px(px(10.0))
        .py(px(5.0))
        .rounded_lg()
        .border_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(label);
    let styled = if selected {
        base.bg(rgba(theme.accent))
            .border_color(rgba(theme.accent))
            .text_color(rgba(theme.accent_fg))
    } else {
        base.bg(rgba(theme.panel))
            .border_color(rgba(theme.border_strong))
            .text_color(rgba(if enabled { theme.text } else { theme.dim }))
    };
    if enabled {
        styled
            .cursor_pointer()
            .hover(|s| {
                s.bg(rgba(if selected {
                    theme.accent_hover
                } else {
                    theme.panel_hover
                }))
            })
            .on_click(on_click)
    } else {
        styled
    }
}

/// An on/off switch.
pub(crate) fn toggle(
    id: impl Into<ElementId>,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let theme = t();
    let track = div()
        .id(id)
        .w(px(42.0))
        .h(px(24.0))
        .rounded_full()
        .bg(rgba(if enabled { theme.accent } else { theme.border }))
        .cursor_pointer()
        .px(px(3.0))
        .flex()
        .items_center();
    let track = if enabled {
        track.justify_end()
    } else {
        track.justify_start()
    };
    track.on_click(on_click).child(
        div()
            .size(px(18.0))
            .rounded_full()
            .bg(rgba(theme.accent_fg)),
    )
}

/// A framed text input.
pub(crate) fn text_field(input: Entity<TextInput>) -> Div {
    let theme = t();
    div()
        .w_full()
        .flex()
        .items_center()
        .px(px(10.0))
        .py(px(8.0))
        .rounded_xl()
        .border_1()
        .border_color(rgba(theme.border_strong))
        .bg(rgba(theme.check_off))
        .child(input)
}

pub(crate) fn overlay(card: impl IntoElement) -> Stateful<Div> {
    div()
        .id("popup-overlay")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(t().overlay))
        .child(
            div()
                .size_full()
                .p_4()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        // Solid window color so the page behind the popup does not show through.
                        .bg(rgba(t().bg | 0xff))
                        .border_1()
                        .border_color(rgba(t().border))
                        .rounded_xl()
                        .shadow_lg()
                        .overflow_hidden()
                        .child(card),
                ),
        )
}
