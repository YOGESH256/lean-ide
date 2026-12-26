//! A block that a plugin fills.
//!
//! The plugin says which shapes to show; this draws them, natively and in the template's
//! look, and tells the plugin what the person did with them. The plugin never draws.

mod surface;

use crate::line_input::{Entered, LineInput};
use crate::plugins::{HostEvent, PluginHost};
use crate::theme::Theme;
use gpui::{AnyElement, ClickEvent, Context, Entity, FocusHandle, Subscription, Window, div, prelude::*, px};
use plugin::{FromPlugin, Id, Shape, ToPlugin};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use surface::Fit;

/// What a shape sits in. Most shapes look the same everywhere; a drawing, which is as tall as
/// its width makes it, takes its room differently in each.
#[derive(Clone, Copy)]
enum Room {
    /// One under the other, in a block or in a `column`.
    Column,
    /// Side by side, in a `row`.
    Row,
    /// One under the other in a `list`, which scrolls.
    List,
}

pub struct PluginArea {
    host: Entity<PluginHost>,
    /// The name templates use for this block.
    block: String,
    /// What the plugin asked to show, last.
    shapes: Vec<Shape>,
    /// The plugin's line for the status bar.
    status: String,
    /// The lines to type in, by the id the plugin gave them. They are kept from one "show" to
    /// the next, so that what the person is typing does not vanish when the plugin shows again.
    inputs: HashMap<Id, (Entity<LineInput>, Subscription)>,
    pub focus: FocusHandle,
    _subscription: Subscription,
}

