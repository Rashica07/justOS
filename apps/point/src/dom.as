# HTML to a tree of elements.
import html

struct Node
    tag
    attrs
    classes
    kids = []
    text = ""
    style = {}
    first = false
    last = false
    first_type = false     # the same among the siblings with its tag
    last_type = false
    prev = nil      # the element before this one, under the same parent

let VOID = {"area": 1, "base": 1, "br": 1, "col": 1, "embed": 1, "hr": 1, "img": 1, "input": 1, "link": 1, "meta": 1, "source": 1, "track": 1, "wbr": 1}
let HIDDEN = {"script": 1, "noscript": 1, "template": 1, "svg": 1, "iframe": 1}
# Their content is kept as written: it is not HTML.
let RAW = {"script": 1, "style": 1, "svg": 1}

fn decode(s)
    if not contains(s, "&")
        return s
    return replace(html.decode(s), "\u{a0}", " ")

# `name="value"`, `name='value'`, `name=value` or a bare `name`, which is "".
fn attributes(source)
    let out = {}
    let text = trim(source)
    if text == "" or text == "/"
        return out
    let c = chars(text)
    let n = len(c)
    let i = 0
    while i < n
        while i < n and (is_space(c[i]) or c[i] == "/")
            i += 1
        let start = i
        while i < n and not is_space(c[i]) and c[i] != "=" and c[i] != "/"
            i += 1
        let name = lower(join(slice(c, start, i), ""))
        while i < n and is_space(c[i])
            i += 1
        let value = ""
        if i < n and c[i] == "="
            i += 1
            while i < n and is_space(c[i])
                i += 1
            if i < n and (c[i] == "\"" or c[i] == "'")
                let quote = c[i]
                i += 1
                start = i
                while i < n and c[i] != quote
                    i += 1
                value = decode(join(slice(c, start, i), ""))
                i += 1
            else
                start = i
                while i < n and not is_space(c[i])
                    i += 1
                value = decode(join(slice(c, start, i), ""))
        if name != "" and not contains(out, name)
            out[name] = value
    return out

# The quote an attribute value leaves open at the end of `piece`, or "".
# `quote` is the one already open where the piece starts.
fn open_quote(quote, piece)
    let rest = piece
    while true
        if quote != ""
            let bits = split(rest, quote)
            if len(bits) == 1
                return quote
            rest = join(slice(bits, 1), quote)
            quote = ""
        let double = split(rest, "=\"")
        let single = split(rest, "='")
        if len(double) == 1 and len(single) == 1
            return ""
        if len(double[0]) < len(single[0])
            quote = "\""
            rest = join(slice(double, 1), "=\"")
        else
            quote = "'"
            rest = join(slice(single, 1), "='")
    return ""

fn is_space(ch)
    return ch == " " or ch == "\n" or ch == "\t" or ch == "\r"

# The document node. A <script> or <style> element has its content in `text`.
fn parse(source)
    let root = Node("#root", {}, [])
    let stack = [root]
    let skip = ""      # inside this tag, nothing is markup
    let skipped = nil  # the <script> or <style> being read
    let chunks = split(source, "<")
    let next = 0
    let comment = false
    while next < len(chunks)
        let i = next
        next += 1
        let chunk = chunks[i]
        if comment or (skip == "" and starts_with(chunk, "!--"))
            # Nothing in a comment is markup.
            let closed = split(chunk, "-->")
            comment = len(closed) == 1
            if not comment
                add_text(stack[-1], join(slice(closed, 1), "-->"))
            continue
        if skip != ""
            if starts_with(lower(slice(chunk, 0, len(skip) + 1)), "/" + skip)
                skip = ""
                let rest = split(chunk, ">")
                if len(rest) > 1
                    add_text(stack[-1], join(slice(rest, 1), ">"))
                if skipped != nil and skipped.tag == "svg"
                    skipped.text += "</svg>"
                skipped = nil
            elif skipped != nil
                skipped.text += "<" + chunk
            continue
        if i == 0 or starts_with(chunk, "!")
            continue
        let parts = split(chunk, ">")
        let head = parts[0]
        let used = 1
        # A ">" or "<" between the quotes of a value does not end the tag.
        let quote = ""
        if not starts_with(head, "/")
            quote = open_quote("", head)
        while quote != ""
            if used < len(parts)
                head += ">" + parts[used]
                quote = open_quote(quote, parts[used])
                used += 1
            elif next < len(chunks)
                parts = split(chunks[next], ">")
                next += 1
                head += "<" + parts[0]
                quote = open_quote(quote, parts[0])
                used = 1
            else
                break
        let tail = join(slice(parts, used), ">")
        if starts_with(head, "/")
            let name = lower(trim(slice(head, 1)))
            let k = len(stack) - 1
            while k > 0
                if stack[k].tag == name
                    while len(stack) > k
                        pop(stack)
                    break
                k -= 1
        else
            let words = split(replace(head, "\n", " "))
            if len(words) == 0
                continue
            let tag = lower(replace(words[0], "/", ""))
            if (tag == "p" or tag == "li") and stack[-1].tag == tag
                pop(stack)
            let attrs = attributes(slice(head, len(words[0])))
            let node = Node(tag, attrs, split(get(attrs, "class").unwrap_or("")))
            push(stack[-1].kids, node)
            # A declarative shadow root is markup, to be shown.
            let shadow = tag == "template" and contains(attrs, "shadowrootmode")
            if tag == "style" or (contains(HIDDEN, tag) and not shadow)
                if not ends_with(head, "/")
                    skip = tag
                    # Scripts and styles keep their text, as written.
                    if contains(RAW, tag)
                        skipped = node
                        node.text = tail
                        if tag == "svg"
                            node.text = "<" + head + ">" + tail
                    continue
            if not contains(VOID, tag) and not ends_with(head, "/")
                push(stack, node)
        # The line break right after <pre> is not part of its text.
        if starts_with(head, "pre") and starts_with(tail, "\n")
            tail = slice(tail, 1)
        add_text(stack[-1], tail)
    wrap(root)
    compose(root)
    number(root)
    return root

