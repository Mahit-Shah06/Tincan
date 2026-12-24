use crate::theme::{Paint, Tin, paint, palette, tin};
use gpui::{prelude::*, *};
use std::{cell::RefCell, collections::HashMap, rc::Rc};
use tincan_core::EndpointId;

const WIDE: f32 = 0.74;
const TILT: f32 = 0.13;

pub type Places = Rc<RefCell<HashMap<EndpointId, Bounds<Pixels>>>>;

pub fn width(height: f32) -> f32 {
    height * WIDE
}

pub fn can(id: EndpointId, name: &str, height: f32, cx: &App) -> Div {
    let (paint, tin) = (paint(id), tin(palette(cx)));
    let initial: SharedString = name.trim().chars().next().unwrap_or('?').to_uppercase().collect::<String>().into();
    let pattern = id.as_bytes()[1] % 5;
    div()
        .relative()
        .flex_none()
        .w(px(width(height)))
        .h(px(height))
        .child(canvas(|_, _, _| (), move |bounds, _, window, _| draw(bounds, paint, tin, pattern, window)).size_full())
        .child(
            div()
                .absolute()
                .inset_0()
                .top(px(height * 0.09))
                .flex()
                .items_center()
                .justify_center()
                .font_family("Gabarito")
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_size(px(height * 0.36))
                .line_height(px(height * 0.36))
                .text_color(paint.ink)
                .child(initial),
        )
}

pub fn placed(can: Div, id: EndpointId, places: &Places) -> Div {
    let places = places.clone();
    let note = move |bounds, _: &mut Window, _: &mut App| {
        places.borrow_mut().insert(id, bounds);
    };
    can.child(canvas(note, |_, _, _, _| ()).absolute().inset_0())
}

struct Round {
    bounds: Bounds<Pixels>,
}

impl Round {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let across = x * 2. - 1.;
        let bow = (1. - across * across).max(0.).sqrt() * self.bow();
        let Bounds { origin, size } = self.bounds;
        point(origin.x + size.width * x, origin.y + px(self.bow()) + (size.height - px(self.bow() * 2.)) * y + px(bow))
    }

    fn bow(&self) -> f32 {
        f32::from(self.bounds.size.width) * TILT
    }

    fn patch(&self, across: (f32, f32), down: impl Fn(f32) -> (f32, f32)) -> Option<Path> {
        const STEPS: usize = 24;
        let x = |step: usize| across.0 + (across.1 - across.0) * step as f32 / STEPS as f32;
        let top = (0..=STEPS).map(|step| self.at(x(step), down(x(step)).0));
        let bottom = (0..=STEPS).rev().map(|step| self.at(x(step), down(x(step)).1));
        let outline: Vec<_> = top.chain(bottom).collect();
        let mut path = PathBuilder::fill();
        path.add_polygon(&outline, true);
        path.build().ok()
    }

    fn lid(&self, inset: f32) -> Option<Path> {
        let Bounds { origin, size } = self.bounds;
        let radii = point(size.width / 2. - px(inset), px(self.bow() - inset * TILT * 3.));
        let left = point(origin.x + px(inset), origin.y + px(self.bow()));
        let right = point(origin.x + size.width - px(inset), left.y);
        let mut path = PathBuilder::fill();
        path.move_to(left);
        path.arc_to(radii, px(0.), false, true, right);
        path.arc_to(radii, px(0.), false, true, left);
        path.close();
        path.build().ok()
    }
}

fn draw(bounds: Bounds<Pixels>, paint: Paint, tin: Tin, pattern: u8, window: &mut Window) {
    let round = Round { bounds };
    let mut fill = |path: Option<Path>, color: Background| {
        if let Some(path) = path {
            window.paint_path(path, color);
        }
    };
    let even = |from: f32, to: f32| move |_: f32| (from, to);
    fill(round.patch((0., 1.), even(0., 1.)), tin.body.into());
    fill(round.patch((0., 1.), even(0.13, 0.9)), paint.fill.into());
    match pattern {
        0 => fill(round.patch((0., 1.), even(0.76, 0.84)), paint.trim.into()),
        1 => {
            fill(round.patch((0., 1.), even(0.17, 0.21)), paint.trim.into());
            fill(round.patch((0., 1.), even(0.82, 0.86)), paint.trim.into());
        }
        2 => {
            for stripe in 0..6 {
                let from = stripe as f32 / 6. + 0.04;
                fill(round.patch((from, from + 0.08), even(0.74, 0.9)), paint.trim.into());
            }
        }
        3 => {
            let zigzag = |x: f32| {
                let tooth = ((x * 6.).fract() - 0.5).abs() * 0.14;
                (0.74 + tooth, 0.8 + tooth)
            };
            fill(round.patch((0., 1.), zigzag), paint.trim.into());
        }
        _ => fill(round.patch((0., 1.), |x| (0.72 + 0.12 * (x * std::f32::consts::PI).sin(), 0.9)), paint.trim.into()),
    }
    let shade = |strength| black().opacity(strength);
    let whole = || round.patch((0., 1.), even(0., 1.));
    fill(whole(), linear_gradient(90., linear_color_stop(shade(0.34), 0.), linear_color_stop(shade(0.), 0.3)));
    fill(whole(), linear_gradient(90., linear_color_stop(shade(0.), 0.55), linear_color_stop(shade(0.42), 1.)));
    fill(round.patch((0.2, 0.29), even(0.04, 0.97)), white().opacity(0.2).into());
    let ring = (f32::from(bounds.size.width) * 0.07).max(1.);
    fill(round.lid(0.), tin.rim.into());
    fill(round.lid(ring), tin.inside.into());
}
