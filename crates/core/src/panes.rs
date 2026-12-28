//! How panes share the window: side by side, above one another, nested.
//!
//! Only their places. What each pane holds is in [`crate::Tabs`], and how large a
//! pane must be is the business of the interface.

/// Panes at once. Each one loads and draws a conversation.
pub const MAX_PANES: usize = 6;
/// What a divider leaves to each side, whatever the interface asks.
const MIN_SHARE: f32 = 0.02;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct PaneId(pub u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    /// Side by side.
    Row,
    /// Above one another.
    Column,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub const fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Row,
            Self::Top | Self::Bottom => Axis::Column,
        }
    }

    /// Whether what goes there comes after what is there.
    pub const fn is_after(self) -> bool {
        matches!(self, Self::Right | Self::Bottom)
    }
}

/// A pane, or several that share its place.
#[derive(Clone, PartialEq, Debug)]
pub enum Layout {
    Pane(PaneId),
    Split(Split),
}

/// Always at least two parts, none of which is split along the same axis: a
/// divider then only moves what is on both of its sides.
#[derive(Clone, PartialEq, Debug)]
pub struct Split {
    pub axis: Axis,
    pub parts: Vec<Part>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Part {
    /// Of the room of the split. Those of a split add up to 1.
    pub share: f32,
    pub place: Layout,
}

/// Where something is, in parts of the whole.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Area {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Layout {
    /// From left to right, and from top to bottom.
    pub fn panes(&self) -> Vec<PaneId> {
        match self {
            Self::Pane(id) => vec![*id],
            Self::Split(split) => split.parts.iter().flat_map(|p| p.place.panes()).collect(),
        }
    }

    /// The room needed for each pane to have at least `pane`, with `gap` between them.
    pub fn min_size(&self, pane: (f32, f32), gap: f32) -> (f32, f32) {
        let Self::Split(split) = self else { return pane };
        let gaps = gap * (split.parts.len() - 1) as f32;
        let sizes = split.parts.iter().map(|p| p.place.min_size(pane, gap));
        match split.axis {
            Axis::Row => {
                let (width, height) = sizes.fold((gaps, 0.0), |(w, h), (pw, ph)| (w + pw, f32::max(h, ph)));
                (width, height)
            }
            Axis::Column => {
                let (width, height) = sizes.fold((0.0, gaps), |(w, h), (pw, ph)| (f32::max(w, pw), h + ph));
                (width, height)
            }
        }
    }

    /// The width of each pane in `room`: its share, or its minimum when that is more,
    /// as in [`Self::min_size`].
    pub fn widths(&self, room: f32, pane: (f32, f32), gap: f32) -> Vec<(PaneId, f32)> {
        let split = match self {
            Self::Pane(id) => return vec![(*id, room)],
            Self::Split(split) => split,
        };
        if split.axis == Axis::Column {
            return split.parts.iter().flat_map(|p| p.place.widths(room, pane, gap)).collect();
        }
        let least: Vec<_> = split.parts.iter().map(|p| p.place.min_size(pane, gap).0).collect();
        let mut held = vec![false; least.len()];
        let mut left = room - gap * (least.len() - 1) as f32;
        let mut shares: f32 = split.parts.iter().map(|p| p.share).sum();
        // Those held at their minimum leave less to the others, which may then reach theirs.
        while let Some(index) =
            (0..least.len()).find(|i| !held[*i] && left * split.parts[*i].share < least[*i] * shares)
        {
            held[index] = true;
            left -= least[index];
            shares -= split.parts[index].share;
        }
        let width = |i: usize| if held[i] { least[i] } else { left * split.parts[i].share / shares };
        let parts = split.parts.iter().enumerate();
        parts.flat_map(|(i, p)| p.place.widths(width(i), pane, gap)).collect()
    }

    fn places(&self) -> Vec<(PaneId, Area)> {
        let mut found = Vec::new();
        self.areas(Area { left: 0.0, top: 0.0, right: 1.0, bottom: 1.0 }, &mut found);
        found
    }

    /// Gives half of the room of `target` to `new`, on that side of it.
    pub(crate) fn insert(&mut self, target: PaneId, side: Side, new: PaneId) {
        self.put(target, side, new);
        self.tidy();
    }

    fn put(&mut self, target: PaneId, side: Side, new: PaneId) {
        match self {
            Self::Pane(id) if *id == target => {
                let half = |id| Part { share: 0.5, place: Self::Pane(id) };
                let parts = if side.is_after() { vec![half(target), half(new)] } else { vec![half(new), half(target)] };
                *self = Self::Split(Split { axis: side.axis(), parts });
            }
            Self::Pane(_) => {}
            Self::Split(split) => split.parts.iter_mut().for_each(|p| p.place.put(target, side, new)),
        }
    }

    /// Takes a pane away; the one next to it takes its room, and is returned. The
    /// last pane stays.
    pub(crate) fn remove(&mut self, pane: PaneId) -> Option<PaneId> {
        let heir = self.take(pane);
        self.tidy();
        heir
    }

