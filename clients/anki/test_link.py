"""python3 -m unittest clients/anki/test_link.py

With CLOCKBLOCK_DIR set to a running daemon's directory, `Daemon` also talks to
it. Never point it at your own: it asks to report as "anki".
"""

import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
# Not `import clockblock`: that needs Anki.
spec = importlib.util.spec_from_file_location("link", os.path.join(HERE, "clockblock", "link.py"))
link = importlib.util.module_from_spec(spec)
spec.loader.exec_module(link)


class Fake:
    """clockblock's side: one token, ids counted once."""

    def __init__(self, counts_from_ms=0):
        self.token, self.since, self.seen, self.asked, self.sizes = None, counts_from_ms, set(), 0, []

    def __call__(self, path, method, params):
        if method == "progress.ask":
            self.asked += 1
            self.token = f"t{self.asked}"
            return {"token": self.token}
        if params["token"] != self.token:
            raise link.Refused("unknown app or token: ask again")
        new = set(params["ids"]) - self.seen
        if new:
            self.sizes.append(len(params["ids"]))
        ok = self.since is not None and self.since <= 1
        if ok:
            self.seen |= new
        toward = [{"done": len(self.seen) % 20, "every": 20, "full": False}]
        return {"approved": self.since is not None, "counts_from_ms": self.since,
                "counted": len(new) if ok else 0, "toward": toward}


class Sending(unittest.TestCase):
    def setUp(self):
        self.fake, self.kept, self.saves = Fake(), {}, 0

    def link(self):
        def save():
            self.saves += 1

        return link.Link(self.kept, save, path="", call=self.fake)

    def test_answers_from_a_phone_are_sent_though_older(self):
        l = self.link()
        l.send([10, 30])
        l.send([10, 20, 30])
        self.assertEqual(self.fake.seen, {"10", "20", "30"})
        self.assertEqual(self.fake.sizes, [2, 1])
        self.assertEqual((self.fake.asked, self.saves), (1, 1))

    def test_a_new_day_forgets_the_old_one(self):
        l = self.link()
        l.send([1, 2])
        l.send([3])
        self.assertEqual(self.kept["sent"], [3])

    def test_many_go_in_parts(self):
        self.link().send(list(range(1200)))
        self.assertEqual(self.fake.sizes, [500, 500, 200])

    def test_nothing_is_marked_sent_before_it_counts(self):
        self.fake.since = None
        r = self.link().send([1, 2])
        self.assertEqual(self.fake.sizes, [])
        self.assertIn("allow Anki", link.state(r))
        self.fake.since = 0
        self.link().send([1, 2])
        self.assertEqual(self.fake.seen, {"1", "2"})

    def test_once_removed_it_asks_again_only_if_told_to(self):
        l = self.link()
        l.send([1])
        self.fake.token = "gone"
        with self.assertRaises(link.Refused):
            l.send([1, 2])
        self.assertEqual(self.fake.asked, 1)
        l.send([1, 2], again=True)
        self.assertEqual(self.fake.asked, 2)
        self.assertEqual(self.fake.seen, {"1", "2"})

    def test_states(self):
        r = {"approved": True, "counts_from_ms": 5_000, "toward": []}
        self.assertIn("count from", link.state(r, now=1))
        self.assertIn("no rule", link.state(r, now=6))
        r["toward"] = [{"done": 14, "every": 20, "full": False}, {"done": 0, "every": 5, "full": True}]
        self.assertEqual(link.state(r, now=6), "14 of 20 cards toward more time; nothing more to earn for now")

    def test_paths(self):
        p = lambda env, platform: link.socket_path(env, platform)
        self.assertEqual(p({"HOME": "/h"}, "linux"), "/h/.local/share/clockblock/clockblockd.sock")
        self.assertEqual(p({"HOME": "/h", "XDG_DATA_HOME": "/x"}, "linux"), "/x/clockblock/clockblockd.sock")
        self.assertIn("Application Support", p({"HOME": "/h"}, "darwin"))
        with self.assertRaises(link.Unreachable):
            link.call("/nowhere.sock", "status", {})


@unittest.skipUnless(os.environ.get("CLOCKBLOCK_DIR"), "no test daemon")
class Daemon(unittest.TestCase):
    def test_asks_waits_and_counts(self):
        path = link.socket_path()
        kept = {}
        l = link.Link(kept, lambda: None)
        self.assertFalse(l.send([1, 2, 3])["approved"])
        link.call(path, "progress.approve", {"source": "anki"})
        r = l.send([1, 2, 3])
        self.assertTrue(r["approved"])
        self.assertEqual(r["toward"][0]["done"], 3)
        self.assertEqual(l.send([1, 2, 3, 4])["toward"][0]["done"], 4)
        kept.clear()
        with self.assertRaises(link.Refused):
            l.send([1])
        link.call(path, "progress.remove", {"source": "anki"})
        kept["token"] = "old"
        with self.assertRaises(link.Refused):
            l.send([1])
        self.assertFalse(l.send([1], again=True)["approved"])


if __name__ == "__main__":
    unittest.main()
