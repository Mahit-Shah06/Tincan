use crate::app::Root;
use crate::ui::*;
use anyhow::Result;
use futures::{
    StreamExt,
    channel::mpsc::{UnboundedSender, unbounded},
};
use gpui::{prelude::*, *};
use std::collections::HashMap;
use tincan_core::{Command, Play};
use zbus::{Connection, ObjectPath, OwnedVariant, Variant, connection, fdo, interface, proxy};

const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/Menu";
const SIDES: [u32; 2] = [24, 48];
const OPEN: i32 = 1;
const QUIT: i32 = 2;
const ROWS: [(i32, &str); 2] = [(OPEN, "Open Tincan"), (QUIT, "Quit")];

enum News {
    Perched(bool),
    Open,
    Quit,
}

type Told = UnboundedSender<News>;
type Picture = (i32, i32, Vec<u8>);
type Looks = HashMap<String, OwnedVariant>;

type Branch = (i32, Looks, Vec<OwnedVariant>);

struct Item {
    told: Told,
    pictures: Vec<Picture>,
}

struct Menu(Told);

#[proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_service = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
trait Watcher {
    fn register_status_notifier_item(&self, service: &str) -> zbus::Result<()>;
}

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    fn activate(&self, _x: i32, _y: i32) {
        self.told.unbounded_send(News::Open).ok();
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.told.unbounded_send(News::Open).ok();
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property)]
    fn category(&self) -> &str {
        "Communications"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "tincan"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Tincan"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Picture> {
        self.pictures.clone()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU)
    }
}

#[interface(name = "com.canonical.dbusmenu")]
impl Menu {
    fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> fdo::Result<(u32, Branch)> {
        let rows = ROWS.iter().filter(|_| parent == 0);
        let rows = rows.map(|(id, _)| OwnedVariant::try_from(Variant::from((*id, looks(*id)?, Vec::<Variant>::new()))));
        let rows = rows.collect::<zbus::Result<_>>()?;
        Ok((1, (parent, looks(parent)?, rows)))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> fdo::Result<Vec<(i32, Looks)>> {
        let known = ROWS.iter().map(|(id, _)| *id).filter(|id| ids.is_empty() || ids.contains(id));
        Ok(known.map(|id| Ok((id, looks(id)?))).collect::<zbus::Result<_>>()?)
    }

    fn get_property(&self, id: i32, name: &str) -> fdo::Result<OwnedVariant> {
        looks(id)?.remove(name).ok_or_else(|| fdo::Error::InvalidArgs(name.into()))
    }

    fn event(&self, id: i32, kind: &str, _data: Variant<'_>, _at: u32) {
        let news = match id {
            OPEN => News::Open,
            QUIT => News::Quit,
            _ => return,
        };
        if kind == "clicked" {
            self.0.unbounded_send(news).ok();
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, kind, data, at) in events {
            self.event(id, &kind, data.into(), at);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        Default::default()
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

fn looks(id: i32) -> zbus::Result<Looks> {
    let (name, says) = match ROWS.iter().find(|(row, _)| *row == id) {
        Some((_, label)) => ("label", *label),
        None => ("children-display", "submenu"),
    };
    Ok(HashMap::from([(name.into(), Variant::from(says).try_into()?)]))
}

fn pictures() -> Result<Vec<Picture>> {
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png"))?;
    let drawn = SIDES.map(|side| {
        let mut icon = icon.resize_exact(side, side, image::imageops::FilterType::Triangle).into_rgba8();
        icon.pixels_mut().for_each(|pixel| pixel.0.rotate_right(1));
        (side as i32, side as i32, icon.into_raw())
    });
    Ok(drawn.into())
}

async fn perch(told: Told) -> Result<()> {
    let item = Item { told: told.clone(), pictures: pictures()? };
    let bus: Connection =
        connection::Builder::session().serve_at(ITEM, item).serve_at(MENU, Menu(told.clone())).build().await?;
    let watcher = WatcherProxy::new(&bus).await?;
    let mut hosts = watcher.inner().receive_owner_changed().await?;
    let name = bus.unique_name().map(|name| name.to_string()).unwrap_or_default();
    let mut perched = watcher.register_status_notifier_item(&name).await.is_ok();
    loop {
        if told.unbounded_send(News::Perched(perched)).is_err() {
            return Ok(());
        }
        let Some(host) = hosts.next().await else { return Ok(()) };
        perched = host.is_some() && watcher.register_status_notifier_item(&name).await.is_ok();
    }
}

impl Root {
    pub fn settle(&self, cx: &mut Context<Self>) {
        let (told, mut hears) = unbounded();
        cx.background_spawn(async move {
            if let Err(error) = perch(told).await {
                log::warn!("no icon by the clock: {error:#}");
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            while let Some(news) = hears.next().await {
                let heard = this.update(cx, |root, cx| match news {
                    News::Perched(perched) => root.perched(perched, cx),
                    News::Open => root.show(cx),
                    News::Quit => cx.quit(),
                });
                if heard.is_err() {
                    return;
                }
            }
            this.update(cx, |root, cx| root.perched(false, cx)).ok();
        })
        .detach();
        let root = cx.entity();
        cx.on_window_closed(move |cx, _| {
            if cx.windows().is_empty() && !root.update(cx, |root, cx| root.closed(cx)) {
                cx.quit();
            }
        })
        .detach();
        let root = cx.weak_entity();
        cx.on_system_notification_response(move |_, cx| drop(root.update(cx, |root, cx| root.show(cx))));
    }

    fn perched(&mut self, perched: bool, cx: &mut Context<Self>) {
        self.perched = perched;
        if perched && self.waits {
            self.shut(cx);
        } else if !perched && self.shown.is_none() {
            self.show(cx);
        }
        cx.notify();
    }

    fn shut(&mut self, cx: &mut Context<Self>) {
        if let Some(shown) = self.shown {
            cx.defer(move |cx| drop(shown.update(cx, |_, window, _| window.remove_window())));
        }
    }

    pub fn show(&mut self, cx: &mut Context<Self>) {
        self.waits = false;
        let root = cx.entity();
        match self.shown {
            Some(shown) => cx.defer(move |cx| drop(shown.update(cx, |_, window, _| window.activate_window()))),
            None if self.opening => {}
            None => {
                self.opening = true;
                cx.defer(move |cx| crate::open_again(root, cx));
            }
        }
    }

    fn closed(&mut self, cx: &mut Context<Self>) -> bool {
        (self.shown, self.awake) = (None, false);
        let waits = std::mem::take(&mut self.waits);
        if !self.perched || self.people.saved.play.closes && !waits {
            return false;
        }
        self.look_away(cx);
        self.drop_tray(cx);
        self.close_sheet(cx);
        (self.filling, self.own_fills) = (false, false);
        self.pops.clear();
        self.preview_own();
        if !waits && !self.people.saved.play.told {
            self.change_play(|play| play.told = true);
            self.tell_it_stays(cx);
        }
        true
    }

    fn change_play(&mut self, change: impl FnOnce(&mut Play)) {
        change(&mut self.people.saved.play);
        self.handle.tell(Command::Play(self.people.saved.play.clone()));
    }

    pub fn stays(&self, cx: &mut Context<Self>) -> Option<Div> {
        let stays = !self.people.saved.play.closes;
        let stay = switch("stays", "Keep running when closed", stays, cx).on_click(cx.listener(|root, _, _, cx| {
            root.change_play(|play| play.closes = !play.closes);
            cx.notify();
        }));
        let says = "Friends still reach you. The icon by the clock opens it.";
        self.perched.then(|| row(about("Keep running when closed", says, cx), stay))
    }
}
