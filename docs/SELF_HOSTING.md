# Hosting your own server

[Français](fr/SELF_HOSTING.md)

`turbocord-server` is a private chat server for the TurboCord application: a
single program, with no database to install. It fits on the smallest VPS you can
rent (1 vCPU, 512 MB of memory). Nobody gets in without an invitation.

**What it does**: guilds, channels, forums and threads, direct and group
messages, roles and permissions, files, reactions, emojis, stickers, polls,
search, presence, scheduled events, webhooks, directory, audit log, two-factor
authentication.
**What it does not do**: bots, link previews. Voice channels are there, and the
server carries screens and cameras; the application does not show them yet: see
the [plan](VOICE.md).

## 1. What you need

- A Linux VPS (Debian or Ubuntu in the examples) and its IP address.
- A domain name, or a subdomain, such as `chat.example.org`.

## 2. The domain name (DNS)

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

## 3. The firewall

Ports 443 (required) and 80 (redirection to HTTPS) must be open, on the VPS and
in the hosting provider's panel if it has a firewall of its own. Voice also needs
port 443 in **UDP**, which is a separate line in every firewall.

```sh
sudo ufw allow OpenSSH     # or you lose access to the VPS
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw allow 443/udp     # voice
sudo ufw enable
```

## 4. Install and start

### With Docker (easiest)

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

### Without Docker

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

## 5. The first account

The `init` command creates the account `alice`, which administers the server, and
prints **only once**:

- its password, to be changed later in the application;
- an invitation for 10 people, valid for 7 days.

In TurboCord: *Add a server* → `chat.example.org` → log in.

