#!/usr/bin/env python3
"""D-Bus protocol/lifecycle only. All notification pixels are drawn by Rust."""
import html
import os
import re
import subprocess
import sys
import time
import tomllib
import sqlite3
import tempfile
import json
import queue
import threading
import hashlib
import struct
import zlib

try:
    from gi.repository import Gio, GLib
except ImportError:
    print("hks-shell notifications: install python-gobject (python3-gi on Debian)", file=sys.stderr)
    sys.exit(1)

NAME = "org.freedesktop.Notifications"
PATH = "/org/freedesktop/Notifications"
MAX_VISIBLE = 3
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
    image_path = hints.get("image-path", hints.get("image_path", ""))
    if isinstance(image_path, str) and image_path:
        # Validate image hints by the same rules as app_icon; an invalid hint
        # must not suppress a valid application icon.
        preferred = icon_hint(app, image_path, {})
        if preferred:
            return preferred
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

def image_data_png(value):
    """Decode the spec's (iiibiiay) RGB(A) tuple into a bounded thumbnail."""
    if not isinstance(value, (tuple, list)) or len(value) != 7:
        return None
    width, height, stride, alpha, bits, channels, raw = value
    if any(type(n) is not int for n in (width, height, stride, bits, channels)):
        return None
    if (type(alpha) is not bool or not 1 <= width <= 1024 or not 1 <= height <= 1024
            or bits != 8 or channels != (4 if alpha else 3)
            or not width * channels <= stride <= 4096):
        return None
    if not isinstance(raw, (bytes, bytearray, list, tuple)):
        return None
    minimum = stride * (height - 1) + width * channels
    if not minimum <= len(raw) <= stride * height or len(raw) > 4 * 1024 * 1024:
        return None
    try:
        raw = bytes(raw)
    except (ValueError, TypeError):
        return None
    # Notification icons occupy a small tile. Bound decoded raster memory too.
    scale = max(width, height, 128)
    out_w, out_h = max(1, width * 128 // scale), max(1, height * 128 // scale)
    pixels = bytearray()
    for y in range(out_h):
        pixels.append(0)  # PNG filter: none
        row = (y * height // out_h) * stride
        for x in range(out_w):
            offset = row + (x * width // out_w) * channels
            pixels.extend(raw[offset:offset + channels])

    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data)))

    header = struct.pack(">IIBBBBB", out_w, out_h, 8, 6 if alpha else 2, 0, 0, 0)
    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
            + chunk(b"IDAT", zlib.compress(pixels)) + chunk(b"IEND", b""))

class BannerImages:
    """Private, bounded cache kept until the current renderer exits.

    Unique files are never overwritten while an animation may reference them.
    At the limit, use the normal app icon rather than grow the renderer cache.
    Raw notification images never enter the SQLite history.
    """
    LIMIT = 64

    def __init__(self):
        self.directory = None
        self.paths = {}

    def image(self, hints):
        value = hints.get("image-data", hints.get("image_data", hints.get("icon_data")))
        png = image_data_png(value)
        if png is None:
            return None
        key = hashlib.sha256(png).hexdigest()
        if key in self.paths:
            return self.paths[key]
        if len(self.paths) >= self.LIMIT:
            return None
        try:
            if self.directory is None:
                self.directory = tempfile.TemporaryDirectory(prefix="hks-notification-images-")
            path = os.path.join(self.directory.name, key + ".png")
            with open(path, "xb") as file:
                file.write(png)
            self.paths[key] = path
            return path
        except OSError:
            return None

    def clear(self):
        if self.directory is not None:
            self.directory.cleanup()
            self.directory = None
        self.paths.clear()

def identity(value):
    return clean(value.strip(), 80).lower().removesuffix(".desktop") if isinstance(value,str) else ""

def app_key(app, hints):
    value = hints.get("desktop-entry", "")
    if not isinstance(value, str) or not value.strip():
        value = app or "Notification"
    return identity(value) or "notification"

