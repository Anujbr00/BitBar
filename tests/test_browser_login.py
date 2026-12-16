"""Synthetic cookie fixtures for the browser-login helper; no browser is accessed."""

from http.cookiejar import Cookie
from pathlib import Path
import runpy
import unittest


helper = runpy.run_path(str(Path(__file__).resolve().parents[1] / "scripts/browser-login.py"))
youtube_session_header = helper["youtube_session_header"]


def cookie(name, value, domain=".youtube.com", path="/", expires=None):
    return Cookie(0, name, value, None, False, domain, True, domain.startswith("."),
                  path, True, True, expires, False, None, None, {})


class BrowserLoginTests(unittest.TestCase):
    def test_only_shared_youtube_auth_cookies_are_imported(self):
        items = [
            cookie("SID", "youtube-fixture"),
            cookie("HSID", "youtube-companion"),
            cookie("SID", "unrelated-site", ".example.test"),
            cookie("SAPISID", "host-only", "music.youtube.com"),
            cookie("HSID", "wrong-path", path="/feed"),
            cookie("SID", "expired", expires=10),
            cookie("UNRELATED", "not-an-auth-cookie"),
            cookie("APISID", "bad;injected=1"),
        ]
        self.assertEqual(youtube_session_header(items), "HSID=youtube-companion; SID=youtube-fixture")

    def test_companion_without_a_session_is_not_a_login(self):
        self.assertEqual(youtube_session_header([cookie("HSID", "fixture")]), "")


if __name__ == "__main__":
    unittest.main()
