# Stylesheets: rules indexed by the last part of their selector, and the cascade.
import values

struct Rule
    parts
    links
    weight
    decls
    pseudo
    needs       # names the ancestors must carry, to turn a rule down early

struct Sheet
    index = {}
    count = 0

    fn add(self, selector, decls)
        let spaced = replace(replace(selector, ">", " > "), "\n", " ")
        # "a+b" and "a~b" are written without spaces; "[x~=y]" is left alone.
        if not contains(spaced, "(")
            spaced = replace(replace(replace(spaced, "+", " + "), "~", " ~ "), " ~ =", "~=")
        let tokens = split(spaced)
        let parts = []
        let links = []     # links[i]: how parts[i] is joined to parts[i + 1]
        let link = " "
        let pseudo = ""
        let weight = 0
        for t in tokens
            # Every link here is one not visited yet.
            t = replace(t, ":link", "")
            if t == ""
                continue
            if t == ">" or t == "+" or t == "~"
                link = t
                continue
            if t == ":root"
                t = "html"
            for name in ["::before", "::after", ":before", ":after"]
                if ends_with(t, name)
                    pseudo = replace(name, ":", "")
                    t = slice(t, 0, -len(name))
                    if t == ""
                        t = "*"
            # States, other pseudo elements, attributes and siblings are not supported.
            # :not(a,b): the alternatives that must not fit.
            let nots = []
            while contains(t, ":not(")
                let pieces = split(t, ":not(")
                let closed = split(pieces[1], ")")
                if len(closed) < 2 or contains(closed[0], "(")
                    return
                for other in split(closed[0], ",")
                    # States such as :focus never hold here.
                    let bare = without_places(split(other, "[")[0])
                    if not contains(bare, ":")
                        push(nots, compound(other))
                t = pieces[0] + join(slice(closed, 1), ")")
                if len(pieces) > 2
                    t += ":not(" + join(slice(pieces, 2), ":not(")
            if t == ""
                t = "*"
            let plain = without_places(t)
            if contains(split(plain, "[")[0], ":") 
                return
            let c = compound(t)
            c.nots = nots
            for other in nots
                weight += len(other.classes) * 100 + len(other.attrs) * 100
            weight += (len(c.classes) + len(c.attrs)) * 100
            if c.place != ""
                weight += 100
            if c.id != ""
                weight += 10000
            if c.tag != ""
                weight += 1
            if len(parts) > 0
                push(links, link)
            push(parts, c)
            link = " "
        if len(parts) == 0
            return
        let last = parts[-1]
        let key = "*"
        if last.id != ""
            key = "#" + last.id
        elif len(last.classes) > 0
            key = "." + last.classes[0]
        elif last.tag != ""
            key = last.tag
        self.count += 1
        if not contains(self.index, key)
            self.index[key] = []
        let needs = []
        for i in 0..len(links)
            if links[i] == " " or links[i] == ">"
                for name in names(parts[i])
                    push(needs, name)
        push(self.index[key], Rule(parts, links, weight * 100000 + self.count, decls, pseudo, needs))

struct Compound
    tag
    id
    classes
    attrs        # [name, operator, value]
    place        # "first-child", "last-child", "first-of-type", "last-of-type" or ""
    nots         # compounds that must not fit

let PLACES = ["first-child", "last-child", "first-of-type", "last-of-type"]

fn without_places(t)
    for name in PLACES
        t = replace(t, ":" + name, "")
    return t

fn compound(t)
    let attrs = []
    let place = ""
    for name in PLACES
        if contains(t, ":" + name)
            place = name
            t = replace(t, ":" + name, "")
    if contains(t, "[")
        let pieces = split(t, "[")
        t = pieces[0]
        for piece in slice(pieces, 1)
            let closed = split(piece, "]")
            t += join(slice(closed, 1), "")
            let test = closed[0]
            let op = ""
            for o in ["*=", "^=", "$=", "~=", "="]
                if contains(test, o)
                    op = o
                    break
            if op == ""
                push(attrs, [lower(test), "", ""])
            else
                let kv = split(test, op)
                push(attrs, [lower(kv[0]), op, replace(replace(kv[1], "\"", ""), "'", "")])
    let by_class = split(t, ".")
    let head = split(by_class[0], "#")
    let id = ""
    if len(head) > 1
        id = head[1]
    let classes = slice(by_class, 1)
    for i in 0..len(classes)
        let sub = split(classes[i], "#")
        if len(sub) > 1
            classes[i] = sub[0]
            id = sub[1]
    let tag = lower(head[0])
    if tag == "*"
        tag = ""
    return Compound(tag, id, classes, attrs, place, [])

