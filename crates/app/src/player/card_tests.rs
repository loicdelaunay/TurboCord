// Not the one of GPUI, which its own attribute would find.
use super::*;
use crate::{
    player::{Can, Playing},
    testing,
};
use core::prelude::v1::test;
use parking_lot::Mutex;
use std::{path::Path, sync::Arc};

type Orders = Arc<Mutex<Vec<(String, Order)>>>;

/// Remembers what it is asked, and when nobody wants it any more.
struct Recorder(Orders);

impl System for Recorder {
    fn order(&self, player: &str, order: Order) {
        self.0.lock().push((player.to_owned(), order));
    }
}

fn playing(id: &str) -> Playing {
    Playing {
        id: id.into(),
        player: id.to_uppercase(),
        title: "Title".into(),
        artist: "Artist".into(),
        cover: None,
        paused: false,
        can: Can { previous: true, toggle: true, next: true, seek: true },
        line: Line::new(100.0, 10.0, Some(1.0), Instant::now()),
        volume: Some(0.5),
    }
}

/// The card, in a window, with players that are not there.
fn card(cx: &mut TestAppContext) -> (Entity<PlayerCard>, Orders, &mut VisualTestContext) {
    let cx = testing::window(cx);
    let orders = Orders::default();
    let card = cx.update(|window, cx| cx.new(|cx| PlayerCard::new(window, cx)));
    card.update(cx, |card, _| {
        assert!(card.system.is_none(), "off unless the user wants it");
        card.system = Some(Box::new(Recorder(orders.clone())));
    });
    (card, orders, cx)
}

#[gpui_kit::test]
fn orders_go_to_the_player_shown(cx: &mut TestAppContext) {
    let (card, orders, cx) = card(cx);
    card.update(cx, |card, cx| {
        card.order(Order::Next, cx);
        assert!(orders.lock().is_empty(), "nothing plays");
        card.told(vec![playing("a"), playing("b")], cx);
        card.order(Order::Next, cx);
        card.choose("b".into(), cx);
        card.order(Order::Toggle, cx);
        card.told(vec![playing("a")], cx);
        card.order(Order::Previous, cx);
    });
    let expected = [("a", Order::Next), ("b", Order::Toggle), ("a", Order::Previous)];
    assert_eq!(*orders.lock(), expected.map(|(id, order)| (id.to_owned(), order)));
}

#[gpui_kit::test]
fn what_the_user_moves_does_not_jump_back(cx: &mut TestAppContext) {
    let (card, _, cx) = card(cx);
    card.update(cx, |card, cx| {
        card.told(vec![playing("a")], cx);
        card.order(Order::Volume(0.8), cx);
        card.order(Order::Seek(Duration::from_secs(70)), cx);
        let shown = card.players.current().unwrap();
        assert_eq!((shown.volume, shown.line.unwrap().at), (Some(0.8), Duration::from_secs(70)));
        // Read before it obeyed.
        card.told(vec![playing("a")], cx);
        assert_eq!(card.players.current().unwrap().volume, Some(0.8));
        card.volume_set = Instant::now().checked_sub(HOLD);
        card.told(vec![playing("a")], cx);
        assert_eq!(card.players.current().unwrap().volume, Some(0.5), "it did not obey");
    });
}

#[gpui_kit::test]
fn the_line_only_moves_while_it_is_seen(cx: &mut TestAppContext) {
    let (card, _, cx) = card(cx);
    let beats = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| card.update(cx, |card, cx| _ = card.render(window, cx)));
        card.read_with(cx, |card, _| card.beat.is_some())
    };
    let tell = |playing: Playing, cx: &mut VisualTestContext| card.update(cx, |card, cx| card.told(vec![playing], cx));
    assert!(!beats(cx), "nothing plays");
    tell(playing("a"), cx);
    card.update(cx, |card, _| card.visible = true);
    assert!(beats(cx));
    card.update(cx, |card, cx| card.fold(true, cx));
    assert!(!beats(cx), "folded");
    card.update(cx, |card, cx| card.fold(false, cx));
    assert!(beats(cx));
    tell(Playing { line: Line::new(100.0, 10.0, None, Instant::now()), paused: true, ..playing("a") }, cx);
    assert!(!beats(cx), "paused");
    tell(playing("a"), cx);
    card.update(cx, |card, _| (card.visible, card.beat) = (false, None));
    assert!(!beats(cx), "hidden");
}

#[gpui_kit::test]
fn nothing_is_left_once_it_is_off(cx: &mut TestAppContext) {
    let (card, orders, cx) = card(cx);
    card.update(cx, |card, cx| {
        card.told(vec![playing("a")], cx);
        assert_eq!(Arc::strong_count(&orders), 2);
        // The setting is off, as it is by default.
        card.listen(cx);
        assert_eq!(Arc::strong_count(&orders), 1, "still listening");
        assert!(card.players.current().is_none());
        card.system = Some(Box::new(Recorder(orders.clone())));
    });
    // The window closes.
    drop(card);
    cx.update(|_, _| ());
    assert_eq!(Arc::strong_count(&orders), 1, "still listening");
}

#[test]
fn times_read_like_on_a_player() {
    let mark = |s| mark(Duration::from_secs(s));
    assert_eq!([mark(0), mark(187), mark(3729)], ["0:00", "3:07", "1:02:09"]);
}

#[test]
fn a_cover_never_leads_to_a_server_of_the_user() {
    let servers = ["https://home.example/api/", "http://192.168.1.4:3180/"].map(|s| url::Url::parse(s).unwrap());
    let is_ours = |cover: Source| is_among(&cover, servers.iter());
    assert!(is_ours("https://home.example:8443/a.png".into()));
    assert!(is_ours("https://192.168.1.4/a.png".into()));
    assert!(!is_ours("https://covers.example/a.png".into()));
    assert!(!is_ours(Arc::<Path>::from(Path::new("/tmp/a.png")).into()));
}