def state_dir():
    return os.path.join(os.environ.get("XDG_STATE_HOME") or os.path.expanduser("~/.local/state"), "hks-shell")

def discover_apps():
    """No executable is launched from a desktop file. Query only the XDG
    application registry and Niri's read-only window IPC."""
    installed = []
    for app in Gio.AppInfo.get_all():
        try:
            if not app.should_show():
                continue
            key = identity(app.get_id())
            if not key:
                continue
            name = clean(app.get_display_name() or key, 80)
            icon = app.get_icon()
            if isinstance(icon,Gio.ThemedIcon):
                names = icon.get_names()
                icon = names[0] if names else ""
            elif isinstance(icon,Gio.FileIcon):
                icon = icon.get_file().get_path() or ""
            else:
                icon = ""
            # Wrapper executable names (flatpak, env, wine, etc.) must not
            # join otherwise unrelated applications.
            executable = os.path.basename(app.get_executable() or "")
            aliases = [name]
            if executable and executable.lower() not in ("flatpak","env","wine","wine64","sh","bash","python","python3","electron","java","steam","xdg-open"):
                aliases.append(executable)
            if isinstance(app,Gio.DesktopAppInfo):
                aliases.append(app.get_startup_wm_class() or "")
            installed.append((key,name,icon_hint(name,icon,{}),aliases))
        except (AttributeError,TypeError,GLib.Error):
            continue
    running = []
    if os.environ.get("NIRI_SOCKET"):
        try:
            result = subprocess.run(["niri","msg","--json","windows"],capture_output=True,text=True,timeout=2,check=True)
            data = json.loads(result.stdout)
            if isinstance(data,list):
                running = [w.get("app_id") for w in data if isinstance(w,dict) and isinstance(w.get("app_id"),str)]
        except (OSError,ValueError,subprocess.SubprocessError):
            pass
    return installed,running

class Catalog:
    """Explicit desktop IDs win. Resolve only unambiguous exact aliases,
    never fuzzy substring matches. Keep legacy configured keys when possible."""
    def __init__(self,installed=(),running=(),observed=()):
        self.rows = {}
        self.aliases = {}
        self.reverse = {}
        for key,name,icon,aliases in installed:
            if key not in self.rows:
                self.rows[key]=(name,icon)
            for alias in (key,*aliases):
                self.add_alias(alias,key)
        for raw in running:
            key=identity(raw)
            if not key:
                continue
            canonical=self.resolve(key)
            if canonical not in self.rows:
                # Steam's window class uses the game's app ID.
                name="Dota 2" if key=="steam_app_570" else clean(raw,80)
                self.rows[canonical]=(name,icon_hint(name,key,{}))
                self.add_alias(name,canonical)
            self.add_alias(key,canonical)
        for key,name,icon in observed:
            canonical=self.resolve(key,name)
            if canonical not in self.rows:
                self.rows[canonical]=(name,icon)
            elif not self.rows[canonical][1] and icon:
                self.rows[canonical]=(self.rows[canonical][0],icon)
            self.add_alias(key,canonical)
            self.add_alias(name,canonical)

    def add_alias(self,alias,key):
        alias=identity(alias)
        if alias:
            self.aliases.setdefault(alias,set()).add(key)
            self.reverse.setdefault(key,set()).add(alias)

    def resolve(self,key,name=""):
        key=identity(key) or "notification"
        if key in self.rows:
            return key
        for value in (key,identity(name)):
            candidates=self.aliases.get(value,set())
            if len(candidates)==1:
                return next(iter(candidates))
        return key

    def policy_key(self,key,configured):
        key=self.resolve(key)
        if key in configured:
            return key
        aliases=sorted(a for a in self.reverse.get(key,()) if a in configured and self.resolve(a)==key)
        return aliases[0] if aliases else key

    def entries(self,configured):
        rows={self.policy_key(key,configured):(name,icon) for key,(name,icon) in self.rows.items()}
        for key in configured:
            canonical=self.resolve(key)
            if canonical not in self.rows:
                rows.setdefault(key,(key,""))
        return sorted(((key,name,icon) for key,(name,icon) in rows.items()),key=lambda row:(row[1].casefold(),row[0]))

