# Interface

[English](../DESIGN.md)

Demandé par le propriétaire du projet : **la structure de Discord, les finitions de
Material Design 3**. Quelqu'un qui connaît Discord doit tout trouver là où il
l'attend, sans rien apprendre. Ce qui change, c'est la matière : rôles de couleur,
formes, couches d'état, échelle typographique et animations viennent de Material 3.

## Structure (densité normale, fenêtre large)

```
┌──────┬──────────────┬───────────────────────────────────────┬───────────────┐
│      │              │ barre d'onglets (ajout de TurboCord)  │               │
│ MP   │ Guilde     ⌄ ├───────────────────────────────────────┴───────────────┤
│ ──── │──────────────│ # salon   │ sujet       🧵 🔔 📌 👥 [ chercher ] 📥 ❔│
│ (G)  │ Évènements   ├───────────────────────────────────────┬───────────────┤
│ (G)  │ ⌄ TEXTE    + │ (av) Nom  12:03                       │ EN LIGNE — 4  │
│ (G)  │   # général  │      message                          │ (av) Nom      │
│ ──── │   # divers   │      message       [barre au survol]  │      statut   │
│ (S)  │ ⌄ VOCAL    + │ ──────────── Nouveau ───────────────  │ (av) Nom      │
│ (S)  │   🔊 Détente │ (av) Nom  12:05                       │               │
│  +   │              │      message   (👍 3) (🎉 1)          │ HORS LIGNE — 9│
│  ◎   ├──────────────┤───────────────────────────────────────┤ (av) Nom      │
│      │ (av) Moi ⚙   │ (+) Message #général      GIF ☺ ⟡     │               │
└──────┴──────────────┴───────────────────────────────────────┴───────────────┘
```

- **Barre de guildes**, tout à gauche : d'abord le bouton des messages privés, un séparateur,
  les guildes et les dossiers, puis ajouter (+) et découvrir. Icône ronde qui devient un carré
  arrondi au survol et à la sélection, pastille blanche allongée sur le bord gauche (petite :
  non lu, moyenne : survol, haute : sélectionnée), pastille rouge des mentions en bas à droite.
  Les instances auto-hébergées suivent dans la même barre après un séparateur, avec un petit
  badge d'origine. Sous les messages privés, un bouton marque tout comme lu (ajout de
  TurboCord), présent seulement tant que quelque chose n'est pas lu.
- **Barre latérale** : en-tête avec le nom de la guilde, qui ouvre son menu ; catégories
  repliables, dans le style majuscules, avec un (+) au survol ; lignes de salons avec l'icône
  de leur genre à gauche, et les icônes d'invitation et de réglages au survol. Dans les
  messages privés : champ de recherche, Amis, demandes de message, puis les conversations avec
  avatar, point de statut et fermeture (x) au survol.
- **Panneau de l'utilisateur**, en bas de la barre latérale : avatar avec statut, nom, texte de
  statut, micro, casque, roue dentée des réglages. Les deux premiers agissent aussi hors d'un
  appel, pour le prochain. Pendant qu'un média est en lecture sur cet ordinateur, son contrôle
  (ajout de TurboCord, désactivé par défaut) est une carte au-dessus, qui se réduit à une ligne.
- **Voix** : un clic sur un salon vocal le rejoint et ouvre sa page ; Ctrl et clic ouvre
  seulement la page. Les personnes sont listées sous leur salon, avec un anneau vert autour de
  qui parle, une marque grise pour ce qu'elles ont coupé et une rouge pour ce qu'un modérateur a
  coupé. `3/10` indique combien sont là quand il y a une limite. La carte « Voix connectée » est
  juste au-dessus du panneau de l'utilisateur, sous le contrôle du lecteur : état, salon, guilde
  et serveur, temps passé là (un interrupteur des fonctionnalités), cadenas et raccrocher. Passer
  sur l'état donne l'aller-retour, et ce qui ne va pas de notre côté y est écrit : un appareil en
  panne, « Appuyer pour parler » sans touche. La page a une tuile par personne, ou des lignes là où
  les tuiles ne tiennent pas, et en bas de quoi couper son micro, ne plus entendre et partir, avec
  la touche à maintenir s'il y en a une. Le cadenas ouvre les 30 chiffres à comparer. Un salon vocal
  que tout le monde ne peut pas rejoindre a un cadenas sur son icône. Un clic droit sur le micro mène
  à ses paramètres. Le volume de 0 à 400 %, rendre muet pour soi et ce que font les modérateurs sont dans le menu de la
  personne, que l'on peut aussi glisser vers un autre salon vocal. Aucun bouton pour ce qui
  n'existe pas encore.
