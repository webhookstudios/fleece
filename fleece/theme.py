"""Fleece's color theme: the shared Sedge theme picker, and the colors Fleece sets itself.

The choice (theme, light or dark, accent) is kept in ~/.config/io.github.webhookstudios.Fleece/theme.json.
The code editor, the diff views and the terminal take their colors from it too: GtkSourceView gets a
small style scheme written from the theme's palette, on top of Adwaita or Adwaita-dark.
"""
import hashlib
import os

import gi

from gi.repository import Adw, GLib, GObject, Gtk

from . import APP_ID
from .sedge import picker, themes

STYLES = os.path.join(GLib.get_user_cache_dir(), 'fleece', 'styles')
_theme = None


def _gtksource():
    # Only Code mode needs GtkSourceView, so chat works without it installed.
    gi.require_version('GtkSource', '5')
    from gi.repository import GtkSource
    return GtkSource


def _hex(color, fallback):
    return color if isinstance(color, str) and len(color) == 7 and color.startswith('#') else fallback


class Theme(GObject.Object):
    """Keeps the app in the chosen theme and tells Fleece's own drawing when the colors change."""
    __gsignals__ = {'changed': (GObject.SignalFlags.RUN_FIRST, None, ())}

    def __init__(self):
        super().__init__()
        self.store = picker.FileStore(APP_ID)
        self.manager = picker.ThemeManager(self.store)
        self._schemes = {}
        self._pending = 0
        self._key = self._state_key()
        self.store.connect('changed', lambda *_: self._queue())
        Adw.StyleManager.get_default().connect('notify::dark', lambda *_: self._queue())

    def _state_key(self):
        return (tuple(sorted(picker.state_of(self.store).items())), self.dark())

    def _queue(self):
        if not self._pending:  # one update for a burst of changes (a theme pick also flips dark)
            self._pending = GLib.idle_add(self._update)

    def _update(self):
        self._pending = 0
        key = self._state_key()
        if key != self._key:
            self._key = key
            scheme = None
            for view in _source_views():
                buf = view.get_buffer()
                if getattr(buf, '_fleece_follows_theme', False):
                    scheme = scheme or self.source_scheme()
                    buf.set_style_scheme(scheme)
            self.emit('changed')
        return GLib.SOURCE_REMOVE

    def dark(self):
        return Adw.StyleManager.get_default().get_dark()

    def palette(self):
        return self.manager.palette()

    def add_to_menu(self, menu_button):
        """The theme picker at the top of a main menu."""
        return picker.add_to_menu(menu_button, self.store)

    def follow(self, buffer):
        """Gives a GtkSource.Buffer the theme's colors now and whenever they change."""
        buffer._fleece_follows_theme = True  # found again through its view on the next change
        buffer.set_style_scheme(self.source_scheme())

    def source_scheme(self):
        dark = self.dark()
        pal = self.palette()
        xml, sid = _scheme_xml(pal, dark)
        if sid in self._schemes:
            return self._schemes[sid]
        manager = _gtksource().StyleSchemeManager.get_default()
        try:
            os.makedirs(STYLES, exist_ok=True)
            for name in os.listdir(STYLES):  # only the current scheme is kept on disk
                if name.startswith('fleece-') and name != f'{sid}.xml':
                    os.remove(os.path.join(STYLES, name))
            with open(os.path.join(STYLES, f'{sid}.xml'), 'w') as f:
                f.write(xml)
            if STYLES not in manager.get_search_path():
                manager.prepend_search_path(STYLES)
            manager.force_rescan()
            scheme = manager.get_scheme(sid)
        except OSError:
            scheme = None
        scheme = scheme or manager.get_scheme('Adwaita-dark' if dark else 'Adwaita')
        self._schemes[sid] = scheme
        return scheme


def _source_views():
    """Every GtkSourceView in every window: editors, the minimap and the AI panel's diffs."""
    if 'GtkSource' not in gi.Repository.get_default().get_loaded_namespaces():
        return
    GtkSource = _gtksource()

    def walk(widget):
        child = widget.get_first_child()
        while child:
            if isinstance(child, GtkSource.View):
                yield child
            yield from walk(child)
            child = child.get_next_sibling()
    for win in Gtk.Window.list_toplevels():
        yield from walk(win)


def _scheme_xml(pal, dark):
    """A GtkSourceView scheme with the theme's editor colors; Adwaita's colors for the code itself."""
    bg = _hex(pal.get('view_bg'), '#1d1d20' if dark else '#ffffff')
    fg = _hex(pal.get('window_fg'), '#e4ebe6' if dark else '#1e2b26')
    muted = _hex(pal.get('muted'), themes.mix(fg, bg, 0.45))
    accent_bg = _hex(pal.get('accent_bg'), '#247268')
    accent = _hex(pal.get('accent'), accent_bg)
    line = themes.mix(bg, fg, 0.06 if dark else 0.04)
    styles = {
        'text': (fg, bg),
        'current-line': (None, line),
        'line-numbers': (muted, bg),
        'current-line-number': (fg, line),
        'selection': (fg, themes.mix(accent_bg, bg, 0.55 if dark else 0.72)),
        'selection-unfocused': (fg, themes.mix(accent_bg, bg, 0.72 if dark else 0.84)),
        'cursor': (accent, None),
        'right-margin': (muted, muted),
        'map-overlay': (None, muted),
        'background-pattern': (None, themes.mix(bg, fg, 0.03)),
    }
    rows = ''.join(
        f'  <style name="{name}"' + (f' foreground="{f}"' if f else '') + (f' background="{b}"' if b else '') + '/>\n'
        for name, (f, b) in styles.items())
    parent = 'Adwaita-dark' if dark else 'Adwaita'
    body = f'  <description>Fleece, in the current Sedge theme</description>\n{rows}'
    sid = 'fleece-' + hashlib.sha1((parent + body).encode()).hexdigest()[:10]
    xml = (f'<?xml version="1.0" encoding="UTF-8"?>\n'
           f'<style-scheme id="{sid}" name="Fleece" version="1.0" parent-scheme="{parent}">\n{body}</style-scheme>\n')
    return xml, sid


def setup():
    """Called once at startup, after sedge.apply()."""
    global _theme
    _theme = Theme()
    return _theme


def current():
    return _theme


def follow(buffer):
    """Theme colors for a GtkSource.Buffer (plain Adwaita before setup(), for example in tests)."""
    if _theme:
        _theme.follow(buffer)
    else:
        manager = _gtksource().StyleSchemeManager.get_default()
        buffer.set_style_scheme(manager.get_scheme(
            'Adwaita-dark' if Adw.StyleManager.get_default().get_dark() else 'Adwaita'))