    fn take(&mut self, pane: PaneId) -> Option<PaneId> {
        let Self::Split(split) = self else { return None };
        let Some(index) = split.parts.iter().position(|p| p.place == Self::Pane(pane)) else {
            return split.parts.iter_mut().find_map(|p| p.place.take(pane));
        };
        let gone = split.parts.remove(index);
        let before = index.checked_sub(1);
        let heir = split.parts.get_mut(before.unwrap_or(0))?;
        heir.share += gone.share;
        let panes = heir.place.panes();
        if before.is_some() { panes.last() } else { panes.first() }.copied()
    }

    /// Restores what is promised about splits.
    pub(crate) fn tidy(&mut self) {
        let Self::Split(split) = self else { return };
        let axis = split.axis;
        let mut parts = Vec::with_capacity(split.parts.len());
        for mut part in std::mem::take(&mut split.parts) {
            part.place.tidy();
            part.share = if part.share.is_finite() { part.share.clamp(MIN_SHARE, 1.0) } else { MIN_SHARE };
            match part.place {
                Self::Split(inner) if inner.axis == axis => {
                    parts.extend(inner.parts.into_iter().map(|p| Part { share: p.share * part.share, ..p }));
                }
                Self::Split(inner) if inner.parts.is_empty() => {}
                place => parts.push(Part { place, ..part }),
            }
        }
        let total: f32 = parts.iter().map(|p| p.share).sum();
        parts.iter_mut().for_each(|p| p.share /= total);
        split.parts = parts;
        if split.parts.len() == 1
            && let Some(only) = split.parts.pop()
        {
            *self = only.place;
        }
    }

    fn split_mut(&mut self, path: &[usize]) -> Option<&mut Split> {
        let Self::Split(split) = self else { return None };
        match path {
            [] => Some(split),
            [first, rest @ ..] => split.parts.get_mut(*first)?.place.split_mut(rest),
        }
    }

    /// Shares the room of a split otherwise, from sizes in any unit. `path` leads
    /// to it from the top, by the index of each part.
    pub(crate) fn resize(&mut self, path: &[usize], sizes: &[f32]) {
        // It may have changed since the divider was taken.
        let Some(split) = self.split_mut(path).filter(|s| s.parts.len() == sizes.len()) else { return };
        let total: f32 = sizes.iter().sum();
        if !(total.is_finite() && total > 0.0) || sizes.iter().any(|s| *s < 0.0) {
            return;
        }
        split.parts.iter_mut().zip(sizes).for_each(|(part, size)| part.share = size / total);
        self.tidy();
    }

    /// Makes both sides of a divider as large as each other, `index` being the
    /// part before it.
    pub(crate) fn equalize(&mut self, path: &[usize], index: usize) {
        if let Some([a, b]) = self.split_mut(path).and_then(|s| s.parts.get_mut(index..index + 2)) {
            let half = (a.share + b.share) / 2.0;
            (a.share, b.share) = (half, half);
        }
    }

    fn areas(&self, area: Area, found: &mut Vec<(PaneId, Area)>) {
        let split = match self {
            Self::Pane(id) => return found.push((*id, area)),
            Self::Split(split) => split,
        };
        let mut start = 0.0;
        for part in &split.parts {
            let end = start + part.share;
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let area = match split.axis {
                Axis::Row => Area { left: area.left + width * start, right: area.left + width * end, ..area },
                Axis::Column => Area { top: area.top + height * start, bottom: area.top + height * end, ..area },
            };
            part.place.areas(area, found);
            start = end;
        }
    }

