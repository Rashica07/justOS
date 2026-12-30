# HTML to a flat list of blocks, in one pass over the pieces between "<".
# Never slice or index the whole page: it is walked from the start each time.

let LETTERS = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"
let NBSP = "\u{a0}"
# What a tag does; every other tag is inline and ignored.
let KIND = {"a": "a", "button": "gap", "label": "gap", "img": "img", "br": "br", "hr": "hr", "base": "base", "meta": "meta", "pre": "pre", "blockquote": "quote", "ul": "list", "ol": "list", "menu": "list", "li": "li", "table": "table", "tr": "tr", "td": "cell", "th": "cell", "nav": "extra", "footer": "extra", "aside": "extra", "main": "main", "title": "title", "script": "raw", "style": "raw", "svg": "raw", "template": "raw", "noscript": "raw", "iframe": "raw", "textarea": "raw", "select": "raw", "h1": "head", "h2": "head", "h3": "head", "h4": "head", "h5": "head", "h6": "head", "p": "block", "div": "block", "section": "block", "article": "block", "header": "block", "figure": "block", "figcaption": "block", "dl": "block", "dt": "block", "dd": "block", "form": "form", "input": "input", "details": "block", "summary": "block", "address": "block", "center": "block", "body": "block", "head": "block", "caption": "block"}
let ENTITIES = {"amp": "&", "lt": "<", "gt": ">", "quot": "\"", "apos": "'", "nbsp": "\u{a0}", "copy": "©", "reg": "®", "trade": "™", "mdash": "—", "ndash": "–", "hellip": "…", "lsquo": "‘", "rsquo": "’", "sbquo": "‚", "ldquo": "“", "rdquo": "”", "bdquo": "„", "laquo": "«", "raquo": "»", "lsaquo": "‹", "rsaquo": "›", "bull": "•", "middot": "·", "deg": "°", "plusmn": "±", "times": "×", "divide": "÷", "frac12": "½", "frac14": "¼", "euro": "€", "pound": "£", "yen": "¥", "cent": "¢", "sect": "§", "para": "¶", "larr": "←", "rarr": "→", "uarr": "↑", "darr": "↓", "agrave": "à", "aacute": "á", "egrave": "è", "eacute": "é", "igrave": "ì", "iacute": "í", "ograve": "ò", "oacute": "ó", "ugrave": "ù", "uacute": "ú", "Agrave": "À", "Egrave": "È", "Eacute": "É", "auml": "ä", "ouml": "ö", "uuml": "ü", "Auml": "Ä", "Ouml": "Ö", "Uuml": "Ü", "szlig": "ß", "ccedil": "ç", "ntilde": "ñ", "acirc": "â", "ecirc": "ê", "ocirc": "ô", "aring": "å", "oslash": "ø", "aelig": "æ"}

# Whole tags that change nothing, as most of a page's are: skipped at once.
let INERT = {"b": 0, "/b": 0, "i": 0, "/i": 0, "em": 0, "/em": 0, "strong": 0, "/strong": 0, "span": 0, "/span": 0, "code": 0, "/code": 0, "small": 0, "/small": 0, "sup": 0, "/sup": 0, "sub": 0, "/sub": 0, "u": 0, "/u": 0}

struct Block
    kind        # "h", "p", "li", "quote", "pre", "row", "links", "hr", "form"
    text = ""
    level = 0   # heading level, or list depth
    marker = ""
    extra = false   # inside nav, footer or aside
    main = false    # inside <main>
    links = []      # [label, href]
    rows = []       # the links as lines of buttons
    form = nil

# A GET form with one text field.
struct Form
    action
    name = ""
    label = "Search"
    hidden = []     # [name, value]
    fields = 0      # text and password fields: only 1 can be shown
    value = [""]    # what is typed

struct Page
    title = ""
    base = ""
    refresh = ""    # where <meta http-equiv="refresh"> sends
    reader = []     # the blocks without nav, footer and aside
    all = []

# The code point of "#38" or "#x26"; -1 when it is not one.
fn code_point(name)
    let digits = slice(name, 1)
    let base = 10
    if starts_with(digits, "x") or starts_with(digits, "X")
        digits = slice(digits, 1)
        base = 16
    if digits == ""
        return -1
    let n = 0
    for c in lower(digits)
        match index_of("0123456789abcdef", c)
            Some(d) =>
                if d >= base
                    return -1
                n = n * base + d
            None => return -1
        if n > 1114111
            return -1
    if n == 0 or (n >= 55296 and n < 57344)
        return -1
    return n

