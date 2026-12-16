#!/usr/bin/env python3
# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-312, AC-313. Run an operator-configured adapter on the Hub machine. Read one JSON record from stdin."""
import contextlib
import hashlib
import hmac
import http.client
import ipaddress
import json
import os
from pathlib import Path
import socket
import sqlite3
import sys
import time
from urllib.parse import urlsplit

from providers import Gmail, Jira, Slack, Refused


class Failure(Exception):
    """Only fixed diagnostic strings go to stderr."""


class Oversize(ValueError):
    """The provider returned a message above the per-exchange limit."""


class Local(http.client.HTTPConnection):
    def __init__(self, path):
        super().__init__("localhost", timeout=10)
        self.path = path

    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(self.timeout)
        self.sock.connect(str(self.path))


def request(conn, method, path, headers, body=None, *, receipt=False):
    """One bounded exchange. No redirects, retries, proxy environment or URL credentials."""
    with contextlib.closing(conn):
        conn.request(method, path, body=body, headers=headers)
        response = conn.getresponse()
        if response.status >= 400 and response.status < 500:
            raise Failure(f"Request refused (HTTP {response.status}). Check access and provider limits.")
        if not 200 <= response.status < 300:
            raise OSError("unconfirmed")
        if receipt:
            return
        data = response.read(8_000_001)
        if len(data) > 8_000_000:
            raise Oversize("Message exceeds the bridge limit.")
        return json.loads(data)


def client(token, send):
    def call(path, payload=None):
        data = None if payload is None else json.dumps(payload, ensure_ascii=False).encode()
        headers = {"Content-Type": "application/json", "Authorization": "Bearer " + token}
        return send("POST" if data is not None else "GET", path, headers, data)
    return call


def public_address(host):
    addresses = [ipaddress.ip_address(a[4][0]) for a in socket.getaddrinfo(host, 443, type=socket.SOCK_STREAM)]
    if not addresses or any(not ip.is_global or ip.is_multicast for ip in addresses):
        raise Failure("Webhook requires a public address.")
    return str(addresses[0])


class Webhook:
    """The owner fixes one endpoint for this connection. The event cannot select or alter it."""
    def __init__(self, config, _api):
        u = urlsplit(config["endpoint"])
        if (u.scheme != "https" or not u.hostname or u.username is not None or u.password is not None
                or u.port not in (443, None) or u.query or u.fragment or u.path.startswith("//")):
            raise Failure("Use an HTTPS destination on port 443 without credentials, query or fragment.")
        self.host = u.hostname
        self.path = u.path or "/"
        self.key = config["signing_secret"].encode()
        if len(self.key) < 32:
            raise Failure("Use a signing secret of at least 32 bytes.")

    def deliver(self, message_id, answer):
        conn = http.client.HTTPSConnection(self.host, timeout=15)
        address = public_address(self.host)
        # Keep the original TLS name. Connect only to the address we validated.
        conn._create_connection = lambda _pair, timeout, *_: socket.create_connection((address, 443), timeout)
        stamp = str(int(time.time()))
        body = json.dumps({"id": message_id, "answer": answer}, separators=(",", ":")).encode()
        sig = hmac.new(self.key, (stamp + "." + answer["id"] + ".").encode() + body, "sha256").hexdigest()
        headers = {"Content-Type": "application/json", "Hub-Timestamp": stamp,
                   "Hub-Delivery": answer["id"], "Hub-Signature": sig}
        request(conn, "POST", self.path, headers, body, receipt=True)


def save_event(db, hub, event, destination):
    """Preserve the exact envelope before POST so a crash repeats the same bytes and routing."""
    if len(json.dumps(event, ensure_ascii=False).encode()) > 65536:
        event = dict(event, text="Content omitted because it exceeds the Hub limit. Open the original to reply.",
                     target="Read only", response={"kind": "none"})
        event.pop("file", None)
        destination = None
    ref = event["event_id"]
    row = db.execute("SELECT id,body FROM events WHERE ref=?", (ref,)).fetchone()
    if row and row[0]:
        return
    if row:
        event = json.loads(row[1])
    else:
        db.execute("INSERT INTO events(ref,body,dest) VALUES(?,?,?)",
                   (ref, json.dumps(event), json.dumps(destination)))
        db.commit()
    result = hub("/messages", event)
    db.execute("UPDATE events SET id=?,body=NULL WHERE ref=?", (result["id"], ref))
    db.commit()


