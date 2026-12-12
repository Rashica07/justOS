"""The authentication server of apsim.py's Enterprise access points: EAP
(RFC 3748) with EAP-PEAP version 0 (EAP-MSCHAPv2 inside) and EAP-TTLS
(MS-CHAPv2 or PAP inside), the TLS tunnel from Python's ssl module (OpenSSL)
through memory buffers.

Written independently of justOS's Rust code: MS-CHAPv2 from RFC 2759 (MD4
here, DES from the 'cryptography' package), PEAP from
draft-josefsson-pppext-eap-tls-eap and [MS-PEAP], TTLS from RFC 5281. The
keys (MSK) come from the TLS master secret, which Python only gives through
its key log (SSLKEYLOGFILE format).
"""

import datetime
import hashlib
import hmac
import os
import ssl
import struct
import tempfile

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.hazmat.primitives.ciphers import Cipher, modes
from cryptography.x509.oid import NameOID

try:
    from cryptography.hazmat.decrepit.ciphers.algorithms import TripleDES
except ImportError:  # older 'cryptography'
    from cryptography.hazmat.primitives.ciphers.algorithms import TripleDES

USERS = {"mario@uni.example": "password-eap", "anna": "password-anna"}
DOMAIN = "uni.example"

# ---------------------------------------------------------------------------
# MS-CHAPv2


def md4(data):
    def f(x, y, z):
        return (x & y) | (~x & z)

    def g(x, y, z):
        return (x & y) | (x & z) | (y & z)

    def h(x, y, z):
        return x ^ y ^ z

    def rol(v, s):
        v &= 0xFFFFFFFF
        return ((v << s) | (v >> (32 - s))) & 0xFFFFFFFF

    msg = data + b"\x80"
    msg += b"\x00" * ((56 - len(msg) % 64) % 64)
    msg += struct.pack("<Q", len(data) * 8)
    a0, b0, c0, d0 = 0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476
    for off in range(0, len(msg), 64):
        x = struct.unpack("<16I", msg[off:off + 64])
        a, b, c, d = a0, b0, c0, d0
        for k in range(16):
            i = k
            s = [3, 7, 11, 19][k % 4]
            t = rol(a + f(b, c, d) + x[i], s)
            a, b, c, d = d, t, b, c
        for k in range(16):
            i = (k % 4) * 4 + k // 4
            s = [3, 5, 9, 13][k % 4]
            t = rol(a + g(b, c, d) + x[i] + 0x5A827999, s)
            a, b, c, d = d, t, b, c
        order = [0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15]
        for k in range(16):
            s = [3, 9, 11, 15][k % 4]
            t = rol(a + h(b, c, d) + x[order[k]] + 0x6ED9EBA1, s)
            a, b, c, d = d, t, b, c
        a0, b0, c0, d0 = (a0 + a) & 0xFFFFFFFF, (b0 + b) & 0xFFFFFFFF, (c0 + c) & 0xFFFFFFFF, (d0 + d) & 0xFFFFFFFF
    return struct.pack("<4I", a0, b0, c0, d0)


def des(key7, block):
    v = int.from_bytes(key7, "big")
    key = bytes(((v >> (49 - 7 * i)) & 0x7F) << 1 for i in range(8))
    e = Cipher(TripleDES(key * 3), modes.ECB()).encryptor()
    return e.update(block) + e.finalize()


def nt_hash(password):
    return md4(password.encode("utf-16-le"))


def challenge_hash(peer, auth, user):
    user = user.split(b"\\")[-1]
    return hashlib.sha1(peer + auth + user).digest()[:8]


def nt_response(auth, peer, user, password):
    ch = challenge_hash(peer, auth, user)
    z = nt_hash(password) + b"\x00" * 5
    return des(z[0:7], ch) + des(z[7:14], ch) + des(z[14:21], ch)


def authenticator_response(password, nt, peer, auth, user):
    hh = md4(nt_hash(password))
    d = hashlib.sha1(hh + nt + b"Magic server to client signing constant").digest()
    d = hashlib.sha1(d + challenge_hash(peer, auth, user) + b"Pad to make it do more than one iteration").digest()
    return "S=" + d.hex().upper()