# Decodes the entities of a text, once. Unknown ones stay as written.
fn decode(text)
    if not contains(text, "&")
        return text
    let parts = split(text, "&")
    let out = [parts[0]]
    for i in 1..len(parts)
        let cut = split(parts[i], ";")
        let name = cut[0]
        let value = nil
        if len(cut) > 1 and len(name) <= 10
            if starts_with(name, "#")
                let n = code_point(name)
                if n >= 0
                    value = chr(n)
            else
                value = ENTITIES.get(name).unwrap_or(nil)
        if value == nil
            push(out, "&" + parts[i])
        else
            push(out, value)
            push(out, join(slice(cut, 1), ";"))
    return join(out, "")

# The value of attribute `name` in the inside of a tag; "" when absent.
fn attr(head, name)
    # The common spelling, name="value", without walking the tag.
    let quoted = split(head, " " + name + "=\"")
    if len(quoted) > 1
        return decode(split(quoted[1], "\"")[0])
    if not contains(lower(head), name)
        return ""
    let flat = replace(replace(replace(head, "\n", " "), "\t", " "), "\r", " ")
    let parts = split(lower(flat), " " + name)
    let at = len(parts[0])
    for i in 1..len(parts)
        at += len(name) + 1
        if starts_with(trim_start(parts[i]), "=")
            let value = trim_start(slice(trim_start(slice(flat, at)), 1))
            if starts_with(value, "\"")
                return decode(split(value, "\"")[1])
            if starts_with(value, "'")
                return decode(split(value, "'")[1])
            return decode(split(value + " ", " ")[0])
        at += len(parts[i])
    return ""

fn loads_a_page(href)
    let low = lower(href)
    if low == "" or starts_with(low, "#")
        return false
    return not (starts_with(low, "javascript:") or starts_with(low, "mailto:") or starts_with(low, "tel:") or starts_with(low, "data:"))

# Collapses the spaces of a paragraph; "\u{1}" stands for <br>.
fn clean(raw)
    let text = join(split(raw), " ")
    if contains(text, "\u{1}")
        text = trim(replace(replace(replace(text, " \u{1}", "\u{1}"), "\u{1} ", "\u{1}"), "\u{1}", "\n"))
    # Invisible marks that justOS's fonts draw as "?".
    return replace(replace(decode(text), "\u{feff}", ""), "\u{200b}", "")

# justOS drops the spaces at the start of a line: keep them as no-break ones.
fn preformatted(raw)
    let text = replace(replace(raw, "\r", ""), "\t", "    ")
    while starts_with(text, "\n")
        text = slice(text, 1)
    text = replace(replace(trim_end(text), "  ", NBSP + NBSP), "\n ", "\n" + NBSP)
    if starts_with(text, " ")
        text = NBSP + slice(text, 1)
    return decode(text)

