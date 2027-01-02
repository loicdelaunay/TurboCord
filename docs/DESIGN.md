# Interface

[Français](fr/DESIGN.md)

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
  Under the direct messages, a button marks everything as read (TurboCord addition), only
  there while something is unread.
- **Sidebar**: guild name header opening the guild menu; collapsible uppercase-style
  categories with a (+) on hover; channel rows with kind icon on the left, invite
  and settings icons on hover. In DMs: search field, Friends, message requests,
  then conversations with avatar, status dot and close (x) on hover.
- **User panel**, bottom of the sidebar: avatar with status, name, status text,
  microphone, headphones, settings gear. The first two also work outside of a call, for the next
  one. While something plays on this computer, the media controls (TurboCord addition, off by
  default) are a card above it, which folds to one line.
- **Voice**: a click on a voice channel joins it and opens its page; Control and click only opens
  the page. The people are listed below their channel, with a green ring around who talks, a
  grey mark for what they turned off and a red one for what a moderator did. `3/10` tells how
  many are there when there is a limit. The card "Voice connected" is right above the user
  panel, below the media controls: status, channel, guild and server, time spent there (a switch
  of the features), lock and hanging up. Hovering the status gives the round trip, and what is
  wrong on our side is written there: a device that fails, push to talk without a key. The page has
  a tile per person, or lines where tiles do not fit, and mute, deafen and leave at the bottom, with
  the key to hold if there is one. The lock opens the 30 digits to compare. A voice channel that not
  everybody can join has a lock on its icon. A right click on the microphone leads to its settings.
  Volume from 0 to 400 %, muting for oneself and what moderators do are in the menu of the person,
  who can also be dragged to another voice channel. No button for what does not exist yet.
- **Screens and cameras**: two buttons, camera and sharing, at the bottom of the page of a call and in the
  card "Voice connected", green while the others see something. They are not there without the permission.
  Sharing opens a dialog: screens or windows with what they show now, quality, pictures a second, what
  matters on a slow connection, and a switch for the sound. While we share, a red line in the card says
  what, with a button to stop. Where the card is not seen, over the settings, in a narrow window or under
  a video that fills the window, the same line crosses the window. The icon next to the clock has a green dot,
  says it, and stops it too. A red "LIVE" is beside whoever shares their screen, in the sidebar and in
  their tile, and a click on it watches. What they share has a tile of its own, with a button to watch:
  the screens being watched then come in front, as large as possible, and everybody else goes below, in
  one line or in a grid where the page is narrow and high. Above a conversation, a call where a screen is
  watched takes three fifths of the height. The volume of a screen, filling the window (also a double click)
  and leaving are over its pictures, while the pointer or the keyboard is there; full screen (`F`) and
  Escape are in the whole window. A camera fills the tile of its owner, ours as in a mirror. What
  cannot be shown says why in its tile, with a button when something can be done. The header of a private
  conversation has a second button that calls with the camera on.
- **Private calls**: the telephone in the header of a conversation calls, or joins. The call is above
  the messages, like the page of a voice channel, in two fifths of the height; those being called are
  dimmed tiles, and someone left alone may ring again. A card per incoming call is at the top of
  the window, whatever it shows: picture, name, server when there are several, refuse in red, answer in
  green. The first one takes Ctrl+Enter and Escape, once nothing else wants that key. Conversations with
  a call are marked in the list, in green for ours and for those that ring. In the conversation, the
  message of a call says how long it lasted or that it had no answer, with a button to join it or to
  call back.
- **Channel header**: kind icon, name, topic; on the right, in Discord's order:
  threads, notifications, pins, member list, search field, inbox.
- **Messages**: cozy layout with 40 px avatar, coloured name, time next to it;
  consecutive messages grouped with the time shown on hover; floating toolbar at
  the top right on hover (react, edit or reply, forward, more); replies with a
  curved line above; reactions as chips below; red "new messages" divider;
  typing indicator under the composer.
- **Composer**: one rounded field, (+) on the left, gift omitted, then GIF,
  sticker, emoji on the right.
  TurboCord adds a keyboard, pressed when nobody sees that we are typing; in a narrow pane it
  goes into the (+). Over the limit, a line above the field offers to send several messages,
  which Enter then does, or a file.
- **Viewer**, over the window: the picture, its author and date below, then a strip of those of
  the conversation (TurboCord addition), older ones on the left. Wheel, pinch, double click and
  the keys `+` `-` `0` (whole) `1` (real size) zoom; buttons at the top right, in a menu when narrow.
- **Member list**, right: grouped by hoisted role with counts, offline dimmed.
- **Profile card** on clicking a name or an avatar; **right-click menus** with the
  same entries and order as Discord.
- **Panes** (TurboCord addition, after the editor groups of VS Code): conversations side by side
  or above one another, up to six. See below.
- **Settings**: full window, categories on the left, content in the middle, close
  (Esc) on the right.