    /// The pane on that side of another: the nearest one, then the one that faces
    /// it the most.
    pub fn neighbour(&self, pane: PaneId, side: Side) -> Option<PaneId> {
        const CLOSE: f32 = 1e-3;
        let areas = self.places();
        let from = areas.iter().find(|(id, _)| *id == pane)?.1;
        let mut best: Option<(f32, f32, PaneId)> = None;
        for (id, area) in areas.into_iter().filter(|(id, _)| *id != pane) {
            let far = match side {
                Side::Left => from.left - area.right,
                Side::Right => area.left - from.right,
                Side::Top => from.top - area.bottom,
                Side::Bottom => area.top - from.bottom,
            };
            let facing = match side.axis() {
                Axis::Row => from.bottom.min(area.bottom) - from.top.max(area.top),
                Axis::Column => from.right.min(area.right) - from.left.max(area.left),
            };
            let better = best.is_none_or(|(d, f, _)| far < d - CLOSE || far < d + CLOSE && facing > f + CLOSE);
            if far > -CLOSE && facing > CLOSE && better {
                best = Some((far, facing, id));
            }
        }
        best.map(|(.., id)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: PaneId = PaneId(1);
    const B: PaneId = PaneId(2);
    const C: PaneId = PaneId(3);
    const D: PaneId = PaneId(4);

    /// `A 50 | (B 50 / C 50) 50`
    fn draw(layout: &Layout) -> String {
        let Layout::Split(split) = layout else { return name(layout) };
        let sign = if split.axis == Axis::Row { " | " } else { " / " };
        let parts = split.parts.iter().map(|p| format!("{} {:.0}", name(&p.place), p.share * 100.0));
        parts.collect::<Vec<_>>().join(sign)
    }

    fn name(layout: &Layout) -> String {
        match layout {
            Layout::Pane(id) => ["A", "B", "C", "D"][id.0 as usize - 1].to_owned(),
            split => format!("({})", draw(split)),
        }
    }

    fn three() -> Layout {
        let mut layout = Layout::Pane(A);
        layout.insert(A, Side::Right, B);
        layout.insert(B, Side::Bottom, C);
        layout
    }

    #[test]
    fn a_pane_gives_half_of_its_room() {
        assert_eq!(draw(&three()), "A 50 | (B 50 / C 50) 50");
        let mut layout = three();
        layout.insert(A, Side::Left, D);
        assert_eq!(draw(&layout), "D 25 | A 25 | (B 50 / C 50) 50", "side by side, they are not nested");
        let mut layout = three();
        layout.insert(C, Side::Top, D);
        assert_eq!(draw(&layout), "A 50 | (B 50 / D 25 / C 25) 50");
        assert_eq!(layout.panes(), [A, B, D, C]);
        layout.insert(PaneId(9), Side::Left, PaneId(8));
        assert_eq!(layout.panes().len(), 4, "next to a pane that is gone");
    }

    #[test]
    fn the_neighbour_takes_the_room() {
        let mut layout = three();
        assert_eq!((layout.remove(B), draw(&layout)), (Some(C), "A 50 | C 50".into()));
        assert_eq!((layout.remove(C), draw(&layout)), (Some(A), "A".into()));
        assert_eq!((layout.remove(A), draw(&layout)), (None, "A".into()), "the last one stays");
        let mut layout = three();
        assert_eq!((layout.remove(A), draw(&layout)), (Some(B), "B 50 / C 50".into()));
        // What was nested comes back along the same axis as what surrounds it.
        let mut layout = Layout::Pane(A);
        layout.insert(A, Side::Right, B);
        layout.insert(B, Side::Bottom, C);
        layout.insert(C, Side::Right, D);
        assert_eq!(draw(&layout), "A 50 | (B 50 / (C 50 | D 50) 50) 50");
        layout.remove(B);
        assert_eq!(draw(&layout), "A 50 | C 25 | D 25");
    }

    #[test]
    fn dividers_move_what_is_around_them() {
        let mut layout = three();
        layout.resize(&[], &[300.0, 900.0]);
        layout.resize(&[1], &[60.0, 20.0]);
        assert_eq!(draw(&layout), "A 25 | (B 75 / C 25) 75");
        layout.equalize(&[1], 0);
        assert_eq!(draw(&layout), "A 25 | (B 50 / C 50) 75");
        let before = layout.clone();
        for sizes in [&[1.0][..], &[f32::NAN, 1.0], &[-1.0, 2.0], &[0.0, 0.0]] {
            layout.resize(&[], sizes);
        }
        layout.resize(&[0], &[1.0, 1.0]);
        layout.equalize(&[], 1);
        layout.equalize(&[5], 0);
        assert_eq!(layout, before);
        layout.resize(&[], &[0.0, 1.0]);
        assert_eq!(draw(&layout), "A 2 | (B 50 / C 50) 98", "it can be found again");
    }

    #[test]
    fn neighbours_are_those_one_sees() {
        let layout = three();
        for (from, side, to) in [
            (A, Side::Right, Some(B)),
            (A, Side::Left, None),
            (A, Side::Top, None),
            (B, Side::Left, Some(A)),
            (C, Side::Left, Some(A)),
            (C, Side::Top, Some(B)),
            (B, Side::Bottom, Some(C)),
            (C, Side::Bottom, None),
        ] {
            assert_eq!(layout.neighbour(from, side), to, "{from:?} {side:?}");
        }
        let mut layout = layout;
        layout.resize(&[1], &[1.0, 3.0]);
        assert_eq!(layout.neighbour(A, Side::Right), Some(C), "the one that faces it the most");
        layout.insert(A, Side::Left, D);
        assert_eq!(layout.neighbour(C, Side::Left), Some(A), "the nearest one");
    }

    #[test]
    fn the_room_a_layout_needs() {
        assert_eq!(three().min_size((280.0, 200.0), 4.0), (564.0, 404.0));
        assert_eq!(Layout::Pane(A).min_size((280.0, 200.0), 4.0), (280.0, 200.0));
        let widths = |layout: &Layout, room| -> Vec<_> {
            layout.widths(room, (280.0, 200.0), 4.0).into_iter().map(|(_, width)| width.round()).collect()
        };
        let mut layout = three();
        assert_eq!(widths(&layout, 1004.0), [500.0, 500.0, 500.0]);
        layout.resize(&[], &[1.0, 9.0]);
        assert_eq!(widths(&layout, 1004.0), [280.0, 720.0, 720.0], "one is as small as it can be");
        layout.insert(A, Side::Left, D);
        layout.resize(&[], &[1.0, 3.0, 6.0]);
        assert_eq!(widths(&layout, 908.0), [280.0, 280.0, 340.0, 340.0], "which leaves less to the next");
    }
}
