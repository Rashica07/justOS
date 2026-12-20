#!/usr/bin/env python3
"""JustShare on the local network, from any computer with Python: finds the
devices nearby (justOS, the JustShare app for Android), sends them files or
a text, and receives what they send. The protocol is in docs/share.md.

Needs the `cryptography` package (pip install cryptography).

Usage:
  justshare.py list                       devices nearby
  justshare.py send <device|ip[:port]> <file>...
  justshare.py text <device|ip[:port]> <text>
  justshare.py receive [folder]           wait for files (accepts after
                                          showing the code; -y: without asking)
"""
import json
import os
import socket
import struct
import sys
import time
import hashlib
import secrets

from cryptography.hazmat.primitives.asymmetric.x25519 import X25519PrivateKey, X25519PublicKey
from cryptography.hazmat.primitives.ciphers.aead import ChaCha20Poly1305
from cryptography.hazmat.primitives import serialization

DISCOVERY_PORT = 47810
PORT = 47811
CHUNK = 64 * 1024
ME = {"id": secrets.token_hex(8), "name": socket.gethostname()[:40] or "Computer", "kind": "pc", "ver": 1}


def raw(pub):
    return pub.public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)


def h(label, *parts):
    d = hashlib.sha256(label)
    for p in parts:
        d.update(p)
    return d.digest()


def code_of(cpub, spub):
    return int.from_bytes(h(b"justshare code", cpub, spub)[:4], "big") % 1_000_000


class Link:
    def __init__(self, sock):
        self.s = sock
        self.seal = self.open = None
        self.sent = self.received = 0

    def send(self, ty, payload=b""):
        body = bytes([ty]) + payload
        if self.seal:
            body = self.seal.encrypt(b"\0" * 4 + struct.pack(">Q", self.sent), body, None)
            self.sent += 1
        self.s.sendall(struct.pack(">I", len(body)) + body)

    def _exact(self, n):
        b = b""
        while len(b) < n:
            got = self.s.recv(n - len(b))
            if not got:
                raise EOFError("closed")
            b += got
        return b

    def recv(self):
        (n,) = struct.unpack(">I", self._exact(4))
        if n == 0 or n > (1 << 20) + 32:
            raise ValueError("bad frame")
        body = self._exact(n)
        if self.open:
            body = self.open.decrypt(b"\0" * 4 + struct.pack(">Q", self.received), body, None)
            self.received += 1
        return body[0], body[1:]

    def handshake(self, client):
        k = X25519PrivateKey.generate()
        mine = raw(k.public_key())
        hello = json.dumps(dict(ME, key=mine.hex())).encode()
        if client:
            self.send(ord("H"), hello)
        ty, p = self.recv()
        if ty != ord("H"):
            raise ValueError("no hello")
        if not client:
            self.send(ord("H"), hello)
        peer = json.loads(p)
        theirs = bytes.fromhex(peer["key"])
        shared = k.exchange(X25519PublicKey.from_public_bytes(theirs))
        cpub, spub = (mine, theirs) if client else (theirs, mine)
        c2s = ChaCha20Poly1305(h(b"justshare c2s", shared, cpub, spub))
        s2c = ChaCha20Poly1305(h(b"justshare s2c", shared, cpub, spub))
        self.seal, self.open = (c2s, s2c) if client else (s2c, c2s)
        return peer, code_of(cpub, spub)


def discover(seconds=2.0):
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    s.settimeout(0.3)
    found = {}
    probe = b"JUSTSHARE? " + json.dumps(ME).encode()
    end = time.time() + seconds
    last = 0
    while time.time() < end:
        if time.time() - last > 0.8:
            s.sendto(probe, ("255.255.255.255", DISCOVERY_PORT))
            last = time.time()
        try:
            data, (ip, _) = s.recvfrom(4096)
        except socket.timeout:
            continue
        if data.startswith(b"JUSTSHARE "):
            d = json.loads(data[10:])
            if d.get("id") != ME["id"]:
                found[d["id"]] = dict(d, ip=ip)
    return list(found.values())


