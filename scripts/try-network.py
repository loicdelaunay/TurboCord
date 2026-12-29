#!/usr/bin/env python3
"""Tries calls through networks that are not kind. As root, on Linux:

    cargo build -p turbocord-server && cargo test --no-run -p turbocord-core --test calls
    scripts/try-network.py TARGET/debug/turbocord-server TARGET/debug/…/calls-… [scenario…]

Two computers in network namespaces call each other through a server in a third one. One is behind a
router that translates addresses. The other one is at the end of a line that delays, loses and
blocks. Nothing leaves this machine, and everything goes away at the end.
"""

import heapq, os, random, select, socket, subprocess, sys, tempfile, threading, time

SERVER = "10.77.1.1"
# Of the line: delay each way in ms, losses in %, and when UDP stops and passes again, in s. How long
# the call lasts, or 25 s.
SCENARIOS = {
    "open": dict(delay=20, lost=0, udp=[]),
    "udp-lost": dict(delay=20, lost=5, udp=[]),
    "blocked": dict(delay=20, lost=0, udp=[(0, 999)]),
    "tunnel-lost": dict(delay=20, lost=5, udp=[(0, 999)]),
    "far-tunnel-lost": dict(delay=80, lost=5, udp=[(0, 999)]),
    "stops": dict(delay=20, lost=0, udp=[(12, 999)]),
    "comes-back": dict(delay=20, lost=0, udp=[(0, 12)], seconds=45),
}


def sh(command):
    subprocess.run(command, shell=True, check=True)


class Line(threading.Thread):
    """Carries frames between two interfaces, as badly as asked. Always loses the same ones."""

    def __init__(self, a, b):
        super().__init__(daemon=True)
        self.ends = [socket.socket(socket.AF_PACKET, socket.SOCK_RAW, socket.htons(3)) for _ in (a, b)]
        for end, name in zip(self.ends, (a, b)):
            end.bind((name, 0))
        self.set(SCENARIOS["open"])

    def set(self, scenario):
        self.random, self.scenario, self.begun = random.Random(7), scenario, time.monotonic()

    def run(self):
        waiting, count = [], 0
        while True:
            now = time.monotonic()
            while waiting and waiting[0][0] <= now:
                _, _, to, frame = heapq.heappop(waiting)
                try:
                    to.send(frame)
                except OSError:
                    pass
            ready, _, _ = select.select(self.ends, [], [], waiting[0][0] - now if waiting else None)
            for end in ready:
                frame, address = end.recvfrom(65536)
                if address[2] == socket.PACKET_OUTGOING:
                    continue
                now, s = time.monotonic(), self.scenario
                is_ip, is_udp = frame[12:14] == b"\x08\x00", frame[12:14] == b"\x08\x00" and frame[23] == 17
                blocked = is_udp and any(a <= now - self.begun < b for a, b in s["udp"])
                if blocked or (is_ip and self.random.random() * 100 < s["lost"]):
                    continue
                count += 1
                to = self.ends[1 - self.ends.index(end)]
                heapq.heappush(waiting, (now + s["delay"] / 1000, count, to, frame))


def build():
    for name in ("vps", "home", "office"):
        sh(f"ip netns add tc-{name}; ip -n tc-{name} link set lo up")
    # Here: the Internet, then the router of the first one.
    for name, far, near in (("vps", SERVER, "10.77.1.254"), ("home", "192.168.77.2", "192.168.77.1")):
        sh(f"ip link add tc-{name} type veth peer name eth0 netns tc-{name}")
        sh(f"ip addr add {near}/24 dev tc-{name}; ip link set tc-{name} up")
        sh(f"ip -n tc-{name} addr add {far}/24 dev eth0; ip -n tc-{name} link set eth0 up")
        sh(f"ip -n tc-{name} route add default via {near}")
    # The line of the second one ends in two interfaces that only our program joins.
    sh("ip link add tc-line-a type veth peer name tc-net; ip link add tc-line-b type veth peer name eth0 netns tc-office")
    sh("ip addr add 10.77.2.254/24 dev tc-net; for i in tc-net tc-line-a tc-line-b; do ip link set $i up; done")
    sh("ip -n tc-office addr add 10.77.2.1/24 dev eth0; ip -n tc-office link set eth0 up")
    sh("ip -n tc-office route add default via 10.77.2.254")
    # Whole and correct frames, as on a cable.
    for where in ("", "ip netns exec tc-office ", "ip netns exec tc-vps "):
        name = "eth0" if where else "tc-net"
        sh(f"{where}ethtool -K {name} tx off tso off gso off gro off > /dev/null 2>&1 || true")
    sh("sysctl -qw net.ipv4.ip_forward=1; iptables -t nat -A POSTROUTING -s 192.168.77.0/24 ! -o tc-home -j MASQUERADE")


