# Interface

Requested by the project owner: **the structure of Discord, the finish of
Material Design 3**. Someone who knows Discord must find everything where they
expect it, without learning anything. What changes is the material: colour roles,
shapes, state layers, type scale and motion come from Material 3.

## Structure (normal density, wide window)

```
┌──────┬──────────────┬───────────────────────────────────────┬────────────┐
│      │              │ tab strip (TurboCord addition)        │            │
│ DMs  │ Guild name ⌄ ├───────────────────────────────────────┴────────────┤
│ ──── │──────────────│ # channel │ topic      🧵 🔔 📌 👥 [ search ] 📥 ❔ │
│ (G)  │ Events       ├───────────────────────────────────────┬────────────┤
│ (G)  │ ⌄ TEXT     + │ (av) Name  12:03                      │ ONLINE — 4 │
│ (G)  │   # general  │      message                          │ (av) Name  │
│ ──── │   # random   │      message        [hover toolbar]   │      status│
│ (S)  │ ⌄ VOICE    + │ ───────────── New ──────────────────  │ (av) Name  │
│ (S)  │   🔊 Lounge  │ (av) Name  12:05                      │            │
│  +   │              │      message   (👍 3) (🎉 1)           │ OFFLINE — 9│
│  ◎   ├──────────────┤───────────────────────────────────────┤ (av) Name  │
│      │ (av) Me  ⚙   │ (+) Message #general      GIF ☺ ⟡     │            │
└──────┴──────────────┴───────────────────────────────────────┴────────────┘
```

- **Guild rail**, far left: direct messages button first, separator, guilds and
  folders, then add (+) and discover. Round icon turning into a rounded square on
  hover and selection, white pill on the left edge (small: unread, medium: hover,
  tall: selected), red mention badge bottom right. Self-hosted instances follow
  in the same rail after a separator, with a small origin badge.
- **Sidebar**: guild name header opening the guild menu; collapsible uppercase-style
  categories with a (+) on hover; channel rows with kind icon on the left, invite
  and settings icons on hover. In DMs: search field, Friends, message requests,
  then conversations with avatar, status dot and close (x) on hover.
- **User panel**, bottom of the sidebar: avatar with status, name, status text,
  settings gear. Microphone and headset buttons only appear once voice exists.
- **Channel header**: kind icon, name, topic; on the right, in Discord's order:
  threads, notifications, pins, member list, search field, inbox.
- **Messages**: cozy layout with 40 px avatar, coloured name, time next to it;
  consecutive messages grouped with the time shown on hover; floating toolbar at
  the top right on hover (react, edit or reply, forward, more); replies with a
  curved line above; reactions as chips below; red "new messages" divider;
  typing indicator under the composer.
- **Composer**: one rounded field, (+) on the left, gift omitted, then GIF,
  sticker, emoji on the right.
- **Member list**, right: grouped by hoisted role with counts, offline dimmed.
- **Profile card** on clicking a name or an avatar; **right-click menus** with the
  same entries and order as Discord.
- **Settings**: full window, categories on the left, content in the middle, close
  (Esc) on the right.
- **Shortcuts**: Discord's own (Ctrl+K, Alt+Up/Down, Ctrl+Alt+Up/Down, Esc, Ctrl+I,
  Ctrl+U, Ctrl+E, Ctrl+G, Shift+Enter...). Tabs use Ctrl+T, Ctrl+W, Ctrl+Tab.

## Material finish

- Surfaces separate by tone, not by lines: rail `surface-container-lowest`, sidebar
  `surface-container-low`, chat `surface`, menus and pop-ups `surface-container-high`.
- State layers on hover, focus and press; ripple on press; selected rows use
  `secondary-container`. Mentions tint with `tertiary-container`, errors use `error`.
  Counters and buttons that delete are full and red: `turbocord_ui::theme::danger`.
- Material shape scale: rows and the composer fully or largely rounded, cards 12-16 px,
  dialogs 28 px. Elevation only for what floats.
- Material type scale; emphasised weight for unread channels.
- Icons are Material Symbols Rounded, chosen for the same meaning and placed where
  Discord puts its own (tag for text, volume_up for voice, campaign for
  announcements, forum for forums, ...). Discord's own icons, logo and artwork are
  its property and are not copied.
- The dark `blurple` theme is the closest to Discord's look and is the default;
  every other theme keeps the same structure.

## Densities

Same structure at every density; only sizes and the message layout change.

| | Super compact | Compact | Normal | Large |
|---|---|---|---|---|
| Messages | one line, no avatar (IRC-like) | time, small avatar, one line | Discord cozy | cozy, larger text |
| Panels | thin rail | tighter rows | Discord sizes | touch-sized rows |

In narrow windows the member list hides first, then rail and sidebar become a drawer.
When the header lacks room for the name, its buttons go to a menu, members last; search
and inbox stay.
