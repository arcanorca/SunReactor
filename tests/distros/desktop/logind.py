#!/usr/bin/env python3
"""A logind for one seat on a private system bus: the calls SunReactor and the
desktops make, recorded in $FAKE_LOGIND_LOG. `SetBrightness` writes the fake
panel. `org.sunreactor.Test.Set(name, bool)` plays lock and sleep."""

import os

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib

LOGIN = "org.freedesktop.login1"
PROPS = "org.freedesktop.DBus.Properties"
SESSION_PATHS = ["/org/freedesktop/login1/session/auto", "/org/freedesktop/login1/session/c1",
                 "/org/freedesktop/login1/session/self"]
USER_PATHS = ["/org/freedesktop/login1/user/self", "/org/freedesktop/login1/user/_1000"]
state = {"LockedHint": False, "IdleHint": False, "PreparingForSleep": False}


sessions = []


def announce(name):
    """What logind does when a session property changes: the daemon listens."""
    for session in sessions:
        session.PropertiesChanged(LOGIN + ".Session", {name: state[name]}, [])


def note(*words):
    with open(os.environ["FAKE_LOGIND_LOG"], "a") as log:
        print(*words, file=log)


def properties(path, interface):
    path_c1 = dbus.ObjectPath(SESSION_PATHS[1])
    if interface.endswith("Manager"):
        return {"PreparingForSleep": state["PreparingForSleep"], "LidClosed": False}
    if interface.endswith("User"):
        return {"Display": dbus.Struct(("c1", path_c1), signature="so"),
                "Sessions": dbus.Array([dbus.Struct(("c1", path_c1), signature="so")], signature="(so)")}
    if interface.endswith("Seat"):
        return {"ActiveSession": dbus.Struct(("c1", path_c1), signature="so")}
    return {"Id": "c1", "Type": os.environ.get("XDG_SESSION_TYPE", "wayland"), "Class": "user",
            "State": "active", "Active": True, "LockedHint": state["LockedHint"],
            "IdleHint": state["IdleHint"], "Remote": False, "VTNr": dbus.UInt32(1),
            "Seat": dbus.Struct(("seat0", dbus.ObjectPath("/org/freedesktop/login1/seat/seat0")), signature="so"),
            "User": dbus.Struct((dbus.UInt32(1000), dbus.ObjectPath(USER_PATHS[0])), signature="uo")}


class Object(dbus.service.Object):
    @dbus.service.method(PROPS, in_signature="ss", out_signature="v", path_keyword="path")
    def Get(self, interface, name, path=None):
        return properties(path, interface)[name]

    @dbus.service.method(PROPS, in_signature="s", out_signature="a{sv}", path_keyword="path")
    def GetAll(self, interface, path=None):
        return properties(path, interface)

    @dbus.service.signal(PROPS, signature="sa{sv}as")
    def PropertiesChanged(self, interface, changed, invalidated):
        pass


class Session(Object):
    @dbus.service.method(LOGIN + ".Session", in_signature="ssu")
    def SetBrightness(self, subsystem, name, value):
        note("SetBrightness", subsystem, name, value)
        with open(f"/sys/class/{subsystem}/{name}/brightness", "w") as file:
            file.write(f"{value}\n")

    @dbus.service.method(LOGIN + ".Session", in_signature="b")
    def SetLockedHint(self, locked):
        note("SetLockedHint", bool(locked))
        state["LockedHint"] = bool(locked)
        announce("LockedHint")

    @dbus.service.method(LOGIN + ".Session", in_signature="b")
    def SetIdleHint(self, idle):
        note("SetIdleHint", bool(idle))
        state["IdleHint"] = bool(idle)
        announce("IdleHint")

    @dbus.service.method(LOGIN + ".Session", in_signature="b")
    def TakeControl(self, force):
        raise dbus.DBusException("no devices here", name=LOGIN + ".DeviceUnavailable")


class Manager(Object):
    @dbus.service.method(LOGIN + ".Manager", in_signature="ssss", out_signature="h")
    def Inhibit(self, what, who, why, mode):
        read, write = os.pipe()
        os.close(write)
        fd = dbus.types.UnixFd(read)
        os.close(read)
        return fd

    @dbus.service.method(LOGIN + ".Manager", in_signature="s", out_signature="o")
    def GetSession(self, name):
        return dbus.ObjectPath(SESSION_PATHS[1])

    @dbus.service.method(LOGIN + ".Manager", in_signature="u", out_signature="o")
    def GetSessionByPID(self, pid):
        return dbus.ObjectPath(SESSION_PATHS[1])

    @dbus.service.method(LOGIN + ".Manager", in_signature="u", out_signature="o")
    def GetUser(self, uid):
        return dbus.ObjectPath(USER_PATHS[0])

    @dbus.service.signal(LOGIN + ".Manager", signature="b")
    def PrepareForSleep(self, start):
        pass

    @dbus.service.method("org.sunreactor.Test", in_signature="sb")
    def Set(self, name, value):
        note("test-set", name, bool(value))
        state[str(name)] = bool(value)
        if name == "PreparingForSleep":
            self.PrepareForSleep(value)
        else:
            announce(str(name))


def main():
    DBusGMainLoop(set_as_default=True)
    bus = dbus.SystemBus()
    keep = [dbus.service.BusName(LOGIN, bus), Manager(bus, "/org/freedesktop/login1"),
            Object(bus, "/org/freedesktop/login1/seat/seat0"), Object(bus, "/org/freedesktop/login1/seat/self")]
    for cls, paths in ((Session, SESSION_PATHS), (Object, USER_PATHS)):
        keep += [cls(bus, path) for path in paths]
    sessions.extend(o for o in keep if isinstance(o, Session))
    GLib.MainLoop().run()


main()