impl PluginArea {
    pub fn new(host: Entity<PluginHost>, block: &str, cx: &mut Context<Self>) -> Self {
        let subscription = cx.subscribe(&host, |area, host, event: &HostEvent, cx| match event {
            HostEvent::Said(FromPlugin::Show { block, shapes }) if host.read(cx).means(block.as_deref(), &area.block) => area.show(shapes.clone(), cx),
            // The status line belongs to the plugin as a whole; its first block carries it.
            HostEvent::Said(FromPlugin::Status(text)) if host.read(cx).means(None, &area.block) => {
                area.status = text.clone();
                cx.notify();
            }
            HostEvent::Said(_) => {}
            // The program was started or has stopped: what it showed is not live any more.
            // Old buttons would look as if they still did something.
            HostEvent::Restarted => {
                area.shapes.clear();
                area.inputs.clear();
                area.status.clear();
                cx.notify();
            }
            HostEvent::Changed => cx.notify(),
        });
        Self { host, block: block.to_string(), shapes: Vec::new(), status: String::new(), inputs: HashMap::new(), focus: cx.focus_handle(), _subscription: subscription }
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    /// Takes what the plugin wants shown from now on.
    fn show(&mut self, shapes: Vec<Shape>, cx: &mut Context<Self>) {
        let mut wanted = Vec::new();
        collect_inputs(&shapes, &mut wanted);
        // Lines the plugin no longer shows go; new ones are made; a value it gives is taken.
        self.inputs.retain(|id, _| wanted.iter().any(|(wanted_id, _, _)| wanted_id == id));
        for (id, hint, value) in wanted {
            if !self.inputs.contains_key(&id) {
                let line = cx.new(|cx| LineInput::new(&hint, cx));
                let entered = id.clone();
                let subscription = cx.subscribe(&line, move |area, _, Entered(text), cx| {
                    area.host.read(cx).say(&ToPlugin::Input { id: entered.clone(), text: text.clone() });
                });
                self.inputs.insert(id.clone(), (line, subscription));
            }
            if let Some((line, _)) = self.inputs.get(&id) {
                line.update(cx, |line, cx| {
                    line.set_hint(&hint);
                    if let Some(value) = &value {
                        line.set_text(value, cx);
                    }
                });
            }
        }
        self.shapes = shapes;
        cx.notify();
    }

    /// What every line to type in holds right now.
    fn typed(&self, cx: &Context<Self>) -> Vec<(Id, String)> {
        self.inputs.iter().map(|(id, (line, _))| (id.clone(), line.read(cx).text().to_string())).collect()
    }

    /// Tells the plugin of a click. `row` is the row of a table that was hit, `at` the place
    /// on a drawing.
    fn clicked(&mut self, id: &Id, row: Option<usize>, at: Option<[f64; 2]>, cx: &mut Context<Self>) {
        self.host.read(cx).say(&ToPlugin::Click { id: id.clone(), row, at, inputs: self.typed(cx) });
    }

    fn checked(&mut self, id: &Id, done: bool, cx: &mut Context<Self>) {
        // Shown at once; the plugin's next "show" has the last word.
        set_done(&mut self.shapes, id, done);
        self.host.read(cx).say(&ToPlugin::Check { id: id.clone(), done });
        cx.notify();
    }

    /// Draws one shape. `room` is what it sits in. `count` numbers the shapes, so that each
    /// one that can be clicked or scrolled has a name of its own in this block.
    fn draw(&self, shape: &Shape, room: Room, count: &mut usize, theme: &Theme, cx: &Context<Self>) -> AnyElement {
        *count += 1;
        let name = ("plugin-shape", *count);
        match shape {
            Shape::Text { text, quiet } => div().text_color(if *quiet { theme.ink_3 } else { theme.ink }).child(text.clone()).into_any_element(),
            Shape::Button { label, id } => {
                let id = id.clone();
                let button = div()
                    .id(name)
                    .flex_none()
                    .h(px(theme.row_height + 2.))
                    .flex()
                    .items_center()
                    .px(px(theme.space(3.)))
                    .rounded(px(theme.control_radius))
                    .border_1()
                    .border_color(theme.line)
                    .text_color(theme.ink_2)
                    .hover(|s| s.bg(theme.hover).text_color(theme.ink))
                    .active(|s| s.bg(theme.active))
                    .on_click(cx.listener(move |area, _, _, cx| area.clicked(&id, None, None, cx)))
                    .child(label.clone());
                // In a column everything is stretched to the full width. A button is not: it
                // sits in a row of its own and keeps the width of its label.
                div().flex_none().flex().child(button).into_any_element()
            }
            Shape::Checkbox { label, id, done } => {
                let (id, done) = (id.clone(), *done);
                let side = theme.ui_size + 2.;
                let tick = div()
                    .size(px(side))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .border_1()
                    .border_color(if done { theme.accent } else { theme.ink_3 })
                    .when(done, |tick| tick.bg(theme.accent).text_color(gpui::white()).text_size(px(theme.ui_size - 2.)).child("✓"));
                div()
                    .id(name)
                    .h(px(theme.row_height))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(theme.space(2.)))
                    .px(px(theme.space(1.)))
                    .rounded(px(theme.control_radius))
                    .hover(|s| s.bg(theme.hover))
                    .on_click(cx.listener(move |area, _, _, cx| area.checked(&id, !done, cx)))
                    .child(tick)
                    .child(div().min_w_0().truncate().text_color(if done { theme.ink_3 } else { theme.ink }).when(done, |label| label.line_through()).child(label.clone()))
                    .into_any_element()
            }
            Shape::Input { id, .. } => match self.inputs.get(id) {
                Some((line, _)) => div().flex_1().min_w_0().child(line.clone()).into_any_element(),
                None => div().into_any_element(),
            },
            Shape::Item { text, icon, id } => {
                let row = div()
                    .id(name)
                    .h(px(theme.row_height))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(theme.space(2.)))
                    .px(px(theme.space(1.)))
                    .rounded(px(theme.control_radius))
                    .text_color(theme.ink_2)
                    .when_some(icon.as_deref().map(icon_sign), |row, sign| row.child(div().w(px(theme.space(4.))).flex_none().text_color(theme.ink_3).child(sign)))
                    .child(div().min_w_0().truncate().child(text.clone()));
                match id.clone() {
                    Some(id) => row.hover(|s| s.bg(theme.hover).text_color(theme.ink)).on_click(cx.listener(move |area, _, _, cx| area.clicked(&id, None, None, cx))).into_any_element(),
                    None => row.into_any_element(),
                }
            }
            Shape::List { items } => {
                let items: Vec<AnyElement> = items.iter().map(|item| self.draw(item, Room::List, count, theme, cx)).collect();
                div().id(name).flex_1().min_h_0().w_full().flex().flex_col().overflow_y_scroll().children(items).into_any_element()
            }
            Shape::Group { across: true, items } => {
                let items: Vec<AnyElement> = items.iter().map(|item| self.draw(item, Room::Row, count, theme, cx)).collect();
                div().flex_none().w_full().flex().flex_row().items_center().gap(px(theme.space(2.))).children(items).into_any_element()
            }
            Shape::Group { across: false, items } => {
                let items: Vec<AnyElement> = items.iter().map(|item| self.draw(item, Room::Column, count, theme, cx)).collect();
                div().flex_1().min_h_0().min_w_0().flex().flex_col().gap(px(theme.space(2.))).children(items).into_any_element()
            }
            Shape::Table { columns, rows, id } => {
                let cells = |texts: &[String]| texts.iter().map(|text| div().flex_1().min_w_0().truncate().child(text.clone())).collect::<Vec<_>>();
                let heading = div().h(px(theme.row_height)).flex_none().flex().items_center().gap(px(theme.space(3.))).px(px(theme.space(1.))).border_b_1().border_color(theme.line).text_color(theme.ink_3).children(cells(columns));
                let lines: Vec<AnyElement> = rows
                    .iter()
                    .enumerate()
                    .map(|(number, row)| {
                        *count += 1;
                        let line = div().id(("plugin-shape", *count)).h(px(theme.row_height)).flex_none().flex().items_center().gap(px(theme.space(3.))).px(px(theme.space(1.))).text_color(theme.ink_2).children(cells(row));
                        match id.clone() {
                            Some(id) => line.hover(|s| s.bg(theme.hover).text_color(theme.ink)).on_click(cx.listener(move |area, _, _, cx| area.clicked(&id, Some(number), None, cx))).into_any_element(),
                            None => line.into_any_element(),
                        }
                    })
                    .collect();
                div().flex_1().min_h_0().w_full().flex().flex_col().child(heading).child(div().id(name).flex_1().min_h_0().flex().flex_col().overflow_y_scroll().children(lines)).into_any_element()
            }
            Shape::Draw { drawing, id } => {
                // The painter notes where the drawing ended up on screen. A click asks that
                // note for its place on the drawing, in the drawing's own coordinates.
                let fit = Rc::new(Cell::new(None));
                // As wide as its room and as tall as its proportions then make it, up to the
                // tallest a drawing is shown; beyond that it is narrower, and in the middle.
                // The painter fills this box, and fits the drawing into it whatever its size.
                let surface = div()
                    .id(name)
                    .relative()
                    .self_center()
                    .w_full()
                    .aspect_ratio(drawing.width / drawing.height)
                    .max_h(px(surface::TALLEST))
                    .child(surface::surface(drawing.clone(), fit.clone()).absolute().inset_0());
                // In a list, which scrolls, a drawing keeps its height. Anywhere else it gives
                // way when the block is too short for all it holds, and is painted smaller.
                let surface = if matches!(room, Room::List) { surface.flex_none() } else { surface.min_h_0() };
                let surface = match id.clone() {
                    Some(id) => surface.on_click(cx.listener(move |area, click: &ClickEvent, _, cx| {
                        let place = click.position();
                        if let Some(at) = fit.get().and_then(|fit: Fit| fit.in_drawing([place.x.into(), place.y.into()])) {
                            area.clicked(&id, None, Some(at.map(f64::from)), cx);
                        }
                    })),
                    None => surface,
                };
                match room {
                    // Side by side with other shapes, a drawing takes the width they leave.
                    Room::Row => div().flex_1().min_w_0().flex().flex_col().child(surface).into_any_element(),
                    Room::Column | Room::List => surface.into_any_element(),
                }
            }
        }
    }
}