def self_test():
    auth = bytes.fromhex("5B5D7C7D7B3F2F3E3C2C602132262628")
    peer = bytes.fromhex("21402324255E262A28295F2B3A337C7E")
    nt = nt_response(auth, peer, b"User", "clientPass")
    assert nt.hex().upper() == "82309ECD8D708B5EA08FAA3981CD83544233114A3D85D6DF"
    assert authenticator_response("clientPass", nt, peer, auth, b"User") == "S=407A5589115FD0D6209F510FE9C04566932CDA56"


self_test()

# ---------------------------------------------------------------------------
# Certificates and TLS


def make_pki(directory):
    """A certificate authority and the server's certificate
    (radius.uni.example), written to `directory`: ca.der for the station."""
    now = datetime.datetime.now(datetime.timezone.utc)
    ca_key = ec.generate_private_key(ec.SECP256R1())
    ca_name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "apsim test CA")])
    ca = (
        x509.CertificateBuilder()
        .subject_name(ca_name)
        .issuer_name(ca_name)
        .public_key(ca_key.public_key())
        .serial_number(1)
        .not_valid_before(now - datetime.timedelta(days=1))
        .not_valid_after(now + datetime.timedelta(days=30))
        .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True)
        .sign(ca_key, hashes.SHA256())
    )
    key = ec.generate_private_key(ec.SECP256R1())
    cert = (
        x509.CertificateBuilder()
        .subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "radius." + DOMAIN)]))
        .issuer_name(ca_name)
        .public_key(key.public_key())
        .serial_number(2)
        .not_valid_before(now - datetime.timedelta(days=1))
        .not_valid_after(now + datetime.timedelta(days=30))
        .add_extension(x509.SubjectAlternativeName([x509.DNSName("radius." + DOMAIN)]), critical=False)
        .sign(ca_key, hashes.SHA256())
    )
    pem = os.path.join(directory, "server.pem")
    with open(pem, "wb") as f:
        f.write(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
        f.write(cert.public_bytes(serialization.Encoding.PEM))
        f.write(ca.public_bytes(serialization.Encoding.PEM))
    with open(os.path.join(directory, "ca.der"), "wb") as f:
        f.write(ca.public_bytes(serialization.Encoding.DER))
    return pem


class Tls:
    """The server's side of a TLS 1.2 tunnel, in memory."""

    pki_dir = None
    pem = None

    def __init__(self):
        if Tls.pem is None:
            Tls.pki_dir = os.environ.get("APSIM_PKI") or tempfile.mkdtemp(prefix="apsim-pki-")
            Tls.pem = make_pki(Tls.pki_dir)
        self.keylog = os.path.join(Tls.pki_dir, "keylog-%d.txt" % id(self))
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.minimum_version = ssl.TLSVersion.TLSv1_2
        ctx.maximum_version = ssl.TLSVersion.TLSv1_2
        ctx.load_cert_chain(Tls.pem)
        ctx.keylog_filename = self.keylog
        self.inb = ssl.MemoryBIO()
        self.outb = ssl.MemoryBIO()
        self.obj = ctx.wrap_bio(self.inb, self.outb, server_side=True)
        self.done = False
        self.client_random = None
        self.server_random = None

    def feed(self, data):
        """TLS bytes from the client; returns (bytes to send, plain data)."""
        if self.client_random is None and len(data) >= 43 and data[0] == 22 and data[5] == 1:
            self.client_random = data[11:43]
        self.inb.write(data)
        plain = b""
        if not self.done:
            try:
                self.obj.do_handshake()
                self.done = True
            except ssl.SSLWantReadError:
                pass
        if self.done:
            while True:
                try:
                    chunk = self.obj.read(65536)
                except (ssl.SSLWantReadError, ssl.SSLZeroReturnError):
                    break
                if not chunk:
                    break
                plain += chunk
        out = self.outb.read()
        if self.server_random is None and len(out) >= 43 and out[0] == 22 and out[5] == 2:
            self.server_random = out[11:43]
        return out, plain

    def write(self, data):
        self.obj.write(data)
        return self.outb.read()

    def export(self, label, n):
        """RFC 5705 keying material (TLS 1.2, no context)."""
        with open(self.keylog) as f:
            lines = f.read().split("\n")
        master = None
        for line in lines:
            p = line.split()
            if len(p) == 3 and p[0] == "CLIENT_RANDOM" and bytes.fromhex(p[1]) == self.client_random:
                master = bytes.fromhex(p[2])
        if master is None:
            raise RuntimeError("no master secret in the key log")
        alg = hashlib.sha384 if "SHA384" in self.obj.cipher()[0] else hashlib.sha256
        seed = label + self.client_random + self.server_random
        out, a = b"", seed
        while len(out) < n:
            a = hmac.new(master, a, alg).digest()
            out += hmac.new(master, a + seed, alg).digest()
        return out[:n]


# ---------------------------------------------------------------------------
# EAP

REQUEST, RESPONSE, SUCCESS, FAILURE = 1, 2, 3, 4
IDENTITY, NAK, TTLS, PEAP, MSCHAPV2, TLV = 1, 3, 21, 25, 26, 33
FRAGMENT = 1000


def packet(code, ident, typ=None, data=b""):
    body = (bytes([typ]) if typ is not None else b"") + data
    return struct.pack("!BBH", code, ident, 4 + len(body)) + body


def avp(code, data, vendor=None):
    flags = 0x40 | (0x80 if vendor else 0)
    head = struct.pack("!IB", code, flags)
    length = 8 + (4 if vendor else 0) + len(data)
    a = head + length.to_bytes(3, "big") + (struct.pack("!I", vendor) if vendor else b"") + data
    return a + b"\x00" * (-len(a) % 4)


def parse_avps(b):
    out = {}
    while len(b) >= 8:
        code = struct.unpack("!I", b[:4])[0]
        flags = b[4]
        n = int.from_bytes(b[5:8], "big")
        if n < 8 or n > len(b):
            break
        if flags & 0x80:
            vendor, data = struct.unpack("!I", b[8:12])[0], b[12:n]
        else:
            vendor, data = 0, b[8:n]
        out[(vendor, code)] = data
        b = b[(n + 3) & ~3:]
    return out


class EapServer:
    """One station's authentication. `send(packet)` gives an EAP packet to
    the access point; `done(msk)` / `failed(why)` end it."""

    def __init__(self, method, log, send, done, failed):
        self.method = method  # PEAP or TTLS
        self.log = log
        self.send_packet = send
        self.done = done
        self.failed = failed
        self.ident = 0
        self.identity = None
        self.tls = None
        self.inbuf = b""
        self.outbuf = b""
        self.state = "identity"
        self.last = None
        self.chap = None
        self.user = None

    def request(self, typ, data):
        self.ident = (self.ident + 1) & 0xFF
        self.last = packet(REQUEST, self.ident, typ, data)
        self.send_packet(self.last)

    def start(self):
        self.state = "identity"
        self.request(IDENTITY, b"")

    def resend(self):
        if self.last:
            self.send_packet(self.last)

    def finish(self, ok, why=""):
        p = packet(SUCCESS if ok else FAILURE, self.ident)
        self.send_packet(p)
        self.last = None
        self.state = "end"
        if ok:
            label = b"client EAP encryption" if self.method == PEAP else b"ttls keying material"
            self.done(self.tls.export(label, 64))
        else:
            self.failed(why)

    def input(self, p):
        if len(p) < 5 or p[0] != RESPONSE or p[1] != self.ident:
            return
        n = struct.unpack("!H", p[2:4])[0]
        typ, data = p[4], p[5:n]
        if self.state == "identity" and typ == IDENTITY:
            self.identity = data
            self.log("EAP identity %r" % data.decode(errors="replace"))
            self.tls = Tls()
            self.state = "tls"
            self.request(self.method, bytes([0x20]))  # Start, version 0
            return
        if typ == NAK:
            self.log("EAP: the station refused the method")
            return self.finish(False, "method refused")
        if typ != self.method or self.state not in ("tls", "inner"):
            return
        flags = data[0]
        payload = data[5:] if flags & 0x80 else data[1:]
        if not payload and self.outbuf:
            return self.send_fragment()
        self.inbuf += payload
        if flags & 0x40:
            return self.request(self.method, b"\x00")  # acknowledge the fragment
        tls_in, self.inbuf = self.inbuf, b""
        out, plain = self.tls.feed(tls_in) if tls_in else (b"", b"")
        if self.tls.done and self.state == "tls":
            self.state = "inner"
            self.log("TLS tunnel up (%s, %s)" % (self.tls.obj.version(), self.tls.obj.cipher()[0]))
            if self.method == PEAP and not plain:
                # The inner identity request, with the server's Finished.
                out += self.tls.write(bytes([IDENTITY]))
        if self.state == "inner" and plain:
            r = self.peap(plain) if self.method == PEAP else self.ttls(plain)
            if r is None:
                return  # finished
            out += r
        elif self.state == "inner" and not tls_in and self.method == TTLS and self.chap == "ok":
            # The acknowledgement after MS-CHAP2-Success.
            return self.finish(True)
        self.outbuf = out
        self.first = True
        self.total = len(out)
        self.send_fragment()

    def send_fragment(self):
        chunk, self.outbuf = self.outbuf[:FRAGMENT], self.outbuf[FRAGMENT:]
        if self.outbuf and self.first:
            d = bytes([0xC0]) + struct.pack("!I", self.total) + chunk
        else:
            d = bytes([0x40 if self.outbuf else 0]) + chunk
        self.first = False
        self.request(self.method, d)

    # -- PEAP version 0 ---------------------------------------------------

    def peap(self, plain):
        if len(plain) >= 5 and plain[0] == RESPONSE and plain[4] == TLV:
            ok = plain[5:11] == b"\x80\x03\x00\x02\x00\x01"
            if ok and self.chap == "ok":
                self.log("PEAP: result TLV acknowledged")
                self.finish(True)
            else:
                self.finish(False, "result TLV")
            return None
        typ = plain[0]
        if typ == IDENTITY:
            self.user = plain[1:]
            self.log("PEAP: inner identity %r" % self.user.decode(errors="replace"))
            self.auth = os.urandom(16)
            name = b"apsim"
            body = bytes([1, 7]) + struct.pack("!H", 4 + 1 + 16 + len(name)) + bytes([16]) + self.auth + name
            return self.tls.write(bytes([MSCHAPV2]) + body)
        if typ == MSCHAPV2 and plain[1] == 2:
            ok, msg = self.check_chap(plain[6:6 + 49], plain[6 + 49:], self.auth)
            if ok:
                self.chap = "ok"
                m = (msg + " M=welcome").encode()
                return self.tls.write(bytes([MSCHAPV2, 3, 7]) + struct.pack("!H", 4 + len(m)) + m)
            m = b"E=691 R=0 C=00000000000000000000000000000000 V=3 M=wrong password"
            return self.tls.write(bytes([MSCHAPV2, 4, 7]) + struct.pack("!H", 4 + len(m)) + m)
        if typ == MSCHAPV2 and plain[1] == 3 and self.chap == "ok":
            tlv = packet(REQUEST, self.ident + 1, TLV, b"\x80\x03\x00\x02\x00\x01")
            return self.tls.write(tlv)
        if typ == MSCHAPV2 and plain[1] == 4:
            self.finish(False, "wrong password")
            return None
        self.log("PEAP: unexpected %r" % plain[:8])
        self.finish(False, "protocol")
        return None

    def check_chap(self, value, name, auth):
        peer, nt = value[:16], value[24:48]
        user = name
        pw = USERS.get(user.decode(errors="replace"))
        if pw is None:
            self.log("MS-CHAPv2: unknown user %r" % user)
            return False, ""
        if not hmac.compare_digest(nt_response(auth, peer, user, pw), nt):
            self.log("MS-CHAPv2: wrong password for %s" % user.decode())
            return False, ""
        self.log("MS-CHAPv2: %s authenticated" % user.decode())
        return True, authenticator_response(pw, nt, peer, auth, user)

    # -- TTLS -------------------------------------------------------------

    def ttls(self, plain):
        a = parse_avps(plain)
        user = a.get((0, 1), b"")
        if (0, 2) in a:
            pw = a[(0, 2)].rstrip(b"\x00").decode(errors="replace")
            if USERS.get(user.decode(errors="replace")) == pw:
                self.log("TTLS/PAP: %s authenticated" % user.decode())
                self.finish(True)
            else:
                self.log("TTLS/PAP: wrong password for %s" % user.decode(errors="replace"))
                self.finish(False, "wrong password")
            return None
        if (311, 25) in a and (311, 11) in a:
            chal = self.tls.export(b"ttls challenge", 17)
            resp = a[(311, 25)]
            if a[(311, 11)] != chal[:16] or resp[0] != chal[16]:
                self.log("TTLS: the challenge is not the tunnel's")
                self.finish(False, "challenge")
                return None
            ok, msg = self.check_chap(resp[2:2 + 48] + b"\x00", user, chal[:16])
            if not ok:
                self.finish(False, "wrong password")
                return None
            self.chap = "ok"
            return self.tls.write(avp(26, bytes([chal[16]]) + msg.encode(), 311))
        self.log("TTLS: no credentials")
        self.finish(False, "protocol")
        return None