class Store:
    """Only the bridge writes the private SQLite history and UI snapshot."""
    def __init__(self):
        self.root = state_dir()
        os.makedirs(self.root, mode=0o700, exist_ok=True)
        path = os.path.join(self.root, "notifications.sqlite3")
        fd = os.open(path, os.O_CREAT | os.O_WRONLY, 0o600)
        os.close(fd)
        os.chmod(path, 0o600)
        self.db = sqlite3.connect(path)
        self.db.execute("PRAGMA secure_delete = ON")
        self.db.executescript("""
            CREATE TABLE IF NOT EXISTS apps (key TEXT PRIMARY KEY, name TEXT, icon TEXT, seen INTEGER);
            CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY, app TEXT, title TEXT, body TEXT, stamp INTEGER);
        """)
        self.db.commit()
        self.installed=[]
        self.running=[]
        self.configured=set()
        self.catalog=Catalog()
        self.discovery=queue.Queue(maxsize=1)
        self.discovering=False
        self.next_discovery=0.0
        self.publish()
        self.poll_catalog()

    def remember(self, key, item, save):
        stamp = int(time.time())
        with self.db:
            self.db.execute("INSERT INTO apps VALUES (?,?,?,?) ON CONFLICT(key) DO UPDATE SET name=excluded.name, icon=excluded.icon, seen=excluded.seen",
                            (key,item["app"],item["icon"],stamp))
            self.db.execute("DELETE FROM apps WHERE key IN (SELECT key FROM apps ORDER BY seen DESC,key LIMIT -1 OFFSET 128)")
            if save:
                self.db.execute("INSERT INTO history(app,title,body,stamp) VALUES (?,?,?,?)",
                                (item["app"],item["title"],item["body"],stamp))
                self.db.execute("DELETE FROM history WHERE id NOT IN (SELECT id FROM history ORDER BY id DESC LIMIT 100)")
        self.publish()

    def poll_catalog(self,configured=None):
        changed=False
        if configured is not None and configured!=self.configured:
            self.configured=configured
            changed=True
        try:
            result=self.discovery.get_nowait()
            self.discovering=False
            if result is not None and result!=(self.installed,self.running):
                self.installed,self.running=result
                changed=True
        except queue.Empty:
            pass
        now=time.monotonic()
        if not self.discovering and now>=self.next_discovery:
            self.discovering=True
            self.next_discovery=now+10
            def scan():
                try:
                    result=discover_apps()
                except Exception as e:
                    print(f"hks-shell application discovery: {e}",file=sys.stderr)
                    result=None
                self.discovery.put(result)
            threading.Thread(target=scan,daemon=True).start()
        if changed:
            self.publish()

    def publish(self):
        observed=list(self.db.execute("SELECT key,name,icon FROM apps ORDER BY seen DESC,key"))
        self.catalog=Catalog(self.installed,self.running,observed)
        fd,path = tempfile.mkstemp(prefix=".notification-index-",dir=self.root)
        try:
            with os.fdopen(fd,"w",encoding="utf-8") as f:
                for key,name,icon in self.catalog.entries(self.configured)[:4096]:
                    f.write("A\t"+"\t".join(map(enc,(key,name,icon)))+"\n")
                for app,title,body,stamp in self.db.execute("SELECT app,title,body,stamp FROM history ORDER BY id DESC"):
                    when=time.strftime("%Y-%m-%d %H:%M",time.localtime(stamp))
                    f.write("H\t"+"\t".join(map(enc,(app,title,body,when)))+"\n")
            os.replace(path,os.path.join(self.root,"notification-index"))
        finally:
            if os.path.exists(path):
                os.unlink(path)

    def poll(self):
        marker = os.path.join(self.root,"clear-notification-history")
        if os.path.exists(marker):
            with self.db:
                self.db.execute("DELETE FROM history")
            self.publish()
            os.unlink(marker)