- **Shortcuts**: Discord's own (Ctrl+K, Alt+Up/Down, Ctrl+Alt+Up/Down, Esc, Ctrl+I,
  Ctrl+U, Ctrl+E, Ctrl+G, Shift+Enter, Ctrl+Shift+M, Ctrl+Shift+D, Ctrl+', Ctrl+Enter...). Tabs use Ctrl+T, Ctrl+W, Ctrl+Tab.
  Panes use Ctrl+\, Ctrl+Shift+\, Ctrl+Shift+W, and Alt+Shift with the left and right arrows,
  Page Up and Page Down.

## Voice messages, statuses, sounds and stages

- **Voice message**: the microphone of the message field, where files may be sent and the channel allows
  it; in the (+) of a narrow pane. The field becomes the recording: give up, a red dot, the time, the level
  as it comes, stop, send. Once stopped it can be listened to. Space stops or listens, Enter sends, Escape
  gives up. Going elsewhere stops it, and it waits in its conversation. The microphone is only open
  meanwhile. People in a call hear it too, unless our microphone is off there, and the field says so.
- **Received ones** play where they are; a click on the shape goes there. One plays at a time, through
  the speakers of the call if there is one.
- **Status of a voice channel**: a line under its name, in the sidebar and on its page, and instead of
  the topic in the header. Who may change it clicks it on the page or uses the menu of the channel.
- **Soundboard**: a button among those of a call, only where the server has one. Favourites first, then the
  sounds of this server, of the others and of everybody, a search field, and how loud they are here. On a
  sound: listen alone, and the star. What cannot be played is dimmed and says why, Nitro included. The sounds of a
  server are managed in its settings, after the stickers.
- **Stage**: its topic and who it is for on top, those who speak as in any call, and the audience below,
  raised hands first. Who listens has a hand to raise instead of a microphone, and speaks only after
  accepting. The menu of a person lets moderators invite them or send them back.

## Panes

- Each pane has its own tab strip, header, content and message field. The rail, the sidebar,
  the user panel and the member list stay single and follow the active pane.
- Dragging a tab, a channel, a thread or a conversation over a pane tints where it would land:
  the half against the nearest edge, or the whole pane from its middle. On a tab strip, a line
  shows between which tabs. Control copies a tab instead of moving it, Escape gives up.
- The active pane has a thin `primary` line on top and its current tab in
  `secondary-container`; in the others the current tab is in `surface-container-high`. With a
  single pane there is no mark, and the window looks as if panes did not exist.
- Panes are separated by a band in the tone of the sidebar, `primary` under the pointer, that
  can be dragged; a double click shares equally. No pane gets smaller than `pane_min_width` and
  `pane_min_height`.
- Next to others, a header says the guild and the server. When it gets narrow its buttons go
  into one menu, and the message field keeps files, emoji and sending.
- With several panes the member list stays as long as one of them has members: the panes must
  not move under the pointer when another one is clicked.

## Window and panels

- **No title bar on Windows.** The tabs are the first line of the window: their empty part moves it, and
  the buttons of the window are at their end. A bar of its own comes back above a page, a banner or a
  warning. **Settings › Appearance** gives back the bar of the system, which macOS and Linux keep.
- **The edges of the channels and of the members are dragged** to change their width; a double click
  gives back the usual one. Made small, the members are reduced to their avatars, then hidden.
- **The members have three states**: the whole list, only the avatars (the pointer over one says who it
  is and what they do), or a button against the edge to have them back.
- **The servers where people talk have a sign**, green where we are. The pointer over it says who is in
  which channel, among the channels we can see.
- **Deleted messages can stay on screen**, in red with the time, and edited ones can show their former texts:
  two switches of **Settings › Features**, off until asked for. In memory only, and never more than chosen.
  Former texts are below the message, or in its text with what was removed struck out and what was added
  highlighted, or under the pointer. The time of a deletion can be under the pointer only as well.
- **Every conversation can be translated as it comes**, on this computer, with an exception for some of them. Only
  what is on screen is.
- **Voice messages can be written**, on this computer: a word to press under each of them, or by themselves. The
  language is found alone, and can be corrected. The translation goes below.
- **Notes can be taken in a call**, of one person from their menu, or of the channel from its button. People who
  are noted have a sign wherever they are shown, and the call panel says for how long and how much it takes, with
  the way to stop; it is said again every half-hour. Only we see it, so a button tells the channel in its
  messages. Notes are read as an exchange, several together if wanted, in the order in which things were said.
- **Everything is searched from one field**, opened by pressing Shift twice (or Ctrl, or Alt, or not at all: it
  is a setting) and by Ctrl+K: places and people of every server, messages, pages of the settings and actions.
  Tab goes from a kind to the next, and results are sorted by likeness, by date or by name. Messages already in
  memory answer at once; those of the server of the open channel are only asked for under **Messages**, once
  nothing more is typed.
