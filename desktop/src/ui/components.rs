//! Primitivos da UI 1: botões, switch, segmented, dropdown, slider, campos e cards.
use super::{
    icons::icon,
    state::NumKind,
    theme::{RADIUS, RADIUS_SM, Theme, mix, tint},
};
use crate::Lobby;
use gpui::{
    AnyElement, AnyView, App, Context, Div, DragMoveEvent, ElementId, FontWeight, MouseButton,
    SharedString, Stateful, Window, anchored, canvas, deferred, div, prelude::*, px, relative, rgb,
};
use std::rc::Rc;

pub(crate) const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(windows) {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    #[default]
    Plain,
    Primary,
    Ghost,
    Danger,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Btn {
    kind: Kind,
    small: bool,
    large: bool,
    off: bool,
    icon: Option<&'static str>,
}

impl Btn {
    pub(crate) fn primary() -> Self {
        Self::of(Kind::Primary)
    }
    pub(crate) fn ghost() -> Self {
        Self::of(Kind::Ghost)
    }
    pub(crate) fn danger() -> Self {
        Self::of(Kind::Danger)
    }
    pub(crate) fn of(kind: Kind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }
    pub(crate) fn sm(mut self) -> Self {
        self.small = true;
        self
    }
    pub(crate) fn lg(mut self) -> Self {
        self.large = true;
        self
    }
    /// Aparência desligada; quem chama não registra o clique.
    pub(crate) fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }
    pub(crate) fn icon(mut self, name: &'static str) -> Self {
        self.icon = Some(name);
        self
    }
}

pub(crate) fn btn(
    t: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    style: Btn,
) -> Stateful<Div> {
    let text = match style.kind {
        Kind::Primary => t.on_accent,
        Kind::Danger => mix(t.err, t.text, 0.85),
        Kind::Plain | Kind::Ghost => t.text,
    };
    let (min_h, pad, size) = if style.small {
        (25., 9., 12.)
    } else if style.large {
        (42., 22., 14.)
    } else {
        (30., 12., 13.)
    };
    let hover_bg = match style.kind {
        Kind::Primary => tint(t.accent, 0.88),
        Kind::Plain => tint(mix(t.panel2, t.text, 0.92), 1.),
        Kind::Ghost => tint(t.text, 0.08),
        Kind::Danger => tint(t.err, 0.10),
    };
    let off = style.off;
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .min_h(px(min_h))
        .px(px(pad))
        .rounded(px(RADIUS_SM))
        .border_1()
        .text_size(px(size))
        .whitespace_nowrap()
        .font_weight(if style.kind == Kind::Primary {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(rgb(text))
        .map(|d| match style.kind {
            Kind::Primary => d.bg(rgb(t.accent)).border_color(tint(t.accent, 0.)),
            Kind::Plain => d.bg(rgb(t.panel2)).border_color(rgb(t.line)),
            Kind::Ghost => d.border_color(tint(t.line, 0.)),
            Kind::Danger => d.border_color(tint(t.err, 0.40)),
        })
        .when(off, |d| d.opacity(0.45))
        .when(!off, |d| d.cursor_pointer().hover(move |s| s.bg(hover_bg)))
        .when_some(style.icon, |d, name| d.child(icon(name, size + 1., text)))
        .child(label.into())
}

/// Botão só de ícone (28×28) com dica ao passar o ponteiro.
pub(crate) fn ibtn(
    t: &Theme,
    id: impl Into<ElementId>,
    name: &'static str,
    color: u32,
    hint: impl Into<SharedString>,
) -> Stateful<Div> {
    let hover = tint(t.text, 0.10);
    div()
        .id(id)
        .size(px(28.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_SM))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .tooltip(tip(hint))
        .child(icon(name, 16., color))
}

struct Tip(SharedString);

impl gpui::Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(rgb(0x14151a))
            .border_1()
            .border_color(rgb(0x3a3c47))
            .text_color(rgb(0xf0f0f4))
            .text_size(px(11.5))
            .max_w(px(320.))
            .child(self.0.clone())
    }
}

pub(crate) fn tip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Tip(text.clone())).into()
}

