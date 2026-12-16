# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""AC-312. Small polling adapters for explicitly selected resources. No provider URLs come from content."""
import base64
import email.errors
import email.policy
import unicodedata
import re
import time
from email.message import EmailMessage
from email.parser import BytesParser
from urllib.parse import urlencode


class Refused(Exception):
    """Known refusal before a write, or a provider's explicit negative result."""


def require(condition):
    if not condition:
        raise Refused("Source identity, audience or access could not be verified.")


def segment(value):
    require(re.fullmatch(r"[a-zA-Z0-9_-]+", value))
    return value


def short(value, limit=450):
    clean = "".join(" " if unicodedata.category(c) in ("Cc", "Cf", "Cs") else c for c in str(value))
    return " ".join(clean.split()).encode()[:limit].decode(errors="ignore") or "(empty)"


def envelope(ref, thread, author, title, body, target, **scores):
    text = body.replace("\x00", "").strip() or "(empty message)"
    if len(text.encode()) > 32000:
        text = text.encode()[:32000].decode(errors="ignore") + "… (truncated)"
    if target and short(target, 512) != target:
        target = None
    return dict(event_id=ref, thread_key=thread, author=short(author), title=short(title), text=text,
                target=target or "Read only", response={"kind": "text" if target else "none"}, **scores)


class Slack:
    host = "slack.com"

    def __init__(self, cfg, api):
        self.api = api
        self.channels = [segment(c) for c in cfg["channels"]]
        self.user, self.team = segment(cfg["user"]), segment(cfg["team"])
        self.since = str(cfg.get("since", int(time.time())))
        self.write = cfg.get("write") is True
        self.threads = cfg.get("threads", {})
        require(self.channels and all(c in self.channels for c in self.threads))

    def call(self, method, params=None, post=False):
        result = self.api("/api/" + method + ("?" + urlencode(params) if params and not post else ""),
                          params if post else None)
        require(result.get("ok"))
        return result

    def check(self):
        me = self.call("auth.test")
        require(me["team_id"] == self.team and me["user_id"] == self.user and not me.get("bot_id"))

    def normalize(self, channel, msg):
        ts = msg["ts"]
        root = msg.get("thread_ts", ts)
        require(re.fullmatch(r"[0-9]+\.[0-9]+", root))
        direct = channel.startswith("D")
        author = msg.get("user") or msg.get("bot_id") or "Slack"
        text = msg.get("text", "")
        address = f"{self.team} · {channel} · thread {root} as {self.user}"
        target = address if self.write and not msg.get("bot_id") else None
        thread = channel if direct else channel + "/" + root
        return envelope(channel + "/" + ts, thread, author, text[:110] or channel, text, target,
                        urgency=2 if direct or f"<@{self.user}>" in text else 1), [channel, root]

    def poll(self, cursor, known):
        cursor = dict(cursor or {})
        streams = [(c, None) for c in self.channels]
        streams.extend((c, ts) for c, roots in self.threads.items() for ts in roots)
        for channel, root in streams:
            key = channel if root is None else channel + "/" + root
            start = cursor.get(key, self.since)
            args = {"channel": channel, "oldest": start, "limit": 100}
            if root is not None:
                require(re.fullmatch(r"[0-9]+\.[0-9]+", root))
                args["ts"] = root
            messages = []
            while True:
                data = self.call("conversations.replies" if root else "conversations.history", args)
                messages.extend(m for m in data["messages"] if m["ts"] != root and float(m["ts"]) > float(start))
                nxt = data.get("response_metadata", {}).get("next_cursor")
                if not nxt:
                    require(not data.get("has_more"))
                    break
                args["cursor"] = nxt
            messages.sort(key=lambda m: float(m["ts"]))
            events = [self.normalize(channel, m) for m in messages if m.get("user") != self.user
                      and m.get("subtype") in (None, "bot_message", "file_share")]
            cursor[key] = messages[-1]["ts"] if messages else start
            yield events, cursor

    def deliver(self, destination, answer):
        channel, root = destination
        require(self.write and channel in self.channels)
        self.check()
        data = self.call("conversations.replies", {"channel": channel, "ts": root, "limit": 1})
        require(data["messages"] and data["messages"][0]["ts"] == root)
        receipt = self.call("chat.postMessage", {"channel": channel, "thread_ts": root, "text": answer["value"],
                            "reply_broadcast": False, "mrkdwn": False, "unfurl_links": False, "unfurl_media": False}, True)
        if not receipt.get("ts"):
            raise OSError("Unconfirmed send")