def deliver(db, hub, adapter):
    for mid in hub("/answers")["ids"]:
        if isinstance(adapter, Webhook):
            destination = mid
        else:
            row = db.execute("SELECT dest FROM events WHERE id=?", (mid,)).fetchone()
            if not row:
                raise Failure("No local destination for this answer. Check the original adapter state.")
            destination = json.loads(row[0])
        base = "/messages/" + mid
        # A lost claim or provider receipt stays unconfirmed. Never replay a claim.
        answer = hub(base + "/claim", {})["answer"]
        try:
            adapter.deliver(destination, answer)
        except (Failure, Refused):
            if not isinstance(adapter, Webhook):
                hub(base + "/receipt", {"status": "failed"})
            raise
        hub(base + "/receipt", {"status": "delivered"})


def run(cfg):
    kind = cfg["kind"]
    cls = {"Slack": Slack, "Gmail": Gmail, "Jira": Jira, "Webhook": Webhook}[kind]
    directory = Path(os.environ.get("TM_APP_DIR") or Path(os.environ.get("TM_HOME") or Path.home() / ".terminum") / "state")
    hub = client(cfg.pop("hub_token"), lambda method, path, *args:
                 request(Local(directory / "hub.sock"), method, "/v1" + path, *args))
    probe = hub("/probe")
    if probe["kind"] != kind:
        raise Failure("Wrong connection type.")
    path = directory / ("hub-" + probe["id"] + ".sqlite")
    token = cfg.pop("access_token", "")
    fingerprint = hashlib.sha256(json.dumps({k: v for k, v in cfg.items() if k != "signing_secret"},
                                            sort_keys=True).encode()).hexdigest()
    api = client(token, lambda method, path, *args:
                 request(http.client.HTTPSConnection(cls.host, timeout=20), method, path, *args))
    adapter = cls(cfg, api)
    hub("/bind", {"fingerprint": fingerprint})
    if kind == "Webhook":
        while True:
            deliver(None, hub, adapter)
            if "--once" in sys.argv:
                return
            time.sleep(10)
    with contextlib.closing(sqlite3.connect(path)) as db:
        db.executescript("""
        CREATE TABLE IF NOT EXISTS checkpoint(id INTEGER PRIMARY KEY, cursor TEXT);
        CREATE TABLE IF NOT EXISTS events(ref TEXT PRIMARY KEY, id TEXT UNIQUE, body TEXT, dest TEXT);
        """)
        def known(ref):
            return db.execute("SELECT 1 FROM events WHERE ref=? AND id IS NOT NULL", (ref,)).fetchone() is not None

        while True:
            deliver(db, hub, adapter)
            adapter.check()
            for body, dest in db.execute("SELECT body,dest FROM events WHERE id IS NULL").fetchall():
                save_event(db, hub, json.loads(body), json.loads(dest))
            row = db.execute("SELECT cursor FROM checkpoint WHERE id=1").fetchone()
            for events, checkpoint in adapter.poll(json.loads(row[0]) if row else None, known):
                for event, destination in events:
                    save_event(db, hub, event, destination)
                if checkpoint is not None:
                    db.execute("INSERT OR REPLACE INTO checkpoint VALUES(1,?)", (json.dumps(checkpoint),))
                    db.commit()
            if "--once" in sys.argv:
                break
            time.sleep(65)


if __name__ == "__main__":
    os.umask(0o077)
    try:
        run(json.loads(sys.stdin.readline()))
    except (Failure, Refused) as error:
        sys.exit(str(error))
    except Exception as error:
        sys.exit(f"Hub adapter stopped ({type(error).__name__}). Check configuration, access and connectivity. "
                 "Review unconfirmed responses before retrying.")
