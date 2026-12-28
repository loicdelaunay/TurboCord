# Héberger son serveur / Hosting your own server

[Français](#français) · [English](#english) · [Référence / Reference](#reference)

---

## Français

`turbocord-server` est un serveur de discussion privé pour l'application
TurboCord : un seul programme, sans base de données à installer. Il tient sur le
plus petit VPS du marché (1 vCPU, 512 Mo de mémoire). On n'y entre que sur
invitation.

**Ce qu'il fait** : serveurs, salons, forums et fils, messages privés et de
groupe, rôles et permissions, fichiers, réactions, emojis, autocollants,
sondages, recherche, présence, événements, webhooks, annuaire, journal de
modération, double authentification.
**Ce qu'il ne fait pas** : bots, aperçu des liens. La voix et la vidéo sont [prévues](ROADMAP.md), pas encore disponibles.

### 1. Ce qu'il faut

- Un VPS sous Linux (Debian ou Ubuntu dans les exemples) et son adresse IP.
- Un nom de domaine, ou un sous-domaine, par exemple `chat.exemple.fr`.

### 2. Le nom de domaine (DNS)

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

### 3. Le pare-feu

Les ports 443 (indispensable) et 80 (redirection vers HTTPS) doivent être
ouverts, sur le VPS et dans l'interface de l'hébergeur s'il a son propre
pare-feu.

```sh
sudo ufw allow OpenSSH     # sinon vous perdez l'accès au VPS
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw enable
```

### 4. Installer et démarrer

#### Avec Docker (le plus simple)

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
[Behind a reverse proxy](#behind-a-reverse-proxy-nginx-caddy-traefik).

#### Sans Docker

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

### 5. Le premier compte

La commande `init` crée le compte `alice`, qui administre le serveur, et affiche
**une seule fois** :

- son mot de passe, à changer ensuite dans l'application ;
- une invitation pour 10 personnes, valable 7 jours.

Dans TurboCord : *Ajouter un serveur* → `chat.exemple.fr` → connectez-vous.

Rien ne répond ? Regardez le journal : `docker compose logs server`, ou
`journalctl -u turbocord-server`. Une ligne `certificate: … DeployedNewCert`
signifie que HTTPS fonctionne. Une erreur à cet endroit vient presque toujours
du DNS (étape 2) ou du port 443 (étape 3).

### 6. Inviter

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

### 7. Sauvegarder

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

### 8. Mettre à jour

Sauvegardez d'abord : la base est convertie au premier démarrage de la nouvelle
version, et l'ancienne ne saura plus la lire.

```sh
docker compose pull && docker compose up -d
# Sans Docker : remplacez /usr/local/bin/turbocord-server, puis
sudo systemctl restart turbocord-server
```

### 9. À savoir

- Un serveur de discussion peut s'afficher dans l'annuaire (*Découvrir*) : toute
  personne ayant un compte peut alors le rejoindre sans invitation.
- Qui administre le VPS peut lire tous les messages : ils ne sont pas chiffrés
  dans la base. Choisissez vos invités, et dites-leur qui héberge.
- Un fichier envoyé reste accessible à qui possède son lien, même après avoir
  quitté le salon, jusqu'à la suppression du message.
- L'adresse d'un webhook permet d'écrire dans son salon sans compte : c'est un
  secret. Les images des messages qu'il envoie ne sont pas affichées.
- Un membre peut supprimer son compte dans l'application. Ses messages restent,
  sans son nom ; il doit d'abord céder ou supprimer les serveurs de discussion
  qu'il possède.
- Le journal de modération garde 90 jours d'actions, visibles par qui a la
  permission « Voir les logs du serveur ».
- Mettez le VPS à jour (`sudo apt update && sudo apt upgrade`) et préférez une clé
  SSH à un mot de passe.

---

## English

`turbocord-server` is a private chat server for the TurboCord application: a
single program, with no database to install. It fits on the smallest VPS you can
rent (1 vCPU, 512 MB of memory). Nobody gets in without an invitation.

**What it does**: guilds, channels, forums and threads, direct and group
messages, roles and permissions, files, reactions, emojis, stickers, polls,
search, presence, scheduled events, webhooks, directory, audit log, two-factor
authentication.
**What it does not**: bots, link previews. Voice and video are [planned](ROADMAP.md), not available yet.

### 1. What you need

- A Linux VPS (Debian or Ubuntu in the examples) and its IP address.
- A domain name, or a subdomain, such as `chat.example.org`.

### 2. The domain name (DNS)

At your domain provider, create a record:

| Type | Name | Value |
|---|---|---|
| `A` | `chat` | the IPv4 address of the VPS |
| `AAAA` | `chat` | its IPv6 address if it has one; otherwise create nothing |

With a version of Docker older than 27, do not create the `AAAA` record: all the
visitors coming over IPv6 would seem to have the same address, and share the limits
meant for one.

Wait a few minutes, then check: `ping chat.example.org` must show the address of
the VPS. Until it does, the HTTPS certificate will be refused.

### 3. The firewall

Ports 443 (required) and 80 (redirection to HTTPS) must be open, on the VPS and
in the hosting provider's panel if it has a firewall of its own.

```sh
sudo ufw allow OpenSSH     # or you lose access to the VPS
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw enable
```

### 4. Install and start

#### With Docker (easiest)

[Install Docker](https://docs.docker.com/engine/install/), then:

```sh
git clone https://github.com/loicdelaunay/TurboCord
cd TurboCord/deploy
echo "TURBOCORD_DOMAIN=chat.example.org" > .env
docker compose run --rm server init --owner alice
docker compose up -d
```

The domain name is required here: without one the server only listens inside its
container, where nothing reaches it. Already a reverse proxy, or no domain? See
[Behind a reverse proxy](#behind-a-reverse-proxy-nginx-caddy-traefik).

#### Without Docker

Copy the `turbocord-server` program to `/usr/local/bin` (from the *Releases* page
of the project, or built with `cargo build --release -p turbocord-server`), then,
from the directory of the project:

```sh
sudo useradd --system --home /var/lib/turbocord --shell /usr/sbin/nologin turbocord
sudo install -d -o turbocord -g turbocord -m 750 /etc/turbocord /var/lib/turbocord
sudo -u turbocord turbocord-server --config /etc/turbocord/turbocord-server.toml init \
    --owner alice --domain chat.example.org --data-dir /var/lib/turbocord
sudo cp deploy/turbocord-server.service /etc/systemd/system/
sudo systemctl enable --now turbocord-server
```

### 5. The first account

The `init` command creates the account `alice`, which administers the server, and
prints **only once**:

- its password, to be changed later in the application;
- an invitation for 10 people, valid for 7 days.

In TurboCord: *Add a server* → `chat.example.org` → log in.

Nothing answers? Read the log: `docker compose logs server`, or
`journalctl -u turbocord-server`. A line `certificate: … DeployedNewCert` means
that HTTPS works. An error there almost always comes from the DNS (step 2) or
from port 443 (step 3).

### 6. Invite people

In the application, whoever administers the server needs no terminal: *Invite
people* offers to let the link open an account too, and *Settings* → *Invitations
to the server* lists and revokes those invitations. Or, from the command line:

```sh
docker compose exec server turbocord-server invite create --uses 5 --days 7
# or
sudo -u turbocord turbocord-server --config /etc/turbocord/turbocord-server.toml invite create --uses 5
```

Give your guests the address of the server and the code printed: they enter both
when creating their account. With `--guild IDENTIFIER` they also join a guild.
Once registered, members invite each other to guilds as on Discord. For those
invitations to be enough to create an account too, set `guild_invites = true` in
`[registration]`.

Forgotten password: `… user reset-password alice` prints a new one and signs
every device of the account out. Lost phone and backup codes: `… user reset-2fa
alice` turns two-factor authentication off. Someone to keep out: `… user disable
bob` closes the account without touching its messages, and `… user enable bob`
opens it again.

### 7. Back up

```sh
# Docker: the copy ends up in ./backup
docker compose exec server turbocord-server backup /data/backup
docker compose cp server:/data/backup/. ./backup
# Without Docker
sudo -u turbocord turbocord-server --config /etc/turbocord/turbocord-server.toml backup /var/lib/turbocord/backup
```

The server can keep running. Running the command again to the same directory only
copies new files. **Keep a copy somewhere else than on the VPS**, and treat it as
a secret: it holds every message.

To restore: stop the server, delete `turbocord.db`, `turbocord.db-wal` and
`turbocord.db-shm` from the data directory, put back `turbocord.db` and `files/`
from the backup (owned by `turbocord`), and start again.

### 8. Update

Back up first: the database is converted when a new version starts, and the
previous one can no longer read it.

```sh
docker compose pull && docker compose up -d
# Without Docker: replace /usr/local/bin/turbocord-server, then
sudo systemctl restart turbocord-server
```

### 9. Good to know

- A guild can be shown in the directory (*Discover*): anyone with an account can
  then join it without an invitation.
- Whoever administers the VPS can read every message: they are not encrypted in
  the database. Choose your guests, and tell them who hosts.
- A file that was sent stays reachable by whoever has its link, even after
  leaving the channel, until the message is deleted.
- The address of a webhook lets anyone write in its channel without an account:
  it is a secret. Pictures in the messages it sends are not shown.
- Members can delete their account in the application. Their messages stay,
  without their name; they first have to hand over or delete the guilds they own.
- The audit log keeps 90 days of actions, visible to whoever has the "View Audit
  Log" permission.
- Keep the VPS up to date (`sudo apt update && sudo apt upgrade`) and prefer an
  SSH key to a password.

---

## Reference

Every setting is described in
[`turbocord-server.example.toml`](../deploy/turbocord-server.example.toml). Each
can also be an environment variable: `TURBOCORD_NAME`, or
`TURBOCORD_LIMITS__FILE_MB` for `file_mb` in `[limits]`. Environment variables win.

### Commands

| Command | Purpose |
|---|---|
| `run` | Start the server. |
| `init --owner NAME [--domain D] [--email E] [--data-dir DIR] [--guild NAME]` | Write the configuration, create the first account, a guild and an invitation. |
| `user add NAME [--admin]` | Create an account without an invitation. |
| `user reset-password NAME` | New password, every device signed out. |
| `user disable NAME`, `user enable NAME` | Keep someone out, or let them in again. |
| `user reset-2fa NAME` | Turn two-factor authentication off for someone who lost their codes. |
| `invite create [--uses N] [--days N] [--guild ID]` | Invitation to register. |
| `backup DIRECTORY` | Copy all data, even while the server runs. |

`init`, `user add` and `user reset-password` print a generated password; with
`--password-stdin` they read yours from the standard input instead.

### Behind a reverse proxy (nginx, Caddy, Traefik)

```toml
domain = "chat.example.org"
tls = "off"
bind = "127.0.0.1:3080"
trusted_proxies = ["127.0.0.1/32"]
```

The proxy must provide HTTPS, pass WebSocket upgrades on `/`, set
`X-Forwarded-For`, and accept bodies as large as `file_mb`. Without
`trusted_proxies`, everyone behind it shares the limits of one address: the
attempts to log in, and 256 connections. With Caddy:

```
chat.example.org {
    reverse_proxy 127.0.0.1:3080
}
```

The server refuses to listen for unencrypted HTTP on anything but the local
machine unless `allow_plain_http = true`: needed in a container, dangerous on any
other network.

#### In a container

Without automatic HTTPS the server listens on `127.0.0.1:3080`, which inside a
container is the container itself: publishing the port is not enough. Listen on
every address of the container, and publish the port to the local machine only:

```yaml
    environment:
      TURBOCORD_DOMAIN: chat.example.org
      TURBOCORD_TLS: "off"
      TURBOCORD_BIND: 0.0.0.0:3080
      TURBOCORD_ALLOW_PLAIN_HTTP: "true"
      # Where the proxy comes from: here, the networks of Docker.
      TURBOCORD_TRUSTED_PROXIES: '["172.16.0.0/12"]'
    ports:
      - "127.0.0.1:3080:3080"
```

To try it at home without a domain, replace `TURBOCORD_DOMAIN` with
`TURBOCORD_PUBLIC_URL: http://192.168.1.2:3080`, the address of the machine on your
network, and publish `"3080:3080"`. Everything then travels unencrypted.

### Data directory

| Path | Content |
|---|---|
| `turbocord.db`, `-wal`, `-shm` | SQLite database. Never copy it while the server runs: use `backup`. |
| `files/` | Attachments, under random names. |
| `cache/` | Resized pictures, up to 256 MB. Can be deleted. |
| `acme/` | HTTPS account and certificate. Secret. |
