# The computed style of every element.
import css
import dom
import values

let BLOCK = {"html": 1, "body": 1, "div": 1, "p": 1, "h1": 1, "h2": 1, "h3": 1, "h4": 1, "h5": 1, "h6": 1, "ul": 1, "ol": 1, "li": 1, "section": 1, "article": 1, "header": 1, "footer": 1, "nav": 1, "main": 1, "aside": 1, "figure": 1, "figcaption": 1, "blockquote": 1, "pre": 1, "table": 1, "tr": 1, "form": 1, "details": 1, "textarea": 1, "center": 1, "tbody": 1, "thead": 1, "tfoot": 1, "summary": 1, "dl": 1, "dt": 1, "dd": 1, "hr": 1}
let NONE = {"head": 1, "style": 1, "script": 1, "noscript": 1, "template": 1, "meta": 1, "link": 1, "title": 1}
let SIZES = {"h1": 2.0, "h2": 1.5, "h3": 1.17, "h5": 0.83, "h6": 0.67, "small": 0.83}
let MARGINS = {"h1": 0.67, "h2": 0.83, "h3": 1.0, "h4": 1.33, "h5": 1.67, "h6": 2.33, "p": 1.0, "ul": 1.0, "ol": 1.0, "dl": 1.0, "pre": 1.0, "blockquote": 1.0, "figure": 1.0}
let INHERITED = ["color", "font-size", "font-weight", "line-height", "text-align", "white-space", "text-transform", "visibility", "list-style", "list-style-type", "font-family", "font-style", "text-decoration"]
let SIDES = ["top", "right", "bottom", "left"]

fn url_of(value)
    let at = index_of(value, "url(")
    if is_none(at)
        return ""
    let rest = trim(slice(value, at.unwrap() + 4))
    # Quoted addresses may hold parentheses and the other quote.
    for quote in ["\"", "'"]
        if starts_with(rest, quote)
            return replace(split(slice(rest, 1), quote + ")")[0], "\\" + quote, quote)
    return trim(split(rest, ")")[0])

fn expand(style, name, value, screen)
    if name == "margin" or name == "padding"
        let v = values.top_split(value, " ")
        if len(v) == 0
            return
        let right = v[min(1, len(v) - 1)]
        let four = [v[0], right, v[0], right]
        if len(v) > 2
            four[2] = v[2]
        if len(v) > 3
            four[3] = v[3]
        for i in 0..4
            style[name + "-" + SIDES[i]] = four[i]
    elif name == "margin-block" or name == "padding-block" or name == "margin-inline" or name == "padding-inline"
        let v = values.top_split(value, " ")
        let base = split(name, "-")
        let pair = ["top", "bottom"]
        if base[1] == "inline"
            pair = ["left", "right"]
        style[base[0] + "-" + pair[0]] = v[0]
        style[base[0] + "-" + pair[1]] = v[-1]
    elif name == "background"
        style["background-color"] = value
        style["background-image"] = url_of(value)
    elif name == "background-image"
        # The first picture of a list of layers; a gradient alone names none.
        style[name] = url_of(value)
    elif name == "mask" or name == "-webkit-mask"
        style["mask"] = value
        style["mask-image"] = url_of(value)
    elif name == "mask-image" or name == "-webkit-mask-image"
        style["mask-image"] = url_of(value)
    else
        style[name] = value

# What a value becomes when a var() in it has nothing to stand for.
let INVALID = "!invalid"

# The value with every var() replaced; `INVALID` when one cannot be.
fn resolve(style, value)
    return substitute(style, value, 0)

fn substitute(style, value, deep)
    let guard = 0
    while contains(value, "var(") and guard < 20
        guard += 1
        let parts = split(value, "var(")
        let last = parts[-1]
        # The end of the innermost var(): the first ")" that closes it.
        let pieces = split(last, ")")
        let depth = 0
        let n = 0
        while n < len(pieces)
            depth += len(split(pieces[n], "(")) - 1
            if depth == 0
                break
            depth -= 1
            n += 1
        let inner = join(slice(pieces, 0, n + 1), ")")
        let rest = join(slice(pieces, n + 1), ")")
        let args = split(inner, ",")
        let found = INVALID
        let name = trim(args[0])
        if contains(style, name)
            found = style[name]
            # A property that names others is worked out before it is used.
            if contains(found, "var(")
                if deep < 8
                    found = substitute(style, found, deep + 1)
                else
                    found = INVALID
        if found == INVALID
            if len(args) == 1
                return INVALID
            found = trim(join(slice(args, 1), ","))
        value = join(slice(parts, 0, -1), "var(") + found + rest
    return value

let KEYWORDS = {"xx-small": 9.0, "x-small": 10.0, "small": 13.0, "medium": 16.0, "large": 18.0, "x-large": 24.0, "xx-large": 32.0}

