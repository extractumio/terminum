# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-312 AC-313. No external accounts, sockets or provider requests."""
import base64
import email.policy
import hashlib
import hmac
import json
from email.parser import BytesParser
from pathlib import Path
import sqlite3
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "hub"))
import bridge
from providers import Slack, Gmail, Jira, Refused, envelope
sys.path.pop(0)


def unseen(_):
    return False


def poll(adapter, cursor=None):
    rows = []
    for batch, checkpoint in adapter.poll(cursor, unseen):
        rows.extend(batch)
    return rows, checkpoint


class Hub(unittest.TestCase):
    def test_slack(self):
        writes = []
        identity = dict(ok=True, team_id="T1", user_id="U1")

        def api(path, body=None):
            if "auth.test" in path:
                return identity
            if "history" in path:
                return dict(ok=True, messages=[dict(ts="2.0", user="U1"), dict(ts="1.0", text="Hello", user="U2")])
            if "replies" in path:
                return dict(ok=True, messages=[dict(ts="1.0"), dict(ts="3.0", thread_ts="1.0", text="Ping", user="U2")])
            writes.append(body)
            return dict(ok=True, ts="4.0")

        adapter = Slack(dict(team="T1", user="U1", channels=["C1"], threads={"C1": ["1.0"]}, write=True, since=0), api)
        rows, cursor = poll(adapter)
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[1][0]["thread_key"], rows[0][0]["thread_key"])
        self.assertEqual(cursor, {"C1": "2.0", "C1/1.0": "3.0"})
        adapter.deliver(rows[1][1], {"value": "OK"})
        self.assertEqual((writes[0]["channel"], writes[0]["thread_ts"]), ("C1", "1.0"))
        identity["team_id"] = "T2"
        with self.assertRaises(Refused):
            adapter.deliver(rows[0][1], {"value": "OK"})
        self.assertEqual(len(writes), 1)

    def test_jira(self):
        writes = []
        fields = dict(summary="Report", updated="1", status={"name": "Open"})
        comment = dict(author=dict(accountId="other", displayName="Team"), id="42", body=dict(type="text", text="Test"))

        def api(path, body=None):
            if "search/jql" in path:
                return {"issues": [dict(id="7", key="APP-1", fields=fields)]}
            if "startAt" in path:
                return dict(total=2, comments=[comment, dict(comment, visibility={"type": "role"})])
            if path.endswith("myself"):
                return dict(accountId="operator")
            if path.endswith("/42"):
                return comment
            if "fields=" in path:
                return dict(key="APP-1")
            writes.append((path, body))
            return {"id": "43"}

        adapter = Jira(dict(cloud="tenant", account="operator", jql="project = APP", write=True), api)
        rows, cursor = poll(adapter)
        self.assertEqual(len(rows), 2)
        self.assertEqual(poll(adapter, cursor)[0], [])
        fields.update(updated="2", status={"name": "Closed"})
        _, cursor = poll(adapter, cursor)
        fields.update(updated="3", status={"name": "Open"})
        self.assertNotEqual(poll(adapter, cursor)[0][0][0]["event_id"], rows[0][0]["event_id"])
        adapter.deliver(rows[1][1], {"value": "Thanks"})
        self.assertTrue(writes[0][0].endswith("/issue/7/comment"))
        comment["visibility"] = {"type": "role"}
        with self.assertRaises(Refused):
            adapter.deliver(rows[1][1], {"value": "Private"})
        self.assertEqual(len(writes), 1)

    def test_mail(self):
        writes = []
        recipient = "team@example.com"

        def api(path, body=None):
            if path.endswith("profile"):
                return dict(emailAddress="owner@example.com")
            if path.endswith("send"):
                writes.append(body)
                return dict(id="sent")
            if "messages?" in path:
                return dict(messages=[dict(id="second"), dict(id="first")])
            if "/first?" in path:
                raise bridge.Oversize()
            raw = (f"From: service@example.com\r\nReply-To: {recipient}\r\nSubject: Build\r\n"
                   "Message-ID: <b@example.com>\r\nContent-Type: text/plain\r\n\r\nReady").encode()
            return dict(id="second", labelIds=["INBOX"], threadId="t", raw=base64.urlsafe_b64encode(raw).decode())

        adapter = Gmail(dict(address="owner@example.com", write=True), api)
        rows, _ = poll(adapter)
        self.assertEqual(rows[0][0]["response"]["kind"], "none")
        self.assertEqual(rows[1][0]["text"], "Ready")
        adapter.deliver(rows[1][1], {"value": "OK"})
        self.assertEqual(writes[0]["threadId"], "t")
        sent = BytesParser(policy=email.policy.default).parsebytes(base64.urlsafe_b64decode(writes[0]["raw"]))
        self.assertEqual((sent["To"], sent["In-Reply-To"], sent["Subject"]), (recipient, "<b@example.com>", "Build"))
        recipient = "other@example.com"
        with self.assertRaises(Refused):
            adapter.deliver(rows[1][1], {"value": "OK"})
        recipient += ", team@example.com"
        self.assertEqual(poll(adapter)[0][1][0]["response"]["kind"], "none")
        self.assertEqual(len(writes), 1)

    def test_journal(self):
        db = sqlite3.connect(":memory:")
        self.addCleanup(db.close)
        db.execute("CREATE TABLE events(ref TEXT PRIMARY KEY,id TEXT,body TEXT,dest TEXT)")
        event = envelope("1", "a", "robot", "A\u202eB", "x", "T")
        self.assertEqual(event["title"], "A B")
        with self.assertRaises(OSError):
            bridge.save_event(db, lambda *_: self.fail_send(), event, "T")
        requests = []

        def accept(_, data):
            requests.append(data)
            return {"id": "ok"}

        bridge.save_event(db, accept, dict(event, text="edit"), "X")
        bridge.save_event(db, accept, event, "T")
        self.assertEqual(requests, [event])
        self.assertEqual(db.execute("SELECT dest FROM events").fetchone()[0], json.dumps("T"))
        bridge.save_event(db, accept, dict(event, event_id="2", text="\x01" * 30000), "T")
        self.assertEqual(requests[-1]["response"]["kind"], "none")

    @staticmethod
    def fail_send():
        raise OSError("timeout")

    def test_webhook(self):
        key = "test" * 10
        with self.assertRaises(bridge.Failure):
            bridge.Webhook(dict(endpoint="http://example.com", signing_secret=key), None)
        with patch.object(bridge.socket, "getaddrinfo", return_value=[(0, 0, 0, 0, ("127.0.0.1", 443))]):
            with self.assertRaises(bridge.Failure):
                bridge.public_address("example.com")
        hook = bridge.Webhook(dict(endpoint="https://example.com/decide", signing_secret=key), None)
        calls = []

        def hub(path, data=None):
            calls.append(path)
            if path == "/answers":
                return {"ids": ["m"] if calls.count("/answers") == 1 else []}
            return {"answer": {"id": "a", "value": "hold"}}

        with patch.object(bridge, "public_address", return_value="192.0.2.1"), patch.object(bridge, "request") as send:
            send.side_effect = OSError()
            with self.assertRaises(OSError):
                bridge.deliver(None, hub, hook)
            bridge.deliver(None, hub, hook)
            self.assertEqual(send.call_count, 1)
            _, method, path, headers, body = send.call_args.args
            self.assertEqual((method, path), ("POST", "/decide"))
            data = (headers["Hub-Timestamp"] + ".a.").encode() + body
            self.assertEqual(headers["Hub-Signature"], hmac.new(key.encode(), data, hashlib.sha256).hexdigest())
            self.assertEqual(calls, ["/answers", "/messages/m/claim", "/answers"])
            calls.clear()
            send.side_effect = None
            bridge.deliver(None, hub, hook)
            self.assertEqual(calls[-1], "/messages/m/receipt")


if __name__ == "__main__":
    unittest.main()
