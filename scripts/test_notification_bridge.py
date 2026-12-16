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
        server.config_watch = Mock()
        server.store = None
        server.timer = None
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
        server.config_watch = Mock()
        server.store = None
        server.timer = None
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
        runtime = tempfile.TemporaryDirectory()
        self.addCleanup(runtime.cleanup)
        with patch.dict(os.environ, {"XDG_RUNTIME_DIR": runtime.name}):
            images = bridge.BannerImages()
        images.LIMIT = 1
        self.addCleanup(images.clear)
        hints = {"image-data": (1, 1, 3, False, 8, 3, [1, 2, 3])}
        first = images.image(hints)
        self.assertTrue(Path(first).is_file())
        self.assertEqual(Path(first).parent.parent, Path(runtime.name) / "hks-shell")
        self.assertEqual(Path(first).parent.stat().st_mode & 0o777, 0o700)
        self.assertEqual(first, images.image(hints))
        self.assertIsNone(images.image({"image-data": (1, 1, 3, False, 8, 3, [4, 5, 6])}))
        images.clear()
        self.assertFalse(Path(first).exists())

    def test_stale_cache_removed_but_live_cache_kept(self):
        with tempfile.TemporaryDirectory() as runtime:
            with patch.dict(os.environ, {"XDG_RUNTIME_DIR": runtime}):
                root = Path(bridge.image_cache_root())
                stale = root / "hks-notification-images-999999-dead"
                live = root / "hks-notification-images-123-live"
                stale.mkdir(mode=0o700)
                live.mkdir(mode=0o700)
                def probe(pid, signal):
                    if pid == 999999:
                        raise ProcessLookupError()
                with patch.object(bridge.os, "kill", side_effect=probe):
                    bridge.BannerImages()
                self.assertFalse(stale.exists())
                self.assertTrue(live.exists())

    def test_cache_without_private_runtime_is_disabled(self):
        with patch.dict(os.environ, {"XDG_RUNTIME_DIR": ""}):
            images = bridge.BannerImages()
        hints = {"image-data": (1, 1, 3, False, 8, 3, [1, 2, 3])}
        self.assertIsNone(images.image(hints))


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

    def test_activation_token_precedes_action_and_is_optional(self):
        s = self.server({})
        s.items = {7: {"default": True, "actions": [], "resident": True}}
        s.emit = Mock()
        s.action(7, -1, "opaque-token")
        self.assertEqual(
            [c.args for c in s.emit.call_args_list],
            [("ActivationToken", "(us)", (7, "opaque-token")),
             ("ActionInvoked", "(us)", (7, "default"))],
        )
        s.emit.reset_mock()
        s.action(7, -1)
        s.emit.assert_called_once_with("ActionInvoked", "(us)", (7, "default"))
        s.emit.reset_mock()
        s.action(7, 0, "unused")
        s.emit.assert_not_called()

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

    def test_history_uses_only_absolute_roots(self):
        for root in ("", "relative"):
            with patch.dict(os.environ, {"XDG_STATE_HOME": root, "HOME": "/home/test"}):
                self.assertEqual(bridge.state_dir(), "/home/test/.local/state/hks-shell")
        with patch.dict(os.environ, {"XDG_STATE_HOME": "relative", "HOME": "."}):
            with self.assertRaises(OSError):
                bridge.state_dir()

    def test_history_limit_and_clear(self):
        with tempfile.TemporaryDirectory() as root, patch.dict(os.environ,{"XDG_STATE_HOME":root}):
            store = bridge.Store()
            self.addCleanup(store.db.close)
            self.assertEqual(store.db.execute("PRAGMA secure_delete").fetchone()[0], 1)
            item={"app":"App","icon":"","title":"Hi","body":"private"}
            for _ in range(105):
                store.remember("app",item,True)
            store.remember("hidden",item,False)
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM history").fetchone()[0],100)
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM apps").fetchone()[0],2)
            Path(store.root,"clear-notification-history").touch()
            store.clear_if_requested()
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM history").fetchone()[0],0)
            self.assertEqual(store.db.execute("SELECT COUNT(*) FROM apps").fetchone()[0],2)
            self.assertFalse(any(line.startswith("H\t") for line in Path(store.root,"notification-index").read_text().splitlines()))
            store.db.close()