class Server:
    def __init__(self, renderer, bus):
        self.renderer = renderer
        self.bus = bus
        self.loop = GLib.MainLoop()
        self.items = {}
        self.images = BannerImages()
        self.next_id = 1
        self.view = None
        self.view_retry = 0.0
        self.last_sound = 0.0
        self.last_snapshot = None
        self.config_stamp = None
        self.prefs = {}
        self.store = None
        try:
            self.store = Store()
        except (OSError, sqlite3.Error) as e:
            print(f'hks-shell notification history: {e}', file=sys.stderr)

    def preferences(self):
        path = os.path.join(os.environ.get('XDG_CONFIG_HOME') or os.path.expanduser('~/.config'), 'hks-shell', 'config.toml')
        try:
            st = os.stat(path)
            stamp = (st.st_mtime_ns, st.st_size, st.st_ino)
            if stamp != self.config_stamp:
                with open(path, 'rb') as f:
                    value = tomllib.load(f).get('notifications', {})
                self.prefs = value if isinstance(value, dict) else {}
                self.config_stamp = stamp
        except FileNotFoundError:
            self.prefs = {}
            self.config_stamp = None
        except (OSError, ValueError, AttributeError):
            self.config_stamp = None
        return self.prefs

    def flag(self, key, default=True):
        return self.prefs.get(key, default) is not False

    def app_flag(self, key, field):
        apps=self.prefs.get("apps",{})
        if not isinstance(apps,dict):
            return True
        store=getattr(self,"store",None)
        if store:
            key=store.catalog.policy_key(key,apps)
        app=apps.get(key,{})
        return not isinstance(app,dict) or app.get(field,True) is not False

    def integer(self, key, default, low, high):
        value=self.prefs.get(key,default)
        return min(high,max(low,value)) if type(value) is int else default

    def position(self):
        value=self.prefs.get("position","top-right")
        return value if value in ("top-right","top-left","bottom-right","bottom-left") else "top-right"

    def allowed(self, key):
        return self.flag("enabled") and self.app_flag(key,"enabled")

    def banners(self, key):
        return self.allowed(key) and not self.flag("dnd",False) and self.app_flag(key,"banners")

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

    def trim_visible(self):
        # Keep only the newest active banners. Evicted messages stay in history
        # (if enabled) and must never reappear after newer banners close.
        limit = self.integer("max_visible", MAX_VISIBLE, 1, 3)
        while len(self.items) > limit:
            self.close(next(iter(self.items)), 4)

    def put_banner(self, ident, item):
        # Updating an existing ID refreshes that banner in place, without
        # evicting an unrelated notification or adding a duplicate.
        self.items[ident] = item
        self.trim_visible()

    def visible(self):
        return list(self.items.items())

    def snapshot(self, sound):
        rows = []
        for ident, item in self.visible():
            fields = [str(ident), enc(item["app"]), enc(item["icon"]),
                      enc(item["title"] if self.flag("previews") else "New notification"),
                      enc(item["body"] if self.flag("previews") else ""), "1" if item["default"] else "0"]
            fields.extend(enc(label) for _, label in item["actions"])
            rows.append("\t".join(fields))
        return ("1" if sound else "0") + ":" + self.position() + ":" + ("1" if self.flag("reduce_motion",False) else "0") + "|" + "|".join(rows) + "\n"

    def update(self, sound=False):
        now = time.monotonic()
        if self.view is not None and self.view.poll() is not None:
            self.view = None
            self.last_snapshot = None
            self.view_retry = now + 0.5
        if not self.items and self.view is None:
            self.images.clear()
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
        sound = bool(any(not item['shown'] and not item['silent'] and self.flag('sounds') and self.app_flag(item['key'],'sounds') for _, item in visible) and now - self.last_sound >= 0.15)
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
        self.preferences()
        if self.store:
            try:
                apps=self.prefs.get('apps',{})
                self.store.poll_catalog(set(apps) if isinstance(apps,dict) else set())
                self.store.poll()
            except (OSError,sqlite3.Error) as e:
                print(f"hks-shell notification history: {e}",file=sys.stderr)
        for ident,item in list(self.items.items()):
            if not self.banners(item["key"]):
                self.close(ident, 4)
        self.trim_visible()
        # Every active banner is visible; no hidden backlog.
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
                invocation.return_value(GLib.Variant("(as)", (["body", "actions", "icon-static"],)))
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
            ident = self.allocate_id(replaces)
            self.preferences()
            key=app_key(app,hints)
            if self.store:
                # Preserve the raw notification identity in the persistent
                # registry, but use a resolved key for live policy checks.
                canonical=self.store.catalog.resolve(key,app)
            else:
                canonical=key
            urgency = hints.get("urgency", 1)
            duration = (0 if urgency == 2 else self.integer("duration",5,1,60)) if timeout < 0 else min(timeout / 1000, 3600)
            pairs = [(clean(k, 128), clean(v, 80)) for k, v in zip(actions[::2], actions[1::2])]
            # Default action lives on the body; up to three explicit buttons.
            explicit = [(k, v) for k, v in pairs if k != "default"][:3]
            item = dict(key=canonical,app=clean(app or "Notification", 80),
                icon=icon_hint(app, icon, hints), title=clean(title, 240), body=body_text(body),
                default=any(k == "default" for k, _ in pairs), actions=explicit,
                resident=bool(hints.get("resident", False)), timeout=duration, deadline=None,
                shown=False, silent=bool(hints.get('suppress-sound', False)))
            if self.store:
                try:
                    self.store.remember(key,item,self.allowed(canonical) and self.flag("history") and self.app_flag(canonical,"history") and not hints.get("transient",False))
                except (OSError,sqlite3.Error) as e:
                    print(f"hks-shell notification history: {e}",file=sys.stderr)
            if self.banners(canonical):
                item["icon"] = self.images.image(hints) or item["icon"]
                self.put_banner(ident,item)
            else:
                self.items.pop(ident,None)
            invocation.return_value(GLib.Variant("(u)", (ident,)))
            if ident not in self.items:
                self.emit("NotificationClosed","(uu)",(ident,4))
            self.update()
        except Exception as e:
            print(f"hks-shell notification method {method}: {e}", file=sys.stderr)
            # Do not return twice if a post-reply UI update failed.
            try:
                invocation.return_dbus_error(NAME + ".Failed", "Notification method failed")
            except Exception:
                pass

    def allocate_id(self, replaces):
        if replaces:
            ident = replaces
            if ident >= self.next_id:
                self.next_id = (ident % 4294967295) + 1
        else:
            ident = self.next_id
            while ident in self.items:
                ident = (ident % 4294967295) + 1
            self.next_id = (ident % 4294967295) + 1
        while self.next_id == ident or self.next_id in self.items:
            self.next_id = (self.next_id % 4294967295) + 1
        return ident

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
        except KeyboardInterrupt:
            # Ctrl+C reaches the foreground process group, including this
            # bridge. It is an expected shutdown, not a notification error.
            # Keep the existing renderer cleanup in finally.
            pass
        finally:
            if self.view is not None:
                self.view.terminate()
                try:
                    self.view.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    self.view.kill()
                    self.view.wait()
            if hasattr(self, "images"):
                self.images.clear()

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
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        # Also handle Ctrl+C during startup, before the GLib loop exists.
        sys.exit(0)
