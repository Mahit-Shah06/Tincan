use crate::can::Places;
use crate::theme::{paint, palette};
use crate::ui::compact;
use gpui::{prelude::*, *};
use std::{collections::HashMap, time::Instant};
use tincan_core::EndpointId;

const MODES: usize = 5;
const STEPS: usize = 48;
const PULSE: f32 = 0.75;

#[derive(Clone, Copy, PartialEq)]
pub enum Reach {
    Whole,
    Thrown,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Hang {
    Upright,
    Across,
}

#[derive(Clone, PartialEq)]
pub struct Bead {
    pub at: f32,
    pub mine: bool,
}

#[derive(Clone, PartialEq)]
pub struct Line {
    pub to: EndpointId,
    pub reach: Reach,
    pub beads: Vec<Bead>,
}

struct Strand {
    modes: [SpringState; MODES],
    beads: Vec<f32>,
    pulses: Vec<(Instant, bool)>,
    grown: SpringState,
    hum: f32,
}

impl Strand {
    fn new() -> Self {
        let still = SpringState { position: 0., velocity: 0. };
        Self { modes: [still; MODES], beads: Vec::new(), pulses: Vec::new(), grown: still, hum: 0. }
    }

    fn pluck(&mut self, strength: f32) {
        for (n, mode) in self.modes.iter_mut().enumerate() {
            mode.velocity += strength * (0.3 * (n + 1) as f32 * std::f32::consts::PI).sin() / (n + 1) as f32;
        }
    }

    fn step(&mut self, line: &Line, passed: f32, now: f32) -> bool {
        for (n, mode) in self.modes.iter_mut().enumerate() {
            let pitch = 9. * (n + 1) as f32;
            if self.hum > 0.01 {
                mode.velocity += (now * (17. + 7. * n as f32)).sin() * self.hum * 5200. * passed / (n + 1) as f32;
            }
            let spring = SpringConfig::new(pitch * pitch, 2.6 + n as f32 * 1.4, 1.);
            *mode = spring.step(*mode, 0., passed);
        }
        self.hum *= (-passed * 9.).exp();
        self.grown = SpringConfig::new(90., 13., 1.).step(self.grown, 1., passed);
        self.beads.resize(line.beads.len(), 0.);
        let mut late = false;
        for (shown, bead) in self.beads.iter_mut().zip(&line.beads) {
            *shown += (bead.at - *shown) * (1. - (-passed * 8.).exp());
            late |= (bead.at - *shown).abs() > 0.001;
        }
        self.pulses.retain(|(from, _)| from.elapsed().as_secs_f32() < PULSE);
        late || !self.pulses.is_empty()
            || self.hum > 0.01
            || line.reach == Reach::Thrown
            || (self.grown.position - 1.).abs() + self.grown.velocity.abs() > 0.002
            || self.modes.iter().any(|mode| mode.position.abs() > 0.15 || mode.velocity.abs() > 1.)
    }

    fn away(&self, x: f32) -> f32 {
        let waves: f32 = self
            .modes
            .iter()
            .enumerate()
            .map(|(n, mode)| mode.position * ((n + 1) as f32 * std::f32::consts::PI * x).sin())
            .sum();
        let bumps: f32 = self
            .pulses
            .iter()
            .map(|(from, mine)| {
                let along = from.elapsed().as_secs_f32() / PULSE;
                let along = if *mine { along } else { 1. - along };
                -20. * (-((x - along) / 0.045).powi(2)).exp() * (x * std::f32::consts::PI).sin().max(0.).sqrt()
            })
            .sum();
        waves + bumps
    }
}

pub struct Pulled(pub EndpointId);

impl EventEmitter<Pulled> for Cords {}

pub struct Cords {
    me: EndpointId,
    places: Places,
    hang: Hang,
    lines: Vec<Line>,
    strands: HashMap<EndpointId, Strand>,
    loose: Option<Point<Pixels>>,
    pulling: bool,
    began: Instant,
    stepped: Instant,
}

impl Cords {
    pub fn new(me: EndpointId, hang: Hang, places: Places) -> Self {
        let now = Instant::now();
        Self {
            me,
            places,
            hang,
            lines: Vec::new(),
            strands: HashMap::new(),
            loose: None,
            pulling: false,
            began: now,
            stepped: now,
        }
    }

