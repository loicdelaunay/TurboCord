//! The three contracts of video fit together: `turbocord-video` on both sides, and in between what
//! `client::voice` carries. The network is a list here: `core::video` is to do the same with the
//! real one.

use parking_lot::Mutex;
use std::{collections::VecDeque, sync::Arc};
use turbocord_core::{
    Snowflake,
    client::voice::{MAX_LAYERS, MAX_PICTURE, Picture, Receive, SoundFrame, VideoFormat, VideoFrame},
    video::{
        self, Backend, Controls, Encoded, Event, Format, Host, Image, Received, Settings, Viewer, ViewerEvent,
        Watching,
        synthetic::{Synthetic, number},
    },
};

const _: () = assert!(MAX_LAYERS == video::MAX_LAYERS && MAX_PICTURE == video::MAX_ENCODED);

/// What left, as `Sender::video` and `VoiceHandle::publish` are given it.
#[derive(Default)]
struct Network {
    published: Vec<VideoFormat>,
    pictures: VecDeque<(u8, u32, bool, Vec<u8>)>,
}

impl Network {
    fn send(&mut self, layer: u8, picture: Picture<'_>) {
        self.pictures.push_back((layer, picture.timestamp, picture.keyframe, picture.data.to_vec()));
    }
}

struct Ours(Arc<Mutex<Network>>);

impl Host for Ours {
    fn encoded(&mut self, picture: Encoded<'_>) {
        let Encoded { layer, timestamp, keyframe, data } = picture;
        self.0.lock().send(layer, Picture { timestamp, keyframe, data });
    }

    fn event(&mut self, event: Event) {
        self.0.lock().published = match event {
            Event::Formats(formats) => formats
                .into_iter()
                .map(|Format { width, height, framerate, bitrate }| VideoFormat { width, height, framerate, bitrate })
                .collect(),
            Event::Stopped(_) => Vec::new(),
        };
    }
}

struct Theirs(Box<dyn Watching>);

impl Receive for Theirs {
    fn sound(&self, _: SoundFrame<'_>) {}

    fn video(&self, frame: VideoFrame<'_>) {
        let VideoFrame { user: _, timestamp, keyframe, data } = frame;
        self.0.push(Received { timestamp, keyframe, data });
    }
}

#[derive(Clone, Default)]
struct Pane(Arc<Mutex<(Vec<u32>, usize)>>);

impl Viewer for Pane {
    fn image(&mut self, image: Image) {
        self.0.lock().0.extend(number(&image));
    }

    fn event(&mut self, event: ViewerEvent) {
        assert_eq!(event, ViewerEvent::KeyframeWanted);
        self.0.lock().1 += 1;
    }
}

#[test]
fn a_picture_goes_from_a_screen_to_a_pane() {
    let (computer, hand) = Synthetic::new();
    let (network, pane) = (Arc::<Mutex<Network>>::default(), Pane::default());
    let screen = computer.offers().unwrap().screens[0].source.clone();
    let host = Box::new(Ours(network.clone()));
    let sharing = computer.record(screen, Settings::default(), Controls::default(), host).unwrap();
    let theirs = Theirs(computer.watch(Box::new(pane.clone())).unwrap());
    theirs.0.show(Some((320, 180)));
    let carry = |lost: bool| {
        hand.draw();
        let (layer, timestamp, keyframe, data) = network.lock().pictures.pop_front().unwrap();
        assert_eq!(layer, 0);
        if !lost {
            theirs.video(VideoFrame { user: Snowflake(1), timestamp, keyframe, data: &data });
        }
    };
    [false, false, true, false].into_iter().for_each(carry);
    assert_eq!(pane.0.lock().0, [1, 2], "nothing is shown after a hole");
    sharing.ask_keyframe(0);
    carry(false);
    assert_eq!(*pane.0.lock(), (vec![1, 2, 5], 2));
    let format = network.lock().published[0];
    assert_eq!((format.width, format.height, format.framerate), (1280, 720, 30));
}
