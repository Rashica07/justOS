# Addresses: what was typed, and links relative to a page.

let SEARCH = "https://html.duckduckgo.com/html/?q="
let LETTERS = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
let SCHEME_CHARS = LETTERS + "0123456789+.-"
# Never percent-encoded in a search.
let UNRESERVED = LETTERS + "0123456789-_.~"
let HEX = "0123456789ABCDEF"

# The scheme of "scheme:rest", lowercase; "" when there is none.
fn scheme(text)
    let parts = split(text, ":")
    if len(parts) < 2 or parts[0] == "" or not contains(LETTERS, parts[0][0])
        return ""
    for c in parts[0]
        if not contains(SCHEME_CHARS, c)
            return ""
    return lower(parts[0])

# Turns what was typed into an address to load.
fn from_input(typed)
    let text = trim(typed)
    let low = lower(text)
    if starts_with(low, "http://") or starts_with(low, "https://") or starts_with(low, "about:") or starts_with(low, "magnet:")
        return replace(text, " ", "%20")
    let host = split(text + "/", "/")[0]
    if not contains(text, " ") and (contains(host, ".") or starts_with(host, "localhost"))
        # A device of the house (a router, a printer) rarely has a certificate.
        let name = split(host, ":")[0]
        if name == "localhost" or all(chars(name), |c| contains("0123456789.", c))
            return "http://" + text
        return "https://" + text
    return SEARCH + encode(text)

fn hex_byte(b)
    return "%" + HEX[b / 16] + HEX[b % 16]

# Percent-encodes text as UTF-8, for a query.
fn encode(text)
    let out = []
    for c in text
        if contains(UNRESERVED, c)
            push(out, c)
        elif c == " "
            push(out, "+")
        else
            let n = ord(c)
            if n < 128
                push(out, hex_byte(n))
            elif n < 2048
                push(out, hex_byte(192 + n / 64) + hex_byte(128 + n % 64))
            elif n < 65536
                push(out, hex_byte(224 + n / 4096) + hex_byte(128 + n / 64 % 64) + hex_byte(128 + n % 64))
            else
                push(out, hex_byte(240 + n / 262144) + hex_byte(128 + n / 4096 % 64) + hex_byte(128 + n / 64 % 64) + hex_byte(128 + n % 64))
    return join(out, "")

# Undoes percent-encoding (UTF-8). What is not valid stays as written.
fn decode(text)
    let parts = split(text, "%")
    let out = [parts[0]]
    let code = 0
    let need = 0
    for i in 1..len(parts)
        let high = index_of(HEX, upper(slice(parts[i], 0, 1)))
        let low = index_of(HEX, upper(slice(parts[i], 1, 2)))
        if len(parts[i]) < 2 or is_none(high) or is_none(low)
            push(out, "%" + parts[i])
            continue
        let b = high.unwrap() * 16 + low.unwrap()
        if b >= 128 and b < 192 and need > 0
            code = code * 64 + b - 128
            need -= 1
        elif b >= 240 and b < 245
            code = b - 240
            need = 3
        elif b >= 224 and b < 240
            code = b - 224
            need = 2
        elif b >= 194 and b < 224
            code = b - 192
            need = 1
        else
            code = b
            need = 0
        if need == 0 and code < 1114112 and (code < 55296 or code >= 57344)
            push(out, chr(code))
        push(out, slice(parts[i], 2))
    return join(out, "")

# Search results link to a redirect page that needs JavaScript or cookies:
# go straight to the address it carries.
fn unwrap_redirect(target)
    if contains(target, "duckduckgo.com/l/?") and contains(target, "uddg=")
        let inner = decode(split(split(target, "uddg=")[1], "&")[0])
        if starts_with(inner, "http://") or starts_with(inner, "https://")
            return inner
    return target

# Removes "." and ".." from a path that starts with "/".
fn normalize(path)
    let out = []
    let parts = split(path, "/")
    for i in 1..len(parts)
        let p = parts[i]
        if p == ".."
            if len(out) > 0
                pop(out)
        elif p != "."
            push(out, p)
        if (p == "." or p == "..") and i == len(parts) - 1
            push(out, "")
    return "/" + join(out, "/")

# The address a link `ref` found on the page at `base` points to.
fn resolve(base, link)
    let target = replace(split(trim(link) + "#", "#")[0], " ", "%20")
    if target == ""
        return base
    if scheme(target) != ""
        return target
    let parts = split(base, "://")
    if len(parts) < 2
        return target
    if starts_with(target, "//")
        return parts[0] + ":" + target
    let rest = split(join(slice(parts, 1), "://") + "#", "#")[0]
    let before_query = split(rest + "?", "?")[0]
    let segments = split(before_query, "/")
    let origin = parts[0] + "://" + segments[0]
    let path = "/" + join(slice(segments, 1), "/")
    if starts_with(target, "?")
        return origin + path + target
    let query_at = split(target + "?", "?")[0]
    let query = slice(target, len(query_at))
    if starts_with(query_at, "/")
        return origin + normalize(query_at) + query
    let dirs = split(path, "/")
    pop(dirs)
    return origin + normalize(join(dirs, "/") + "/" + query_at) + query