pub(crate) fn switch(t: &Theme, id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .w(px(36.))
        .h(px(21.))
        .flex_shrink_0()
        .rounded_full()
        .relative()
        .cursor_pointer()
        .bg(if on {
            tint(t.ok, 1.)
        } else {
            tint(t.muted, 0.45)
        })
        .child(
            div()
                .absolute()
                .top(px(2.))
                .left(px(if on { 17. } else { 2. }))
                .size(px(17.))
                .rounded_full()
                .bg(rgb(0xffffff))
                .shadow_sm(),
        )
}

/// Trilho do controle segmentado.
pub(crate) fn seg_track(t: &Theme) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(RADIUS_SM + 2.))
        .bg(tint(t.text, 0.07))
}

/// Many Linux systems have no color emoji font and would show an empty box.
pub(crate) fn with_emoji(emoji: &str, text: &str) -> String {
    if cfg!(target_os = "linux") {
        text.to_owned()
    } else {
        format!("{emoji} {text}")
    }
}

pub(crate) fn seg_item(
    t: &Theme,
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let hover = tint(t.text, 0.06);
    div()
        .id(id)
        .min_h(px(25.))
        .px(px(11.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_SM))
        .cursor_pointer()
        .whitespace_nowrap()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(if active { t.text } else { t.muted }))
        .when(active, |d| d.bg(rgb(t.panel)).shadow_sm())
        .when(!active, |d| d.hover(move |s| s.bg(hover)))
        .child(label.into())
}

pub(crate) fn badge(t: &Theme, label: impl Into<SharedString>, tone: u32) -> Div {
    div()
        .flex_shrink_0()
        .px(px(9.))
        .py(px(2.))
        .rounded_full()
        .bg(tint(tone, 0.15))
        .text_color(rgb(t.tone_text(tone)))
        .text_size(px(11.5))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label.into())
}

pub(crate) fn tag(t: &Theme, label: impl Into<SharedString>) -> Div {
    div()
        .px(px(5.))
        .rounded(px(5.))
        .border_1()
        .border_color(rgb(t.line))
        .text_color(rgb(t.muted))
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap()
        .child(label.into())
}

pub(crate) fn dot(tone: u32, size: f32) -> Div {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(tone))
}

/// Campo de texto: a digitação é tratada em `Lobby::handle_key`.
pub(crate) fn input(
    t: &Theme,
    id: impl Into<ElementId>,
    value: &str,
    focused: bool,
    placeholder: &'static str,
) -> Stateful<Div> {
    let empty = value.is_empty();
    let shown: SharedString = match (empty, focused) {
        (true, true) => "|".into(),
        (true, false) => placeholder.into(),
        (false, true) => format!("{value}|").into(),
        (false, false) => value.to_owned().into(),
    };
    div()
        .id(id)
        .min_h(px(31.))
        .min_w_0()
        .flex()
        .items_center()
        .px(px(10.))
        .rounded(px(RADIUS_SM))
        .bg(rgb(t.field))
        .border_1()
        .border_color(rgb(if focused { t.accent } else { t.line }))
        .cursor_text()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_color(rgb(if empty && !focused { t.muted } else { t.text }))
        .child(shown)
}

pub(crate) fn group(t: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .bg(rgb(t.panel))
        .border_1()
        .border_color(rgb(t.line))
        .rounded(px(RADIUS))
}

pub(crate) fn card(t: &Theme) -> Div {
    group(t).p(px(13.)).gap(px(10.))
}

/// Linhas empilhadas com divisória entre elas.
pub(crate) fn rows(t: &Theme, items: Vec<AnyElement>) -> Vec<AnyElement> {
    items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            if i == 0 {
                item
            } else {
                div()
                    .border_t_1()
                    .border_color(rgb(t.line))
                    .child(item)
                    .into_any_element()
            }
        })
        .collect()
}

pub(crate) fn heading(t: &Theme, label: &'static str) -> Div {
    div()
        .px(px(4.))
        .pt(px(4.))
        .text_size(px(11.5))
        .text_color(rgb(t.muted))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}

pub(crate) fn note(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(11.5))
        .text_color(rgb(t.muted))
        .child(text.into())
}

