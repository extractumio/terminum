# SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-Commercial
"""e2e_typing_review.py judges what bash printed, never the typed command that shows the same word first (AC-40)."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import e2e_typing_review  # noqa: E402

TYPED = "review$ printf '%s\\n' a😀b"
EDITED = "review$ printf '%s\\n' aX😀b"
PRINTED = f"{EDITED}\naX😀b\nreview$"


class PrintedLine(unittest.TestCase):
    def test_a_capture_before_the_output_is_not_judged(self):  # AC-40
        screens, sent = iter([TYPED, EDITED, PRINTED]), []
        shown = e2e_typing_review.insert_before_emoji(lambda: next(screens), sent.append, "\x1b[D" * 2)
        self.assertEqual(shown, PRINTED)
        self.assertEqual(sent, ["printf '%s\\n' a😀b", "\x1b[D\x1b[DX\r"])

    def test_the_typed_command_alone_is_no_output(self):  # AC-40
        self.assertFalse(e2e_typing_review.printed(EDITED))
        self.assertFalse(e2e_typing_review.printed(f"{TYPED}\na😀b\nreview$"))


if __name__ == "__main__":
    unittest.main()