- **Écrans et caméras** : deux boutons, caméra et partage, en bas de la page d'un appel et dans la carte
  « Voix connectée », verts tant que les autres voient quelque chose. Sans la permission, ils n'y sont
  pas. Partager ouvre une boîte de dialogue : écrans ou fenêtres avec ce qu'ils montrent, qualité, images
  par seconde, ce qui compte quand la connexion est lente, et un interrupteur pour le son. Pendant un
  partage, une ligne rouge de la carte dit quoi, avec un bouton pour arrêter. Là où la carte ne se voit pas,
  par-dessus les paramètres, dans une fenêtre étroite ou sous une vidéo qui remplit la fenêtre, la même
  ligne traverse la fenêtre. L'icône près de l'horloge a un point vert, le dit, et l'arrête aussi. « EN DIRECT », en rouge, est à
  côté de qui partage son écran, dans la barre latérale et sur sa tuile, et un clic dessus le regarde. Ce
  qui est partagé a sa propre tuile, avec un bouton pour regarder : les écrans regardés passent alors
  devant, aussi grands que possible, et tous les autres au-dessous, sur une ligne, ou en grille là où la
  page est étroite et haute. Au-dessus d'une conversation, un appel où l'on regarde un écran prend trois
  cinquièmes de la hauteur. Le volume d'un écran, remplir la fenêtre (aussi par un double clic) et ne plus
  regarder sont sur ses images, tant que le pointeur ou le clavier y est ; le plein écran (`F`) et Échap
  sont dans la fenêtre entière. Une caméra remplit la tuile de son propriétaire, la nôtre comme dans un
  miroir. Ce qui ne peut pas être montré dit pourquoi dans sa tuile, avec un bouton quand on peut y faire
  quelque chose. L'en-tête d'une conversation privée a un second bouton, qui appelle caméra allumée.
- **Appels privés** : le téléphone, dans l'en-tête d'une conversation, appelle ou rejoint. L'appel est
  au-dessus des messages, comme la page d'un salon vocal, sur deux cinquièmes de la hauteur ; ceux que
  l'on appelle sont des tuiles estompées, et quelqu'un resté seul peut refaire sonner. Chaque appel
  entrant a une carte en haut de la fenêtre, quoi qu'elle montre : image, nom, serveur quand il y en a
  plusieurs, refuser en rouge, répondre en vert. La première obéit à Ctrl+Entrée et à Échap, quand rien
  d'autre ne veut de cette touche. Les conversations où il y a un appel sont marquées dans la liste, en
  vert pour le nôtre et pour ceux qui sonnent. Dans la conversation, le message d'un appel dit combien
  il a duré ou qu'il est resté sans réponse, avec un bouton pour le rejoindre ou pour rappeler.
- **En-tête du salon** : icône du genre, nom, sujet ; à droite, dans l'ordre de Discord :
  fils, notifications, messages épinglés, liste des membres, champ de recherche, boîte de
  réception.
- **Messages** : disposition « cozy » avec un avatar de 40 px, le nom en couleur et l'heure à
  côté ; messages consécutifs regroupés, avec l'heure au survol ; barre d'outils flottante en
  haut à droite au survol (réagir, modifier ou répondre, transférer, plus) ; réponses surmontées
  d'une ligne courbe ; réactions en pastilles au-dessous ; séparateur rouge « nouveaux
  messages » ; indicateur de saisie sous le champ de message.
- **Champ de message** : un seul champ arrondi, (+) à gauche, pas de bouton cadeau, puis GIF,
  autocollant et emoji à droite. TurboCord ajoute un clavier, enfoncé quand personne ne voit que
  nous écrivons ; dans un volet étroit, il passe dans le (+). Au-delà de la limite, une ligne
  au-dessus du champ propose d'envoyer plusieurs messages, ce que fait alors Entrée, ou un
  fichier.