class EventDrivenBridge(unittest.TestCase):
    def wait_for(self, condition):
        context = bridge.GLib.MainContext.default()
        deadline = bridge.time.monotonic() + 3
        while not condition():
            self.assertLess(bridge.time.monotonic(), deadline, "missing GLib event")
            context.iteration(False)
            bridge.time.sleep(0.005)

    def test_idle_deadlines_and_replacement(self):
        server = bridge.Server.__new__(bridge.Server)
        server.timer = None
        server.items = {}
        server.view = None
        server.view_retry = 0.0
        server.render = Mock()
        server.emit = Mock()
        with patch.object(bridge.time, "monotonic", return_value=10.0) as clock, \
                patch.object(bridge.GLib, "source_remove") as remove, \
                patch.object(bridge.GLib, "timeout_add", return_value=100) as add:
            server.update()
            server.items[1] = dict(timeout=0, deadline=None)
            server.update()
            add.assert_not_called()
            server.items[2] = dict(timeout=2, deadline=None)
            server.items[3] = dict(timeout=3, deadline=None)
            server.update()
            add.assert_called_once_with(2000, server.on_deadline)
            clock.return_value = 11.0
            server.items[2] = dict(timeout=5, deadline=None)
            server.update()
            remove.assert_called_once_with(100)
            add.assert_called_with(2000, server.on_deadline)
            clock.return_value = 13.0
            self.assertFalse(server.on_deadline())
            server.emit.assert_called_once_with("NotificationClosed", "(uu)", (3, 1))
            add.assert_called_with(3000, server.on_deadline)
            clock.return_value = 16.0
            server.on_deadline()
            self.assertEqual(list(server.items), [1])
            self.assertIsNone(server.timer)
            server.view_retry = 16.5
            server.update()
            add.assert_called_with(500, server.on_deadline)
            server.items.clear()
            server.update()
            self.assertIsNone(server.timer)

    def test_config_follows_atomic_target_replacement_and_retargeting(self):
        with tempfile.TemporaryDirectory() as root, patch.dict(os.environ, {
            "XDG_STATE_HOME": root, "XDG_CONFIG_HOME": os.path.join(root, "prefs"),
            "NIRI_SOCKET": "",
        }), patch.object(bridge.Store, "scan"):
            link = Path(root, "prefs/hks-shell/config.toml")
            link.parent.mkdir(parents=True)
            a, b = Path(root, "a"), Path(root, "b")
            enabled = "[notifications]\ndnd = true\n"
            disabled = "[notifications]\ndnd = false\n"
            a.write_text(disabled)
            b.write_text(disabled)
            link.symlink_to("../../a")
            server = bridge.Server("unused", Mock())
            try:
                self.assertFalse(server.flag("dnd", False))
                tmp = Path(root, "new")
                tmp.write_text(enabled)
                tmp.replace(a)
                self.wait_for(lambda: server.flag("dnd", False))
                tmp.symlink_to(b)
                tmp.replace(link)
                self.wait_for(lambda: not server.flag("dnd", False))
                tmp.write_text(enabled)
                tmp.replace(b)
                self.wait_for(lambda: server.flag("dnd", False))
                self.assertIsNone(server.timer)
            finally:
                server.config_watch.stop()
                server.store.stop()

    def test_live_config_atomic_replace_and_history_clear(self):
        with tempfile.TemporaryDirectory() as root, patch.dict(os.environ, {
            "XDG_STATE_HOME": root, "XDG_CONFIG_HOME": os.path.join(root, "prefs"),
            "NIRI_SOCKET": "",
        }), patch.object(bridge.Store, "scan"):
            server = bridge.Server("unused", Mock())
            try:
                self.assertIsNone(server.timer)
                path = Path(server.config_path)
                path.parent.mkdir(parents=True)
                path.write_text("[notifications]\ndnd = true\n")
                self.wait_for(lambda: server.flag("dnd", False))
                candidate = path.with_suffix(".tmp")
                candidate.write_text("[notifications]\ndnd = false\n[notifications.apps.chat]\nbanners = false\n")
                candidate.replace(path)
                self.wait_for(lambda: not server.flag("dnd", False))
                self.assertFalse(server.banners("chat"))
                self.assertEqual(server.store.configured, {"chat"})
                server.store.remember("app", dict(app="App", icon="", title="Hi", body="Text"), True)
                marker = Path(server.store.marker)
                pending = marker.with_suffix(".tmp")
                pending.touch()
                pending.replace(marker)
                self.wait_for(lambda: not marker.exists())
                self.assertEqual(server.store.db.execute("SELECT COUNT(*) FROM history").fetchone()[0], 0)
                path.unlink()
                self.wait_for(lambda: not server.store.configured)
                self.assertIsNone(server.timer)
            finally:
                server.config_watch.stop()
                server.store.stop()

    def test_niri_only_app_changes_and_reconnect_snapshot(self):
        windows = {}
        self.assertTrue(bridge.window_event(windows, {"WindowsChanged": {"windows": [
            {"id": 8, "app_id": "chat", "title": "not retained"}, {"id": 9, "app_id": None}]}}))
        self.assertEqual(windows, {8: "chat"})
        self.assertFalse(bridge.window_event(windows, {"WindowFocusChanged": {"id": 8}}))
        self.assertFalse(bridge.window_event(windows, {"WindowOpenedOrChanged": {
            "window": {"id": 8, "app_id": "chat", "title": "different"}}}))
        self.assertTrue(bridge.window_event(windows, {"WindowOpenedOrChanged": {
            "window": {"id": 9, "app_id": "music"}}}))
        self.assertTrue(bridge.window_event(windows, {"WindowClosed": {"id": 8}}))
        self.assertEqual(windows, {9: "music"})
        self.assertTrue(bridge.window_event(windows, {"WindowsChanged": {"windows": []}}))
        self.assertFalse(windows)

    def test_discovery_coalesces_new_events_during_scan(self):
        with tempfile.TemporaryDirectory() as root, patch.dict(os.environ, {"XDG_STATE_HOME": root}), \
                patch.object(bridge, "discover_apps", side_effect=[[], [("app", "App", "", [])]]) as scan:
            store = bridge.Store()
            try:
                for _ in range(10):
                    store.scan()
                self.wait_for(lambda: not store.discovering)
                self.assertEqual(scan.call_count, 2)
                self.assertIn("app", store.catalog.rows)
            finally:
                store.db.close()

    def test_ipc_reader_subscribes_and_clears_on_disconnect(self):
        import io
        import threading
        events = io.BytesIO(
            b'{"Ok":"Handled"}\n'
            b'{"WindowsChanged":{"windows":[{"id":7,"app_id":"chat"}]}}\n'
            b'{"WindowOpenedOrChanged":{"window":{"id":7,"app_id":"chat","title":"changed"}}}\n'
            b'{"WindowOpenedOrChanged":{"window":{"id":9,"app_id":"chat"}}}\n'
            b'{"WindowClosed":{"id":7}}\n'
        )
        with patch.object(bridge.socket, "socket") as factory, \
                patch.object(threading, "Thread"), patch.object(bridge.GLib, "idle_add") as post:
            sock = factory.return_value.__enter__.return_value
            sock.makefile.return_value = events
            listener = bridge.NiriWindows("test", Mock())
            with patch.object(listener.stopped, "wait", side_effect=lambda _: listener.stopped.set()):
                listener.listen()
            sock.sendall.assert_called_once_with(b'"EventStream"\n')
            self.assertEqual(post.call_args_list[0].args[1], ["chat"])
            self.assertEqual(post.call_args_list[-1].args[1], [])