def resolve(who):
    host, _, port = who.partition(":")
    try:
        socket.inet_aton(host)
        return host, int(port or PORT), who
    except OSError:
        pass
    for d in discover():
        if who in (d.get("name"), d.get("id")):
            return d["ip"], int(d.get("port", PORT)), d["name"]
    sys.exit(f"{who}: not found nearby")


def send(who, paths=(), text=None):
    ip, port, name = resolve(who)
    sock = socket.create_connection((ip, port), timeout=10)
    sock.settimeout(180)
    link = Link(sock)
    peer, code = link.handshake(True)
    print(f"{peer.get('name')}: code {code:06d}, waiting for an answer...")
    files = [{"name": os.path.basename(p), "size": os.path.getsize(p)} for p in paths]
    offer = {"files": files}
    if text is not None:
        offer["text"] = text
    link.send(ord("O"), json.dumps(offer).encode())
    ty, _ = link.recv()
    if ty == ord("R"):
        sys.exit("declined")
    if ty != ord("A"):
        sys.exit(f"unexpected answer {chr(ty)}")
    for p in paths:
        with open(p, "rb") as f:
            while chunk := f.read(CHUNK):
                link.send(ord("F"), chunk)
    link.send(ord("E"))
    ty, p = link.recv()
    print("done" if ty == ord("D") else f"failed ({chr(ty)})")
    sock.close()


def receive(folder, ask=True):
    os.makedirs(folder, exist_ok=True)
    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    u.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    u.bind(("", DISCOVERY_PORT))
    u.setblocking(False)
    t = socket.socket()
    t.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    t.bind(("", PORT))
    t.listen(4)
    t.settimeout(0.2)
    print(f"{ME['name']}: waiting on port {PORT}")
    while True:
        try:
            while True:
                data, addr = u.recvfrom(4096)
                if data.startswith(b"JUSTSHARE? "):
                    u.sendto(b"JUSTSHARE " + json.dumps(dict(ME, port=PORT)).encode(), addr)
        except BlockingIOError:
            pass
        try:
            sock, addr = t.accept()
        except socket.timeout:
            continue
        sock.settimeout(120)
        try:
            take(Link(sock), folder, ask)
        except Exception as e:  # one bad sender doesn't stop the others
            print(f"{addr[0]}: {e}")
        sock.close()


def take(link, folder, ask):
    peer, code = link.handshake(False)
    ty, p = link.recv()
    offer = json.loads(p)
    files = offer.get("files", [])
    print(f"{peer.get('name')} sends {len(files)} file(s){' and a text' if offer.get('text') else ''}, code {code:06d}")
    for f in files:
        print(f"  {f['name']} ({f['size']} bytes)")
    if ask and input("accept? [y/N] ").strip().lower() not in ("y", "s", "yes", "si"):
        link.send(ord("R"))
        return
    link.send(ord("A"))
    for f in files:
        name = os.path.basename(f["name"]) or "file"
        path = os.path.join(folder, name)
        n = 2
        while os.path.exists(path):
            stem, ext = os.path.splitext(name)
            path = os.path.join(folder, f"{stem} ({n}){ext}")
            n += 1
        got = 0
        with open(path, "wb") as out:
            while got < f["size"]:
                ty, p = link.recv()
                if ty != ord("F"):
                    raise ValueError("cancelled")
                out.write(p)
                got += len(p)
        print(f"  saved {path}")
    ty, _ = link.recv()
    if ty != ord("E"):
        raise ValueError("no end")
    link.send(ord("D"), b'{"ok":true}')
    if offer.get("text"):
        print("text:", offer["text"])


def main():
    a = sys.argv[1:]
    if not a or a[0] in ("-h", "--help"):
        print(__doc__)
    elif a[0] == "list":
        for d in discover(3):
            print(f"{d.get('name')}  ({d.get('kind')}, {d['ip']}:{d.get('port')})")
    elif a[0] == "send" and len(a) >= 3:
        send(a[1], a[2:])
    elif a[0] == "text" and len(a) >= 3:
        send(a[1], text=" ".join(a[2:]))
    elif a[0] == "receive":
        rest = [x for x in a[1:] if x != "-y"]
        receive(rest[0] if rest else ".", ask="-y" not in a)
    else:
        print(__doc__)


if __name__ == "__main__":
    main()
