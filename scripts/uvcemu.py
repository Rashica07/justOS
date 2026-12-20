#!/usr/bin/env python3
"""A USB webcam for QEMU, over usbredir: tests the uvc driver without one.

It is a UVC 1.10 camera (1d6b:0102 here, "Webcam Emu") at full speed: a
video control interface and a video streaming interface with one format,
YUY2 160 x 120, and an isochronous IN endpoint (alternate setting 1, 1023
bytes a frame). It answers probe and commit as a real camera does: the
format and picture size asked, the picture's size and the bytes per packet.
Once the host has switched to alternate 1 and starts the isochronous
stream, it sends pictures of four vertical stripes (red, green, blue,
white), each packet with its UVC payload header (FID flips from one
picture to the next, EOF on a picture's last packet).

QEMU keeps the isochronous packets in a buffer of about 120 and drops what
does not fit, so the pictures go two at a time, a few times a second.

Everything it sees and does is printed with a "uvcemu:" prefix; the test
looks for those lines.

Usage: scripts/uvcemu.py --socket PATH
"""
import argparse
import os
import socket
import struct
import sys
import threading
import time


def log(msg):
    print(f"uvcemu: {msg}", flush=True)


HELLO, CONNECT, DISCONNECT, RESET, IFACE_INFO, EP_INFO = 0, 1, 2, 3, 4, 5
SET_CONFIG, GET_CONFIG, CONFIG_STATUS, SET_ALT, GET_ALT, ALT_STATUS = 6, 7, 8, 9, 10, 11
START_ISO, STOP_ISO, ISO_STATUS = 12, 13, 14
START_INT, STOP_INT, INT_STATUS, CANCEL = 15, 16, 17, 21
CONTROL, BULK, ISO, INTERRUPT = 100, 101, 102, 103
CAP_CONNECT_DEVICE_VERSION, CAP_EP_INFO_MAX_PACKET_SIZE = 1, 4
CAP_64BITS_IDS, CAP_32BITS_BULK_LENGTH = 5, 6
ST_SUCCESS, ST_STALL = 0, 4

VID, PID = 0x1D6B, 0x0102
W, H = 160, 120
FRAME_BYTES = W * H * 2
INTERVAL = 400_000          # 100 ns units: 25 pictures a second
PACKET = 1023               # bytes an isochronous frame
EP = 0x81

DEVICE_DESC = struct.pack("<BBHBBBBHHHBBBB", 18, 1, 0x0200, 0xEF, 0x02, 0x01, 64, VID, PID, 0x0100, 1, 2, 0, 1)
STRINGS = {1: "justOS", 2: "Webcam Emu"}
GUID_YUY2 = bytes.fromhex("5955593200001000800000aa00389b71")


def config_desc():
    d = b""
    # Interface association: interfaces 0 and 1 are one video function.
    d += bytes([8, 0x0B, 0, 2, 0x0E, 0x03, 0x00, 2])
    # Interface 0: video control.
    d += struct.pack("<BBBBBBBBB", 9, 4, 0, 0, 0, 0x0E, 0x01, 0x00, 2)
    camera = struct.pack("<BBBBHBBHHHB3s", 18, 0x24, 2, 1, 0x0201, 0, 0, 0, 0, 0, 3, b"\0\0\0")
    output = struct.pack("<BBBBHBBB", 9, 0x24, 3, 2, 0x0101, 0, 1, 0)
    vc_len = 13 + len(camera) + len(output)
    d += struct.pack("<BBBHHIBB", 13, 0x24, 1, 0x0110, vc_len, 48_000_000, 1, 1) + camera + output
    # Interface 1, alternate 0: video streaming, no bandwidth, the format.
    d += struct.pack("<BBBBBBBBB", 9, 4, 1, 0, 0, 0x0E, 0x02, 0x00, 0)
    fmt = struct.pack("<BBBBB", 27, 0x24, 4, 1, 1) + GUID_YUY2 + struct.pack("<BBBBBB", 16, 1, 0, 0, 0, 0)
    frame = struct.pack("<BBBBBHHIIIIBI", 30, 0x24, 5, 1, 0, W, H, FRAME_BYTES * 8 * 25, FRAME_BYTES * 8 * 25, FRAME_BYTES, INTERVAL, 1, INTERVAL)
    vs_len = 14 + len(fmt) + len(frame)
    d += struct.pack("<BBBBHBBBBBBBB", 14, 0x24, 1, 1, vs_len, EP, 0, 2, 0, 0, 0, 1, 0) + fmt + frame
    # Interface 1, alternate 1: the isochronous endpoint.
    d += struct.pack("<BBBBBBBBB", 9, 4, 1, 1, 1, 0x0E, 0x02, 0x00, 0)
    d += struct.pack("<BBBBHB", 7, 5, EP, 0x05, PACKET, 1)
    total = 9 + len(d)
    return struct.pack("<BBHBBBBB", 9, 2, total, 2, 1, 0, 0x80, 250) + d