struct Parser
    page = Page()
    cur = []        # the text of the block being read
    links = []      # its links
    link = ""       # href of the open <a>
    link_from = 0
    link_name = ""  # its aria-label, for a link without text
    link_end = -1   # where the last link closed
    linked = 0      # characters of the block inside links
    lists = []      # one counter per open list; -1 for <ul>
    marker = ""
    heading = 0
    item = false
    quote = 0
    pre = false
    row = false
    extra = 0
    main = false
    form = nil      # the open GET form

    fn end_form(self)
        let f = self.form
        self.form = nil
        if f != nil and f.fields == 1 and f.name != ""
            let b = Block("form")
            b.form = f
            b.extra = self.extra > 0
            push(self.page.all, b)

    fn input(self, head)
        if self.form == nil
            return
        let kind = lower(attr(head, "type"))
        if kind == "hidden"
            push(self.form.hidden, [attr(head, "name"), attr(head, "value")])
        elif kind == "submit"
            if attr(head, "value") != ""
                self.form.label = attr(head, "value")
        elif kind == "" or kind == "text" or kind == "search"
            self.form.name = attr(head, "name")
            self.form.fields += 1
        elif kind == "password" or kind == "email"
            self.form.fields += 2

    fn meta(self, head)
        if lower(attr(head, "http-equiv")) != "refresh"
            return
        # "0; url=/next": only a short delay is a redirect.
        let parts = split(attr(head, "content"), ";")
        if len(parts) < 2 or parse_int(trim(parts[0])).unwrap_or(99) > 5
            return
        let target = trim(join(slice(parts, 1), ";"))
        if starts_with(lower(target), "url=")
            target = trim(slice(target, 4))
        self.page.refresh = replace(replace(target, "'", ""), "\"", "")

    fn text(self, s)
        if s != ""
            push(self.cur, s)

    fn end_link(self)
        if self.link == ""
            return
        let label = clean(join(slice(self.cur, self.link_from), ""))
        if label == ""
            label = self.link_name
        self.linked += len(label)
        self.link_end = len(self.cur)
        # A picture that only opens the picture's own page is of no use here.
        if label != "" and not (starts_with(label, "[image:") and contains(self.link, "File:"))
            let entry = [replace(label, "\n", " "), self.link]
            if not contains(self.links, entry)
                push(self.links, entry)

    # Closes the block being read.
    fn flush(self)
        if self.link != ""
            # A link around several blocks belongs to the first with text.
            self.end_link()
            if len(self.links) > 0
                self.link = ""
            self.link_from = 0
        if len(self.cur) == 0 and len(self.links) == 0
            return
        let raw = join(self.cur, "")
        let text = ""
        if self.pre
            text = preformatted(raw)
        else
            text = clean(raw)
        let links = self.links
        let linked = self.linked
        self.cur = []
        self.links = []
        self.linked = 0
        self.link_end = -1
        if self.row
            text = replace(text, "| | ", "| ")
            if starts_with(text, "| ")
                text = slice(text, 2)
        if text == "" and len(links) == 0
            return
        # MediaWiki's "[edit]" beside every heading.
        if len(links) > 0 and all(links, |l| contains(l[1], "action=edit") or contains(l[1], "veaction="))
            return
        let b = Block("p", text)
        b.main = self.main
        b.links = links
        b.extra = self.extra > 0
        if self.pre
            b.kind = "pre"
        elif self.heading > 0
            b.kind = "h"
            b.level = self.heading
        elif self.row
            b.kind = "row"
        elif self.item
            b.kind = "li"
            b.level = max(len(self.lists), 1)
            b.marker = self.marker
            self.marker = ""
        elif self.quote > 0
            b.kind = "quote"
        # Nothing but links (a menu, a card): only their buttons are shown.
        if len(links) > 0 and b.kind != "pre"
            if len(text) - linked <= 2 * len(links)
                let all = self.page.all
                if len(all) > 0 and all[-1].kind == "links" and all[-1].extra == b.extra and all[-1].main == b.main and len(all[-1].links) < 40
                    extend(all[-1].links, links)
                    return
                b.kind = "links"
                b.text = ""
                b.marker = ""
        push(self.page.all, b)

    # A tag that starts or ends a block.
    fn tag(self, kind, name, closing, head)
        if kind == "cell"
            if self.row
                if not closing and len(self.cur) > 0
                    self.text(" | ")
                return
        if self.row and kind == "block"
            self.text(" ")
            return
        self.flush()
        self.heading = 0
        if kind == "form"
            self.end_form()
            let method = lower(attr(head, "method"))
            if not closing and (method == "" or method == "get")
                self.form = Form(attr(head, "action"))
        if kind == "head"
            self.item = false
            if not closing
                self.heading = ord(name[1]) - 48
        elif kind == "list"
            self.item = false
            if not closing
                push(self.lists, if_ordered(name, head))
            elif len(self.lists) > 0
                pop(self.lists)
                self.item = len(self.lists) > 0
        elif kind == "li"
            self.item = not closing
            self.marker = ""
            if not closing
                self.marker = "•"
                if len(self.lists) > 0 and self.lists[-1] >= 0
                    self.lists[-1] += 1
                    self.marker = "{self.lists[-1]}."
        elif kind == "quote"
            if not closing
                self.quote += 1
            elif self.quote > 0
                self.quote -= 1
        elif kind == "pre"
            self.pre = not closing
        elif kind == "tr"
            self.row = not closing
        elif kind == "table"
            self.row = false
        elif kind == "extra"
            if not closing
                self.extra += 1
            elif self.extra > 0
                self.extra -= 1
        elif kind == "main"
            self.main = not closing
            if not closing
                # A <nav> left open before <main> must not hide the page.
                self.extra = 0
        elif kind == "hr"
            let b = Block("hr")
            b.extra = self.extra > 0
            push(self.page.all, b)

fn if_ordered(name, head)
    if name != "ol"
        return -1
    return min(parse_int(attr(head, "start")).unwrap_or(1), 1000000) - 1

# The lines of buttons under a block: rows() does not wrap, so estimate.
fn button_rows(links, room)
    let rows = []
    let line = []
    let used = 0
    for i in 0..len(links)
        if len(links[i][0]) > 40
            links[i] = [slice(links[i][0], 0, 39) + "…", links[i][1]]
        let w = len(links[i][0]) * 7 + 50
        if used + w > room and len(line) > 0
            push(rows, line)
            line = []
            used = 0
        push(line, i)
        used += w
    if len(line) > 0
        push(rows, line)
    return rows