- **A call fits in a small window** above the other programs: the video that was chosen, else a screen that is
  watched, else the camera of whoever speaks, else the people. It can be moved from anywhere, keeps its place,
  ends with the call, and stays when the large window is closed. On Wayland, only the menu of the window can
  keep it above.
- **A shared screen is seen before it is watched**, in a bubble over its author: a small picture that their
  application sends every few minutes. Ours is sent too, to those who may join the channel.
- **What is behind us can be blurred**, on this computer, before anything is sent. Without the model that finds
  people, the camera does not start rather than show the room.
- **Eleven fonts come with the application**, each written with itself in **Settings › Appearance**, with a
  sample of the one under the pointer. A font of the computer can be named too.
- **The game being played is found here**, only when asked to: what runs is compared with the list of games of
  Discord, and only the game and its start are told.
- **What we play is hidden in one click**, beside our name, for an account of Discord. It is the setting
  of the account: it counts in every application.
- **A voice channel has its messages too**: a button of its header shows them beside the people.
- **Settings › Appearance** chooses the graphics card on Windows, by the setting Windows has for each program.

## What people show

- **Tag of a server**, after the name in messages, in the member list, below a voice channel and in
  the profile: its little picture and its letters, in the quiet tone of a counter. The pointer over it
  says which server it is when we are in it, and the profile leads there. Ours is chosen in the profile.
- **Roles with several colours**: each letter takes its own, made readable on the surface like a
  single one. It is still: nothing is drawn again. Mentions and the dots of roles keep the first colour.
- **Around an avatar, behind a member**: they follow the setting of the animated pictures,
  but are still in lists unless these always move. The moving version is only read once it has to move. What is behind a name fades before
  reaching it. One switch of the features turns both off.
- **Attachments that are too large can be made lighter**, however they came: a dialog offers the quality, the format
  of pictures, the largest size and to fit what the channel allows. The work goes on in the card of each file, and
  the message waits for it. The card says what was gained, and its button offers other choices or the original. The
  settings ask, do it at once or never, for large files or for all; the (+) has an entry to choose lighter files.
- **A picture can be copied** without being saved, from its menu, in the viewer, or there with Ctrl+C: the picture
  itself, as large as it is, without what its file says of where it was taken.
- **Emoji and stickers are found from a column on the left**: what was used last, the guild on screen, the others as
  in the bar, then the kinds of emoji. It follows the grid, and a button for the kinds stays in sight below many
  guilds. In a narrow window, there are fewer emoji on a line.
- **Super reactions** have a chip of their own before the plain one, in the colours of the emoji. Sparks leave it
  once, when one more comes while it is on screen, and never with the animations off. Without Nitro, the
  entry of the menu says so and stays grey.
- **Message requests**, below the friends: strangers who wrote, spam last. They have no badge and notify
  nobody. Above the field, a bar accepts or deletes; until then nothing can be written.
- **Ignoring**, above blocking in the menu of someone: their messages fold into a line, without a badge,
  a notification or a ring. They are not told, and the settings list them beside the blocked people.

## Signing in

One page, arranged like Discord's: the form (e-mail or phone number, password) on the left, the
QR code on the right, below it in a narrow window. Signing in to another server and with a token
are two links under the form.

- **The warning comes before anything reaches Discord.** Until it is accepted there is no code,
  only a button that asks for one. Accepting it resumes what it interrupted: the login starts
  with what was typed, or the code appears.
- **The form and the code do not depend on each other.** An error of the code is written in its
  place. It is renewed a few times while the window is in use, then on request.
- **A captcha is for the user to answer.** On Windows and macOS, Discord's own login page then opens
  inside the window, in the browser of the system; a link under the form opens it at any time. It is
  private, cannot leave Discord, and is closed once logged in: only the session is kept. On Linux the
  message points to the QR code.
- A server of one's own has neither a warning nor a code; its address is shown above the form.

## Newcomers and administration

The pages of Discord that other servers lack are only there when the server of the guild answers
their requests: official Discord always, any other one is asked once, in silence, when the settings of
the guild open. Each also takes its permission, and its feature where Discord wants one.

- **Arriving.** A guild that asks questions shows them once to who just joined, one at a time over the
  whole window, with "Later" to leave them. They stay in the sidebar above the channels, under
  "Channels & Roles", where each change is sent at once. Rules to accept take the place of the
  message field: a sentence and a button that opens them. So does the wait, when moderators decide.
- **AutoMod** groups the rules by what they look for, with a switch on each. A list of words has
  one per line. What a kind of rule cannot do is not shown.
- **Integrations** says who added each one. The key next to an application opens who may use its
  commands.
- **The address of its own** is above the other invitations; without the feature, a line says which
  boost level gives it.
- **Insights** shows the figures that Discord gives to any client. Their history is only on its site,
  where a button leads.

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

In narrow windows the member list hides first, then rail and sidebar become a drawer. When
they do, or when the panes no longer fit, only the active one is shown; the others return with
the room. When a header lacks room for the name of the conversation, that of the guild goes
first, then its buttons go to a menu: members after the others, search and inbox last.
