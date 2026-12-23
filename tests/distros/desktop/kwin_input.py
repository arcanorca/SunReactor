#!/usr/bin/env python3
"""A pointer movement (no arguments) or a click (X Y) through
org_kde_kwin_fake_input, speaking the Wayland wire protocol directly (KWin has no virtual-keyboard protocol). Needs
KWIN_WAYLAND_NO_PERMISSION_CHECKS=1 on the test compositor."""

import os
import socket
import struct
import sys
import time

INTERFACE = "org_kde_kwin_fake_input"


def string(text):
    data = text.encode() + b"\0"
    return struct.pack("=I", len(data)) + data + b"\0" * (-len(data) % 4)


def message(obj, opcode, args=b""):
    return struct.pack("=II", obj, (8 + len(args)) << 16 | opcode) + args


client = socket.socket(socket.AF_UNIX)
client.settimeout(5)
client.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))
# wl_display.get_registry(2), wl_display.sync(3)
client.sendall(message(1, 1, struct.pack("=I", 2)) + message(1, 0, struct.pack("=I", 3)))
buffer, name = b"", None
while True:
    buffer += client.recv(4096)
    done = False
    while len(buffer) >= 8:
        obj, word = struct.unpack_from("=II", buffer)
        size, opcode = word >> 16, word & 0xFFFF
        if len(buffer) < size:
            break
        body, buffer = buffer[8:size], buffer[size:]
        if obj == 2 and opcode == 0:
            global_name, length = struct.unpack_from("=II", body)
            if body[8 : 8 + length - 1].decode() == INTERFACE:
                name = global_name
        done = done or obj == 3
    if done:
        break
if name is None:
    sys.exit("the compositor offers no fake input")
def fixed(*values):
    return struct.pack(f"={len(values)}i", *(int(value * 256) for value in values))


if len(sys.argv) > 2:  # pointer_motion_absolute, then BTN_LEFT down and up
    actions = [
        message(4, 9, fixed(float(sys.argv[1]), float(sys.argv[2]))),
        message(4, 2, struct.pack("=II", 0x110, 1)),
        message(4, 2, struct.pack("=II", 0x110, 0)),
    ]
else:
    actions = [message(4, 1, fixed(7, 7))]
client.sendall(
    message(2, 0, struct.pack("=I", name) + string(INTERFACE) + struct.pack("=II", 1, 4))
    + message(4, 0, string("sunreactor-test") + string("idle wake test"))
)
# Spaced like a hand: a press in the same instant as the motion opens nothing.
for action in actions:
    time.sleep(0.2)
    client.sendall(action)
time.sleep(0.2)
client.sendall(message(1, 0, struct.pack("=I", 5)))
client.recv(4096)
