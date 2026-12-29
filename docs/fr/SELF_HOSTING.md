# Héberger son serveur

[English](../SELF_HOSTING.md)

`turbocord-server` est un serveur de discussion privé pour l'application
TurboCord : un seul programme, sans base de données à installer. Il tient sur le
plus petit VPS du marché (1 vCPU, 512 Mo de mémoire). On n'y entre que sur
invitation.

**Ce qu'il fait** : serveurs de discussion, salons, forums et fils, messages privés et de
groupe, rôles et permissions, fichiers, réactions, emojis, autocollants,
sondages, recherche, présence, évènements programmés, webhooks, annuaire, journal
d'audit, double authentification.
**Ce qu'il ne fait pas** : bots, aperçu des liens. Les salons vocaux sont prêts ici, mais
l'application ne sait pas encore y entrer ; la vidéo viendra ensuite : voir le [plan](VOICE.md).

## 1. Ce qu'il faut

- Un VPS sous Linux (Debian ou Ubuntu dans les exemples) et son adresse IP.
- Un nom de domaine, ou un sous-domaine, par exemple `chat.exemple.fr`.

## 2. Le nom de domaine (DNS)

Chez le fournisseur du domaine, créez un enregistrement :

| Type | Nom | Valeur |
|---|---|---|
| `A` | `chat` | l'adresse IPv4 du VPS |
| `AAAA` | `chat` | son adresse IPv6, si elle en a une ; sinon ne créez rien |

Avec une version de Docker antérieure à 27, ne créez pas l'enregistrement `AAAA` :
tous les visiteurs en IPv6 y sembleraient avoir la même adresse, et partageraient
les limites prévues pour un seul.

Attendez quelques minutes puis vérifiez : `ping chat.exemple.fr` doit afficher
l'adresse du VPS. Tant que ce n'est pas le cas, le certificat HTTPS sera refusé.

## 3. Le pare-feu

Les ports 443 (indispensable) et 80 (redirection vers HTTPS) doivent être
ouverts, sur le VPS et dans l'interface de l'hébergeur s'il a son propre
pare-feu. La voix demande aussi le port 443 en **UDP**, qui est une ligne à part
dans tous les pare-feu.

```sh
sudo ufw allow OpenSSH     # sinon vous perdez l'accès au VPS
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw allow 443/udp     # la voix
sudo ufw enable
```

## 4. Installer et démarrer

### Avec Docker (le plus simple)

