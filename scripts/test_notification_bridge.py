"""Run with python3 -m unittest discover -s scripts -p 'test_notification*.py'."""
import importlib.util
import os
from pathlib import Path
import tempfile
import struct
import zlib
import unittest
from unittest.mock import Mock, patch

spec = importlib.util.spec_from_file_location("bridge", Path(__file__).with_name("notification-bridge.py"))
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)

class Shutdown(unittest.TestCase):
    def test_ctrl_c_still_cleans_up_renderer(self):
        server = bridge.Server.__new__(bridge.Server)
        server.bus = Mock()
        server.loop = Mock()
        server.loop.run.side_effect = KeyboardInterrupt
        server.view = Mock()
        with patch.object(bridge.GLib, "io_add_watch"), patch.object(bridge.GLib, "timeout_add"):
            server.run()
        server.view.terminate.assert_called_once_with()
        server.view.wait.assert_called_once_with(timeout=2)

    def test_unexpected_error_is_not_swallowed(self):
        server = bridge.Server.__new__(bridge.Server)
        server.bus = Mock()
        server.loop = Mock()
        server.loop.run.side_effect = RuntimeError("unexpected failure")
        server.view = Mock()
        with patch.object(bridge.GLib, "io_add_watch"), patch.object(bridge.GLib, "timeout_add"):
            with self.assertRaisesRegex(RuntimeError, "unexpected failure"):
                server.run()
        server.view.terminate.assert_called_once_with()
        server.view.wait.assert_called_once_with(timeout=2)


class ImageData(unittest.TestCase):
    def test_rgb_with_row_padding_and_rgba(self):
        for channels in (3, 4):
            raw = bytes(range(2 * channels)) + b"\0\0" + bytes(range(2 * channels))
            png = bridge.image_data_png((2, 2, 2 * channels + 2, channels == 4, 8, channels, raw))
            self.assertEqual(png[:8], b"\x89PNG\r\n\x1a\n")
            self.assertEqual(struct.unpack(">II", png[16:24]), (2, 2))
            length = struct.unpack(">I", png[33:37])[0]
            self.assertEqual(png[37:41], b"IDAT")
            self.assertEqual(zlib.decompress(png[41:41 + length]),
                             (b"\0" + bytes(range(2 * channels))) * 2)

    def test_malformed_and_oversized_data_are_rejected(self):
        for value in (None, (1, 1, 4, True, 8, 4, b"abc"),
                      (1025, 1, 4100, True, 8, 4, b""),
                      (1, 1, 4, True, 16, 4, b"abcd"),
                      (1, 1, 3, True, 8, 3, b"abc"),
                      (1, 1, 3, False, 8, 3, [0, 1, 999])):
            self.assertIsNone(bridge.image_data_png(value))

    def test_cache_is_bounded_and_private(self):
        images = bridge.BannerImages()
        images.LIMIT = 1
        self.addCleanup(images.clear)
        hints = {"image-data": (1, 1, 3, False, 8, 3, [1, 2, 3])}
        first = images.image(hints)
        self.assertTrue(Path(first).is_file())
        self.assertEqual(Path(first).parent.stat().st_mode & 0o777, 0o700)
        self.assertEqual(first, images.image(hints))
        self.assertIsNone(images.image({"image-data": (1, 1, 3, False, 8, 3, [4, 5, 6])}))
        images.clear()
        self.assertFalse(Path(first).exists())

