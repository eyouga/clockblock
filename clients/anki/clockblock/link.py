"""Talks to clockblock on this computer and remembers what was sent.

Nothing of Anki is used here, so it is tested without it (../test_link.py).
Protocol: JSON-RPC, one object per line, over the daemon's socket
(docs/adr/0029-local-ipc-json-rpc.md, docs/adr/0046-earned-time-progress-api.md).
"""

import json
import os
import socket
import sys
import threading
import time

SOURCE, NAME, UNIT = "anki", "Anki", "cards"
AT_ONCE = 500


class Unreachable(Exception):
    """clockblock isn't running here."""


class Refused(Exception):
    """clockblock said no; the message says why."""


def socket_path(env=os.environ, platform=sys.platform):
    home = env.get("HOME", "")
    if env.get("CLOCKBLOCK_DIR"):
        base = env["CLOCKBLOCK_DIR"]
    elif platform == "darwin":
        base = os.path.join(home, "Library", "Application Support", "clockblock")
    elif env.get("XDG_DATA_HOME"):
        base = os.path.join(env["XDG_DATA_HOME"], "clockblock")
    else:
        base = os.path.join(home, ".local", "share", "clockblock")
    return os.path.join(base, "clockblockd.sock")


def call(path, method, params, timeout=3):
    """One request, on a connection of its own."""
    hello = {"min": "1.0", "max": "1.0", "client": "anki"}
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
            s.settimeout(timeout)
            s.connect(path)
            with s.makefile("rw", encoding="utf-8", newline="\n") as f:
                for i, (m, p) in enumerate([("ipc.hello", hello), (method, params)]):
                    request = {"jsonrpc": "2.0", "id": i, "method": m, "params": p}
                    f.write(json.dumps(request) + "\n")
                    f.flush()
                    answer = json.loads(f.readline() or "null")
                    if answer is None:
                        raise Unreachable("the connection was closed")
                    if "error" in answer:
                        raise Refused(answer["error"].get("message", "refused"))
                return answer["result"]
    # No AF_UNIX in Python on Windows: clockblock isn't there yet either.
    except (OSError, ValueError, AttributeError) as e:
        raise Unreachable(str(e)) from e


class Link:
    """`kept` is a dict that `save` writes: the token, and today's answers sent."""

    def __init__(self, kept, save, path=None, call=call):
        self.kept, self.save = kept, save
        self.path = path or socket_path()
        self.call = call
        self.lock = threading.Lock()

    def _ask(self):
        r = self.call(self.path, "progress.ask", {"source": SOURCE, "name": NAME, "unit": UNIT})
        self.kept["token"] = r["token"]
        self.save()

    def _report(self, ids):
        params = {"source": SOURCE, "token": self.kept["token"], "ids": [str(i) for i in ids]}
        return self.call(self.path, "progress.report", params)

    def send(self, today, again=False):
        """Reports today's answers, given as their ids in Anki's review log.

        Returns clockblock's last reply. It counts an answer once however
        often it is sent, so when in doubt they are sent again. Which ones
        were sent is kept, not just the last: answers synced from a phone are
        older than some already sent from here.

        Raises Refused once the user removed Anki in clockblock. It only asks
        again if they want it to: `again`.
        """
        with self.lock:
            sent = set(self.kept.get("sent", ())) & set(today)
            new = [i for i in today if i not in sent]
            if not self.kept.get("token"):
                self._ask()
            try:
                reply = self._report([])
            except Refused:
                if not again:
                    raise
                self._ask()
                reply = self._report([])
            if not counts(reply):
                return reply
            for at in range(0, len(new), AT_ONCE):
                some = new[at : at + AT_ONCE]
                reply = self._report(some)
                sent.update(some)
                self.kept["sent"] = sorted(sent)
            return reply


def counts(reply, now=None):
    """Whether results are taken now: allowed, and the wait is over."""
    since = reply.get("counts_from_ms")
    return since is not None and since <= (time.time() if now is None else now) * 1000


def state(reply, now=None):
    """One line for the user."""
    if not reply["approved"]:
        return "waiting for you to allow Anki in clockblock's settings"
    if not counts(reply, now):
        at = time.strftime("%d %b, %H:%M", time.localtime(reply["counts_from_ms"] / 1000))
        return f"allowed; cards count from {at}"
    if not reply["toward"]:
        return "allowed, but no rule in clockblock gives time for cards yet"
    return "; ".join(
        "nothing more to earn for now"
        if t["full"]
        else f"{t['done']} of {t['every']} cards toward more time"
        for t in reply["toward"]
    )