/// The lines to type in among these shapes, however deep: (id, hint, value).
fn collect_inputs(shapes: &[Shape], found: &mut Vec<(Id, String, Option<String>)>) {
    for shape in shapes {
        match shape {
            Shape::Input { hint, id, value } => found.push((id.clone(), hint.clone(), value.clone())),
            Shape::List { items } | Shape::Group { items, .. } => collect_inputs(items, found),
            _ => {}
        }
    }
}

/// Ticks or unticks the checkbox with this id, wherever it sits.
fn set_done(shapes: &mut [Shape], id: &Id, to: bool) {
    for shape in shapes {
        match shape {
            Shape::Checkbox { id: this, done, .. } if this == id => *done = to,
            Shape::List { items } | Shape::Group { items, .. } => set_done(items, id, to),
            _ => {}
        }
    }
}

/// The small sign in front of an item. A few names are known; any other short text is drawn as
/// it is, so a plugin can bring a sign of its own.
fn icon_sign(icon: &str) -> String {
    match icon {
        "file" => "▫".to_string(),
        "folder" => "▸".to_string(),
        "table" => "▦".to_string(),
        "note" => "♪".to_string(),
        "play" => "▶".to_string(),
        "check" => "✓".to_string(),
        "dot" => "•".to_string(),
        other => other.chars().take(2).collect(),
    }
}

