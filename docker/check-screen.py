"""Require that the viewer shows a drawn window: a failing graphics driver leaves it black."""
import socket
import struct
import time


def black_share():
    """Read the whole screen once over VNC, as noVNC does, and return how much is black."""
    with socket.create_connection(("127.0.0.1", 5900), timeout=20) as connection:
        stream = connection.makefile("rb")
        connection.sendall(stream.read(12))  # Protocol version
        stream.read(stream.read(1)[0])  # Security types
        connection.sendall(b"\x01")  # No password: the port is local to the container
        if stream.read(4) != bytes(4):
            raise SystemExit("The VNC server refused the connection")
        connection.sendall(b"\x01")  # Share the screen with other viewers
        width, height, bits = struct.unpack(">HHB", stream.read(5))
        stream.read(15)
        stream.read(struct.unpack(">I", stream.read(4))[0])  # Desktop name
        connection.sendall(struct.pack(">BxHi", 2, 1, 0))  # Raw pixels only
        connection.sendall(struct.pack(">BBHHHH", 3, 0, 0, 0, width, height))
        black = total = 0
        for _ in range(struct.unpack(">BxH", stream.read(4))[1]):
            size = struct.unpack(">4H", stream.read(12)[:8])
            pixels = memoryview(stream.read(size[2] * size[3] * bits // 8)).cast("I").tolist()
            # Three bytes of colour, and one that a window may fill in or leave empty.
            black += pixels.count(0) + pixels.count(0xFF000000)
            total += len(pixels)
        return black / total


for _ in range(20):
    share = black_share()
    if share < 0.5:
        print(f"The window is drawn ({share:.0%} of the screen is black)")
        break
    time.sleep(1)
else:
    raise SystemExit("The screen stays black: the window is not drawn")