fn declarations(body)
    let out = []
    let parts = split(body, ";")
    # A "data:" address may hold ";" between its parentheses.
    if contains(body, "url(\"data:") or contains(body, "url('data:") or contains(body, "url(data:")
        parts = values.top_split(body, ";")
    for d in parts
        let at = index_of(d, ":")
        if is_some(at)
            let name = trim(slice(d, 0, at.unwrap()))
            if not starts_with(name, "--")
                name = lower(name)
            let value = trim(replace(slice(d, at.unwrap() + 1), "!important", ""))
            if value != ""
                push(out, [name, value])
    return out

# Does this window (dark, with a mouse, wider than tall) answer the query of
# an "@media" rule? Commas and "or" join alternatives, "and" conditions.
fn media_matches(query, width)
    let q = trim(replace(replace(lower(query), "@media", ""), "\n", " "))
    return any(values.top_split(q, ","), |one| condition(one, width))

fn condition(text, width)
    let words = values.top_split(replace(replace(text, "and(", "and ("), ")and", ") and"), " ")
    if len(words) == 0
        return true
    if words[0] == "not"
        return not condition(join(slice(words, 1), " "), width)
    if contains(words, "or")
        return any(split(join(words, " "), " or "), |one| condition(one, width))
    return all(words, |w| term(w, width))

fn term(word, width)
    if word == "and" or word == "only" or word == "screen" or word == "all"
        return true
    if not starts_with(word, "(")
        return false      # print, speech
    let inner = trim(slice(word, 1, -1))
    if starts_with(inner, "(") or starts_with(inner, "not ")
        return condition(inner, width)
    let flat = replace(inner, " ", "")
    for yes in ["hover:hover", "pointer:fine", "prefers-color-scheme:dark", "orientation:landscape", "prefers-reduced-motion:no-preference"]
        if flat == yes
            return true
    for no in ["forced-colors", "prefers-contrast", "prefers-color-scheme", "prefers-reduced", "orientation", "hover", "pointer", "max-aspect-ratio:1"]
        if starts_with(flat, no)
            return false
    let colon = split(inner, ":")
    if len(colon) == 2
        let name = trim(colon[0])
        let side = 700.0
        if ends_with(name, "width")
            side = width
        let edge = measure_of(colon[1], width)
        if starts_with(name, "min-")
            return side >= edge
        if starts_with(name, "max-")
            return side <= edge
        return true
    if contains(inner, "<") or contains(inner, ">") or contains(inner, "=")
        return ranged(inner, width)
    return true

fn measure_of(text, width)
    return values.length(trim(text), width, 16.0, values.Screen(width, 700.0), 0.0)

# "width <= 600px", "400px < width <= 800px"
fn ranged(inner, width)
    let s = inner
    for op in ["<", ">", "="]
        s = replace(s, op, " " + op + " ")
    s = replace(replace(s, "<  =", "<="), ">  =", ">=")
    let t = values.top_split(s, " ")
    let i = 1
    while i + 1 < len(t)
        let side = []
        for part in [t[i - 1], t[i + 1]]
            if ends_with(part, "width")
                push(side, width)
            elif ends_with(part, "height")
                push(side, 700.0)
            else
                push(side, measure_of(part, width))
        let ok = side[0] == side[1]
        if t[i] == "<"
            ok = side[0] < side[1]
        elif t[i] == ">"
            ok = side[0] > side[1]
        elif t[i] == "<="
            ok = side[0] <= side[1]
        elif t[i] == ">="
            ok = side[0] >= side[1]
        if not ok
            return false
        i += 2
    return true

fn parse(sheet, source, width)
    parse_scoped(sheet, source, width, "")

# ":is(a, b)" and ":where(a, b)" written out: one selector for each choice.
fn alternatives(selector)
    let at = nil
    for name in [":is(", ":where("]
        let found = index_of(selector, name)
        if is_some(found) and (at == nil or found.unwrap() > at)
            at = found.unwrap()
    if at == nil
        return [selector]
    let rest = slice(selector, at)
    let open = index_of(rest, "(").unwrap()
    let c = chars(slice(rest, open + 1))
    let depth = 1
    for i in 0..len(c)
        if c[i] == "("
            depth += 1
        elif c[i] == ")"
            depth -= 1
            if depth == 0
                let out = []
                for choice in values.top_split(join(slice(c, 0, i), ""), ",")
                    if len(out) < 32
                        extend(out, alternatives(slice(selector, 0, at) + trim(choice) + join(slice(c, i + 1), "")))
                return out
    return [selector]

# A selector of a shadow root's styles, seen from the page: ":host" is the
# element that holds the root, everything else is inside it.
fn scoped(selector, tag)
    if tag == ""
        return selector
    let host = tag + "[data-shadow]"
    if starts_with(selector, ":host(")
        let c = chars(slice(selector, 6))
        let depth = 1
        for i in 0..len(c)
            if c[i] == "("
                depth += 1
            elif c[i] == ")"
                depth -= 1
                if depth == 0
                    return host + join(slice(c, 0, i), "") + join(slice(c, i + 1), "")
        return ""
    if starts_with(selector, ":host")
        return host + slice(selector, 5)
    if starts_with(selector, "::slotted(")
        return host + " " + replace(slice(selector, 10), ")", "")
    return host + " " + selector