impl Render for PluginArea {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let host = self.host.read(cx);
        let (problem, nonsense, name) = (host.problem().map(String::from), host.nonsense().map(String::from), host.name().to_string());
        let not_listening = host.not_listening();

        let mut count = 0;
        let mut parts: Vec<AnyElement> = self.shapes.iter().map(|shape| self.draw(shape, Room::Column, &mut count, &theme, cx)).collect();
        if parts.is_empty() && problem.is_none() {
            parts.push(div().text_color(theme.ink_3).child(format!("Waiting for the {name} plugin…")).into_any_element());
        }
        // A plugin that is not running says so in its block, with a way to start it again.
        if let Some(problem) = problem {
            let again = div()
                .id("plugin-start-again")
                .flex_none()
                .px(px(theme.space(3.)))
                .h(px(theme.row_height + 2.))
                .flex()
                .items_center()
                .rounded(px(theme.control_radius))
                .border_1()
                .border_color(theme.line)
                .text_color(theme.ink_2)
                .hover(|s| s.bg(theme.hover).text_color(theme.ink))
                .on_click(cx.listener(|area, _, _, cx| area.host.update(cx, |host, cx| host.start(cx))))
                .child("Start again");
            parts.push(div().flex_none().flex().flex_col().items_start().gap(px(theme.space(2.))).child(div().text_color(theme.err).child(problem)).child(again).into_any_element());
        }
        if not_listening {
            parts.push(div().flex_none().text_color(theme.warn).child("The plugin has stopped listening: what you do here does not reach it.").into_any_element());
        }
        if let Some(nonsense) = nonsense {
            parts.push(div().flex_none().text_color(theme.warn).child(format!("The plugin wrote something that is no message: {nonsense}")).into_any_element());
        }

        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(theme.space(2.)))
            .p(px(theme.space(3.)))
            .bg(theme.bg)
            .track_focus(&self.focus)
            .font_family(theme.ui_font.clone())
            .text_size(px(theme.ui_size))
            .children(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_and_checkboxes_are_found_however_deep_they_sit() {
        let mut shapes = vec![
            Shape::Group { across: true, items: vec![Shape::Input { hint: "Add".into(), id: Id::text("new"), value: Some(String::new()) }, Shape::Button { label: "Add".into(), id: Id::text("add") }] },
            Shape::List { items: vec![Shape::Checkbox { label: "Buy milk".into(), id: Id::number(0), done: false }, Shape::Checkbox { label: "Call".into(), id: Id::number(1), done: false }] },
        ];
        let mut found = Vec::new();
        collect_inputs(&shapes, &mut found);
        assert_eq!(found, [(Id::text("new"), "Add".to_string(), Some(String::new()))]);

        set_done(&mut shapes, &Id::number(1), true);
        let Shape::List { items } = &shapes[1] else { panic!() };
        assert_eq!(items[0], Shape::Checkbox { label: "Buy milk".into(), id: Id::number(0), done: false });
        assert_eq!(items[1], Shape::Checkbox { label: "Call".into(), id: Id::number(1), done: true });
    }

    #[test]
    fn an_icon_is_a_known_name_or_a_short_sign_of_the_plugins_own() {
        assert_eq!(icon_sign("file"), "▫");
        assert_eq!(icon_sign("♫"), "♫");
        assert_eq!(icon_sign("something long"), "so");
    }
}