def adf_text(node):
    if node.get("type") == "text":
        return node.get("text", "")
    if node.get("type") == "mention":
        return node.get("attrs", {}).get("text", "@mention")
    return "".join(adf_text(child) for child in node.get("content", [])) + (
        "\n" if node.get("type") in ("paragraph", "hardBreak") else "")


class Jira:
    host = "api.atlassian.com"

    def __init__(self, cfg, api):
        self.api = api
        self.account = cfg["account"]
        self.cloud = segment(cfg["cloud"])
        self.root = "/ex/jira/" + self.cloud + "/rest/api/3/"
        self.jql = cfg["jql"]
        self.write = cfg.get("write") is True
        self.high = cfg.get("high_priority_ids", [])

    def check(self):
        require(self.api(self.root + "myself")["accountId"] == self.account)

    def comments(self, issue):
        start = 0
        while True:
            result = self.api(self.root + "issue/" + issue + "/comment?startAt=" + str(start))
            yield from result["comments"]
            start += len(result["comments"])
            if start >= result["total"]:
                return
            require(result["comments"])

    def normalize(self, item, comment):
        issue = segment(item["id"])
        fields = item["fields"]
        key = item["key"]
        ref = issue + "/" + segment(comment["id"])
        target = f"{self.cloud} · {key} · all issue readers as {self.account}" if self.write else None
        severity = 2 if (fields.get("priority") or {}).get("id") in self.high else 1
        return envelope(ref, issue, comment["author"]["displayName"], key + " · " + fields["summary"],
                        adf_text(comment["body"]), target, severity=severity), [issue, key, comment["id"]]

    def poll(self, cursor, known):
        # Reconcile the JQL result, fetching comments only for new issue versions.
        checkpoint = {}
        args = {"jql": self.jql, "fields": ["summary", "priority", "updated", "status"], "maxResults": 50}
        while True:
            page = self.api(self.root + "search/jql", args)
            for item in page["issues"]:
                issue, fields = segment(item["id"]), item["fields"]
                checkpoint[issue] = fields["updated"]
                if (cursor or {}).get(issue) == fields["updated"]:
                    continue
                title = item["key"] + " · " + fields["summary"]
                status = fields["status"]["name"]
                marker = issue + "/status/" + fields["updated"]
                info = envelope(marker, issue, "Jira", title, status, None)
                events = [(info, None)]
                for c in self.comments(issue):
                    if c.get("visibility") or c.get("jsdPublic") is False or c["author"].get("accountId") == self.account:
                        continue
                    events.append(self.normalize(item, c))
                yield events, None
            if not page.get("nextPageToken"):
                yield [], checkpoint
                return
            args["nextPageToken"] = page["nextPageToken"]

    def deliver(self, destination, answer):
        issue, key, comment = destination
        require(self.write)
        self.check()
        path = self.root + "issue/" + segment(issue)
        require(self.api(path + "?fields=summary")["key"] == key)
        original = self.api(path + "/comment/" + segment(comment))
        require(not original.get("visibility") and original.get("jsdPublic") is not False)
        text = {"type": "text", "text": answer["value"]}
        body = {"type": "doc", "version": 1, "content": [{"type": "paragraph", "content": [text]}]}
        result = self.api(path + "/comment", {"body": body})
        if not result.get("id"):
            raise OSError("Unconfirmed comment")


def recipient(message):
    for header in ["Reply-To", "From"]:
        values = message.get_all(header, [])
        if not values:
            continue
        if len(values) != 1 or values[0].defects or len(values[0].addresses) != 1:
            return None
        addr = values[0].addresses[0]
        if addr.domain and addr.username and addr.addr_spec.isascii():
            return addr.addr_spec
        return None
    return None


