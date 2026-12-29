"""Cards done in Anki earn time in clockblock.

Counts every answer of today in Anki's review log, also those that arrive by
syncing from a phone. Only their ids (the time of each answer) are sent, to
clockblock on this computer: nothing about cards, decks or how well it went.
"""

from aqt import gui_hooks, mw
from aqt.qt import QAction
from aqt.utils import showInfo

from .link import Link, Refused, Unreachable, state

# Kinds of log entries that are answers: learning, review, relearning,
# filtered. Not manual changes or rescheduling.
ANSWERS = "select id from revlog where id >= ? and type in (0, 1, 2, 3) and ease > 0 order by id"

link = None


def todays_answers(col):
    return col.db.list(ANSWERS, (col.sched.day_cutoff - 86400) * 1000)


def send(done=lambda reply: None, failed=lambda error: None, again=False):
    """Off the main thread, so a slow clockblock never holds Anki up."""
    if link is None or mw.col is None:
        return
    task, answers = link, todays_answers(mw.col)

    def finished(future):
        try:
            done(future.result())
        except (Unreachable, Refused) as e:
            failed(e)

    mw.taskman.run_in_background(lambda: task.send(answers, again), finished, uses_collection=False)


def on_profile():
    global link
    kept = mw.pm.profile.setdefault("clockblock", {})
    # Anki writes the profile when it closes. The token is only told once, so
    # it is written at once.
    link = Link(kept, save=lambda: mw.taskman.run_on_main(mw.pm.save))
    send()


def show_state():
    send(
        done=lambda r: showInfo(f"clockblock: {state(r)}."),
        failed=lambda e: showInfo(f"clockblock can't be reached: {e}"),
        again=True,  # Removed there, and now wanted after all.
    )


gui_hooks.profile_did_open.append(on_profile)
gui_hooks.reviewer_did_answer_card.append(lambda *_: send())
gui_hooks.sync_did_finish.append(lambda: send())

action = QAction("clockblock…", mw)
action.triggered.connect(lambda *_: show_state())
mw.form.menuTools.addAction(action)
