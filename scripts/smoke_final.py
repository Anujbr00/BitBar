import asyncio, sys
sys.path.insert(0, "src")
from tests.test_tui import FakeEngine, SONGS
from bitchord.tui import BitChordApp, NowPlayingScreen, SettingsScreen, CommandPaletteScreen
async def main():
    app = BitChordApp(search_fn=lambda *a, **k: SONGS, home_fn=lambda n=8: ("", list(SONGS[:3])), engine=FakeEngine())
    async with app.run_test(size=(120,45)) as pilot:
        await pilot.pause()
        for s in SONGS[:3]:
            app.engine.play(s); await pilot.pause(0.2)
            app.action_next_track()
        app.engine.play(SONGS[0]); await pilot.pause()
        await pilot.resize_terminal(80, 30); await pilot.pause()
        await pilot.resize_terminal(120, 45); await pilot.pause()
        await pilot.press("z"); await pilot.pause()
        print("NP open:", isinstance(app.screen, NowPlayingScreen))
        if isinstance(app.screen, NowPlayingScreen):
            app.screen._refresh(); await pilot.pause()
            svg = app.export_screenshot(); open("/tmp/bitchord-np.svg","w").write(svg)
            print("NP esc-in-text:", "\x1b[" in svg)
        await pilot.press("z"); await pilot.pause()
        print("NP closed:", not isinstance(app.screen, NowPlayingScreen))
        app.push_screen(SettingsScreen()); await pilot.pause()
        print("Settings open:", isinstance(app.screen, SettingsScreen))
        svg = app.export_screenshot(); open("/tmp/bitchord-settings.svg","w").write(svg)
        await pilot.press("escape"); await pilot.pause()
        await pilot.press("ctrl+k"); await pilot.pause()
        print("Palette open:", isinstance(app.screen, CommandPaletteScreen))
        svg2 = app.export_screenshot(); open("/tmp/bitchord-palette.svg","w").write(svg2)
        await pilot.press("escape"); await pilot.pause()
        print("Palette closed:", not isinstance(app.screen, CommandPaletteScreen))
        # escape leak scan over visible text widgets
        leaks = []
        for w in app.walk_children():
            try:
                r = w.render()
                t = r.plain if hasattr(r, "plain") else str(r)
                if "\x1b[" in t or "\\x1b[" in t:
                    leaks.append((getattr(w, "id", "?"), t[:80]))
            except Exception:
                pass
        print("esc leaks:", leaks[:3], "count", len(leaks))
        print("SMOKE_DONE")
asyncio.run(main())