/// Linha de opção: título e explicação à esquerda, controle à direita.
pub(crate) fn opt_row(
    t: &Theme,
    title: impl Into<SharedString>,
    hint: Option<SharedString>,
    highlight: bool,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .px(px(13.))
        .py(px(9.))
        .when(highlight, |d| d.bg(tint(t.accent, 0.18)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(150.))
                .child(div().font_weight(FontWeight::BOLD).child(title.into()))
                .when_some(hint, |d, h| d.child(note(t, h))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .min_w_0()
                .gap(px(8.))
                .child(control),
        )
        .into_any_element()
}

type Pick = Rc<dyn Fn(&mut Lobby, usize, &mut Context<Lobby>)>;

/// Lista suspensa. Só uma fica aberta por vez (`ui.menu`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn dropdown(
    lobby: &Lobby,
    t: &Theme,
    key: &'static str,
    options: Vec<String>,
    selected: usize,
    width: f32,
    cx: &mut Context<Lobby>,
    pick: impl Fn(&mut Lobby, usize, &mut Context<Lobby>) + 'static,
) -> AnyElement {
    let pick: Pick = Rc::new(pick);
    let open = lobby.ui.menu == Some(key);
    let current = options.get(selected).cloned().unwrap_or_default();
    let bounds = lobby.ui.bounds.clone();
    let trigger_area = bounds.clone();
    let trigger = div()
        .id(key)
        .relative()
        .w(px(width))
        .min_h(px(31.))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(6.))
        .px(px(10.))
        .rounded(px(RADIUS_SM))
        .bg(rgb(t.field))
        .border_1()
        .border_color(rgb(if open { t.accent } else { t.line }))
        .cursor_pointer()
        .child(div().min_w_0().truncate().child(current))
        .child(icon("chev", 13., t.muted))
        .child(
            canvas(
                move |b, _, _| {
                    bounds.borrow_mut().insert(key, b);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            s.ui.toggle_menu(key);
            cx.notify();
        }));
    let t = *t;
    div()
        .relative()
        .flex_shrink_0()
        .child(trigger)
        .when(open, |wrap| {
            let hover = tint(t.accent, 0.12);
            let list = div()
                .id((key, 1usize))
                .occlude()
                .min_w(px(width))
                .max_w(px(420.))
                .max_h(px(300.))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .p(px(4.))
                .gap(px(1.))
                .rounded(px(9.))
                .bg(rgb(t.panel))
                .border_1()
                .border_color(rgb(t.line))
                .shadow_lg()
                .text_color(rgb(t.text))
                .on_mouse_down_out(cx.listener(move |s, e: &gpui::MouseDownEvent, _, cx| {
                    // No próprio gatilho quem fecha é o clique; aqui ele reabriria a lista.
                    let on_trigger = trigger_area
                        .borrow()
                        .get(key)
                        .is_some_and(|b| b.contains(&e.position));
                    if !on_trigger {
                        s.ui.menu = None;
                        cx.notify();
                    }
                }))
                .children(options.into_iter().enumerate().map(|(i, label)| {
                    let pick = pick.clone();
                    div()
                        .id((key, i + 2))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .px(px(10.))
                        .py(px(5.))
                        .rounded(px(RADIUS_SM))
                        .cursor_pointer()
                        .when(i == selected, |d| d.bg(tint(t.accent, 0.20)))
                        .hover(move |s| s.bg(hover))
                        .child(div().flex_1().whitespace_nowrap().child(label))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.ui.menu = None;
                            pick(s, i, cx);
                            cx.notify();
                        }))
                }));
            wrap.child(div().absolute().top(px(35.)).left_0().child(deferred(
                anchored().snap_to_window_with_margin(px(8.)).child(list),
            )))
        })
        .into_any_element()
}

