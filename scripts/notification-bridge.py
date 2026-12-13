#!/usr/bin/env python3
"""D-Bus protocol/lifecycle only. All notification pixels are drawn by Rust."""
import html
import os
import re
import subprocess
import sys
import time
import tomllib

try:
    from gi.repository import Gio, GLib
except ImportError:
    print("hks-shell notifications: install python-gobject (python3-gi on Debian)", file=sys.stderr)
    sys.exit(1)

NAME = "org.freedesktop.Notifications"
PATH = "/org/freedesktop/Notifications"
MAX_VISIBLE = 3
MAX_PENDING = 48
XML = """<node><interface name="org.freedesktop.Notifications">
<method name="GetCapabilities"><arg type="as" direction="out"/></method>
<method name="Notify">
<arg type="s" direction="in"/><arg type="u" direction="in"/>
<arg type="s" direction="in"/><arg type="s" direction="in"/><arg type="s" direction="in"/>
<arg type="as" direction="in"/><arg type="a{sv}" direction="in"/><arg type="i" direction="in"/>
<arg type="u" direction="out"/></method>
<method name="CloseNotification"><arg type="u" direction="in"/></method>
<method name="GetServerInformation"><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/><arg type="s" direction="out"/></method>
<signal name="NotificationClosed"><arg type="u"/><arg type="u"/></signal>
<signal name="ActionInvoked"><arg type="u"/><arg type="s"/></signal>
</interface></node>"""

def clean(text, limit):
    return "".join(c if c >= " " or c == "\n" else " " for c in text)[:limit]

def body_text(text):
    return clean(html.unescape(re.sub(r"</?[^>]{1,256}>", "", text)), 1200)

def enc(text):
    return text.encode("utf-8").hex()

def icon_hint(app, icon, hints):
    desktop = hints.get("desktop-entry", "")
    if not isinstance(desktop, str):
        desktop = ""
    if icon.startswith("file://"):
        f = Gio.File.new_for_uri(icon)
        icon = f.get_path() or ""
    # No remote images or arbitrary special renderer identifiers.
    # Absolute local paths must be regular image files of bounded size.
    if icon.startswith("/"):
        try:
            if not (os.path.isfile(icon) and os.path.getsize(icon) <= 4 * 1024 * 1024
                    and os.path.splitext(icon)[1].lower() in (".png", ".jpg", ".jpeg", ".webp", ".svg")):
                icon = ""
        except OSError:
            icon = ""
    elif not re.fullmatch(r"[a-zA-Z0-9._ -]{0,160}", icon):
        icon = ""
    if not icon and re.fullmatch(r"[a-zA-Z0-9._ -]{1,160}", desktop):
        icon = desktop
    return icon