    pub fn show(&mut self, lines: Vec<Line>, cx: &mut Context<Self>) {
        if self.lines == lines {
            return;
        }
        for line in &lines {
            let before = self.lines.iter().find(|before| before.to == line.to);
            let joined = line.reach == Reach::Whole && before.is_some_and(|before| before.reach == Reach::Thrown);
            let strand = self.strands.entry(line.to).or_insert_with(Strand::new);
            if joined {
                strand.pluck(420.);
            }
        }
        self.strands.retain(|id, _| lines.iter().any(|line| line.to == *id));
        self.lines = lines;
        cx.notify();
    }

    pub fn is_pulled(&self) -> bool {
        self.pulling
    }

    fn pull(&mut self, touch: &TouchDragEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mine = self.places.borrow().get(&self.me).copied();
        match touch.phase {
            TouchPhase::Started if mine.is_some_and(|can| can.contains(&touch.start_position)) => {
                window.prevent_default();
                self.pulling = true;
            }
            TouchPhase::Moved if self.pulling => self.loose(Some(touch.position), cx),
            TouchPhase::Ended | TouchPhase::Cancelled if self.pulling => {
                let places = self.places.borrow();
                let onto = places.iter().find(|(id, can)| **id != self.me && can.contains(&touch.position));
                let onto = onto.map(|(id, _)| *id).filter(|_| touch.phase == TouchPhase::Ended);
                drop(places);
                self.pulling = false;
                self.loose(None, cx);
                if let Some(id) = onto {
                    cx.emit(Pulled(id));
                }
            }
            _ => {}
        }
    }

    pub fn loose(&mut self, end: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if self.loose != end {
            self.loose = end;
            cx.notify();
        }
    }

    pub fn pulse(&mut self, id: EndpointId, mine: bool, cx: &mut Context<Self>) {
        if let Some(strand) = self.strands.get_mut(&id).filter(|_| !cx.reduce_motion()) {
            strand.pulses.push((Instant::now(), mine));
            strand.pluck(if mine { -90. } else { 90. });
            cx.notify();
        }
    }

    pub fn hum(&mut self, levels: &[(EndpointId, f32)], cx: &mut Context<Self>) {
        let mine = levels.iter().find(|(id, _)| *id == self.me).map_or(0., |(_, level)| *level);
        for (id, level) in levels {
            if let Some(strand) = self.strands.get_mut(id).filter(|_| level.max(mine) > 0.02) {
                strand.hum = level.max(mine);
                cx.notify();
            }
        }
    }

    fn ends(&self, to: EndpointId) -> Option<(Point<Pixels>, Point<Pixels>)> {
        let places = self.places.borrow();
        let (mine, theirs) = (places.get(&self.me)?, places.get(&to)?);
        Some(match self.hang {
            Hang::Upright => (point(mine.center().x, mine.top() + mine.size.height * 0.07), knot(theirs, 0.5, 0.97)),
            Hang::Across => (knot(mine, 0.98, 0.52), knot(theirs, 0.02, 0.52)),
        })
    }