fn parse_scoped(sheet, source, width, scope)
    # Comments first.
    let pieces = split(source, "/*")
    for i in 1..len(pieces)
        let end = split(pieces[i], "*/")
        pieces[i] = join(slice(end, 1), "*/")
    let blocks = split(join(pieces, ""), "\}")
    let skipping = 0    # depth inside an at-rule that does not apply
    let inside = 0      # depth inside @media that applies
    for block in blocks
        let opens = split(block, "\{")
        if len(opens) == 1
            # The end of an at-rule.
            if skipping > 0
                skipping -= 1
            elif inside > 0
                inside -= 1
            continue
        # All but the last "\{" open at-rules; the last one holds declarations.
        for i in 0..len(opens) - 1
            let head = trim(split(opens[i], ";")[-1])
            if skipping > 0
                if i < len(opens) - 2
                    skipping += 1
                continue
            if starts_with(head, "@")
                # @font-face and the like hold declarations: the "\}" that
                # ends this piece closes them.
                if i == len(opens) - 2
                    continue
                let layer = starts_with(head, "@layer") or (starts_with(head, "@supports") and not starts_with(head, "@supports not"))
                if layer or (starts_with(head, "@media") and media_matches(head, width))
                    inside += 1
                else
                    skipping += 1
            elif i == len(opens) - 2
                let decls = declarations(opens[-1])
                for selector in values.top_split(head, ",")
                    for plain in alternatives(trim(selector))
                        let one = scoped(plain, scope)
                        if one != ""
                            sheet.add(one, decls)

# The tag, id and classes a compound asks for, as keys of one set.
fn names(c)
    let out = map(c.classes, |name| "." + name)
    if c.id != ""
        push(out, "#" + c.id)
    if c.tag != ""
        push(out, c.tag)
    return out

# Counts an element's names into the set of those above, or out of it.
fn see(seen, node, step)
    let own = map(node.classes, |name| "." + name)
    push(own, node.tag)
    if contains(node.attrs, "id")
        push(own, "#" + node.attrs["id"])
    for name in own
        let n = get(seen, name).unwrap_or(0) + step
        if n > 0
            seen[name] = n
        else
            remove(seen, name)

# The cheapest tests first: most rules fail on a tag or a class.
fn fits(c, node)
    if c.tag != "" and c.tag != node.tag
        return false
    for name in c.classes
        if not contains(node.classes, name)
            return false
    if c.id != "" and get(node.attrs, "id").unwrap_or("") != c.id
        return false
    if c.place != ""
        if c.place == "first-child" and node.first != true
            return false
        if c.place == "last-child" and node.last != true
            return false
        if c.place == "first-of-type" and node.first_type != true
            return false
        if c.place == "last-of-type" and node.last_type != true
            return false
    for a in c.attrs
        if not contains(node.attrs, a[0])
            return false
        let v = node.attrs[a[0]]
        if a[1] == "=" and v != a[2]
            return false
        if a[1] == "*=" and not contains(v, a[2])
            return false
        if a[1] == "^=" and not starts_with(v, a[2])
            return false
        if a[1] == "$=" and not ends_with(v, a[2])
            return false
        if a[1] == "~=" and not contains(split(v), a[2])
            return false
    for other in c.nots
        if fits(other, node)
            return false
    return true

fn matches(rule, node, parents)
    if not fits(rule.parts[-1], node)
        return false
    let p = len(parents) - 1
    let at = node
    let i = len(rule.parts) - 2
    while i >= 0
        let link = rule.links[i]
        if link == "+" or link == "~"
            # An element before this one, under the same parent.
            at = at.prev
            while link == "~" and at != nil and not fits(rule.parts[i], at)
                at = at.prev
            if at == nil or not fits(rule.parts[i], at)
                return false
        else
            while link == " " and p >= 0 and not fits(rule.parts[i], parents[p])
                p -= 1
            if p < 0 or not fits(rule.parts[i], parents[p])
                return false
            at = parents[p]
            p -= 1
        i -= 1
    return true

# The declarations that apply to `node`, weakest first.
fn matching(sheet, node, parents, seen)
    let keys = ["*", node.tag]
    if contains(node.attrs, "id")
        push(keys, "#" + node.attrs["id"])
    for c in node.classes
        push(keys, "." + c)
    let found = []
    for k in keys
        if contains(sheet.index, k)
            for rule in sheet.index[k]
                let possible = true
                for name in rule.needs
                    if not contains(seen, name)
                        possible = false
                        break
                if possible and matches(rule, node, parents)
                    push(found, rule)
    sort(found, |r| r.weight)
    return found
