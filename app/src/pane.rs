use crate::app::Root;
use gpui::{prelude::*, *};

#[derive(Clone, Copy)]
pub enum Part {
    Side,
    Lines,
    Pictures,
    Own,
}

pub struct Pane {
    root: WeakEntity<Root>,
    part: Part,
    _following: Subscription,
}

impl Pane {
    pub fn new(part: Part, cx: &mut Context<Root>) -> Entity<Self> {
        let root = cx.entity();
        cx.new(|cx| Self {
            root: root.downgrade(),
            part,
            _following: cx.observe(&root, |_, _, cx: &mut Context<Self>| cx.notify()),
        })
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let part = self.part;
        let within = self.root.update(cx, |root, cx| match part {
            Part::Side => root.list_pane(window, cx).into_any_element(),
            Part::Lines => root.lines(window, cx),
            Part::Pictures => root.pictures(window, cx).into_any_element(),
            Part::Own => root.own_picture(window, cx).into_any_element(),
        });
        div().size_full().flex().children(within.ok())
    }
}

pub fn kept(pane: &Entity<Pane>, window: &Window) -> AnyElement {
    match window.is_a11y_active() {
        true => div().size_full().child(pane.clone()).into_any_element(),
        false => pane.clone().cached(StyleRefinement::default().size_full()).into_any_element(),
    }
}