def string_desc(i):
    if i == 0:
        return bytes([4, 3, 0x09, 0x04])
    s = STRINGS.get(i, "").encode("utf-16-le")
    return bytes([2 + len(s), 3]) + s


# Four vertical stripes, in BT.601 studio range: red, green, blue, white.
STRIPES = [(81, 90, 240), (145, 54, 34), (41, 240, 110), (235, 128, 128)]


def picture():
    row = b""
    for x in range(0, W, 2):
        y, u, v = STRIPES[x * 4 // W]
        row += bytes([y, u, y, v])
    return row * H


class Cam:
    def __init__(self, sock):
        self.sock = sock
        self.out = threading.Lock()
        self.ids64 = False
        self.alt = 0
        self.streaming = False
        self.committed = None
        self.pictures = 0
        self.next_id = 1
        self.fid = 0
        self.pic = picture()

    def send(self, kind, ident, payload):
        with self.out:
            fmt = "<IIQ" if self.ids64 else "<III"
            self.sock.sendall(struct.pack(fmt, kind, len(payload), ident) + payload)

    def recv_exact(self, n):
        b = b""
        while len(b) < n:
            c = self.sock.recv(n - len(b))
            if not c:
                raise EOFError
            b += c
        return b

    def announce(self):
        info = struct.pack("<I", 2)
        info += bytes([0, 1] + [0] * 30) + bytes([0x0E, 0x0E] + [0] * 30)
        info += bytes([1, 2] + [0] * 30) + bytes([0, 0] + [0] * 30)
        self.send(IFACE_INFO, 0, info)
        self.ep_info()
        self.send(CONNECT, 0, struct.pack("<BBBBHHH", 1, 0xEF, 0x02, 0x01, VID, PID, 0x0100))
        log(f"device connected: {VID:04x}:{PID:04x} full speed")

    def ep_info(self):
        types, interval, iface, mps = [255] * 32, [0] * 32, [0] * 32, [0] * 32
        for ep, t, ivl, ifc, size in ((0x00, 0, 0, 0, 64), (0x80, 0, 0, 0, 64), (EP, 1, 1, 1, PACKET)):
            i = ((ep & 0x80) >> 3) | (ep & 0x0F)
            types[i], interval[i], iface[i], mps[i] = t, ivl, ifc, size
        self.send(EP_INFO, 0, bytes(types) + bytes(interval) + bytes(iface) + struct.pack("<32H", *mps))

    def probe_answer(self):
        b = bytearray(34)
        b[2], b[3] = 1, 1
        struct.pack_into("<I", b, 4, INTERVAL)
        struct.pack_into("<I", b, 18, FRAME_BYTES)
        struct.pack_into("<I", b, 22, PACKET)
        struct.pack_into("<I", b, 26, 48_000_000)
        return bytes(b)

    def control(self, ident, d):
        ep, req, rtype, _st, value, index, length = struct.unpack_from("<BBBBHHH", d)
        data = d[10:]
        reply, status = None, ST_SUCCESS
        if rtype & 0x80:
            if rtype == 0x80 and req == 6:
                kind, i = value >> 8, value & 0xFF
                reply = {1: DEVICE_DESC, 2: config_desc(), 3: string_desc(i)}.get(kind)
            elif rtype == 0x80 and req == 0:
                reply = b"\0\0"
            elif rtype == 0x80 and req == 8:
                reply = b"\x01"
            elif rtype == 0xA1 and index & 0xFF == 1 and value >> 8 in (1, 2):
                if req == 0x81:
                    log(f"{'probe' if value >> 8 == 1 else 'commit'} read")
                    reply = self.probe_answer()
                elif req in (0x82, 0x83, 0x84, 0x87):  # min, max, res, def
                    reply = self.probe_answer()
            if reply is None:
                status, reply = ST_STALL, b""
            reply = reply[:length]
            self.send(CONTROL, ident, struct.pack("<BBBBHHH", ep, req, rtype, status, value, index, len(reply)) + reply)
            return
        if rtype == 0x21 and req == 0x01 and index & 0xFF == 1 and value >> 8 in (1, 2):
            fmt, frame, ivl = data[2], data[3], struct.unpack_from("<I", data, 4)[0] if len(data) >= 8 else 0
            what = "probe" if value >> 8 == 1 else "commit"
            ok = fmt == 1 and frame == 1
            log(f"{what}: format {fmt}, frame {frame}, interval {ivl} ({'right' if ok else 'WRONG'})")
            if value >> 8 == 2:
                self.committed = ok
        elif rtype != 0x00:
            log(f"control {rtype:#04x}/{req:#04x} value {value:#06x} index {index:#06x}")
        self.send(CONTROL, ident, struct.pack("<BBBBHHH", ep, req, rtype, status, value, index, len(data)))

    def stream(self):
        """Pictures, two at a time, while the host takes them."""
        sent = 0
        while self.streaming:
            for _ in range(2):
                pic = self.pic
                n = PACKET - 2
                for at in range(0, len(pic), n):
                    last = at + n >= len(pic)
                    hdr = bytes([2, 0x80 | self.fid | (0x02 if last else 0)])
                    payload = hdr + pic[at:at + n]
                    self.send(ISO, self.next_id, struct.pack("<BBH", EP, ST_SUCCESS, len(payload)) + payload)
                    self.next_id += 1
                self.fid ^= 1
                sent += 1
                self.pictures = sent
                if sent in (1, 10, 50):
                    log(f"{sent} pictures sent")
            time.sleep(0.4)

    def run(self):
        version = b"uvcemu 1.0".ljust(64, b"\0")
        caps = (1 << CAP_CONNECT_DEVICE_VERSION) | (1 << CAP_EP_INFO_MAX_PACKET_SIZE) | (1 << CAP_64BITS_IDS) | (1 << CAP_32BITS_BULK_LENGTH)
        self.send(HELLO, 0, version + struct.pack("<I", caps))
        while True:
            if self.ids64:
                kind, length, ident = struct.unpack("<IIQ", self.recv_exact(16))
            else:
                kind, length, ident = struct.unpack("<III", self.recv_exact(12))
            d = self.recv_exact(length) if length else b""
            self.packet(kind, ident, d)

    def packet(self, kind, ident, d):
        if kind == HELLO:
            caps = struct.unpack_from("<I", d, 64)[0] if len(d) >= 68 else 0
            self.ids64 = bool(caps & (1 << CAP_64BITS_IDS))
            self.announce()
        elif kind == RESET:
            log("usb reset")
        elif kind == SET_CONFIG:
            self.send(CONFIG_STATUS, ident, bytes([ST_SUCCESS, d[0]]))
        elif kind == GET_CONFIG:
            self.send(CONFIG_STATUS, ident, bytes([ST_SUCCESS, 1]))
        elif kind == SET_ALT:
            iface, alt = d[0], d[1]
            if iface == 1 and alt != self.alt:
                log(f"alternate {alt}" + (" (the isochronous endpoint)" if alt else " (no bandwidth)"))
                self.alt = alt
            self.send(ALT_STATUS, ident, bytes([ST_SUCCESS, iface, alt]))
            self.ep_info()
        elif kind == GET_ALT:
            self.send(ALT_STATUS, ident, bytes([ST_SUCCESS, d[0], self.alt if d[0] == 1 else 0]))
        elif kind == START_ISO:
            log(f"isochronous stream started ({d[1]} packets a transfer, {d[2]} transfers)" + ("" if self.alt == 1 else ": WRONG, alternate 0"))
            if not self.streaming:
                self.streaming = True
                threading.Thread(target=self.stream, daemon=True).start()
        elif kind == STOP_ISO:
            if self.streaming:
                log(f"isochronous stream stopped after {self.pictures} pictures")
            self.streaming = False
        elif kind in (START_INT, STOP_INT):
            self.send(INT_STATUS, ident, bytes([ST_SUCCESS, d[0]]))
        elif kind == CONTROL:
            self.control(ident, d)
        elif kind == CANCEL:
            pass


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--socket", required=True)
    a = ap.parse_args()
    if os.path.exists(a.socket):
        os.remove(a.socket)
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(a.socket)
    srv.listen(1)
    log(f"waiting for QEMU on {a.socket}")
    conn, _ = srv.accept()
    try:
        Cam(conn).run()
    except (EOFError, ConnectionResetError, BrokenPipeError):
        log("QEMU went away")
    sys.stdout.flush()
    os._exit(0)


if __name__ == "__main__":
    main()