# The font size `value` asks for, from the parent's `size`.
fn font_size(value, size, screen)
    if contains(KEYWORDS, value)
        return KEYWORDS[value]
    if value == "smaller"
        return size / 1.2
    if value == "larger"
        return size * 1.2
    return values.length(value, size, size, screen, size)

# "\201C" in a CSS string is the character with that number.
fn unescape(text)
    if not contains(text, "\\")
        return text
    let parts = split(text, "\\")
    let out = parts[0]
    for part in slice(parts, 1)
        let digits = ""
        for c in chars(part)
            if len(digits) < 6 and contains("0123456789abcdefABCDEF", c)
                digits += c
            else
                break
        if digits == ""
            out += part
            continue
        let rest = slice(part, len(digits))
        if starts_with(rest, " ")
            rest = slice(rest, 1)
        out += dom.decode("&#x" + digits + ";") + rest
    return out

# `vars` are the custom properties in force: shared down the tree, and copied
# only where an element declares its own (a page may have hundreds).
fn compute(node, parents, seen, inherited, vars, sheet, hide, screen)
    let style = copy(inherited)
    let tag = node.tag
    if contains(NONE, tag)
        style["display"] = "none"
        node.style = style
        return
    if contains(BLOCK, tag)
        style["display"] = "block"
    else
        style["display"] = "inline"
    if tag == "slot"
        style["display"] = "contents"
    let size = style["font-size-px"]
    if contains(SIZES, tag)
        style["font-size"] = "{SIZES[tag]}em"
    if tag == "h1" or tag == "h2" or tag == "h3" or tag == "h4" or tag == "h5" or tag == "h6" or tag == "strong" or tag == "b"
        style["font-weight"] = "700"
    if tag == "em" or tag == "i" or tag == "cite" or tag == "var" or tag == "address" or tag == "dfn"
        style["font-style"] = "italic"
    if contains(MARGINS, tag)
        style["margin-top"] = "{MARGINS[tag]}em"
        style["margin-bottom"] = "{MARGINS[tag]}em"
    if tag == "blockquote" or tag == "figure"
        style["margin-left"] = "40px"
        style["margin-right"] = "40px"
    if tag == "dd"
        style["margin-left"] = "40px"
    if tag == "ul" or tag == "ol"
        style["padding-left"] = "40px"
    if tag == "body"
        style["margin-left"] = "8px"
        style["margin-right"] = "8px"
        style["margin-top"] = "8px"
        style["margin-bottom"] = "8px"
    if tag == "a" and contains(node.attrs, "href")
        style["color"] = "#0000ee"
        style["text-decoration"] = "underline"
    if tag == "u" or tag == "ins"
        style["text-decoration"] = "underline"
    if tag == "s" or tag == "del" or tag == "strike"
        style["text-decoration"] = "line-through"
    # A browser sets fixed-width text a little smaller than the rest.
    if (tag == "pre" or tag == "code" or tag == "kbd" or tag == "samp" or tag == "tt") and get(inherited, "font-family").unwrap_or("") != "monospace"
        style["font-size"] = "0.8125em"
    if tag == "pre" or tag == "code" or tag == "kbd" or tag == "samp" or tag == "tt"
        style["font-family"] = "monospace"
    if tag == "pre"
        style["white-space"] = "pre"

    let a = node.attrs
    if tag == "input" or tag == "button" or tag == "select" or tag == "textarea"
        style["display"] = "inline-block"
    if tag == "input" and get(a, "type").unwrap_or("") == "hidden"
        style["display"] = "none"
    if tag == "input" and (get(a, "type").unwrap_or("") == "checkbox" or get(a, "type").unwrap_or("") == "radio")
        style["margin-left"] = "4px"
        style["margin-right"] = "3px"
    # A button that is not one of the system's controls looks like Chrome's
    # until the page says otherwise.
    if tag == "button" and not contains(a, "data-jw")
        for side in ["left", "right"]
            style["padding-" + side] = "6px"
        for side in ["top", "bottom"]
            style["padding-" + side] = "1px"
        style["border"] = "1px solid #767676"
        style["border-radius"] = "3px"
        style["background-color"] = "#efefef"
        style["color"] = "#000000"
        style["font-size"] = "13.333px"
        style["font-family"] = "sans-serif"
        style["text-align"] = "center"
    # So do text fields.
    let typed = get(a, "type").unwrap_or("text")
    if tag == "textarea" or (tag == "input" and not contains({"checkbox": 1, "radio": 1, "submit": 1, "button": 1, "reset": 1, "image": 1, "hidden": 1, "file": 1}, typed))
        style["border"] = "1px solid #767676"
        style["border-radius"] = "2px"
        style["background-color"] = "#ffffff"
        style["color"] = "#000000"
    if contains(a, "bgcolor")
        style["background-color"] = a["bgcolor"]
    if tag == "font" and contains(a, "color")
        style["color"] = a["color"]
    if contains(a, "width") and (tag == "table" or tag == "td" or tag == "th")
        style["width"] = a["width"]
        if not ends_with(a["width"], "%")
            style["width"] = a["width"] + "px"
    if tag == "center" or get(a, "align").unwrap_or("") == "center"
        style["text-align"] = "center"
    if get(a, "align").unwrap_or("") == "right"
        style["text-align"] = "right"
    # A centered parent centers a table, not the text in its cells.
    if tag == "table"
        if get(inherited, "text-align").unwrap_or("") == "center"
            style["margin-left"] = "auto"
        style["text-align"] = "left"
    if tag == "th"
        style["font-weight"] = "700"
        if get(a, "align").unwrap_or("") == ""
            style["text-align"] = "center"
    if tag == "td" or tag == "th"
        style["padding-left"] = "1px"
        style["padding-right"] = "1px"
        style["padding-top"] = "1px"
        style["padding-bottom"] = "1px"
    # The old "border" attribute frames the table and each of its cells.
    let framed = tag == "table" and get(a, "border").unwrap_or("0") != "0"
    if (tag == "td" or tag == "th") and any(parents, |up| up.tag == "table" and get(up.attrs, "border").unwrap_or("0") != "0")
        framed = true
    if framed
        style["border"] = "1px solid #808080"
        if tag != "table"
            for side in ["padding-left", "padding-right", "padding-top", "padding-bottom"]
                style[side] = "2px"
    if tag == "hr"
        style["border-top"] = "1px solid #808080"
        style["margin-top"] = "8px"
        style["margin-bottom"] = "8px"

    let declared = []
    let generated = {"before": [], "after": []}
    for rule in css.matching(sheet, node, parents, seen)
        if rule.pseudo == ""
            extend(declared, rule.decls)
        else
            extend(generated[rule.pseudo], rule.decls)
    if contains(node.attrs, "style")
        extend(declared, css.declarations(node.attrs["style"]))
    # Custom properties first: any declaration may use them.
    let own_names = {}
    for d in declared
        if starts_with(d[0], "--")
            own_names[d[0]] = true
    if len(own_names) > 0
        vars = copy(vars)
        for d in declared
            if starts_with(d[0], "--")
                if trim(d[1]) == "initial"
                    remove(vars, d[0])
                else
                    vars[d[0]] = d[1]
        for name in keys(own_names)
            if contains(vars, name)
                let value = resolve(vars, vars[name])
                if value == INVALID
                    remove(vars, name)
                else
                    vars[name] = value
    for d in declared
        if not starts_with(d[0], "--")
            let value = resolve(vars, d[1])
            if value == "inherit"
                # Back to the parent's: a later rule wins over ours and the
                # page's alike.
                if contains(inherited, d[0])
                    style[d[0]] = inherited[d[0]]
                elif d[0] == "text-decoration"
                    remove(style, d[0])
            elif value != INVALID
                expand(style, d[0], value, screen)
    if len(css.matching(hide, node, parents, seen)) > 0
        style["display"] = "none"
    if contains(node.attrs, "hidden")
        style["display"] = "none"

    let own = get(style, "font-size").unwrap_or("")
    if own != get(inherited, "font-size").unwrap_or("")
        size = font_size(own, size, screen)
        # A computed size is what the children inherit.
        style["font-size"] = "{size}px"
    style["font-size-px"] = size
    node.style = style

    let down = {"font-size-px": size}
    for key in INHERITED
        if contains(style, key)
            down[key] = style[key]
    # ::before and ::after that have a string as content are boxes of their
    # own: an empty one is a block to paint, one with text flows with the text.
    for side in ["before", "after"]
        let content = ""
        for d in generated[side]
            if d[0] == "content"
                content = d[1]
        if content != ""
            content = trim(resolve(vars, content))
        if starts_with(content, "\"") or starts_with(content, "'")
            # What follows "/" is for screen readers.
            let text = split(slice(content, 1), slice(content, 0, 1))[0]
            let extra = dom.Node("::" + side, {}, [])
            extra.style = copy(down)
            extra.style["display"] = "block"
            if text != ""
                extra.style["display"] = "inline"
            for d in generated[side]
                let value = resolve(vars, d[1])
                if value != INVALID and d[0] != "content"
                    expand(extra.style, d[0], value, screen)
            if text != ""
                let size_of = font_size(get(extra.style, "font-size").unwrap_or(""), size, screen)
                extra.style["font-size-px"] = size_of
                let words = {"font-size-px": size_of}
                for key in INHERITED
                    if contains(extra.style, key)
                        words[key] = extra.style[key]
                let kid = dom.Node("#text", {}, [], [], unescape(text))
                kid.style = words
                push(extra.kids, kid)
            if side == "before"
                insert(node.kids, 0, extra)
            else
                push(node.kids, extra)
    push(parents, node)
    css.see(seen, node, 1)
    for kid in node.kids
        if starts_with(kid.tag, "::")
            continue
        if kid.tag == "#text"
            kid.style = down
        else
            compute(kid, parents, seen, down, vars, sheet, hide, screen)
    css.see(seen, node, -1)
    pop(parents)
