def screenshot(path):
    """The whole virtual screen, through KWin, as a PNG. Pasted by
    inside-widget.sh into the nest driver, whose imports it uses."""
    import struct
    import zlib
    read, write = os.pipe()
    # Another process drains the pipe: a blocking D-Bus call here must not stop it.
    with open(path + ".raw", "wb") as raw:
        reader = subprocess.Popen(["cat"], stdin=read, stdout=raw)
    os.close(read)
    shot = dbus.Interface(dbus.SessionBus().get_object("org.kde.KWin", "/org/kde/KWin/ScreenShot2"),
                          "org.kde.KWin.ScreenShot2")
    meta = shot.CaptureWorkspace(dbus.Dictionary({}, signature="sv"), dbus.types.UnixFd(write), timeout=60)
    os.close(write)
    reader.wait(60)
    data = pathlib.Path(path + ".raw").read_bytes()
    os.unlink(path + ".raw")
    width, height, stride = int(meta["width"]), int(meta["height"]), int(meta["stride"])
    rows = bytearray()
    for y in range(height):
        line = data[y * stride : y * stride + width * 4]
        rgb = bytearray(width * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = line[2::4], line[1::4], line[0::4]
        rows += b"\0" + rgb
    chunk = lambda kind, body: struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    with open(path, "wb") as out:
        out.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                  + chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b""))
