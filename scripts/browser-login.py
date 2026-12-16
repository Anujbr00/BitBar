"""Internal helper embedded by the Rust app. Writes a scoped header to a private pipe."""

from contextlib import redirect_stdout
import sys


BROWSERS = {"firefox", "chromium", "chrome", "brave"}
SESSION_NAMES = {
    "SID", "SAPISID", "__Secure-1PSID", "__Secure-3PSID",
    "__Secure-1PAPISID", "__Secure-3PAPISID",
}
AUTH_NAMES = SESSION_NAMES | {
    "HSID", "SSID", "APISID", "SIDCC", "LOGIN_INFO", "__Secure-1PSIDCC",
    "__Secure-3PSIDCC", "__Secure-1PSIDTS", "__Secure-3PSIDTS",
}


def youtube_session_header(jar):
    cookies = {}
    for cookie in jar:
        # The app uses the shared session for both music.youtube.com and www.youtube.com.
        if (cookie.domain != ".youtube.com" or not cookie.domain_specified
                or cookie.path != "/" or cookie.name not in AUTH_NAMES or cookie.is_expired()):
            continue
        value = cookie.value
        if value and all(0x21 <= ord(ch) <= 0x7e and ch != ";" for ch in value):
            cookies[cookie.name] = value
    if not SESSION_NAMES.intersection(cookies):
        return ""
    return "; ".join(f"{name}={value}" for name, value in sorted(cookies.items()))


def main():
    if len(sys.argv) != 2 or sys.argv[1] not in BROWSERS:
        return 12
    try:
        from yt_dlp.cookies import extract_cookies_from_browser
    except ImportError:
        return 10
    try:
        # Discard extraction diagnostics and never export a browser-wide cookie file.
        with redirect_stdout(sys.stderr):
            browser = sys.argv[1]
            options = {"container": "none"} if browser == "firefox" else {}
            jar = extract_cookies_from_browser(browser, **options)
        header = youtube_session_header(jar)
    except Exception:
        return 12
    if not header:
        return 11
    if len(header) > 8192:
        return 12
    sys.stdout.write(header)
    return 0


if __name__ == "__main__":
    sys.exit(main())