    fn draw(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let colors = palette(cx);
        let passed = self.stepped.elapsed().as_secs_f32().min(0.05);
        let now = self.began.elapsed().as_secs_f32();
        self.stepped = Instant::now();
        let calm = cx.reduce_motion();
        let mut moving = false;
        for line in self.lines.clone() {
            let Some((from, mut to)) = self.ends(line.to) else { continue };
            let Some(strand) = self.strands.get_mut(&line.to) else { continue };
            moving |= strand.step(&line, passed, now) && !calm;
            let length = (to - from).magnitude() as f32;
            let mut slack = (length * 0.17).clamp(8., if self.hang == Hang::Across { 38. } else { 54. });
            if line.reach == Reach::Thrown {
                let reach = if calm { 0.7 } else { 0.62 + 0.24 * (now * 3.1).sin() };
                to = from + (to - from) * reach + point(px((now * 4.7).sin() * 12.), px(26.));
                slack *= 1.6;
            } else if !calm {
                to = from + (to - from) * strand.grown.position.max(0.05);
            }
            let shape: Vec<_> = (0..=STEPS)
                .map(|step| {
                    let x = step as f32 / STEPS as f32;
                    along(from, to, x, slack, if calm { 0. } else { strand.away(x) })
                })
                .collect();
            twine(&shape, 3.5, colors.thread, colors.fibre, window);
            dot(from, 5., colors.thread, window);
            dot(to, if line.reach == Reach::Whole { 5. } else { 7. }, colors.thread, window);
            let tint = paint(line.to).fill;
            for (at, bead) in strand.beads.iter().zip(&line.beads) {
                let at = if bead.mine { *at } else { 1. - *at };
                let step = (at.clamp(0., 1.) * STEPS as f32) as usize;
                let passed = if bead.mine { &shape[..=step] } else { &shape[step..] };
                stroke(passed, 7., colors.thread, window);
                dot(shape[step], 13., colors.paper, window);
                dot(shape[step], 9., if bead.mine { paint(self.me).fill } else { tint }, window);
            }
        }
        let mine = self.places.borrow().get(&self.me).copied();
        if let Some(mine) = mine.filter(|_| self.hang == Hang::Upright) {
            let from = point(mine.center().x, mine.top() + mine.size.height * 0.07);
            if let Some(end) = self.loose {
                let shape: Vec<_> =
                    (0..=STEPS).map(|step| along(from, end, step as f32 / STEPS as f32, 34., 0.)).collect();
                twine(&shape, 3.5, colors.thread, colors.fibre, window);
                dot(from, 5., colors.thread, window);
                dot(end, 9., colors.thread, window);
            } else {
                let far = if compact(window) { 26. } else { 74. };
                let shape: Vec<_> = (0..=STEPS)
                    .map(|step| {
                        let x = step as f32 / STEPS as f32;
                        let rise = -30. * (x * 2.6).sin() + 78. * x.powi(3);
                        from + point(px(far * x), px(rise))
                    })
                    .collect();
                twine(&shape, 3.5, colors.thread, colors.fibre, window);
                dot(from, 5., colors.thread, window);
                dot(shape[STEPS], 7., colors.thread, window);
            }
        }
        moving
    }
}

fn knot(can: &Bounds<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    can.origin + point(can.size.width * x, can.size.height * y)
}

fn along(from: Point<Pixels>, to: Point<Pixels>, x: f32, slack: f32, away: f32) -> Point<Pixels> {
    let span = to - from;
    let length = (span.magnitude() as f32).max(1.);
    let normal = point(span.y * (-1. / length), span.x * (1. / length));
    from + span * x + normal * away + point(px(0.), px(slack * 4. * x * (1. - x)))
}

fn trace(points: &[Point<Pixels>], mut path: PathBuilder) -> Option<Path> {
    let (first, last) = (points.first()?, points.last()?);
    if points.len() < 2 {
        return None;
    }
    path.move_to(*first);
    for pair in points.windows(2) {
        path.curve_to((pair[0] + pair[1]) * 0.5, pair[0]);
    }
    path.line_to(*last);
    path.build().ok()
}

fn stroke(points: &[Point<Pixels>], thick: f32, color: Hsla, window: &mut Window) {
    if let Some(path) = trace(points, PathBuilder::stroke(px(thick))) {
        window.paint_path(path, color);
    }
}

fn twine(points: &[Point<Pixels>], thick: f32, color: Hsla, fibre: Hsla, window: &mut Window) {
    stroke(points, thick, color, window);
    if let Some(path) = trace(points, PathBuilder::stroke(px(thick * 0.36)).dash_array(&[px(3.), px(4.)])) {
        window.paint_path(path, fibre);
    }
}

fn dot(at: Point<Pixels>, radius: f32, color: Hsla, window: &mut Window) {
    let bounds = Bounds::centered_at(at, size(px(radius * 2.), px(radius * 2.)));
    window.paint_quad(fill(bounds, color).corner_radii(px(radius)));
}

impl Render for Cords {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let cords = cx.entity();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, cx| {
                if cords.read(cx).hang == Hang::Upright {
                    let cords = cords.clone();
                    window.on_mouse_event(move |touch: &TouchDragEvent, phase, window, cx| {
                        let free = cords.read(cx).pulling || hitbox.is_hovered(window);
                        if phase == DispatchPhase::Bubble && free {
                            cords.update(cx, |cords, cx| cords.pull(touch, window, cx));
                        }
                    });
                }
                if cords.update(cx, |cords, cx| cords.draw(window, cx)) {
                    window.request_animation_frame();
                }
            },
        )
        .size_full()
    }
}