class Policies(unittest.TestCase):
    def server(self, prefs):
        s = bridge.Server.__new__(bridge.Server)
        s.prefs = prefs
        return s

    def test_global_and_per_app_policy(self):
        s = self.server({"apps": {"discord": {"banners": False, "sounds": False}, "steam": {"enabled": False}}})
        self.assertTrue(s.allowed("discord"))
        self.assertFalse(s.banners("discord"))
        self.assertFalse(s.app_flag("discord","sounds"))
        self.assertFalse(s.allowed("steam"))
        self.assertTrue(s.banners("other"))
        s.prefs["dnd"] = True
        self.assertTrue(s.allowed("other"))
        self.assertFalse(s.banners("other"))

    def test_bounds_and_identity(self):
        s = self.server({"duration":1000,"max_visible":0,"position":"invalid"})
        self.assertEqual(s.integer("duration",5,1,60),60)
        self.assertEqual(s.integer("max_visible",3,1,3),1)
        self.assertEqual(s.position(),"top-right")
        self.assertEqual(bridge.app_key("Other",{"desktop-entry":"ORG.App.desktop"}),"org.app")

    def test_explicit_replacement_id_is_preserved(self):
        s = self.server({})
        s.items = {}
        s.next_id = 1
        self.assertEqual(s.allocate_id(9999), 9999)
        self.assertEqual(s.allocate_id(0), 10000)
        s.items[9999] = {}
        self.assertEqual(s.allocate_id(9999), 9999)
        self.assertEqual(s.allocate_id(0), 10001)

    def test_image_path_hint_and_invalid_fallback(self):
        self.assertEqual(bridge.icon_hint("App", "app-icon", {"image-path": "avatar"}), "avatar")
        self.assertEqual(bridge.icon_hint("App", "app-icon", {"image-path": "https://example.org/a.png"}), "app-icon")

    def test_newest_banners_evict_oldest_without_backlog(self):
        s = self.server({"max_visible": 3})
        s.items = {}
        closed = []
        s.emit = lambda signal, signature, args: closed.append((signal,args))
        for ident in range(1, 7):
            s.put_banner(ident, {"id":ident})
        self.assertEqual(list(s.items), [4,5,6])
        self.assertEqual([i for i,_ in s.visible()], [4,5,6])
        self.assertEqual(closed, [("NotificationClosed",(i,4)) for i in [1,2,3]])
        s.close(6,2)
        self.assertEqual(list(s.items), [4,5])

    def test_replace_and_live_limit_changes(self):
        s = self.server({"max_visible": 3})
        s.items = {}
        closed = []
        s.emit = lambda signal, signature, args: closed.append(args)
        for ident in [1,2,3]:
            s.put_banner(ident, {"text":"old"})
        s.put_banner(2, {"text":"updated"})
        self.assertEqual(list(s.items), [1,2,3])
        self.assertEqual(s.items[2]["text"],"updated")
        self.assertEqual(closed, [])
        s.prefs["max_visible"]=1
        s.trim_visible()
        self.assertEqual(list(s.items),[3])
        self.assertEqual(closed,[(1,4),(2,4)])
        s.put_banner(4,{})
        self.assertEqual(list(s.items),[4])

    def test_catalog_merges_sources_and_preserves_legacy_policy(self):
        c=bridge.Catalog(
            [("com.discordapp.discord","Discord","discord",["discord"]),
             ("steam","Steam","steam",[]),("steam_app_570","Dota 2","steam_icon_570",[])],
            ["Discord","steam_app_570","niri"],
            [("discord","Discord",""),("notify-send","notify-send","")])
        self.assertEqual(c.resolve("discord"),"com.discordapp.discord")
        self.assertEqual(c.resolve("unknown","Discord"),"com.discordapp.discord")
        self.assertEqual(c.policy_key("com.discordapp.discord",{"discord"}),"discord")
        self.assertEqual(c.policy_key("discord",{"discord","com.discordapp.discord"}),"com.discordapp.discord")
        rows=c.entries({"discord"})
        self.assertEqual(sum(name=="Discord" for _,name,_ in rows),1)
        self.assertIn(("steam_app_570","Dota 2","steam_icon_570"),rows)
        self.assertTrue(any(key=="niri" for key,_,_ in rows))
        self.assertTrue(any(key=="notify-send" for key,_,_ in rows))

    def test_ambiguous_alias_is_not_joined(self):
        c=bridge.Catalog([("one","Same","",["shared"]),("two","Same","",["shared"])])
        self.assertEqual(c.resolve("shared"),"shared")
        self.assertEqual(c.resolve("two","Same"),"two")

    def test_history_limit_and_clear(self):
        with tempfile.TemporaryDirectory() as root, patch.dict(os.environ,{"XDG_STATE_HOME":root}):
            with patch.object(bridge.Store,"poll_catalog"):
                store=bridge.Store()
            self.assertEqual(store.db.execute("PRAGMA secure_delete").fetchone()[0], 1)
            item={"app":"App","icon":"","title":"Hi","body":"private"}
            for _ in range(105):
                store.remember("app",item,True)
            store.remember("hidden",item,False)
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM history").fetchone()[0],100)
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM apps").fetchone()[0],2)
            Path(store.root,"clear-notification-history").touch()
            store.poll()
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM history").fetchone()[0],0)
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM apps").fetchone()[0],2)
            self.assertFalse(any(line.startswith("H\t") for line in Path(store.root,"notification-index").read_text().splitlines()))
            store.db.close()
