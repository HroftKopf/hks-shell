"""Run with python3 -m unittest discover -s scripts -p 'test_notification*.py'."""
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("bridge", Path(__file__).with_name("notification-bridge.py"))
bridge = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)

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

    def test_history_limit_and_clear(self):
        with tempfile.TemporaryDirectory() as root, patch.dict(os.environ,{"XDG_STATE_HOME":root}):
            store=bridge.Store()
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
