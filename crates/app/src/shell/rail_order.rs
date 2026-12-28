//! Moving guilds in the rail.

use turbocord_core::{RailEntry, Snowflake};

/// What can be dragged in the rail, or dropped on.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Place {
    Guild(Snowflake),
    Folder(u64),
}

/// Puts `moved` before `target`, or after it. A guild dropped next to one that is
/// in a folder joins that folder; a folder never enters another.
pub fn drop_on(entries: &mut Vec<RailEntry>, moved: Place, target: Place, after: bool) {
    if moved == target || !contains(entries, target) {
        return;
    }
    let is_folder = matches!(moved, Place::Folder(_));
    if is_folder && inside(entries, moved, target) {
        return;
    }
    let Some(entry) = take(entries, moved) else { return };
    let shift = usize::from(after);
    let at = |entries: &[RailEntry], place| entries.iter().position(|e| of(e) == place);
    if let Some(i) = at(entries, target) {
        entries.insert(i + shift, entry);
    } else {
        let Place::Guild(id) = target else { return };
        let found = entries.iter_mut().enumerate().find_map(|(i, e)| match e {
            RailEntry::Folder(f) => Some((i, f.guilds.iter().position(|g| *g == id)?)),
            RailEntry::Guild(_) => None,
        });
        // `target` was checked above: it is in one of the folders.
        let Some((folder, position)) = found else { return };
        match (entry, &mut entries[folder]) {
            (RailEntry::Guild(guild), RailEntry::Folder(f)) => f.guilds.insert(position + shift, guild),
            (entry, _) => entries.insert(folder + shift, entry),
        }
    }
    entries.retain(|e| !matches!(e, RailEntry::Folder(f) if f.guilds.is_empty()));
}

fn of(entry: &RailEntry) -> Place {
    match entry {
        RailEntry::Guild(id) => Place::Guild(*id),
        RailEntry::Folder(f) => Place::Folder(f.id),
    }
}

fn contains(entries: &[RailEntry], place: Place) -> bool {
    entries.iter().any(|e| {
        of(e) == place || matches!((e, place), (RailEntry::Folder(f), Place::Guild(g)) if f.guilds.contains(&g))
    })
}

fn inside(entries: &[RailEntry], folder: Place, target: Place) -> bool {
    entries.iter().any(|e| match (e, target) {
        (RailEntry::Folder(f), Place::Guild(g)) => of(e) == folder && f.guilds.contains(&g),
        _ => false,
    })
}

fn take(entries: &mut Vec<RailEntry>, place: Place) -> Option<RailEntry> {
    if let Some(i) = entries.iter().position(|e| of(e) == place) {
        return Some(entries.remove(i));
    }
    let Place::Guild(id) = place else { return None };
    entries.iter_mut().find_map(|e| match e {
        RailEntry::Folder(f) => {
            let i = f.guilds.iter().position(|g| *g == id)?;
            Some(RailEntry::Guild(f.guilds.remove(i)))
        }
        RailEntry::Guild(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use turbocord_core::RailFolder;

    fn rail() -> Vec<RailEntry> {
        let folder = RailFolder { id: 9, guilds: vec![Snowflake(3), Snowflake(4)], ..RailFolder::default() };
        vec![RailEntry::Guild(Snowflake(1)), RailEntry::Guild(Snowflake(2)), RailEntry::Folder(folder)]
    }

    fn text(entries: &[RailEntry]) -> String {
        let of = |e: &RailEntry| match e {
            RailEntry::Guild(g) => g.to_string(),
            RailEntry::Folder(f) => format!("({})", f.guilds.iter().map(|g| g.to_string()).collect::<String>()),
        };
        entries.iter().map(of).collect()
    }

    #[test]
    fn guilds_and_folders_move() {
        let g = |n| Place::Guild(Snowflake(n));
        for (moved, target, after, expected) in [
            (g(1), g(2), true, "21(34)"),
            (g(2), g(1), false, "21(34)"),
            (g(1), g(3), true, "2(314)"),
            (g(4), g(1), false, "412(3)"),
            (Place::Folder(9), g(1), false, "(34)12"),
            (g(1), Place::Folder(9), true, "2(34)1"),
            // Nothing to do, or nothing sensible.
            (g(1), g(1), true, "12(34)"),
            (Place::Folder(9), g(3), true, "12(34)"),
            (g(1), g(77), true, "12(34)"),
            (g(77), g(1), true, "12(34)"),
        ] {
            let mut entries = rail();
            drop_on(&mut entries, moved, target, after);
            assert_eq!(text(&entries), expected, "{moved:?} on {target:?}");
        }
    }

    #[test]
    fn an_empty_folder_goes_away() {
        let mut entries = rail();
        for n in [3, 4] {
            drop_on(&mut entries, Place::Guild(Snowflake(n)), Place::Guild(Snowflake(1)), true);
        }
        assert_eq!(text(&entries), "1432");
    }
}
