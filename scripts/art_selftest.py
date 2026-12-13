"""Headless check: render a known image, print sizes, colours, headless screen."""
import sys, os
sys.path.insert(0, "src")
os.environ.setdefault("TERM", "dumb")
from PIL import Image
from bitchord import art

im = Image.new("RGB", (40, 40))
for y in range(40):
    for x in range(40):
        im.putpixel((x, y), (255,0,0) if x<20 and y<20 else (0,255,0) if x>=20 and y<20 else (0,0,255) if x<20 else (255,255,255))
im.save("/tmp/art_selftest.png")
for cols, rows in [(16,3),(30,15),(4,2)]:
    t = art.render_image("/tmp/art_selftest.png", cols, rows)
    lines = t.plain.splitlines()
    print(f"render {cols}x{rows}: lines={len(lines)} widths={[len(x) for x in lines]} esc={chr(27) in t.plain}")
    print(" styles:", [str(s.style) for s in t.spans][:3])
print("placeholder 16x3:", [len(x) for x in art.placeholder("Test Song Artist",16,3).plain.splitlines()])
print("hires:", art.hi_res_thumbnail("https://lh3/x=w60-h60"))
print("mode auto dumb:", art.choose_art_mode("auto", {"TERM":"dumb"}))
print("mode auto kitty:", art.choose_art_mode("auto", {"TERM":"xterm-kitty","KITTY_WINDOW_ID":"1"}))
print("mode auto tmux+sixel:", art.choose_art_mode("auto", {"TERM":"xterm","TERM_PROGRAM":"foot","TMUX":"/tmp/s"}))
# headless textual screenshot
try:
    import asyncio
    from bitchord.tui import BitChordApp
    async def shot():
        app = BitChordApp(search_fn=lambda *a, **k: [], home_fn=lambda n=8: ("", []))
        async with app.run_test(size=(110,40)) as pilot:
            await pilot.pause()
            svg = app.export_screenshot()
            open("/tmp/bitchord-shot1.svg","w").write(svg)
            print("screenshot bytes:", len(svg), "has esc text:", chr(27) in svg)
    asyncio.run(shot())
except Exception as e:
    print("headless shot failed:", type(e).__name__, e)