fn parse(source)
    let p = Parser()
    p.page = Page()
    let pieces = split(source, "<")
    let raw = ""        # the raw-text element being skipped
    let comment = false
    let carry = ""      # a tag cut by a "<" inside a quoted value
    let carried = 0
    let title = []
    p.text(pieces[0])
    for i in 1..len(pieces)
        let s = pieces[i]
        if comment
            let c = split(s, "-->")
            if len(c) > 1
                comment = false
                p.text(join(slice(c, 1), "-->"))
            continue
        if raw != ""
            if starts_with(s, "/") and starts_with(lower(s), "/" + raw)
                raw = ""
                p.text(join(slice(split(s, ">"), 1), ">"))
            elif raw == "title"
                push(title, "<" + s)
            continue
        if carry != ""
            s = carry + "<" + s
            carry = ""
        if s == ""
            p.text("<")
            continue
        let first = s[0]
        if not contains(LETTERS, first)
            if first == "!" and starts_with(s, "!--")
                let c = split(slice(s, 3), "-->")
                if len(c) > 1
                    p.text(join(slice(c, 1), "-->"))
                else
                    comment = true
                continue
            if not (first == "/" or first == "!" or first == "?")
                p.text("<" + s)
                continue
        let parts = split(s, ">")
        let head = parts[0]
        if len(parts) == 2 and contains(INERT, head)
            p.text(parts[1])
            continue
        let used = 1
        # A ">" inside a quoted value does not end the tag.
        if contains(head, "=\"")
            while len(split(head, "\"")) % 2 == 0 and used < len(parts)
                head = head + ">" + parts[used]
                used += 1
            if len(split(head, "\"")) % 2 == 0
                if carried < 3 and i < len(pieces) - 1
                    carry = s
                    carried += 1
                    continue
                head = parts[0]
                used = 1
        carried = 0
        if len(parts) == 1 and not contains(head, "=") and contains(head, " ")
            # "a<b in text": not a tag, keep the words.
            p.text("<" + s)
            continue
        let rest = ""
        if len(parts) == used + 1
            rest = parts[used]
        elif len(parts) > used
            rest = join(slice(parts, used), ">")
        let words = split(head)
        if len(words) == 0
            p.text(rest)
            continue
        let name = lower(words[0])
        let closing = starts_with(name, "/")
        if contains(name, "/")
            name = replace(name, "/", "")
        let kind = KIND.get(name).unwrap_or("")
        if kind == ""
            p.text(rest)
            continue
        if kind == "a"
            p.end_link()
            p.link = ""
            if not closing and contains(head, "href")
                let href = trim(attr(head, "href"))
                if loads_a_page(href)
                    if len(p.cur) == p.link_end
                        p.text(" ")
                    p.link = href
                    p.link_from = len(p.cur)
                    p.link_name = attr(head, "aria-label")
        elif kind == "img"
            let alt = attr(head, "alt")
            if alt != ""
                # Re-escaped: the block's text is decoded once, later.
                p.text(" [image: " + replace(alt, "&", "&amp;") + "] ")
        elif kind == "gap"
            # Controls side by side have no spaces in the source.
            if not p.pre
                p.text(" ")
        elif kind == "br"
            if p.pre
                p.text("\n")
            else
                p.text(" \u{1} ")
        elif kind == "input"
            p.input(head)
        elif kind == "meta"
            p.meta(head)
        elif kind == "base"
            p.page.base = attr(head, "href")
        elif kind == "raw" or kind == "title"
            if not closing and not ends_with(head, "/")
                raw = name
                if kind == "title"
                    push(title, rest)
                continue
        else
            p.tag(kind, name, closing, head)
        p.text(rest)
    p.flush()
    p.end_form()
    let page = p.page
    page.title = clean(join(title, ""))
    finish(page)
    return page

fn weight(blocks)
    let n = 0
    for b in blocks
        n += len(b.text)
        for l in b.links
            n += len(l[0])
    return n

# A long list of links before the first real paragraph is a menu.
fn without_menus(blocks)
    for i in 0..len(blocks)
        if blocks[i].kind == "p" and len(blocks[i].text) >= 120
            let top = filter(slice(blocks, 0, i), |b| not (b.kind == "links" and len(b.links) >= 8))
            return top + slice(blocks, i)
    return blocks

# Button rows, and the reader view: <main> when there is one, without nav,
# footer, aside and menus; all of the page when that leaves almost nothing.
fn finish(page)
    for b in page.all
        if len(b.links) > 0
            b.rows = button_rows(b.links, 720 - 24 * b.level)
    let chosen = filter(page.all, |b| not b.extra)
    let inside = filter(chosen, |b| b.main)
    if weight(inside) >= 200
        chosen = inside
    chosen = without_menus(chosen)
    page.reader = chosen
    if len(chosen) < len(page.all)
        let shown = weight(chosen)
        if len(chosen) == 0 or (shown < 200 and weight(page.all) > 2 * shown)
            page.reader = page.all

# A text file, shown as it is.
fn plain(source)
    let page = Page()
    push(page.all, Block("pre", preformatted(replace(source, "&", "&amp;"))))
    page.reader = page.all
    return page