Nothing answers? Read the log: `docker compose logs server`, or
`journalctl -u turbocord-server`. A line `certificate: … DeployedNewCert` means
that HTTPS works. An error there almost always comes from the DNS (step 2) or
from port 443 (step 3). A line `voice channels are off` says that something else
already uses port 443 in UDP: see [Voice](#voice).

Every new guild has a voice channel, *General*: join it from two places to try it.

## 6. Invite people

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

## 7. Back up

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

## 8. Update

Back up first: the database is converted when a new version starts, and the
previous one can no longer read it.

```sh
docker compose pull && docker compose up -d
# Without Docker: replace /usr/local/bin/turbocord-server, then
sudo systemctl restart turbocord-server
```

## 9. Good to know

- A guild can be shown in the directory (*Discover servers*): anyone with an account can
  then join it without an invitation.
- Whoever administers the VPS can read every message: they are not encrypted in
  the database. Calls are encrypted from end to end: the server only passes on sounds
  that it cannot play. Choose your guests, and tell them who hosts.
- A file that was sent stays reachable by whoever has its link, even after
  leaving the channel, until the message is deleted.
- The address of a webhook lets anyone write in its channel without an account:
  it is a secret. Pictures in the messages it sends are not shown.
- Members can delete their account in the application. Their messages stay,
  without their name; they first have to hand over or delete the guilds they own.
- The audit log keeps 90 days of actions, visible to whoever has the "View audit
  log" permission.
- Keep the VPS up to date (`sudo apt update && sudo apt upgrade`) and prefer an
  SSH key to a password.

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
| `check` | Say what is wrong with the voice port and its address. |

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
      # Voice goes round the proxy, which may already have 443 in UDP.
      TURBOCORD_VOICE__PORT: 50000
    ports:
      - "127.0.0.1:3080:3080"
      - "50000:50000/udp"
```

To try it at home without a domain, replace `TURBOCORD_DOMAIN` with
`TURBOCORD_PUBLIC_URL: http://192.168.1.2:3080`, the address of the machine on your
network, and publish `"3080:3080"`. Everything then travels unencrypted.

### Voice

Sound goes straight to the server over **UDP**, on one port whatever the number of channels: 443
unless told otherwise. With the installation above, nothing is to be configured. Three things have
to be true:

1. **UDP 443 is open** in the firewall of the VPS (`sudo ufw allow 443/udp`) *and* in the panel of
   the hosting provider, where TCP and UDP are often two separate rules.
2. **Nothing else holds that port.** A proxy with HTTP/3 does: see below.
3. **The domain leads to the VPS itself**, not to a service such as Cloudflare.

The server says what it can see of this by itself:

```sh
docker compose exec server turbocord-server check
# or
sudo turbocord-server --config /etc/turbocord/turbocord-server.toml check
```

```
ok     UDP port 443 is held by the server, which is running
ok     packets go to 203.0.113.7, an address of this machine
look   a firewall cannot be seen from here: UDP 443 must be open on this machine and at its host. …
```

`WRONG` is to be corrected, `look` is for you to judge. It asks nobody but the DNS. A firewall can
only be seen from outside: join a voice channel from another network, such as a phone's shared
connection, then read the log. A line `voice: someone goes through HTTPS, … and nobody was ever
reached over UDP` means that the port is closed.

**Networks that block UDP**, in some companies and hotels, still work: after a second and a half
without an answer, or up to five during a call, the application goes through a WebSocket on the
HTTPS port (`/voice/tunnel`), as encrypted as before and with the same limits. The sound is then
less steady: over HTTPS, one lost packet delays the next ones, and what is more than 0.2 s late is
dropped. The application comes back to UDP by itself. That is a rescue: with the port closed for
everybody, everybody hears worse, and each person costs the processor
[about five times more](VOICE.md#budget).

#### Settings

```toml
[voice]
enabled = true
port = 443
# address = "203.0.113.7"
people = 100
people_per_channel = 25
ring_seconds = 30
total_mbps = 80
# Screens and cameras
streams = 10
streams_per_channel = 3
video_width = 1920
video_height = 1080
video_framerate = 30
video_kbps = 4000
```

- **Another port**: with Docker, a line `TURBOCORD_VOICE__PORT=50000` in `.env`; otherwise `port`.
  Open the same number in UDP in the firewalls. Applications learn it from the server.
- **When the domain does not lead to the server itself**, because it goes through a service such as
  Cloudflare, give the address of the server in `address`. The address of the VPS is then visible
  to your members.
- **Bandwidth** is what runs out first. Three people talking at once take about 3 Mb/s in a channel
  of 10, 7 in a channel of 25, 14 with 50 (calculated). Processor and memory hardly count: see
  the [measures](VOICE.md#budget).
- **Video** takes far more: 4.3 Mb/s for each person who watches a screen at 4 Mb/s, thus 43 with 10
  of them (calculated). `total_mbps` is what all calls may send together: set it to about nine tenths
  of what your line sends. When videos would need more, everybody sees them at a lower rate, then
  new viewers are refused; sound comes first and is never lowered.
- `streams` is how many screens may be shared at once on the whole server, `streams_per_channel` in
  one channel; 0 for none. They do not count cameras, which the permission *Video* of a role or of a
  channel allows or forbids, like screens.
- `video_width`, `video_height`, `video_framerate` and `video_kbps` are the best that anyone may send,
  up to 3840 × 2160, 60 pictures a second and 20000 kb/s. Applications are told of it. The server
  counts what passes, and refuses a video that announces a larger size; it cannot see the size inside
  an encrypted picture, only its weight. Cameras stay at 1280 × 720 at most.
- `people_per_channel` limits every channel, 99 at most. Each arrival or departure changes the keys
  of everyone in the channel, which weighs more and more as it grows.
- Someone who arrives in a full channel gets no answer, as on Discord.
- `ring_seconds` is how long a private call rings at someone who does not answer, 120 at most. Whoever
  calls may then wait, or ring again.
- `enabled = false` closes the port, and voice channels can no longer be created, nor anybody called.
- **Buffers of the system.** The server asks for 1 MB, and most systems give 200 kB: enough for
  voice, and little for videos, whose large pictures come as hundreds of packets at once.
  [`turbocord-sysctl.conf`](../deploy/turbocord-sysctl.conf) raises the limit.

A restart ends the calls: clients come back by themselves.

#### Voice behind a reverse proxy

A reverse proxy only passes HTTPS on. Voice packets go round it: open the UDP port on the machine,
and publish it if the server is in a container. **443 in UDP may already belong to the proxy**, for
HTTP/3. Either leave it to the proxy and choose another number, which is the simplest:

```toml
[voice]
port = 50000
```

or turn HTTP/3 off there, and voice keeps 443, which more networks let through:

- Caddy, at the top of the `Caddyfile`: `{ servers { protocols h1 h2 } }`, on several lines;
- nginx: remove the lines `listen … quic`;
- Traefik: remove `http3` from the entry point, and publish `443:443/udp` for this server only.

`trusted_proxies` has to be right: people whose packets do not come from the same address as their
HTTPS connection lose the sound when their network changes, and hear nothing at all with other
applications. With nginx, WebSockets have to be allowed explicitly:

```nginx
map $http_upgrade $connection_upgrade { default upgrade; "" close; }

server {
    listen 443 ssl;
    server_name chat.example.org;
    # ssl_certificate …; ssl_certificate_key …;
    client_max_body_size 25m;

    location / {
        proxy_pass http://127.0.0.1:3080;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
    }
}
```

### Data directory

| Path | Content |
|---|---|
| `turbocord.db`, `-wal`, `-shm` | SQLite database. Never copy it while the server runs: use `backup`. |
| `files/` | Attachments, under random names. |
| `cache/` | Resized pictures, up to 256 MB. Can be deleted. |
| `acme/` | HTTPS account and certificate. Secret. |
