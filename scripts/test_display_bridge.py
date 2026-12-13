"""Run with python3 -m unittest discover -s scripts -p 'test_display*.py'."""
import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch
import io
import contextlib

spec=importlib.util.spec_from_file_location("display_bridge",Path(__file__).with_name("display-bridge.py"))
bridge=importlib.util.module_from_spec(spec)
spec.loader.exec_module(bridge)

def output(scale=1.2):
    return {"logical":{"scale":scale,"transform":"Normal","x":0,"y":0,"width":2867,"height":1200},
            "modes":[{"width":3440,"height":1440,"refresh_rate":180000}],"current_mode":0}

class DisplayTests(unittest.TestCase):
    def test_mode_and_rotation(self):
        o=output()
        self.assertEqual(bridge.current(o),"3440x1440@180.000")
        o["logical"]["transform"]="Flipped90"
        self.assertEqual(bridge.transform(o),"flipped-90")
        with self.assertRaises(ValueError):
            bridge.validate(o,"mode","1920x1080@60.000")
    def test_timeout_rolls_back(self):
        commands=[]
        with patch.object(bridge,"outputs",side_effect=[{"DP-1":output()},{"DP-1":output(1.5)},{"DP-1":output()}]), patch.object(bridge,"command",side_effect=lambda *a:commands.append(a)), patch.object(bridge.select,"select",return_value=([],[],[])), contextlib.redirect_stdout(io.StringIO()) as log:
            bridge.preview("DP-1","scale","1.5")
        self.assertEqual(commands,[("output","DP-1","scale","1.5"),("output","DP-1","scale","1.2")])
        self.assertIn("REVERTED",log.getvalue())
    def test_keep_does_not_restore(self):
        commands=[]
        stream=io.StringIO("keep\n")
        with patch.object(bridge,"outputs",side_effect=[{"DP-1":output()},{"DP-1":output(1.5)}]), patch.object(bridge,"command",side_effect=lambda *a:commands.append(a)),patch.object(bridge.sys,"stdin",stream),patch.object(bridge.select,"select",return_value=([stream],[],[])),contextlib.redirect_stdout(io.StringIO()) as log:
            bridge.preview("DP-1","scale","1.5")
        self.assertEqual(commands,[("output","DP-1","scale","1.5")])
        self.assertIn("KEPT",log.getvalue())
