# Themes

[Français](fr/THEMES.md)

A theme is one text file. One colour, the *seed*, is enough: TurboCord derives the
whole palette from it, light and dark, with the rules of Material You.

## Make yours in four steps

1. In TurboCord, open **Settings › Appearance**, choose the theme you like best and
   click **Duplicate and edit**. Or copy a file of the [`themes`](../themes) folder into your
   own themes folder:

   | System | Themes folder |
   |---|---|
   | Linux | `~/.local/share/turbocord/themes` |
   | Windows | `%APPDATA%\TurboCord\themes` |
   | macOS | `~/Library/Application Support/TurboCord/themes` |

2. Open the file in any text editor. Change `id`, `name` and `seed`:

   ```toml
   id = "my-theme"
   name = "My theme"
   seed = "#C4552D"
   ```

3. Save.
4. While the theme editor (or the developer mode) is open, the window follows each
   save. If something is wrong, the line and the reason are shown and the previous
   colours stay.

To share a theme, send its file, or put it on GitHub: people import `owner/repo` when the
file is called `theme.toml` at the root of the repository, else the address of the file. To
use one you received: **Import**, or put it in the folder above. A theme only contains
colours and sizes: it cannot run anything.

## All options

Only `name` and `seed` are required. An unknown option is ignored, with a warning.

```toml
id = "my-theme"            # lowercase letters, digits, - and _; the file name if absent
name = "My theme"
author = "Me"
seed = "#C4552D"           # #RRGGBB or #RGB
variant = "tonal_spot"     # see below
contrast = 0.0             # -1 (soft) to 1 (strong)
mode = "auto"              # auto (follows the system), light, dark
density = "normal"         # super_compact, compact, normal, large; your own setting comes first

[shape]
scale = 1.0                # roundness: 0 square, 1 normal, 2 very round

[font]
family = "Inter"           # must be installed; the system's font if absent
mono = "JetBrains Mono"    # for code
size = 14                  # 8 to 32

[chat]                     # one colour, or { light = "..", dark = ".." }
mention = "#E8A33D"        # messages that mention you
deleted = { light = "#B3261E", dark = "#F2777A" }   # text of deleted messages
own_message = "#22301D"    # behind your own messages

[overrides.dark]           # exact colours instead of the derived ones
surface = "#101014"
primary = "#FFB59A"

[overrides.light]
surface = "#FFFFFF"
```

| `variant` | Result |
|---|---|
| `tonal_spot` | Calm, the default of Material You |
| `vibrant` | As colourful as possible |
| `expressive` | Playful, hues shifted away from the seed |
| `fidelity`, `content` | Stay close to the seed itself |
| `neutral` | Almost grey |
| `monochrome` | Grey only |
| `rainbow`, `fruit_salad` | Several hues |

## Colours that can be overridden

A name starting with `on_` is the text or icon drawn on the colour of the same name:
change both together, and keep them readable.

- **Backgrounds**: `surface` (chat), `surface_container_lowest`,
  `surface_container_low`, `surface_container`, `surface_container_high`,
  `surface_container_highest` (panels, from the furthest to the closest),
  `surface_dim`, `surface_bright`, `surface_variant`
- **Text**: `on_surface`, `on_surface_variant` (secondary)
- **Lines**: `outline`, `outline_variant` (separators)
- **Accents**: `primary`, `secondary`, `tertiary`, `error`, each with `on_…`,
  `…_container` and `on_…_container`
- **Status**: `success`, `warning`, `info`, each with `on_…`
- **Inverted** (temporary messages): `inverse_surface`, `inverse_on_surface`,
  `inverse_primary`
- **Same in light and dark**: `primary_fixed`, `primary_fixed_dim`,
  `on_primary_fixed`, `on_primary_fixed_variant`, and the same for `secondary` and
  `tertiary`
- **Others**: `shadow`, `scrim`

## Suggest a theme for TurboCord

Add the file to `themes/` and its name to `BUILT_IN` in
`crates/theme/src/library.rs`, then run `cargo test -p turbocord-theme`: the tests
check, among other things, that text is readable on every background.