struct SliderDrag(&'static str);
struct Nothing;

impl gpui::Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// Barra deslizante. `set` recebe a posição de 0 a 1; a gravação em disco espera soltar o ponteiro.
pub(crate) fn slider(
    lobby: &Lobby,
    t: &Theme,
    key: &'static str,
    frac: f32,
    cx: &mut Context<Lobby>,
    set: impl Fn(&mut Lobby, f32) + 'static,
) -> AnyElement {
    let set = Rc::new(set);
    let set_drag = set.clone();
    let bounds = lobby.ui.bounds.clone();
    let read = bounds.clone();
    let frac = frac.clamp(0., 1.);
    div()
        .id(key)
        .relative()
        .flex_1()
        .min_w(px(90.))
        .h(px(20.))
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .top(px(8.))
                .left_0()
                .w_full()
                .h(px(4.))
                .rounded_full()
                .bg(rgb(t.line)),
        )
        .child(
            div()
                .absolute()
                .top(px(8.))
                .left_0()
                .w(relative(frac))
                .h(px(4.))
                .rounded_full()
                .bg(rgb(t.accent)),
        )
        .child(
            div()
                .absolute()
                .top(px(3.))
                .left(relative(frac))
                .ml(px(-7.))
                .size(px(14.))
                .rounded_full()
                .bg(rgb(t.accent)),
        )
        .child(
            canvas(
                move |b, _, _| {
                    bounds.borrow_mut().insert(key, b);
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, e: &gpui::MouseDownEvent, _, cx| {
                let found = read.borrow().get(key).copied();
                if let Some(b) = found {
                    set(s, ((e.position.x - b.left()) / b.size.width).clamp(0., 1.));
                    s.ui.dirty = true;
                    cx.notify();
                }
            }),
        )
        .on_drag(SliderDrag(key), |_, _, _, cx| cx.new(|_| Nothing))
        .on_drag_move(cx.listener(move |s, e: &DragMoveEvent<SliderDrag>, _, cx| {
            if e.drag(cx).0 == key {
                let x = (e.event.position.x - e.bounds.left()) / e.bounds.size.width;
                set_drag(s, x.clamp(0., 1.));
                s.ui.dirty = true;
                cx.notify();
            }
        }))
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|s, _, _, cx| {
                s.flush_settings();
                cx.notify();
            }),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|s, _, _, cx| {
                s.flush_settings();
                cx.notify();
            }),
        )
        .into_any_element()
}

/// Campo numérico digitável ao lado da barra.
pub(crate) fn number(
    lobby: &Lobby,
    t: &Theme,
    kind: NumKind,
    value: String,
    unit: &'static str,
    cx: &mut Context<Lobby>,
) -> AnyElement {
    let typed = lobby
        .ui
        .number
        .as_ref()
        .filter(|e| e.kind == kind)
        .map(|e| format!("{}|", e.text));
    let focused = typed.is_some();
    div()
        .id(("number", kind as usize))
        .w(px(94.))
        .h(px(28.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(3.))
        .px(px(7.))
        .rounded(px(RADIUS_SM))
        .bg(rgb(t.field))
        .border_1()
        .border_color(rgb(if focused { t.accent } else { t.line }))
        .cursor_text()
        .whitespace_nowrap()
        .child(
            div()
                .font_family(MONO)
                .text_size(px(12.))
                .child(typed.unwrap_or(value)),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(t.muted))
                .child(unit),
        )
        .on_click(cx.listener(move |s, _, _, cx| {
            s.focus_number(kind);
            cx.notify();
        }))
        .when(focused, |d| {
            d.on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.commit_number();
                cx.notify();
            }))
        })
        .into_any_element()
}

/// Cartão neutro de modal.
pub(crate) fn modal_card(t: &Theme, width: f32) -> Stateful<Div> {
    div()
        .id("modal-card")
        .occlude()
        .w(px(width))
        .max_h(relative(0.92))
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(px(12.))
        .p(px(20.))
        .rounded(px(RADIUS + 4.))
        .bg(rgb(t.panel))
        .border_1()
        .border_color(rgb(t.line))
        .shadow_lg()
        .text_color(rgb(t.text))
}

pub(crate) fn scrim(top: f32, card: impl IntoElement) -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .bg(gpui::rgba(0x06080c80))
        .flex()
        .flex_col()
        .items_center()
        .pt(px(top))
        .px(px(20.))
        .child(card)
}

pub(crate) fn modal_title(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(15.))
        .font_weight(FontWeight::BOLD)
        .child(text.into())
}