class Server:
    def __init__(self, renderer, bus):
        self.renderer = renderer
        self.bus = bus
        self.loop = GLib.MainLoop()
        self.items = {}
        self.next_id = 1
        self.view = None
        self.view_retry = 0.0
        self.last_sound = 0.0
        self.last_snapshot = None
        self.config_stamp = None
        self.enabled = True

    def preferences(self):
        path = os.path.join(os.environ.get('XDG_CONFIG_HOME') or os.path.expanduser('~/.config'), 'hks-shell', 'config.toml')
        try:
            st = os.stat(path)
            stamp = (st.st_mtime_ns, st.st_size, st.st_ino)
            if stamp != self.config_stamp:
                with open(path, 'rb') as f:
                    value = tomllib.load(f).get('notifications', {}).get('enabled', True)
                self.enabled = value if isinstance(value, bool) else True
                self.config_stamp = stamp
        except (OSError, ValueError, AttributeError):
            self.enabled = True
            self.config_stamp = None
        return self.enabled

    def emit(self, signal, signature, args):
        self.bus.emit_signal(None, PATH, NAME, signal, GLib.Variant(signature, args))

    def close(self, ident, reason):
        item = self.items.pop(ident, None)
        if item is None:
            return False
        self.emit("NotificationClosed", "(uu)", (ident, reason))
        return True

    def action(self, ident, index):
        item = self.items.get(ident)
        if item is None:
            return
        if index == -1:
            key = "default" if item["default"] else None
        else:
            actions = item["actions"]
            key = actions[index][0] if 0 <= index < len(actions) else None
        if key is not None:
            self.emit("ActionInvoked", "(us)", (ident, key))
            if not item["resident"]:
                self.close(ident, 2)

    def visible(self):
        # Oldest first: bursts do not silently replace the cards already shown.
        return list(self.items.items())[:MAX_VISIBLE]

    def snapshot(self, sound):
        rows = []
        for ident, item in self.visible():
            fields = [str(ident), enc(item["app"]), enc(item["icon"]), enc(item["title"]),
                      enc(item["body"]), "1" if item["default"] else "0"]
            fields.extend(enc(label) for _, label in item["actions"])
            rows.append("\t".join(fields))
        return ("1" if sound else "0") + "|" + "|".join(rows) + "\n"

    def update(self, sound=False):
        now = time.monotonic()
        if self.view is not None and self.view.poll() is not None:
            self.view = None
            self.last_snapshot = None
            self.view_retry = now + 0.5
        if not self.items and self.view is None:
            return
        if self.view is None:
            if now < self.view_retry:
                return
            try:
                self.view = subprocess.Popen([self.renderer, "--notification-view"],
                    stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, bufsize=1)
                GLib.io_add_watch(self.view.stdout, GLib.PRIORITY_DEFAULT, GLib.IO_IN | GLib.IO_HUP | GLib.IO_ERR,
                                  self.on_view, self.view)
                self.last_snapshot = None
            except OSError as e:
                print(f"hks-shell notification renderer: {e}", file=sys.stderr)
                self.view_retry = now + 3
                return
        plain = self.snapshot(False)
        visible = self.visible()
        sound = bool(any(not item['shown'] and not item['silent'] for _, item in visible) and now - self.last_sound >= 0.15)
        if plain == self.last_snapshot and not sound:
            return
        try:
            self.view.stdin.write(self.snapshot(sound))
            self.view.stdin.flush()
            self.last_snapshot = plain
            for _, item in visible:
                item['shown'] = True
            if sound:
                self.last_sound = now
        except (BrokenPipeError, OSError):
            self.view_retry = now + 0.5

    def on_view(self, stream, condition, process):
        if condition & GLib.IO_IN:
            line = stream.readline()
            if line:
                try:
                    parts = line.strip().split("\t")
                    ident = int(parts[1])
                    if parts[0] == "close" and len(parts) == 2:
                        self.close(ident, 2)
                    elif parts[0] == "action" and len(parts) == 3:
                        self.action(ident, int(parts[2]))
                    self.update()
                except (ValueError, IndexError):
                    pass
                return True
        if self.view is process:
            self.view = None
            self.last_snapshot = None
            self.view_retry = time.monotonic() + 0.5
        try:
            process.stdin.close()
        except OSError:
            pass
        stream.close()
        # A compositor-closed surface or failed renderer must not leak a child.
        if process.poll() is None:
            process.terminate()
        GLib.timeout_add(100, self.reap, process)
        return False

    @staticmethod
    def reap(process):
        return process.poll() is None

    def tick(self):
        now = time.monotonic()
        if self.items and not self.preferences():
            for ident in list(self.items):
                self.close(ident, 4)
        # Only start expiry for the three displayed notifications.
        for ident, item in self.visible():
            if item["deadline"] is None and item["timeout"] > 0:
                item["deadline"] = now + item["timeout"]
            elif item["deadline"] is not None and now >= item["deadline"]:
                self.close(ident, 1)
        self.update()
        return True

    def method(self, connection, sender, path, interface, method, params, invocation):
        try:
            if method == "GetCapabilities":
                invocation.return_value(GLib.Variant("(as)", (["body", "actions"],)))
                return
            if method == "GetServerInformation":
                invocation.return_value(GLib.Variant("(ssss)", ("hks-shell", "hks-shell", "0.1.0", "1.2")))
                return
            if method == "CloseNotification":
                ident, = params.unpack()
                if not self.close(ident, 3):
                    invocation.return_dbus_error(NAME + ".InvalidNotification", "Unknown notification")
                    return
                invocation.return_value(GLib.Variant("()", ()))
                self.update()
                return
            if method != "Notify":
                invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method)
                return
            app, replaces, icon, title, body, actions, hints, timeout = params.unpack()
            if replaces in self.items:
                ident = replaces
            else:
                ident = self.next_id
                self.next_id = (ident % 4294967295) + 1
                while self.next_id in self.items:
                    self.next_id = (self.next_id % 4294967295) + 1
            if not self.preferences():
                self.items.pop(ident, None)
                invocation.return_value(GLib.Variant('(u)', (ident,)))
                self.emit('NotificationClosed', '(uu)', (ident, 4))
                self.update()
                return
            urgency = hints.get("urgency", 1)
            duration = (0 if urgency == 2 else 5) if timeout < 0 else min(timeout / 1000, 3600)
            pairs = [(clean(k, 128), clean(v, 80)) for k, v in zip(actions[::2], actions[1::2])]
            # Default action lives on the body; up to three explicit buttons.
            explicit = [(k, v) for k, v in pairs if k != "default"][:3]
            if ident not in self.items and len(self.items) >= MAX_PENDING:
                self.close(next(iter(self.items)), 4)
            self.items[ident] = dict(app=clean(app or "Notification", 80),
                icon=icon_hint(app, icon, hints), title=clean(title, 240), body=body_text(body),
                default=any(k == "default" for k, _ in pairs), actions=explicit,
                resident=bool(hints.get("resident", False)), timeout=duration, deadline=None,
                shown=False, silent=bool(hints.get('suppress-sound', False)))
            invocation.return_value(GLib.Variant("(u)", (ident,)))
            self.update(not bool(hints.get("suppress-sound", False)))
        except Exception as e:
            print(f"hks-shell notification method {method}: {e}", file=sys.stderr)
            # Do not return twice if a post-reply UI update failed.
            try:
                invocation.return_dbus_error(NAME + ".Failed", "Notification method failed")
            except Exception:
                pass

    def parent_closed(self, stream, condition):
        self.loop.quit()
        return False

    def run(self):
        info = Gio.DBusNodeInfo.new_for_xml(XML)
        self.bus.register_object(PATH, info.interfaces[0], self.method, None, None)
        GLib.io_add_watch(sys.stdin, GLib.PRIORITY_DEFAULT, GLib.IO_HUP | GLib.IO_ERR, self.parent_closed)
        GLib.timeout_add(100, self.tick)
        try:
            self.loop.run()
        finally:
            if self.view is not None:
                self.view.terminate()
                try:
                    self.view.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    self.view.kill()
                    self.view.wait()

def main():
    if len(sys.argv) != 2:
        return 2
    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    # RequestName DO_NOT_QUEUE; never replace a different notification daemon.
    reply = bus.call_sync("org.freedesktop.DBus", "/org/freedesktop/DBus",
        "org.freedesktop.DBus", "RequestName", GLib.Variant("(su)", (NAME, 4)),
        GLib.VariantType.new("(u)"), Gio.DBusCallFlags.NONE, 3000, None)
    if reply.unpack()[0] != 1:
        print("hks-shell notifications: another daemon owns org.freedesktop.Notifications", file=sys.stderr)
        return 1
    Server(sys.argv[1], bus).run()
    return 0

if __name__ == "__main__":
    sys.exit(main())