- **Visionneuse**, par-dessus la fenêtre : l'image, son auteur et sa date au-dessous, puis une
  bande avec celles de la conversation (ajout de TurboCord), les plus anciennes à gauche. La
  molette, le pincement, le double-clic et les touches `+` `-` `0` (entière) `1` (taille réelle)
  zooment ; boutons en haut à droite, dans un menu quand la place manque.
- **Liste des membres**, à droite : regroupée par rôle affiché séparément, avec le nombre de
  membres ; ceux qui sont hors ligne sont estompés.
- **Carte de profil** en cliquant sur un nom ou un avatar ; **menus du clic droit** avec les
  mêmes entrées que Discord, dans le même ordre.
- **Volets** (ajout de TurboCord, d'après les groupes d'éditeurs de VS Code) : des
  conversations côte à côte ou l'une au-dessus de l'autre, jusqu'à six. Voir plus bas.
- **Réglages** : toute la fenêtre, catégories à gauche, contenu au milieu, fermeture (Échap) à
  droite.
- **Raccourcis** : ceux de Discord (Ctrl+K, Alt+Haut/Bas, Ctrl+Alt+Haut/Bas, Échap, Ctrl+I,
  Ctrl+U, Ctrl+E, Ctrl+G, Maj+Entrée, Ctrl+Maj+M, Ctrl+Maj+D, Ctrl+', Ctrl+Entrée...). Les onglets utilisent Ctrl+T, Ctrl+W, Ctrl+Tab.
  Les volets utilisent Ctrl+\, Ctrl+Maj+\, Ctrl+Maj+W, et Alt+Maj avec les flèches gauche et
  droite, Page précédente et Page suivante.

## Messages vocaux, statuts, sons et conférences

- **Message vocal** : le micro du champ de message, là où l'on peut envoyer des fichiers et où le salon le
  permet ; dans le (+) d'un volet étroit. Le champ devient l'enregistrement : abandonner, un point rouge, la
  durée, le niveau au fur et à mesure, arrêter, envoyer. Une fois arrêté, il s'écoute. Espace arrête ou écoute,
  Entrée envoie, Échap abandonne. Aller ailleurs l'arrête, et il attend dans sa conversation. Le micro n'est
  ouvert que pendant ce temps. Les personnes en appel l'entendent aussi, sauf si notre micro y est coupé, et
  le champ le dit.
- **Ceux que l'on reçoit** se lisent sur place ; un clic sur le tracé va à cet endroit. Un seul se lit à la
  fois, par les haut-parleurs de l'appel s'il y en a un.
- **Statut d'un salon vocal** : une ligne sous son nom, dans la barre latérale et sur sa page, et à la place
  du sujet dans l'en-tête. Qui peut le changer clique dessus sur la page, ou passe par le menu du salon.
- **Soundboard** : un bouton parmi ceux d'un appel, seulement là où le serveur en a un. Les favoris d'abord,
  puis les sons de ce serveur, ceux des autres et ceux de tout le monde, une recherche, et leur volume ici.
  Sur un son : l'écouter seul, et l'étoile. Ce qui ne peut pas être joué est estompé et dit pourquoi, Nitro
  compris. Les sons d'un serveur se gèrent dans ses paramètres, après les autocollants.
- **Conférence** : son sujet et à qui elle s'adresse en haut, ceux qui parlent comme dans tout appel, et le
  public au-dessous, mains levées d'abord. Qui écoute a une main à lever au lieu d'un micro, et ne parle
  qu'après avoir accepté. Le menu d'une personne permet aux modérateurs de l'inviter ou de la renvoyer.

## Volets

- Chaque volet a sa propre barre d'onglets, son en-tête, son contenu et son champ de message. La
  barre de guildes, la barre latérale, le panneau de l'utilisateur et la liste des membres
  restent uniques et suivent le volet actif.
- Faire glisser un onglet, un salon, un fil ou une conversation au-dessus d'un volet teinte
  l'endroit où il se poserait : la moitié contre le bord le plus proche, ou le volet entier
  depuis son milieu. Sur une barre d'onglets, un trait montre entre quels onglets. Ctrl copie un
  onglet au lieu de le déplacer, Échap abandonne.
- Le volet actif a un mince trait `primary` en haut et son onglet courant en
  `secondary-container` ; dans les autres, l'onglet courant est en `surface-container-high`. Avec
  un seul volet, il n'y a aucune marque, et la fenêtre se présente comme si les volets
  n'existaient pas.
- Les volets sont séparés par une bande du ton de la barre latérale, `primary` sous le pointeur,
  que l'on peut faire glisser ; un double clic partage à parts égales. Aucun volet ne devient
  plus petit que `pane_min_width` et `pane_min_height`.
- À côté d'autres volets, un en-tête indique la guilde et le serveur. Quand il devient étroit,
  ses boutons passent dans un seul menu, et le champ de message garde les fichiers, les emojis
  et l'envoi.
- Avec plusieurs volets, la liste des membres reste tant que l'un d'eux a des membres : les
  volets ne doivent pas bouger sous le pointeur quand on clique sur un autre.

## Fenêtre et panneaux

- **Pas de barre de titre sous Windows.** Les onglets sont la première ligne de la fenêtre : leur partie
  vide la déplace, et les boutons de la fenêtre sont au bout. Une barre à part revient au-dessus d'une
  page, d'une bannière ou d'un avertissement. **Paramètres › Apparence** remet la barre du système, que
  macOS et Linux gardent.
- **Les bords des salons et des membres se glissent** pour changer leur largeur ; un double-clic remet la
  largeur habituelle. Rendus petits, les membres se réduisent à leurs avatars, puis disparaissent.
- **Les membres ont trois états** : la liste entière, les avatars seuls (le pointeur dessus dit qui c'est
  et ce qu'ils font), ou un bouton contre le bord pour les retrouver.
- **Les serveurs où l'on parle ont un signe**, vert là où nous sommes. Le pointeur dessus dit qui est dans
  quel salon, parmi ceux que l'on voit.
- **Les messages supprimés peuvent rester à l'écran**, en rouge avec l'heure, et les messages modifiés montrer
  leurs anciens textes : deux interrupteurs de **Paramètres › Fonctionnalités**, éteints au départ. En mémoire
  seulement, et jamais plus que le nombre choisi. Les anciens textes sont sous le message, ou dans son texte avec
  ce qui a été retiré barré et ce qui a été ajouté surligné, ou au survol. L'heure d'une suppression peut aussi
  n'apparaître qu'au survol.
- **Toutes les conversations peuvent se traduire au fur et à mesure**, sur cet ordinateur, sauf certaines si on
  le veut. Seul ce qui est à l'écran l'est.
- **Les messages vocaux peuvent être écrits**, sur cet ordinateur : un mot à presser sous chacun, ou tout seuls. La
  langue est trouvée toute seule, et peut être corrigée. La traduction va dessous.
- **On peut prendre des notes en vocal**, d'une personne depuis son menu, ou du salon depuis son bouton. Les
  personnes prises en note ont un signe partout où elles apparaissent, et le panneau d'appel dit depuis quand et
  combien cela prend, avec de quoi arrêter ; c'est redit toutes les demi-heures. Nous seuls le voyons, donc un
  bouton prévient le salon dans ses messages. Les notes se relisent comme un échange, à plusieurs si on veut, dans
  l'ordre où les choses ont été dites.
- **Tout se cherche depuis un seul champ**, ouvert en appuyant deux fois sur Maj (ou Ctrl, ou Alt, ou jamais :
  c'est un réglage) et par Ctrl+K : lieux et personnes de tous les serveurs, messages, pages des paramètres et
  actions. Tab passe d'une catégorie à la suivante, et les résultats se trient par pertinence, par date ou par
  nom. Les messages déjà en mémoire répondent tout de suite ; ceux du serveur du salon ouvert ne sont demandés
  que dans **Messages**, une fois la frappe finie.
- **Un appel tient dans une petite fenêtre** au-dessus des autres programmes : la vidéo choisie, sinon un écran
  que l'on regarde, sinon la caméra de qui parle, sinon les personnes. Elle se déplace de partout, garde sa
  place, finit avec l'appel, et reste quand la grande fenêtre est fermée. Sous Wayland, seul le menu de la
  fenêtre peut la garder au-dessus.
- **Un écran partagé se voit avant d'être regardé**, dans une bulle sur son auteur : une petite image que son
  application envoie toutes les quelques minutes. La nôtre est envoyée aussi, à ceux qui peuvent rejoindre le
  salon.
- **Ce qui est derrière nous peut être flouté**, sur cet ordinateur, avant tout envoi. Sans le modèle qui trouve
  les personnes, la caméra ne démarre pas plutôt que de montrer la pièce.
- **Onze polices viennent avec l'application**, chacune écrite avec elle-même dans **Paramètres › Apparence**,
  avec un exemple de celle sous le pointeur. Une police de l'ordinateur peut aussi être nommée.
- **Le jeu en cours est trouvé ici**, seulement si on le demande : ce qui tourne est comparé à la liste de jeux
  de Discord, et seuls le jeu et son début sont transmis.
- **Ce à quoi nous jouons se masque en un clic**, à côté de notre nom, pour un compte Discord. C'est le
  réglage du compte : il vaut dans toutes les applications.
- **Un salon vocal a aussi ses messages** : un bouton de son en-tête les affiche à côté des personnes.
- **Paramètres › Apparence** choisit la carte graphique sous Windows, par le réglage que Windows a pour chaque programme.

## Ce que les gens affichent

- **Tag de serveur**, après le nom dans les messages, dans la liste des membres, sous un salon vocal et
  dans le profil : sa petite image et ses lettres, dans le ton discret d’un compteur. Sous le pointeur, il dit
  de quel serveur il s’agit quand on y est, et le profil y mène. Le nôtre se choisit dans le profil.
- **Rôles à plusieurs couleurs** : chaque lettre prend la sienne, rendue lisible sur la surface comme une
  couleur unique. C’est fixe : rien n’est redessiné. Les mentions et les points des rôles gardent la première couleur.
- **Autour d’un avatar, derrière un membre** : selon le réglage des images animées, mais fixe dans
  les listes sauf si elles bougent toujours. La version animée n’est lue que lorsqu’elle doit bouger. Ce qui est derrière un nom s’efface
  avant de l’atteindre. Un seul interrupteur des fonctionnalités désactive les deux.
- **Les pièces jointes trop lourdes peuvent être optimisées**, quelle que soit la façon dont elles arrivent : une
  fenêtre propose la qualité, le format des images, la taille maximale et de tenir dans ce que permet le salon. Le
  travail avance dans la carte de chaque fichier, et le message l'attend. La carte dit ce qui a été gagné, et son
  bouton propose d'autres choix ou l'original. Les réglages demandent, le font aussitôt ou jamais, pour les gros
  fichiers ou pour tous ; le (+) a une entrée pour choisir des fichiers à optimiser.
- **Une image se copie** sans l'enregistrer, depuis son menu, dans la visionneuse, ou là avec Ctrl+C : l'image
  elle-même, en taille réelle, sans ce que son fichier dit du lieu où elle a été prise.
- **Les emojis et les autocollants se trouvent depuis une colonne à gauche** : les derniers utilisés, la guilde à
  l'écran, les autres dans l'ordre de la barre, puis les types d'emojis. Elle suit la grille, et un bouton vers les
  types reste visible sous de nombreuses guildes. Dans une fenêtre étroite, il y a moins d'emojis par ligne.
- **Les super réactions** ont leur propre pastille avant la normale, aux couleurs de l’émoji. Des étincelles en
  partent une fois, quand il en arrive une de plus à l’écran, et jamais sans les animations. Sans Nitro,
  l’entrée du menu le dit et reste grise.
- **Demandes de message**, sous les amis : les inconnus qui ont écrit, le spam en dernier. Elles n’ont pas de
  pastille et n’avertissent personne. Au-dessus de la zone de saisie, une barre accepte ou supprime ; d’ici là,
  rien ne peut être écrit.
- **Ignorer**, au-dessus de bloquer dans le menu d’une personne : ses messages se replient en une ligne, sans
  pastille, notification ni sonnerie. Elle n’en sait rien, et les paramètres la listent près des comptes bloqués.

## Connexion

Une seule page, disposée comme celle de Discord : le formulaire (e-mail ou numéro de téléphone,
mot de passe) à gauche, le QR code à droite, ou en dessous dans une fenêtre étroite. La connexion
à un autre serveur et celle avec un token sont deux liens sous le formulaire.

- **L'avertissement vient avant tout contact avec Discord.** Tant qu'il n'est pas accepté, il n'y
  a pas de code, seulement un bouton pour le demander. L'accepter reprend ce qu'il a interrompu :
  la connexion part avec ce qui était saisi, ou le code apparaît.
- **Le formulaire et le code ne dépendent pas l'un de l'autre.** Une erreur du code s'écrit à sa
  place. Il est renouvelé quelques fois tant que la fenêtre est utilisée, puis à la demande.
- **C'est à l'utilisateur de répondre à un captcha.** Sous Windows et macOS, la page de connexion de
  Discord s'ouvre alors dans la fenêtre, avec le navigateur du système ; un lien sous le formulaire
  l'ouvre à tout moment. Elle est privée, ne peut pas quitter Discord et se ferme une fois la
  connexion faite : seule la session est gardée. Sous Linux, le message oriente vers le QR code.
- Un serveur à soi n'a ni avertissement ni code ; son adresse est affichée au-dessus du formulaire.

## Nouveaux venus et administration

Les pages de Discord que les autres serveurs n'ont pas ne sont là que si le serveur répond à leurs
requêtes : Discord officiel toujours, tout autre est interrogé une fois, en silence, à l'ouverture des
paramètres. Chacune demande aussi sa permission, et sa fonctionnalité quand Discord en veut une.

- **Arriver.** Un serveur qui pose des questions les montre une fois à qui vient de le rejoindre, une
  par une sur toute la fenêtre, avec « Plus tard » pour les laisser. Elles restent dans la barre
  latérale au-dessus des salons, sous « Salons et rôles », où chaque changement part aussitôt. Les
  règles à accepter prennent la place du champ de message : une phrase, et un bouton qui les ouvre.
  L'attente aussi, quand les modérateurs décident.
- **AutoMod** regroupe les règles selon ce qu'elles cherchent, avec un interrupteur sur chacune. Une
  liste de mots en a un par ligne. Ce qu'un type de règle ne peut pas faire n'est pas montré.
- **Intégrations** dit qui a ajouté chacune. La clé à côté d'une application ouvre qui peut utiliser
  ses commandes.
- **L'adresse personnalisée** est au-dessus des autres invitations ; sans la fonctionnalité, une ligne
  dit quel niveau de boost la donne.
- **Statistiques** montre les chiffres que Discord donne à tout client. Leur historique n'est que sur
  son site, où mène un bouton.

## Finitions Material

- Les surfaces se distinguent par le ton, pas par des lignes : barre de guildes en
  `surface-container-lowest`, barre latérale en `surface-container-low`, conversation en
  `surface`, menus et fenêtres surgissantes en `surface-container-high`.
- Couches d'état au survol, au focus et à l'appui ; onde à l'appui ; les lignes sélectionnées
  utilisent `secondary-container`. Les mentions sont teintées avec `tertiary-container`, les
  erreurs utilisent `error`. Les compteurs et les boutons qui suppriment sont pleins et rouges :
  `turbocord_ui::theme::danger`.
- Échelle de formes de Material : lignes et champ de message entièrement ou largement arrondis,
  cartes 12-16 px, boîtes de dialogue 28 px. De l'élévation seulement pour ce qui flotte.
- Échelle typographique de Material ; graisse plus forte pour les salons non lus.
- Les icônes sont des Material Symbols Rounded, choisies pour avoir le même sens et placées là où
  Discord met les siennes (tag pour le texte, volume_up pour la voix, campaign pour les annonces,
  forum pour les forums, ...). Les icônes, le logo et les illustrations de Discord lui
  appartiennent et ne sont pas copiés.
- Le thème sombre `blurple` est le plus proche de l'aspect de Discord et c'est celui par défaut ;
  tous les autres thèmes gardent la même structure.

## Densités

La structure est la même à toutes les densités ; seules changent les tailles et la disposition
des messages.

| | Super compact | Compact | Normal | Large |
|---|---|---|---|---|
| Messages | une ligne, sans avatar (façon IRC) | heure, petit avatar, une ligne | « cozy » de Discord | « cozy », texte plus grand |
| Panneaux | barre de guildes étroite | lignes plus serrées | tailles de Discord | lignes à la taille du doigt |

Dans une fenêtre étroite, la liste des membres disparaît d'abord, puis la barre de guildes et la
barre latérale deviennent un tiroir. À ce moment-là, ou quand les volets ne tiennent plus, seul
le volet actif est affiché ; les autres reviennent avec la place. Quand un en-tête manque de
place pour le nom de la conversation, celui de la guilde part en premier, puis ses boutons
passent dans un menu : les membres après les autres, la recherche et la boîte de réception en
dernier.
