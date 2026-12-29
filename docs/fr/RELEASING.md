# Publier une version

[English](../RELEASING.md)

C'est `.github/workflows/release.yml` qui fabrique une version, quand une étiquette (tag)
`vX.Y.Z` est envoyée sur GitHub. Les applications déjà installées la trouvent toutes seules, à
condition qu'elle soit signée.

## Une seule fois : créer la clé de signature

Tant que ce n'est pas fait, `crates/update/keys/app.pub` est vide. L'application indique alors
que les mises à jour sont désactivées et n'en cherche aucune ; les versions publiées ne
contiennent ni `turbocord.json`, ni les premières extensions.

1. Sur votre propre ordinateur, pas sur un serveur ni dans la CI, lancez :

   ```sh
   cargo run -p turbocord-update --example sign -- keygen \
     --public crates/update/keys/app.pub --secret ~/turbocord.key
   ```

   Sans Rust, [minisign](https://jedisct1.github.io/minisign/) fabrique la même paire :
   `minisign -G -W -p app.pub -s turbocord.key`.

2. Sauvegardez `~/turbocord.key` hors ligne, par exemple dans un gestionnaire de mots de passe
   et sur une clé USB. Quiconque possède ce fichier peut envoyer du code à tous les
   utilisateurs ; si vous le perdez, vous ne pourrez plus mettre à jour personne. Il n'est pas
   protégé par un mot de passe.

3. Sur GitHub, ouvrez **Settings › Environments**, créez l'environnement `release`, puis
   ajoutez-y le secret `TURBOCORD_SIGNING_KEY` avec *tout le contenu* du fichier, c'est-à-dire
   ses deux lignes. Ou bien, en ligne de commande :

   ```sh
   gh api -X PUT repos/loicdelaunay/TurboCord/environments/release
   gh secret set TURBOCORD_SIGNING_KEY --env release < ~/turbocord.key
   ```

   Sur la même page, limitez l'environnement aux étiquettes `v*`, et exigez votre approbation
   si vous voulez un dernier contrôle avant chaque publication.

4. Faites un commit de `crates/update/keys/app.pub`, la moitié publique de la clé. Seules les
   applications compilées avec elle peuvent se mettre à jour : les personnes qui en ont installé
   une plus ancienne devront télécharger la version suivante à la main.

5. Dans **Settings › General › Releases**, activez les publications immuables (« immutable
   releases »). Le workflow envoie les fichiers dans un brouillon, puis le publie : c'est
   exactement ce qu'elles demandent.

Les premières extensions (`typing-everywhere`, `deleted-messages`) sont signées avec la même
clé. Ajoutez-la à leurs entrées dans `registry/index.json`, sous la forme
`"key": "<seconde ligne de app.pub>"`, pour qu'une première installation n'ait pas à faire
confiance à la seule publication.

Ne faites jamais de commit du fichier `.key`, et ne le collez jamais dans un ticket ou une
discussion.

## À chaque version

1. Changez `version` dans la section `[workspace.package]` de `Cargo.toml`, lancez `cargo check`
   pour mettre à jour `Cargo.lock`, puis faites un commit. Dites ce qui change dans
   `docs/CHANGELOG.md` et ses traductions : la section de la version, en anglais, devient les
   notes de version, que l'application affiche aussi. Augmentez aussi `version` dans
   `extensions/*/plugin.toml` pour les extensions qui ont changé.
2. Regardez la dernière répétition (ci-dessous), puis créez l'étiquette et envoyez-la.

   ```sh
   git tag v0.2.0 && git push origin v0.2.0
   ```

3. Approuvez l'environnement `release` si vous l'avez demandé, puis vérifiez la page de la
   publication.

Une version avec un suffixe, comme `0.3.0-rc.1`, devient une préversion : elle n'est pas
proposée aux applications installées, et l'étiquette Docker `latest` ne bouge pas.

Le workflow refuse une étiquette qui ne correspond pas à `Cargo.toml` ou que le journal des
versions ne connaît pas, un programme qui n'ouvre pas de fenêtre sur son système, et une clé
secrète qui ne correspond pas à `app.pub`.

### Les répétitions

Un changement de l'empaquetage, envoyé sur `main` ou `claude/**`, lance le même workflow sans
rien publier : tous les fichiers sont fabriqués, l'application est lancée sur chaque système, et
le tout est signé avec une clé créée pour l'occasion. La page de l'exécution garde les fichiers
et une image de chaque fenêtre pendant sept jours. **Actions › Release › Run workflow** en lance
une à tout moment, une fois le workflow sur `main`.

### Ce qui est publié

| Fichier | Pour |
|---|---|
| `TurboCord-*-linux-x86_64.AppImage`, `.tar.gz` | les utilisateurs, et les mises à jour |
| `TurboCord-*-windows-x86_64.zip`, `TurboCord-*-macos-*.zip` | les utilisateurs |
| `update-*-windows-x86_64.tar.gz`, `update-*-macos-*.tar.gz` | les mises à jour de l'application |
| `turbocord-server-*-linux-*.tar.gz` | le serveur, un seul fichier statique |
| `turbocord.json`, `turbocord.json.minisig` | ce que l'application vérifie |
| `<plugin>.wasm`, `<plugin>.turbocord.json`, `.minisig`, `.pub` | les premières extensions |
| `SHA256SUMS` | une vérification à la main |

ainsi que `ghcr.io/<owner>/turbocord-server`. La première fois, rendez ce paquet public dans
ses paramètres sur GitHub.

### Si une version est mauvaise

Publiez une version au numéro plus élevé. Les applications ne reviennent jamais à un numéro
inférieur, et un fichier publié ne doit pas être remplacé. En attendant, supprimez la mauvaise
publication (ou marquez-la comme préversion) : la précédente redevient la plus récente, et plus
personne d'autre ne reçoit la mauvaise.

Une version qui ne démarre pas se retire d'elle-même : après deux démarrages ratés, la
précédente est remise en place, et la version fautive n'est plus installée.

## Changer de clé

Deux clés peuvent être acceptées en même temps, ce qui permet d'en changer sans perdre
personne :

1. Créez la nouvelle paire ailleurs et ajoutez sa ligne publique à la fin de `app.pub`, qui
   contient alors deux clés. Publiez une version, signée avec l'**ancienne** clé.
2. Quand la plupart des gens ont cette version, remplacez le secret par la nouvelle clé, ainsi
   que `key` dans `registry/index.json` pour les extensions qu'elle signe. Plus
   tard, retirez l'ancienne ligne de `app.pub`.

Ceux qui ont manqué la version de l'étape 1 ne peuvent plus se mettre à jour tout seuls :
laissez passer quelques mois entre les deux étapes. Si l'ancienne clé a été volée, n'attendez
pas, et dites à tout le monde de réinstaller l'application. Pour éviter cette situation, créez
la seconde paire tout de suite, gardez-la hors ligne et inscrivez-la dans `app.pub` dès la
première version.

## Essayer sur son ordinateur

Avec une clé créée pour l'occasion, jamais la vraie :

```sh
cargo run -p turbocord-update --example sign -- keygen --public test.pub --secret test.key
cargo build --release -p turbocord
packaging/linux/package.sh target/release/turbocord 0.2.0 dist
TURBOCORD_SIGNING_KEY="$(cat test.key)" cargo run -p turbocord-update --example sign -- app \
  --version 0.2.0 --repo loicdelaunay/TurboCord --out dist \
  --asset linux-x86_64=dist/TurboCord-0.2.0-linux-x86_64.tar.gz
cargo run -p turbocord-update --example sign -- verify --trusted test.pub dist/turbocord.json
```

`target/` et `dist/` sont ignorés par git.

## Les signatures des systèmes

Elles n'ont rien à voir avec la clé ci-dessus, et ne sont pas payées pour le moment :

- **macOS** : l'application est signée *ad hoc*. Le premier lancement est refusé ; on l'autorise
  dans **Réglages Système › Confidentialité et sécurité › Ouvrir quand même**. Pour l'éviter, il
  faut un Developer ID d'Apple et la notarisation, à ajouter dans `packaging/macos/package.sh`.
  Sans cela, macOS redemande probablement l'accès au micro après chaque mise à jour.
- **Windows** : SmartScreen signale un éditeur inconnu ; choisissez **Informations
  complémentaires › Exécuter quand même**. Pour l'éviter, il faut un certificat de signature de
  code, à appliquer au `.exe` avant que `packaging/windows/package.ps1` ne le mette dans
  l'archive.

## Dépendances

`packaging/THIRD-PARTY.txt` accompagne l'application, dans chaque paquet et dans
**Paramètres › À propos** : mettez-le à jour avec les versions qu'il nomme, un test les compare à
`Cargo.lock`. Il ne cite pas encore toutes les bibliothèques.
`ci.yml` lance `cargo deny` à chaque modification et tous les jours, parce que le moteur des
extensions compile du code qui n'est pas de confiance : un échec de l'exécution quotidienne est
une alerte de sécurité à traiter. Les actions sont fixées à un commit précis ; le commentaire à
côté de chacune donne sa version.