[Installez Docker](https://docs.docker.com/engine/install/), puis :

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord/deploy
echo "TURBOCORD_DOMAIN=chat.exemple.fr" > .env
docker compose run --rm server init --owner alice
docker compose up -d
```

Le nom de domaine est obligatoire ici : sans lui, le serveur n'écoute que dans son
conteneur et rien ne l'atteint. Déjà un reverse proxy, ou pas de domaine ? Voir
[Derrière un reverse proxy](#derrière-un-reverse-proxy-nginx-caddy-traefik).

### Sans Docker

Copiez le programme `turbocord-server` dans `/usr/local/bin` (depuis la page
*Releases* du projet, ou compilé avec `cargo build --release -p turbocord-server`),
puis, depuis le dossier du projet :

```sh
sudo useradd --system --home /var/lib/turbocord --shell /usr/sbin/nologin turbocord
sudo install -d -o turbocord -g turbocord -m 750 /etc/turbocord /var/lib/turbocord
sudo -u turbocord turbocord-server --config /etc/turbocord/turbocord-server.toml init \
    --owner alice --domain chat.exemple.fr --data-dir /var/lib/turbocord
sudo cp deploy/turbocord-server.service /etc/systemd/system/
sudo systemctl enable --now turbocord-server
```

## 5. Le premier compte

La commande `init` crée le compte `alice`, qui administre le serveur, et affiche
**une seule fois** :

- son mot de passe, à changer ensuite dans l'application ;
- une invitation pour 10 personnes, valable 7 jours.

Dans TurboCord : *Ajouter un serveur* → `chat.exemple.fr` → connectez-vous.

Rien ne répond ? Regardez le journal : `docker compose logs server`, ou
`journalctl -u turbocord-server`. Une ligne `certificate: … DeployedNewCert`
signifie que HTTPS fonctionne. Une erreur à cet endroit vient presque toujours
du DNS (étape 2) ou du port 443 (étape 3). Une ligne `voice channels are off`
indique qu'autre chose occupe déjà le port 443 en UDP : voir [La voix](#la-voix).

## 6. Inviter

Depuis l'application, qui administre le serveur peut tout faire sans terminal :
*Inviter des gens* propose de laisser le lien ouvrir aussi un compte, et
*Paramètres* → *Invitations au serveur* liste et retire ces invitations. Ou, en
ligne de commande :

```sh
docker compose exec server turbocord-server invite create --uses 5 --days 7
# ou
sudo -u turbocord turbocord-server --config /etc/turbocord/turbocord-server.toml invite create --uses 5
```

Donnez à vos invités l'adresse du serveur et le code affiché : ils les saisissent
en créant leur compte. Avec `--guild IDENTIFIANT`, ils rejoignent aussi un serveur
de discussion. Une fois inscrits, les membres s'invitent entre eux comme sur
Discord. Pour que ces invitations suffisent aussi à créer un compte, mettez
`guild_invites = true` dans `[registration]`.

Mot de passe oublié : `… user reset-password alice` en affiche un nouveau et
déconnecte tous les appareils du compte. Téléphone et codes de secours perdus :
`… user reset-2fa alice` retire la double authentification. Quelqu'un à écarter :
`… user disable bob` ferme son compte sans toucher à ses messages, et
`… user enable bob` le rouvre.

## 7. Sauvegarder

```sh
# Docker : la copie arrive dans ./sauvegarde
docker compose exec server turbocord-server backup /data/backup
docker compose cp server:/data/backup/. ./sauvegarde
# Sans Docker
sudo -u turbocord turbocord-server --config /etc/turbocord/turbocord-server.toml backup /var/lib/turbocord/backup
```

Le serveur peut rester allumé. Refaire la commande vers le même dossier ne copie
que les nouveaux fichiers. **Gardez une copie ailleurs que sur le VPS**, et
traitez-la comme un secret : elle contient tous les messages.

Pour restaurer : arrêtez le serveur, supprimez `turbocord.db`, `turbocord.db-wal`
et `turbocord.db-shm` du dossier de données, remettez-y `turbocord.db` et `files/`
de la sauvegarde (propriétaire : `turbocord`), puis redémarrez.

## 8. Mettre à jour

Sauvegardez d'abord : la base est convertie au premier démarrage de la nouvelle
version, et l'ancienne ne saura plus la lire.

```sh
docker compose pull && docker compose up -d
# Sans Docker : remplacez /usr/local/bin/turbocord-server, puis
sudo systemctl restart turbocord-server
```

## 9. À savoir

- Un serveur de discussion peut s'afficher dans l'annuaire (*Découvrir des serveurs*) : toute
  personne ayant un compte peut alors le rejoindre sans invitation.
- Qui administre le VPS peut lire tous les messages : ils ne sont pas chiffrés
  dans la base. Les appels sont chiffrés de bout en bout : le serveur ne fait que
  transmettre des sons qu'il ne peut pas écouter. Choisissez vos invités, et dites-leur qui héberge.
- Un fichier envoyé reste accessible à qui possède son lien, même après avoir
  quitté le salon, jusqu'à la suppression du message.
- L'adresse d'un webhook permet d'écrire dans son salon sans compte : c'est un
  secret. Les images des messages qu'il envoie ne sont pas affichées.
- Un membre peut supprimer son compte dans l'application. Ses messages restent,
  sans son nom ; il doit d'abord céder ou supprimer les serveurs de discussion
  qu'il possède.
- Le journal d'audit garde 90 jours d'actions, visibles par qui a la
  permission « Voir le journal d'audit ».
- Mettez le VPS à jour (`sudo apt update && sudo apt upgrade`) et préférez une clé
  SSH à un mot de passe.

## Référence

Chaque réglage est décrit dans
[`turbocord-server.example.toml`](../../deploy/turbocord-server.example.toml). Chacun peut
aussi être une variable d'environnement : `TURBOCORD_NAME`, ou `TURBOCORD_LIMITS__FILE_MB`
pour `file_mb` dans `[limits]`. Les variables d'environnement l'emportent.

### Commandes

| Commande | Rôle |
|---|---|
| `run` | Démarre le serveur. |
| `init --owner NOM [--domain D] [--email E] [--data-dir DOSSIER] [--guild NOM]` | Écrit la configuration, crée le premier compte, un serveur de discussion et une invitation. |
| `user add NOM [--admin]` | Crée un compte sans invitation. |
| `user reset-password NOM` | Nouveau mot de passe, tous les appareils déconnectés. |
| `user disable NOM`, `user enable NOM` | Écarte quelqu'un, ou le laisse revenir. |
| `user reset-2fa NOM` | Retire la double authentification à qui a perdu ses codes. |
| `invite create [--uses N] [--days N] [--guild ID]` | Invitation à s'inscrire. |
| `backup DOSSIER` | Copie toutes les données, même pendant que le serveur tourne. |

`init`, `user add` et `user reset-password` affichent un mot de passe tiré au hasard ; avec
`--password-stdin`, ils lisent le vôtre sur l'entrée standard.

### Derrière un reverse proxy (nginx, Caddy, Traefik)

```toml
domain = "chat.exemple.fr"
tls = "off"
bind = "127.0.0.1:3080"
trusted_proxies = ["127.0.0.1/32"]
```

Le proxy doit fournir HTTPS, laisser passer les connexions WebSocket sur `/`, remplir
`X-Forwarded-For` et accepter des envois aussi gros que `file_mb`. Sans `trusted_proxies`,
tous ceux qui passent par lui partagent les limites d'une seule adresse : les essais de
connexion, et 256 connexions. Avec Caddy :

```
chat.exemple.fr {
    reverse_proxy 127.0.0.1:3080
}
```

Le serveur refuse d'écouter en HTTP non chiffré ailleurs que sur la machine elle-même, sauf
avec `allow_plain_http = true` : nécessaire dans un conteneur, dangereux sur tout autre
réseau.

#### Dans un conteneur

Sans HTTPS automatique, le serveur écoute sur `127.0.0.1:3080`, ce qui, dans un conteneur,
désigne le conteneur lui-même : publier le port ne suffit pas. Écoutez sur toutes les adresses
du conteneur, et ne publiez le port que pour la machine :

```yaml
    environment:
      TURBOCORD_DOMAIN: chat.exemple.fr
      TURBOCORD_TLS: "off"
      TURBOCORD_BIND: 0.0.0.0:3080
      TURBOCORD_ALLOW_PLAIN_HTTP: "true"
      # D'où vient le proxy : ici, les réseaux de Docker.
      TURBOCORD_TRUSTED_PROXIES: '["172.16.0.0/12"]'
    ports:
      - "127.0.0.1:3080:3080"
```

Pour essayer chez vous sans domaine, remplacez `TURBOCORD_DOMAIN` par
`TURBOCORD_PUBLIC_URL: http://192.168.1.2:3080`, l'adresse de la machine sur votre réseau, et
publiez `"3080:3080"`. Tout circule alors sans chiffrement.

### La voix

Le son ne passe pas par HTTPS : il va droit au serveur, en UDP. Tout le monde partage un seul
port, quel que soit le nombre de salons.

```toml
[voice]
enabled = true
port = 443
# address = "203.0.113.7"
people = 100
people_per_channel = 25
total_mbps = 80
```

- **Derrière un reverse proxy** aussi, les clients viennent directement sur ce port UDP :
  ouvrez-le sur la machine, et publiez-le si le serveur est dans un conteneur
  (`"443:443/udp"`). Un proxy qui propose HTTP/3 (c'est le cas de Caddy) occupe déjà le 443 en
  UDP : choisissez un autre numéro pour `port`, le même partout. `trusted_proxies` doit être
  juste : une personne dont les paquets n'arrivent pas de la même adresse que sa connexion HTTPS
  perd le son quand son réseau change, et n'entend rien du tout avec une autre application.
- **Quand le domaine ne mène pas au serveur lui-même**, parce qu'il passe par un service comme
  Cloudflare, donnez l'adresse du serveur dans `address`.
- **Le débit** est ce qui manque en premier. Trois personnes qui parlent en même temps prennent
  environ 3 Mb/s dans un salon de 10, 7 dans un salon de 25, 14 à 50 (calculé). Le processeur et
  la mémoire comptent à peine : voir les [mesures](VOICE.md#budget).
- `people_per_channel` limite chaque salon, 99 au plus. Chaque arrivée et chaque départ change les
  clés de tout le salon, ce qui pèse de plus en plus quand il grandit.
- Une personne qui arrive dans un salon plein ne reçoit pas de réponse, comme sur Discord.
- `enabled = false` ferme le port, et on ne peut plus créer de salon vocal.

Un redémarrage met fin aux appels : les clients reviennent d'eux-mêmes.

### Dossier des données

| Chemin | Contenu |
|---|---|
| `turbocord.db`, `-wal`, `-shm` | Base SQLite. Ne la copiez jamais pendant que le serveur tourne : utilisez `backup`. |
| `files/` | Fichiers envoyés, sous des noms tirés au hasard. |
| `cache/` | Images réduites, 256 Mo au plus. Peut être supprimé. |
| `acme/` | Compte et certificat HTTPS. Secret. |