class Gmail:
    host = "gmail.googleapis.com"
    root = "/gmail/v1/users/me/"

    def __init__(self, cfg, api):
        self.api = api
        self.address = cfg["address"]
        self.label = segment(cfg.get("label", "INBOX"))
        self.write = cfg.get("write") is True
        self.since = int(cfg.get("since", time.time()))
        self.aliases = {addr.lower() for addr in [self.address, *cfg.get("aliases", [])]}

    def check(self):
        profile = self.api(self.root + "profile")
        require(profile["emailAddress"].lower() == self.address.lower())

    def load(self, ref):
        data = self.api(self.root + "messages/" + segment(ref) + "?format=raw")
        labels = data.get("labelIds", [])
        if "SENT" in labels or "DRAFT" in labels or self.label not in labels:
            return None
        msg = BytesParser(policy=email.policy.default).parsebytes(base64.urlsafe_b64decode(data["raw"] + "==="))
        return data, msg

    def destination(self, data, msg):
        to = recipient(msg)
        message_id = str(msg.get("Message-ID", ""))
        if not (self.write and to and to.lower() not in self.aliases and re.fullmatch(r"<[^<>\s]+@[^<>\s]+>", message_id)):
            to = None
        return [data["id"], data["threadId"], to, message_id]

    def normalize(self, data, msg):
        plain = msg.get_body(preferencelist=("plain",))
        body = plain.get_content() if plain else data.get("snippet", "(no text part)")
        destination = self.destination(data, msg)
        ref, thread, to, _ = destination
        target = f"{self.address} → {to}" if to else None
        event = envelope(ref, thread, msg.get("From", "Gmail"), msg.get("Subject", "(no subject)"), body, target,
                         urgency=2 if "IMPORTANT" in data.get("labelIds", []) else 1)
        for part in msg.iter_attachments():
            if part.get_content_type() in ("text/plain", "text/markdown"):
                name = short(part.get_filename() or "attachment.txt", 160).replace("/", "_").replace(chr(92), "_")
                text = part.get_content()
                if len(text.encode()) <= 16000:
                    event["file"] = {"name": name, "text": text}
                    break
        return event, destination

    def poll(self, cursor, known):
        # Snapshot before paging. Overlap the last complete pass to cover messages received during a scan.
        watermark = int(time.time())
        start = self.since if cursor is None else max(cursor["since"], cursor["through"] - 300)
        args = {"labelIds": self.label, "q": f"after:{start}", "maxResults": 100}
        ids = []
        while True:
            page = self.api(self.root + "messages?" + urlencode(args))
            ids.extend(m["id"] for m in page.get("messages", []))
            if not page.get("nextPageToken"):
                break
            args["pageToken"] = page["nextPageToken"]
        for ref in reversed(ids):
            if known(ref):
                continue
            try:
                if loaded := self.load(ref):
                    yield [self.normalize(*loaded)], None
            except (LookupError, ValueError, email.errors.MessageError, RecursionError):
                yield [(envelope(ref, ref, "Gmail", "Unreadable email",
                                        "Open this message in Gmail. Its content could not be decoded.", None), None)], None
        yield [], {"since": self.since if cursor is None else cursor["since"], "through": watermark}

    def deliver(self, destination, answer):
        ref, thread, to, message_id = destination
        self.check()
        loaded = self.load(ref)
        require(loaded and to and self.destination(*loaded) == destination)
        _, original = loaded
        msg = EmailMessage(policy=email.policy.SMTP)
        msg["From"], msg["To"] = self.address, to
        msg["Subject"] = original.get("Subject", "")
        msg["In-Reply-To"] = message_id
        msg["References"] = (str(original.get("References", "")) + " " + message_id).strip()
        msg.set_content(answer["value"])
        raw = base64.urlsafe_b64encode(msg.as_bytes()).decode()
        result = self.api(self.root + "messages/send", {"threadId": thread, "raw": raw})
        if not result.get("id"):
            raise OSError("Unconfirmed email")