def main():
    # Everything below lives in a namespace of its own: nothing of this machine changes.
    if os.environ.get("TRY_NETWORK") != "inside":
        inside = dict(os.environ, TRY_NETWORK="inside")
        # `ip netns` needs a folder to name its namespaces in, which is not shared either.
        prepare = 'mount -t tmpfs none /var/run 2>/dev/null || mount -t tmpfs none /run; ip link set lo up; exec "$@"'
        sys.exit(subprocess.run(["unshare", "-nm", "sh", "-c", prepare, "sh", sys.executable, *sys.argv], env=inside).returncode)
    server, calls, *wanted = sys.argv[1:]
    build()
    line = Line("tc-line-a", "tc-line-b")
    line.start()
    folder = tempfile.mkdtemp()
    settings = dict(
        os.environ,
        TURBOCORD_CONFIG=f"{folder}/server.toml",
        TURBOCORD_DATA_DIR=f"{folder}/data",
        TURBOCORD_BIND="0.0.0.0:3080",
        TURBOCORD_PUBLIC_URL=f"http://{SERVER}:3080",
        TURBOCORD_ALLOW_PLAIN_HTTP="true",
        TURBOCORD_VOICE__PORT="50443",
        NO_COLOR="1",
    )
    open(f"{folder}/server.toml", "w").close()
    vps = ["ip", "netns", "exec", "tc-vps"]

    def admin(*arguments):
        done = subprocess.run([*vps, server, *arguments], env=settings, input="correct horse battery", text=True, stdout=subprocess.PIPE, check=True)
        return done.stdout

    admin("init", "--owner", "alice", "--password-stdin")
    running = subprocess.Popen([*vps, server, "run"], env=settings)
    try:
        time.sleep(1)
        print(subprocess.run([*vps, server, "check"], env=settings, text=True, stdout=subprocess.PIPE).stdout)
        channel = prepare_accounts(vps, admin)
        for name in wanted or SCENARIOS:
            print(f"\n=== {name}: {SCENARIOS[name]}", flush=True)
            line.set(SCENARIOS[name])
            people = [("home", "alice", 0), ("office", "bob", 1)]
            seconds = SCENARIOS[name].get("seconds", 25)
            started = [call(calls, channel, seconds, *person) for person in people]
            for (place, _, _), one in zip(people, started):
                said = one.communicate()[0]
                print(*(f"{place:7}{text}" for text in said.splitlines() if text.startswith(("at ", "hears", "test "))), sep="\n")
    finally:
        running.terminate()
        running.wait()


def call(calls, channel, seconds, place, user, tone):
    env = dict(
        os.environ,
        CALL_SERVER=f"http://{SERVER}:3080",
        CALL_CHANNEL=channel,
        CALL_USER=user,
        CALL_PASSWORD="correct horse battery",
        CALL_TONE=str(tone),
        CALL_SECONDS=os.environ.get("CALL_SECONDS", str(seconds)),
    )
    command = ["ip", "netns", "exec", f"tc-{place}", calls, "another_implementation", "--ignored", "--nocapture"]
    return subprocess.Popen(command, env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


def prepare_accounts(vps, admin):
    """Bob joins the guild of alice. Returns its voice channel."""
    import json

    admin("user", "add", "bob", "--password-stdin")

    def ask(method, path, token=None, body=None):
        command = [*vps, "curl", "-sS", "--noproxy", "*", "-X", method, f"http://{SERVER}:3080/api/v9{path}"]
        command += ["-H", "content-type: application/json"] + (["-H", f"authorization: {token}"] if token else [])
        command += ["-d", json.dumps(body)] if body is not None else []
        return json.loads(subprocess.run(command, stdout=subprocess.PIPE, check=True).stdout)

    login = lambda name: ask("POST", "/auth/login", None, {"login": name, "password": "correct horse battery"})["token"]
    alice, bob = login("alice"), login("bob")
    guild = ask("GET", "/users/@me/guilds", alice)[0]["id"]
    channels = ask("GET", f"/guilds/{guild}/channels", alice)
    voice = next(c["id"] for c in channels if c["type"] == 2)
    invite = ask("POST", f"/channels/{voice}/invites", alice, {})
    ask("POST", f"/invites/{invite['code']}", bob, {})
    return voice


main()
