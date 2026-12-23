#!/usr/bin/env python3
"""One relative pointer movement through Mutter's RemoteDesktop interface."""

import dbus

bus = dbus.SessionBus()
name = "org.gnome.Mutter.RemoteDesktop"
root = dbus.Interface(bus.get_object(name, "/org/gnome/Mutter/RemoteDesktop"), name)
session = dbus.Interface(bus.get_object(name, root.CreateSession()), name + ".Session")
session.Start()
session.NotifyPointerMotionRelative(7.0, 7.0)
session.Stop()
