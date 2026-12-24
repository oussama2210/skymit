//! The parts that the pages are made of.

use eframe::egui::{
    Align, Button, CornerRadius, Frame, Id, Layout, Margin, Rect, Response, RichText, Role, Sense,
    Shape, Stroke, TextEdit, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use crate::look::{Colours, strong};

pub fn title(ui: &mut Ui, words: &str) {
    ui.heading(words);
}

pub fn quiet(ui: &mut Ui, words: &str) {
    let colour = Colours::of(ui.ctx()).quiet;
    ui.label(RichText::new(words).color(colour));
}

pub fn small(ui: &mut Ui, words: &str) {
    let colour = Colours::of(ui.ctx()).quiet;
    ui.label(RichText::new(words).small().color(colour));
}

pub fn bold(ui: &mut Ui, words: &str, size: f32) {
    ui.label(RichText::new(words).font(strong(size)));
}

/// The one thing that the user most likely wants to do.
pub fn main_button(ui: &mut Ui, words: &str, size: Vec2) -> Response {
    let colours = Colours::of(ui.ctx());
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        for (widget, fill) in [
            (&mut widgets.inactive, colours.main),
            (&mut widgets.hovered, colours.main_hovered),
            (&mut widgets.active, colours.main_hovered),
        ] {
            widget.weak_bg_fill = fill;
            widget.bg_stroke = Stroke::NONE;
        }
        let words = RichText::new(words)
            .font(strong(if size.y > 44.0 { 18.0 } else { 15.0 }))
            .color(eframe::egui::Color32::WHITE);
        let round = CornerRadius::same((size.y / 2.0) as u8);
        let button = ui.add_sized(size, Button::new(words).corner_radius(round));
        ring(ui, &button, size.y / 2.0);
        button
    })
    .inner
}

pub fn button(ui: &mut Ui, words: &str) -> Response {
    let button = ui.add(Button::new(words).min_size(vec2(0.0, 36.0)));
    ring(ui, &button, 18.0);
    button
}

/// Shows where the keyboard is.
fn ring(ui: &Ui, response: &Response, round: f32) {
    if response.has_focus() {
        let colour = Colours::of(ui.ctx()).sky;
        ui.painter().rect_stroke(
            response.rect.expand(3.0),
            round + 3.0,
            Stroke::new(2.0, colour),
            eframe::egui::StrokeKind::Middle,
        );
    }
}

/// Words that lead to a page in the browser or to another page here.
pub fn link(ui: &mut Ui, words: &str) -> Response {
    let colour = Colours::of(ui.ctx()).sky;
    ui.link(RichText::new(words).color(colour))
}

/// A box with a line around it.
pub fn card<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> R {
    let colours = Colours::of(ui.ctx());
    Frame::new()
        .fill(colours.card)
        .stroke(Stroke::new(1.0, colours.line))
        .corner_radius(16.0)
        .inner_margin(Margin::symmetric(18, 14))
        .show(ui, contents)
        .inner
}

/// A large box that is one button.
pub fn choice(ui: &mut Ui, name: &str, size: Vec2, contents: impl FnOnce(&mut Ui)) -> Response {
    let colours = Colours::of(ui.ctx());
    let builder = UiBuilder::new()
        .id_salt(name)
        .layout(Layout::top_down(Align::Min))
        .sense(Sense::click());
    let response = ui
        .scope_builder(builder, |ui| {
            let response = ui.response();
            let is_near = response.hovered() || response.has_focus();
            let (fill, line) = if is_near {
                (colours.chosen, Stroke::new(2.0, colours.sky))
            } else {
                (colours.card, Stroke::new(1.0, colours.line))
            };
            let margin = Margin::same(20);
            Frame::new()
                .fill(fill)
                .stroke(line)
                .corner_radius(20.0)
                .inner_margin(margin)
                .show(ui, |ui| {
                    ui.set_min_size(size - margin.sum());
                    ui.set_max_width(size.x - margin.sum().x);
                    contents(ui);
                });
        })
        .response;
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    response.on_hover_cursor(eframe::egui::CursorIcon::PointingHand)
}

/// One of a few. Returns the one that was clicked, if it is another one.
pub fn one_of<T: Copy + PartialEq>(ui: &mut Ui, now: T, all: &[(T, &str)]) -> Option<T> {
    let colours = Colours::of(ui.ctx());
    let mut clicked = None;
    Frame::new()
        .fill(colours.soft)
        .corner_radius(18.0)
        .inner_margin(3)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let mut all: Vec<_> = all.iter().collect();
                // On the right side of a line, the first one is the last.
                if ui.layout().prefer_right_to_left() {
                    all.reverse();
                }
                for (value, words) in all {
                    let is_chosen = *value == now;
                    let fill = if is_chosen {
                        colours.chosen
                    } else {
                        colours.soft
                    };
                    let colour = if is_chosen {
                        colours.text
                    } else {
                        colours.quiet
                    };
                    let button = Button::selectable(is_chosen, RichText::new(*words).color(colour))
                        .fill(fill)
                        .stroke(Stroke::NONE)
                        .corner_radius(16.0)
                        .min_size(vec2(0.0, 32.0));
                    let button = ui.add(button);
                    ring(ui, &button, 16.0);
                    if button.clicked() && !is_chosen {
                        clicked = Some(*value);
                    }
                }
            });
        });
    clicked
}

/// A choice with its name on the left.
pub fn setting<R>(ui: &mut Ui, name: &str, about: &str, value: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - 250.0).max(180.0));
            ui.spacing_mut().item_spacing.y = 1.0;
            bold(ui, name, 15.0);
            small(ui, about);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), value)
            .inner
    })
    .inner
}

/// Whether something is there.
pub fn state(ui: &mut Ui, is_good: bool, words: &str) {
    let colours = Colours::of(ui.ctx());
    let colour = if is_good { colours.good } else { colours.quiet };
    let sign = |ui: &mut Ui| {
        let (place, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        let stroke = Stroke::new(2.0, colour);
        if is_good {
            tick(ui, place, stroke);
        } else {
            ui.painter().circle_stroke(place.center(), 5.0, stroke);
        }
    };
    let words = RichText::new(words).small().color(colour);
    ui.scope(|ui| {
        // A line that nobody can click may be as low as its words.
        ui.spacing_mut().interact_size.y = 18.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui.layout().prefer_right_to_left() {
                ui.label(words);
                sign(ui);
            } else {
                sign(ui);
                ui.label(words);
            }
        });
    });
}

fn tick(ui: &Ui, place: Rect, stroke: Stroke) {
    let point = |x, y| pos2(place.left() + x, place.top() + y);
    let points = vec![point(3.0, 8.5), point(6.5, 12.0), point(13.0, 4.5)];
    ui.painter().add(Shape::line(points, stroke));
}

/// An empty line for words. With `is_hidden`, nobody can read or copy them.
pub fn field(ui: &mut Ui, id: Id, words: &mut String, hint: &str, is_hidden: bool) -> Response {
    let colours = Colours::of(ui.ctx());
    let hint = RichText::new(hint).color(colours.quiet);
    ui.add(
        TextEdit::singleline(words)
            .id(id)
            .password(is_hidden)
            .hint_text(hint)
            .desired_width(f32::INFINITY)
            .margin(Margin::symmetric(14, 9)),
    )
}