# An element with a shadow root shows the root's content, with its own
# children where the slots are. The root's styles are kept to that element:
# their <style> nodes carry the tag they belong to in "data-scope".
fn compose(node)
    for k in node.kids
        compose(k)
    let at = -1
    for i in 0..len(node.kids)
        if node.kids[i].tag == "template" and contains(node.kids[i].attrs, "shadowrootmode")
            at = i
            break
    if at < 0
        return
    let shadow = node.kids[at]
    let light = []
    for i in 0..len(node.kids)
        if i != at
            push(light, node.kids[i])
    node.attrs["data-shadow"] = ""
    scope_styles(shadow, node.tag)
    fill_slots(shadow, light)
    node.kids = shadow.kids

fn scope_styles(node, tag)
    for k in node.kids
        if k.tag == "style"
            k.attrs["data-scope"] = tag
        else
            scope_styles(k, tag)

fn fill_slots(node, light)
    for k in node.kids
        if k.tag == "slot"
            let name = get(k.attrs, "name").unwrap_or("")
            let given = filter(light, |l| get(l.attrs, "slot").unwrap_or("") == name)
            if len(given) > 0
                k.kids = given
        else
            fill_slots(k, light)

# A page may leave out <html> and <body>: browsers add them, and styles
# count on it.
fn wrap(root)
    if any(root.kids, |k| k.tag == "html")
        return
    let body = root.kids
    if not any(root.kids, |k| k.tag == "body")
        body = [Node("body", {}, [], root.kids)]
    root.kids = [Node("html", {}, [], body)]

# Which elements are the first and last of their parent.
fn number(node)
    let elements = filter(node.kids, |k| k.tag != "#text")
    if len(elements) > 0
        elements[0].first = true
        elements[-1].last = true
    for i in 1..len(elements)
        elements[i].prev = elements[i - 1]
    let found = {}
    for k in elements
        k.first_type = not contains(found, k.tag)
        if not k.first_type
            found[k.tag].last_type = false
        k.last_type = true
        found[k.tag] = k
    for k in elements
        number(k)

fn add_text(parent, text)
    if text != ""
        push(parent.kids, Node("#text", {}, [], [], decode(text)))

# The tree as lists, to hand it to JavaScript, and back.
fn data(node)
    if node.tag == "#text"
        return node.text
    let kids = map(node.kids, |k| data(k))
    if node.text != ""
        kids = [node.text]
    return [node.tag, node.attrs, kids]

fn element(item)
    if type_of(item) == "string"
        return Node("#text", {}, [], [], item)
    let tag = item[0]
    let node = Node(tag, item[1], split(get(item[1], "class").unwrap_or("")))
    if contains(RAW, tag)
        node.text = join(item[2], "")
    else
        node.kids = map(item[2], |k| element(k))
    return node

fn document(items)
    let root = Node("#root", {}, [], map(items, |k| element(k)))
    number(root)
    return root
