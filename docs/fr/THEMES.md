# Thèmes

[English](../THEMES.md)

Un thème est un simple fichier texte. Une seule couleur, la *graine* (`seed`),
suffit : TurboCord en déduit toute la palette, claire et sombre, avec les règles de
Material You.

## Créer le vôtre en quatre étapes

1. Dans TurboCord, ouvrez **Paramètres › Apparence**, choisissez le thème qui vous
   plaît le plus et cliquez sur **Dupliquer et modifier**. Ou copiez un fichier du dossier
   [`themes`](../../themes) dans votre dossier de thèmes :

   | Système | Dossier des thèmes |
   |---|---|
   | Linux | `~/.local/share/turbocord/themes` |
   | Windows | `%APPDATA%\TurboCord\themes` |
   | macOS | `~/Library/Application Support/TurboCord/themes` |

2. Ouvrez le fichier dans n'importe quel éditeur de texte. Changez `id`, `name` et
   `seed` :

   ```toml
   id = "mon-theme"
   name = "Mon thème"
   seed = "#C4552D"
   ```

3. Enregistrez.
4. Tant que l'éditeur de thème (ou le mode développeur) est ouvert, la fenêtre suit
   chaque enregistrement. En cas d'erreur, la ligne et la raison s'affichent et les
   couleurs précédentes restent.

Pour partager un thème, envoyez son fichier, ou mettez-le sur GitHub : on importe
`proprietaire/depot` si le fichier s'appelle `theme.toml` à la racine du dépôt, sinon
l'adresse du fichier. Pour en utiliser un reçu : **Importer**, ou déposez-le dans le
dossier ci-dessus. Un thème ne contient que des couleurs et des tailles : il ne peut rien
exécuter.

## Toutes les options

Seuls `name` et `seed` sont obligatoires. Une option inconnue est ignorée, avec un
avertissement.

```toml
id = "mon-theme"           # minuscules, chiffres, - et _ ; le nom du fichier par défaut
name = "Mon thème"
author = "Moi"
seed = "#C4552D"           # #RRGGBB ou #RGB
variant = "tonal_spot"     # voir plus bas
contrast = 0.0             # de -1 (doux) à 1 (fort)
mode = "auto"              # auto (suit le système), light (clair), dark (sombre)
density = "normal"         # super_compact, compact, normal, large ; votre propre réglage passe avant

[shape]
scale = 1.0                # arrondi : 0 carré, 1 normal, 2 très rond

[font]
family = "Inter"           # doit être installée ; celle du système par défaut
mono = "JetBrains Mono"    # pour le code
size = 14                  # de 8 à 32

[chat]                     # une couleur, ou { light = "..", dark = ".." }
mention = "#E8A33D"        # messages qui vous mentionnent
deleted = { light = "#B3261E", dark = "#F2777A" }   # texte des messages supprimés
own_message = "#22301D"    # derrière vos propres messages

[overrides.dark]           # des couleurs exactes à la place des couleurs déduites
surface = "#101014"
primary = "#FFB59A"

[overrides.light]
surface = "#FFFFFF"
```

| `variant` | Résultat |
|---|---|
| `tonal_spot` | Calme, la variante par défaut de Material You |
| `vibrant` | Aussi coloré que possible |
| `expressive` | Ludique, avec des teintes éloignées de la graine |
| `fidelity`, `content` | Restent proches de la graine elle-même |
| `neutral` | Presque gris |
| `monochrome` | Gris uniquement |
| `rainbow`, `fruit_salad` | Plusieurs teintes |

## Couleurs remplaçables

Un nom qui commence par `on_` est le texte ou l'icône dessiné sur la couleur du même
nom : changez les deux ensemble, et gardez-les lisibles.

- **Fonds** : `surface` (discussion), `surface_container_lowest`,
  `surface_container_low`, `surface_container`, `surface_container_high`,
  `surface_container_highest` (panneaux, du plus lointain au plus proche),
  `surface_dim`, `surface_bright`, `surface_variant`
- **Texte** : `on_surface`, `on_surface_variant` (secondaire)
- **Traits** : `outline`, `outline_variant` (séparateurs)
- **Accents** : `primary`, `secondary`, `tertiary`, `error`, chacun avec `on_…`,
  `…_container` et `on_…_container`
- **États** : `success`, `warning`, `info`, chacun avec `on_…`
- **Inversées** (messages temporaires) : `inverse_surface`, `inverse_on_surface`,
  `inverse_primary`
- **Identiques en clair et en sombre** : `primary_fixed`, `primary_fixed_dim`,
  `on_primary_fixed`, `on_primary_fixed_variant`, et de même pour `secondary` et
  `tertiary`
- **Autres** : `shadow`, `scrim`

## Proposer un thème à TurboCord

Ajoutez le fichier à `themes/` et son nom à `BUILT_IN` dans
`crates/theme/src/library.rs`, puis lancez `cargo test -p turbocord-theme` : les
tests vérifient notamment que le texte est lisible sur chaque fond.
