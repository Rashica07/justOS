# Boxes and lines: turns the styled tree into things to draw.
import os
import values

# kind: "box", "text" or "image".
struct Op
    kind
    x
    y
    w = 0.0
    h = 0.0
    color = ""
    text = ""
    size = 14.0
    weight = "regular"
    radius = 0.0
    href = ""
    italic = false

struct Painter
    screen
    ops = []
    above = []      # sticky and fixed boxes, painted over the rest
    floats = []     # [left, right, top, bottom, side] of the floated boxes
    lifted = []     # what the floats drew, painted over the blocks beside them
    widths = {}
    given = 0.0     # the margin already left above the block being laid out
    trailing = 0.0  # the margin left below the last block laid out

    # As wide as the renderer draws it: it sets text at a whole number of
    # points, and tells how much room that takes.
    fn measure(self, text, size, weight)
        let points = int(size + 0.5)
        let key = "{points} {weight} {text}"
        if not contains(self.widths, key)
            self.widths[key] = os.text_width(text, float(points), weight).unwrap_or(float(len(text) * points) * 0.55)
        return self.widths[key]

    fn px(self, node, name, whole, fallback)
        let v = get(node.style, name).unwrap_or("")
        if v == ""
            return fallback
        return values.length(v, whole, node.style["font-size-px"], self.screen, fallback)

fn float_of(node)
    if node.tag == "#text"
        return ""
    let side = get(node.style, "float").unwrap_or("")
    if side == "left" or side == "right"
        return side
    return ""

# Where the text may go in a strip `h` tall at `y`: [left, width].
fn room(p, x, width, y, h)
    let left = x
    let right = x + width
    for f in p.floats
        if f[2] < y + h and f[3] > y and f[0] < x + width and f[1] > x
            if f[4] == "left"
                left = max(left, f[1])
            else
                right = min(right, f[0])
    return [left, max(0.0, right - left)]

# The first height under `y` where one of the floats ends; `y` if none does.
fn next_bottom(p, y)
    let found = y
    for f in p.floats
        if f[3] > y and (found == y or f[3] < found)
            found = f[3]
    return found

# The height under all the floats that `clear` names, `y` at least.
fn under(p, clear, y)
    for f in p.floats
        if clear == "both" or clear == f[4]
            y = max(y, f[3])
    return y

# A box that keeps its own floats in, and does not run under others'.
fn encloses(node)
    if node.tag == "#text"
        return false
    let s = node.style
    if node.tag == "html" or node.tag == "body" or node.tag == "table" or node.tag == "td" or node.tag == "th"
        return true
    let d = s["display"]
    if d != "block" and d != "inline" and d != "list-item" and d != "contents"
        return true
    for name in ["overflow", "overflow-x", "overflow-y"]
        let v = get(s, name).unwrap_or("")
        if v != "" and v != "visible"
            return true
    let position = get(s, "position").unwrap_or("")
    return float_of(node) != "" or position == "absolute" or position == "fixed"

# Puts a floated box at the side of its block, at `y` or under other floats.
fn float_box(p, node, x, y, width)
    let ml = p.px(node, "margin-left", width, 0.0)
    let mr = p.px(node, "margin-right", width, 0.0)
    let outer = p.px(node, "width", width, -1.0)
    if outer < 0.0
        outer = min(width - ml - mr, natural_box(p, node, width - ml - mr) + 1.0)
    outer = min(outer, p.px(node, "max-width", width, outer))
    let whole = ml + outer + mr
    let start = len(p.ops)
    let outside = p.floats
    p.floats = []
    let height = block(p, node, 0.0, 0.0, width, true)
    p.floats = outside
    let top = under(p, get(node.style, "clear").unwrap_or(""), y)
    while room(p, x, width, top, max(1.0, height))[1] < whole and next_bottom(p, top) > top
        top = next_bottom(p, top)
    let free = room(p, x, width, top, max(1.0, height))
    let at = free[0]
    if float_of(node) == "right"
        at = free[0] + free[1] - whole
    let drawn = slice(p.ops, start)
    while len(p.ops) > start
        pop(p.ops)
    for op in drawn
        op.x += at
        op.y += top
        push(p.lifted, op)
    # Margins may be negative; an empty float takes no room.
    if whole > 0.0 and height > 0.0
        push(p.floats, [at, at + whole, top, top + height, float_of(node)])

# The families the bundled fonts can stand for.
let SERIF_NAMES = ["serif", "ui-serif", "times", "times new roman", "georgia", "linux libertine", "liberation serif", "cambria", "garamond", "palatino", "book antiqua", "dejavu serif", "noto serif", "merriweather", "lora", "playfair display"]
let SANS_NAMES = ["sans-serif", "system-ui", "ui-sans-serif", "-apple-system", "blinkmacsystemfont", "arial", "helvetica", "helvetica neue", "verdana", "tahoma", "segoe ui", "roboto", "inter", "open sans", "liberation sans", "noto sans", "ubuntu", "lato"]
let MONO_NAMES = ["monospace", "ui-monospace", "courier", "courier new", "consolas", "menlo", "monaco"]

# The first family of the list that one of the fonts stands for.
fn family_of(s)
    for part in split(lower(get(s, "font-family").unwrap_or("")), ",")
        let name = trim(replace(replace(part, "\"", ""), "'", ""))
        if contains(MONO_NAMES, name) or contains(name, " mono")
            return "mono"
        if contains(SERIF_NAMES, name)
            return "serif"
        if contains(SANS_NAMES, name)
            return "sans"
    return "sans"

fn weight_of(s)
    let family = family_of(s)
    if family == "mono"
        return "mono"
    let thickness = thickness_of(s)
    if family == "sans"
        return thickness
    if thickness == "bold"
        return "serif-bold"
    return "serif"

fn thickness_of(style)
    let w = get(style, "font-weight").unwrap_or("400")
    if w == "bold"
        return "bold"
    let n = parse_int(w).unwrap_or(400)
    if n >= 650
        return "bold"
    if n >= 500
        return "medium"
    return "regular"

fn shown(node)
    if node.tag == "#text"
        return node.text != ""
    let s = node.style
    # Text kept only for screen readers is one pixel wide.
    if get(s, "width").unwrap_or("") == "1px" and get(s, "position").unwrap_or("") == "absolute"
        return false
    return get(s, "display").unwrap_or("") != "none" and get(s, "opacity").unwrap_or("1") != "0" and get(s, "visibility").unwrap_or("") != "hidden"

# The children that make boxes: a "display: contents" element stands for its own.
fn kids_of(node)
    if not any(node.kids, |k| get(k.style, "display").unwrap_or("") == "contents")
        return node.kids
    let out = []
    for k in node.kids
        if get(k.style, "display").unwrap_or("") != "contents"
            push(out, k)
            continue
        for g in kids_of(k)
            push(out, g)
    return out

fn label_of(node)
    let text = ""
    for k in kids_of(node)
        if k.tag == "#text"
            text += k.text
        else
            text += label_of(k)
    if trim(text) == ""
        text = get(node.attrs, "value").unwrap_or("")
    if trim(text) == ""
        return "Submit"
    return trim(text)

fn find_options(node, out)
    for k in kids_of(node)
        if k.tag == "option"
            push(out, k)
        elif k.tag != "#text"
            find_options(k, out)
    return out

fn control_width(p, node, width)
    let fixed = p.px(node, "width", width, -1.0)
    if fixed > 0.0
        return fixed
    if node.attrs["data-jw-kind"] == "submit"
        return p.measure(label_of(node), 15.0, "medium") + 48.0
    if node.attrs["data-jw-kind"] == "check" or node.attrs["data-jw-kind"] == "radio"
        return 13.0
    if node.attrs["data-jw-kind"] == "select"
        let widest = 0.0
        for option in find_options(node, [])
            widest = max(widest, p.measure(label_of(option), 13.333, "regular"))
        return widest + 30.0
    return 240.0

# Only the spaces between elements.
fn blank(node)
    return node.tag == "#text" and trim(node.text) == ""

fn rows_of(node, out)
    for k in kids_of(node)
        if k.tag == "tr" and shown(k)
            push(out, k)
        elif k.tag == "tbody" or k.tag == "thead" or k.tag == "tfoot"
            rows_of(k, out)
    return out

fn span_of(cell)
    return max(1, min(20, parse_int(get(cell.attrs, "colspan").unwrap_or("1")).unwrap_or(1)))

# The room between the cells of a table.
fn spacing_of(node)
    if get(node.style, "border-collapse").unwrap_or("") == "collapse" or get(node.attrs, "cellspacing").unwrap_or("") == "0" or get(node.style, "border-spacing").unwrap_or("") == "0"
        return 0.0
    return 2.0

# Columns as wide as their widest cell, then stretched or shrunk to the room.
fn table(p, node, x, y, width)
    let rows = rows_of(node, [])
    let cells = map(rows, |r| filter(kids_of(r), |k| (k.tag == "td" or k.tag == "th") and shown(k)))
    let wanted = []
    for row in cells
        let column = 0
        for cell in row
            let span = span_of(cell)
            while len(wanted) < column + span
                push(wanted, 0.0)
            if span == 1
                wanted[column] = max(wanted[column], natural(p, cell, width) + 1.0)
            column += span
    if len(wanted) == 0
        return 0.0
    let gap = spacing_of(node)
    width -= gap * float(len(wanted) + 1)
    let total = sum(wanted)
    let widths = copy(wanted)
    if total > width
        # Narrow columns keep their size; the wide ones share what is left.
        let fair = width / float(len(wanted))
        let small = sum(filter(wanted, |w| w <= fair))
        let large = total - small
        for i in 0..len(widths)
            if widths[i] > fair
                widths[i] = widths[i] * max(fair, width - small) / large
    elif get(node.style, "width").unwrap_or("") != ""
        widths[-1] += width - total
    let height = gap
    for r in 0..len(rows)
        let cx = x + gap
        let column = 0
        let tallest = p.px(rows[r], "height", 0.0, 0.0)
        let start = len(p.ops)
        let boxes = []
        for cell in cells[r]
            let span = span_of(cell)
            let w = sum(slice(widths, column, column + span)) + gap * float(span - 1)
            let first = len(p.ops)
            tallest = max(tallest, block(p, cell, cx, y + height, w, false))
            if first < len(p.ops) and p.ops[first].kind == "box"
                push(boxes, p.ops[first])
            cx += w + gap
            column += span
        # Every cell is as tall as its row.
        for box in boxes
            box.h = tallest
        let paint = values.color(get(rows[r].style, "background-color").unwrap_or(""))
        if paint != ""
            insert(p.ops, start, Op("box", x, y + height, sum(widths) + gap * float(len(widths) + 1), tallest, paint))
        height += tallest + gap
    return height

# A box that sits in a line of text like one big letter.
fn is_atom(node)
    if node.tag == "#text" or not shown(node)
        return false
    if get(node.style, "position").unwrap_or("") == "absolute"
        return false
    let d = node.style["display"]
    if d == "inline-block" or d == "inline-flex" or d == "inline-grid"
        return true
    return d == "inline" and (node.tag == "img" or node.tag == "svg" or contains(node.attrs, "data-jw"))

# Text and inline elements flow in lines, with the atoms among them.
fn is_inline(node)
    if node.tag == "#text"
        return true
    let d = node.style["display"]
    if d != "inline" or node.tag == "img" or node.tag == "svg" or contains(node.attrs, "data-jw")
        return false
    return all(kids_of(node), |k| not shown(k) or is_atom(k) or is_inline(k))

struct Word
    text
    size
    weight
    color
    href
    line_height
    space
    back = ""     # the background of the inline element it is in
    pad = 0.0     # an empty stretch: the margin or padding of an inline element
    node = nil    # an atom
    italic = false
    mark = ""     # "underline" or "line-through"

fn gap_word(node, href, back, pad)
    let size = node.style["font-size-px"]
    return Word("", size, "regular", "", href, size * 1.25, false, back, pad)

fn collect(p, node, href, words)
    collect_in(p, node, href, words, "")

fn collect_in(p, node, href, words, back)
    if node.tag == "#text"
        let s = node.style
        let size = s["font-size-px"]
        let color = values.color(get(s, "color").unwrap_or("#ffffff"))
        let height = size * 1.25
        let lh = get(s, "line-height").unwrap_or("")
        if lh != ""
            if is_some(parse_float(lh))
                height = size * parse_float(lh).unwrap()
            elif starts_with(lh, "calc(") and not any(chars(slice(lh, 5)), |c| contains("abcdefghijklmnopqrstuvwxyz%", c))
                # A plain number, worked out: of the text's size.
                height = size * values.length(lh, 1.0, 1.0, p.screen, 1.25)
            else
                height = values.length(lh, size, size, p.screen, height)
        let text = replace(replace(node.text, "\r", ""), "\t", "    ")
        let preformatted = starts_with(get(s, "white-space").unwrap_or(""), "pre")
        if not preformatted
            text = replace(text, "\n", " ")
        # The bundled fonts have no primes (minutes and seconds).
        text = replace(replace(text, "′", "'"), "″", "\"")
        if get(s, "text-transform").unwrap_or("") == "uppercase"
            text = upper(text)
        let weight = weight_of(s)
        let italic = get(s, "font-style").unwrap_or("") == "italic" or get(s, "font-style").unwrap_or("") == "oblique"
        let mark = get(s, "text-decoration").unwrap_or("")
        if contains(mark, "underline")
            mark = "underline"
        elif contains(mark, "line-through")
            mark = "line-through"
        else
            mark = ""
        if preformatted
            # Lines and spaces are kept; a long line breaks before a word.
            let lines = split(text, "\n")
            for n in 0..len(lines)
                if n > 0
                    push(words, Word("\n", size, "regular", "", "", height, false))
                let pieces = split(lines[n], " ")
                let lead = ""
                for i in 0..len(pieces)
                    if i > 0
                        lead += " "
                    if pieces[i] != ""
                        push(words, Word(lead + pieces[i], size, weight, color, href, height, false, back, italic: italic, mark: mark))
                        lead = ""
                if lead != ""
                    push(words, Word(lead, size, weight, color, href, height, false, back, italic: italic, mark: mark))
            return
        let pieces = split(text, " ")
        for i in 0..len(pieces)
            if pieces[i] != ""
                push(words, Word(pieces[i], size, weight, color, href, height, i > 0, back, italic: italic, mark: mark))
            elif i > 0 and len(words) > 0
                push(words, Word("", size, "regular", color, href, height, true, back))
        return
    if not shown(node)
        return
    if node.tag == "br"
        push(words, Word("\n", node.style["font-size-px"], "regular", "", "", node.style["font-size-px"] * 1.25, false))
        return
    let link = href
    if node.tag == "a" or link_of(node) != ""
        link = link_of(node)
    if is_atom(node)
        push(words, Word("", node.style["font-size-px"], "regular", "", link, 0.0, false, back, 0.0, node))
        return
    let paint = values.color(get(node.style, "background-color").unwrap_or(""))
    let inside = back
    if paint != ""
        inside = paint
    let margin_left = p.px(node, "margin-left", 0.0, 0.0)
    let margin_right = p.px(node, "margin-right", 0.0, 0.0)
    let pad_left = p.px(node, "padding-left", 0.0, 0.0)
    let pad_right = p.px(node, "padding-right", 0.0, 0.0)
    if margin_left > 0.0
        push(words, gap_word(node, link, back, margin_left))
    if pad_left > 0.0
        push(words, gap_word(node, link, inside, pad_left))
    for kid in kids_of(node)
        collect_in(p, kid, link, words, inside)
    if pad_right > 0.0
        push(words, gap_word(node, link, inside, pad_right))
    if margin_right > 0.0
        push(words, gap_word(node, link, back, margin_right))

fn is_space_mark(w)
    return w.text == "" and w.node == nil and w.pad == 0.0

# How much room a word takes, without the space before it.
fn advance(p, w, width)
    if w.node != nil
        return min(width, natural(p, w.node, width) + 1.0)
    if w.pad > 0.0
        return w.pad
    return p.measure(w.text, w.size, w.weight)

# The words on lines as long as they like: the longest line's width.
fn run_width(p, words, width)
    let most = 0.0
    let used = 0.0
    let space = false
    for w in words
        if is_space_mark(w)
            space = true
            continue
        if w.text == "\n"
            used = 0.0
            space = false
            continue
        if (space or w.space) and used > 0.0
            used += p.measure(" ", w.size, w.weight)
        used += advance(p, w, width)
        most = max(most, used)
        space = false
    return most

# Draws an atom at (0, 0); returns what it drew and the height it takes.
fn draw_atom(p, w, width)
    let start = len(p.ops)
    let outside = p.floats
    p.floats = []
    let height = block(p, w.node, 0.0, 0.0, width, true)
    p.floats = outside
    let drawn = slice(p.ops, start)
    while len(p.ops) > start
        pop(p.ops)
    return [drawn, height]

# Breaks words into lines; returns the height used. Consecutive words of one
# look are drawn as one run.
fn flow(p, words, x, y, width, align)
    let top = y
    let line = []      # [word, offset, width, space before, what an atom drew]
    let used = 0.0
    let space = false
    let lx = x         # the room of the line being made, beside any floats
    let lw = width
    for w in words
        if is_space_mark(w)
            space = true
            continue
        if w.text == "\n"
            y += place(p, line, lx, y, lw, used, align, w.line_height)
            line = []
            used = 0.0
            space = false
            continue
        let gap = 0.0
        if (space or w.space) and len(line) > 0
            gap = p.measure(" ", w.size, w.weight)
        let size = advance(p, w, width)
        let drawn = nil
        if w.node != nil
            drawn = draw_atom(p, w, width)
        if len(line) == 0
            let free = room(p, x, width, y, max(1.0, w.line_height))
            while free[1] < min(size, width) - 0.5 and next_bottom(p, y) > y
                y = next_bottom(p, y)
                free = room(p, x, width, y, max(1.0, w.line_height))
            lx = free[0]
            lw = free[1]
        if used + gap + size > lw + 0.5 and len(line) > 0
            # An element's opening space goes down with its first word.
            let carried = []
            # So does a word with no space before it: "(" and what follows
            # it break together, after the last space.
            if gap == 0.0
                let cut = 0
                for i in 1..len(line)
                    if line[i][3]
                        cut = i
                while cut > 0 and len(line) > cut
                    insert(carried, 0, pop(line))
                while len(line) > 1 and line[-1][0].pad > 0.0
                    insert(carried, 0, pop(line))
            y += place(p, line, lx, y, lw, used, align, 0.0)
            line = []
            used = 0.0
            gap = 0.0
            let free = room(p, x, width, y, max(1.0, w.line_height))
            while free[1] < min(size, width) - 0.5 and next_bottom(p, y) > y
                y = next_bottom(p, y)
                free = room(p, x, width, y, max(1.0, w.line_height))
            lx = free[0]
            lw = free[1]
            for item in carried
                push(line, [item[0], used, item[2], false, item[4]])
                used += item[2]
        push(line, [w, used + gap, size, gap > 0.0, drawn])
        used += gap + size
        space = false
    if len(line) > 0
        y += place(p, line, lx, y, lw, used, align, 0.0)
    return y - top

fn place(p, line, x, y, width, used, align, empty)
    if len(line) == 0
        return empty
    let shift = 0.0
    if align == "center"
        shift = max(0.0, (width - used) / 2.0)
    elif align == "right" or align == "end"
        shift = max(0.0, width - used)
    let height = 0.0
    for item in line
        if item[4] != nil
            height = max(height, item[4][1])
        else
            height = max(height, item[0].line_height)
    # The backgrounds of inline elements go under all the words.
    let box = nil
    for item in line
        let w = item[0]
        if w.back == "" or w.node != nil
            box = nil
            continue
        let left = x + shift + item[1]
        if box != nil and box.color == w.back
            box.w = left + item[2] - box.x
        else
            box = Op("box", left, y + (height - w.size * 1.25) / 2.0, item[2], w.size * 1.25, w.back)
            box.radius = 4.0
            push(p.ops, box)
    let run = nil
    let marked = []
    let marked_as = ""
    for item in line
        let w = item[0]
        if item[4] != nil
            run = nil
            for op in item[4][0]
                op.x += x + shift + item[1]
                op.y += y + (height - item[4][1]) / 2.0
                if op.kind == "text" and op.href == ""
                    op.href = w.href
                push(p.ops, op)
            continue
        if w.pad > 0.0
            run = nil
            continue
        if run != nil and run.size == w.size and run.weight == w.weight and run.color == w.color and run.href == w.href and run.italic == w.italic and marked_as == w.mark
            if item[3]
                run.text += " "
            run.text += w.text
            run.w = x + shift + item[1] + item[2] - run.x
        else
            run = Op("text", x + shift + item[1], y + (height - w.size * 1.25) / 2.0, item[2], w.size * 1.25, w.color, w.text, w.size, w.weight, 0.0, w.href, w.italic)
            push(p.ops, run)
            marked_as = w.mark
            if w.mark != ""
                push(marked, [run, w.mark])
    # The lines under or through the words, as long as their runs turned out.
    for pair in marked
        let op = pair[0]
        let down = op.size * 1.1
        if pair[1] == "line-through"
            down = op.size * 0.68
        push(p.ops, Op("box", op.x, op.y + down, op.w, max(1.0, float(int(op.size / 16.0))), op.color))
    return height

# The width the content would take on one line, padding and margins included.
fn natural(p, node, limit)
    if node.tag == "#text" or not shown(node)
        return natural_box(p, node, limit)
    return natural_box(p, node, limit) + p.px(node, "margin-left", limit, 0.0) + p.px(node, "margin-right", limit, 0.0)

# The same without the margins.
fn natural_box(p, node, limit)
    if node.tag == "#text"
        let words = []
        collect(p, node, "", words)
        return run_width(p, words, limit)
    if not shown(node)
        return 0.0
    # A share of a box that is itself as wide as its content says nothing.
    let fixed = -1.0
    if not ends_with(get(node.style, "width").unwrap_or(""), "%")
        fixed = p.px(node, "width", limit, -1.0)
    if fixed >= 0.0
        return fixed
    if contains(node.attrs, "data-jw")
        return min(limit, p.px(node, "padding-left", limit, 0.0) + p.px(node, "padding-right", limit, 0.0) + control_width(p, node, limit))
    if node.tag == "img"
        return parse_float(get(node.attrs, "width").unwrap_or("")).unwrap_or(limit)
    if node.tag == "svg"
        return svg_size(p, node, limit)[0]
    let pad = p.px(node, "padding-left", limit, 0.0) + p.px(node, "padding-right", limit, 0.0)
    if node.tag == "table"
        let most = 0.0
        for r in rows_of(node, [])
            let cells = filter(kids_of(r), |k| (k.tag == "td" or k.tag == "th") and shown(k))
            most = max(most, sum(map(cells, |c| natural(p, c, limit) + 1.0)) + spacing_of(node) * float(len(cells) + 1))
        return min(limit, pad + most)
    let kids = filter(kids_of(node), |k| shown(k))
    if len(kids) == 0
        return pad
    let d = node.style["display"]
    let flex = ends_with(d, "flex")
    if flex and not starts_with(get(node.style, "flex-direction").unwrap_or("row"), "column")
        let items = filter(kids, |k| not blank(k))
        let each = map(items, |k| natural(p, k, limit))
        return min(limit, pad + sum(each) + p.px(node, "gap", limit, 0.0) * float(max(0, len(each) - 1)))
    # A block is as wide as its widest part; words in a row are one part.
    let most = 0.0
    let words = []
    let floated = 0.0   # floats stand side by side
    for k in kids
        if not flex and float_of(k) != ""
            floated += natural(p, k, limit)
            continue
        if not flex and (is_inline(k) or is_atom(k))
            collect(p, k, "", words)
            continue
        most = max(max(most, run_width(p, words, limit)), natural(p, k, limit))
        words = []
    return min(limit, pad + max(floated, max(most, run_width(p, words, limit))))

# The named areas of a grid, a list of names for each row.
fn areas_of(node)
    let spec = get(node.style, "grid-template-areas").unwrap_or("")
    if spec == ""
        spec = get(node.style, "grid-template").unwrap_or("")
    let parts = split(replace(spec, "'", "\""), "\"")
    let rows = []
    let i = 1
    while i < len(parts)
        push(rows, split(parts[i]))
        i += 2
    return rows

fn tracks_of(p, node, width, gap)
    let spec = get(node.style, "grid-template-columns").unwrap_or("")
    let short = get(node.style, "grid-template").unwrap_or("")
    if spec == "" and contains(short, "/")
        spec = trim(values.top_split(short, "/")[-1])
    if spec == ""
        return []
    let tracks = []
    # "[name other-name]" names a line: it is no track.
    if contains(spec, "[")
        let pieces = split(spec, "[")
        for i in 1..len(pieces)
            pieces[i] = " " + join(slice(split(pieces[i], "]"), 1), "]")
        spec = join(pieces, "")
    for t in values.top_split(spec, " ")
        if starts_with(t, "repeat(")
            let args = values.top_split(slice(t, 7, -1), ",")
            let count = parse_int(args[0])
            if is_some(count)
                for i in 0..count.unwrap()
                    extend(tracks, values.top_split(args[1], " "))
            else
                let least = 200.0
                if starts_with(args[1], "minmax(")
                    least = values.length(values.top_split(slice(args[1], 7, -1), ",")[0], width, 16.0, p.screen, 200.0)
                for i in 0..max(1, int((width + gap) / (max(1.0, least) + gap)))
                    push(tracks, "1fr")
        else
            push(tracks, t)
    return tracks

# Column widths: fixed ones first, then those as wide as their content, and
# what is left shared among the "fr" ones.
fn columns_of(p, node, items, places, width, gap)
    let tracks = tracks_of(p, node, width, gap)
    if len(tracks) == 0
        let areas = areas_of(node)
        if len(areas) == 0
            return [width]
        tracks = map(areas[0], |a| "auto")
    let font = node.style["font-size-px"]
    let out = []
    let shares = []
    let content = []
    let free = width - gap * float(len(tracks) - 1)
    for i in 0..len(tracks)
        let t = tracks[i]
        let share = 0.0
        let wide = 0.0
        let fits = false
        if contains(t, "fr")
            let fr = t
            if starts_with(t, "minmax(")
                fr = values.top_split(slice(t, 7, -1), ",")[-1]
            share = parse_float(replace(trim(fr), "fr", "")).unwrap_or(1.0)
        else
            wide = values.length(t, width, font, p.screen, -1.0)
            if starts_with(t, "minmax(")
                wide = values.length(values.top_split(slice(t, 7, -1), ",")[-1], width, font, p.screen, -1.0)
            if wide < 0.0
                fits = true
                wide = 0.0
                for n in 0..len(items)
                    if places[n][1] == i and places[n][2] == 1
                        wide = max(wide, natural(p, items[n], width) + 1.0)
        push(out, wide)
        push(shares, share)
        push(content, fits)
        free -= wide
    let total = sum(shares)
    if total > 0.0
        for i in 0..len(out)
            if shares[i] > 0.0
                out[i] = max(0.0, free) * shares[i] / max(total, 1.0)
                if starts_with(tracks[i], "minmax(")
                    # Never narrower than its stated least.
                    let least = values.length(values.top_split(slice(tracks[i], 7, -1), ",")[0], width, font, p.screen, 0.0)
                    out[i] = max(out[i], least)
        # "minmax(0, 768px)" gives way when the others need the room.
        let over = sum(out) + gap * float(len(out) - 1) - width
        for i in 0..len(out)
            if over > 0.0 and shares[i] == 0.0 and starts_with(tracks[i], "minmax(0")
                let cut = min(over, out[i])
                out[i] -= cut
                over -= cut
    else
        let autos = len(filter(range_of(len(out)), |i| tracks[i] == "auto"))
        if free > 0.0 and autos > 0
            for i in 0..len(out)
                if tracks[i] == "auto"
                    out[i] += free / float(autos)
        elif free < 0.0
            let flexible = sum(map(range_of(len(out)), |i| pick(content[i], out[i])))
            if flexible > 0.0
                for i in 0..len(out)
                    if content[i]
                        out[i] = max(0.0, out[i] + free * out[i] / flexible)
    return out

fn range_of(n)
    let out = []
    for i in 0..n
        push(out, i)
    return out

fn pick(yes, value)
    if yes
        return value
    return 0.0

# Where each item goes: [row, column, columns across, rows down].
fn places_of(p, node, items, width, gap)
    let areas = areas_of(node)
    let across = len(tracks_of(p, node, width, gap))
    if len(areas) > 0
        across = len(areas[0])
    across = max(1, across)
    let places = []
    let row = len(areas)
    let column = 0
    for k in items
        let area = get(k.style, "grid-area").unwrap_or("")
        let found = nil
        for r in 0..len(areas)
            for c in 0..len(areas[r])
                if areas[r][c] != area
                    continue
                if found == nil
                    found = [r, c, 1, 1]
                else
                    found[2] = max(found[2], c - found[1] + 1)
                    found[3] = max(found[3], r - found[0] + 1)
        if found != nil
            push(places, found)
            continue
        # The next free cell, below the named areas.
        let line = replace(get(k.style, "grid-column").unwrap_or(""), " ", "")
        let span = 1
        if line == "1/-1"
            span = across
        elif starts_with(line, "span")
            span = max(1, min(across, parse_int(slice(line, 4)).unwrap_or(1)))
        if column + span > across
            row += 1
            column = 0
        push(places, [row, column, span, 1])
        column += span
    return places

fn grid(p, node, items, x, y, width, gap)
    let s = node.style
    let row_gap = p.px(node, "row-gap", width, gap)
    let places = places_of(p, node, items, width, gap)
    let tracks = columns_of(p, node, items, places, width, gap)
    let narrow = get(s, "justify-items").unwrap_or("") == "center" or get(s, "place-items").unwrap_or("") == "center"
    let rows = 0
    for spot in places
        rows = max(rows, spot[0] + spot[3])
    let ends = []      # [last row, bottom] of what is laid out
    let top = y
    for row in 0..rows
        let bottom = top
        let used = false
        for n in 0..len(items)
            let spot = places[n]
            if spot[0] != row
                continue
            used = true
            let column = min(spot[1], len(tracks) - 1)
            let at = x + sum(slice(tracks, 0, column)) + gap * float(column)
            let last = min(len(tracks), column + spot[2])
            let wide = sum(slice(tracks, column, last)) + gap * float(last - column - 1)
            let shift = 0.0
            if narrow
                shift = max(0.0, (wide - natural(p, items[n], wide)) / 2.0)
            let tall = block(p, items[n], at + shift, top, wide, narrow)
            push(ends, [row + spot[3] - 1, top + tall])
        for e in ends
            if e[0] == row
                bottom = max(bottom, e[1])
                used = true
        if used
            top = bottom + row_gap
    return max(0.0, top - y - row_gap)

# Lays out one element in a column of `width` at (x, y); returns the height it
# takes, margins included.
# position: absolute covering the whole of its parent.
fn covers(node)
    if node.tag == "#text" or get(node.style, "position").unwrap_or("") != "absolute"
        return false
    let s = node.style
    return get(s, "inset").unwrap_or("") == "0" or all(["top", "left", "right", "bottom"], |side| get(s, side).unwrap_or("") == "0")

# position: absolute held to the bottom of its parent, whose height is only
# known once the content is laid out.
fn sits_at_bottom(node)
    if node.tag == "#text" or get(node.style, "position").unwrap_or("") != "absolute" or covers(node)
        return false
    let s = node.style
    let top = get(s, "top").unwrap_or("auto")
    let bottom = get(s, "bottom").unwrap_or("auto")
    return top == "auto" and bottom != "auto"

# The size of an inline SVG drawing: CSS, its attributes, or its viewBox.
fn svg_size(p, node, limit)
    let box = split(replace(get(node.attrs, "viewbox").unwrap_or(""), ",", " "))
    let natural_w = 24.0
    let natural_h = 24.0
    if len(box) == 4
        natural_w = parse_float(box[2]).unwrap_or(24.0)
        natural_h = parse_float(box[3]).unwrap_or(24.0)
    let font = node.style["font-size-px"]
    let w = p.px(node, "width", limit, -1.0)
    let h = p.px(node, "height", 0.0, -1.0)
    if w < 0.0
        w = values.length(get(node.attrs, "width").unwrap_or(""), limit, font, p.screen, -1.0)
    if h < 0.0
        h = values.length(get(node.attrs, "height").unwrap_or(""), 0.0, font, p.screen, -1.0)
    if w < 0.0 and h < 0.0
        w = min(limit, natural_w)
    if w < 0.0
        w = h * natural_w / max(natural_h, 1.0)
    if h < 0.0
        h = w * natural_h / max(natural_w, 1.0)
    return [min(w, limit), h]

fn svg_address(node)
    let text = node.text
    let ink = values.color(get(node.style, "color").unwrap_or("#000000"))
    let paint = values.color(get(node.style, "fill").unwrap_or(""))
    if paint != "" and not contains(split(text, ">")[0], "fill=")
        text = "<svg fill=\"" + paint + "\"" + slice(text, 4)
    text = replace(replace(text, "currentColor", ink), "currentcolor", ink)
    if not contains(text, "xmlns=")
        text = "<svg xmlns=\"http://www.w3.org/2000/svg\"" + slice(text, 4)
    return "data:image/svg+xml," + replace(text, "%", "%25")

# A background or a masked shape over the box (x, y, w, h).
fn overlay(p, node, x, y, w, h)
    if not shown(node)
        return nil
    let s = node.style
    let paint = get(s, "background-color").unwrap_or("")
    let color = values.color(paint)
    let picture = get(s, "background-image").unwrap_or("")
    let mask = get(s, "mask").unwrap_or("")
    # A picture with its own place and size, "url(..) 50% 35% / 800px auto":
    # a mask is filled with the color, a background is shown as it is.
    let spec = get(s, "background-color").unwrap_or("")
    if contains(mask, "url(")
        spec = mask
    let after = split(split(spec, "url(")[-1], ")")
    let placed = split(join(slice(after, 1), ")"), "/")
    if contains(spec, "url(") and len(placed) > 1 and not contains(placed[1], "cover")
        let wide = values.length(values.top_split(placed[1], " ")[0], w, 16.0, p.screen, w)
        let at = split(placed[0])
        let share = 0.5
        if len(at) > 1
            share = values.length(at[1], 1.0, 16.0, p.screen, 0.5)
        let src = replace(split(split(spec, "url(")[-1], ")")[0], "\"", "")
        let tint = ""
        if contains(mask, "url(")
            tint = color
        let op = Op("image", x + (w - wide) / 2.0, y, wide, h * share * 2.0, tint, src)
        op.weight = "contain"
        push(p.ops, op)
    elif contains(mask, "gradient")
        return nil      # fading layers are not supported
    elif picture != ""
        push(p.ops, Op("image", x, y, w, h, "", picture))
    elif color != "" and not starts_with(paint, "linear-gradient(transparent")
        push(p.ops, Op("box", x, y, w, h, color))
    for k in kids_of(node)
        if covers(k)
            overlay(p, k, x, y, w, h)
    return nil

fn block(p, node, x, y, width, shrink)
    if not shown(node)
        return 0.0
    let s = node.style
    let above = p.given
    p.given = 0.0
    p.trailing = 0.0
    let font = s["font-size-px"]
    let mt = p.px(node, "margin-top", width, 0.0)
    let mb = p.px(node, "margin-bottom", width, 0.0)
    let ml = p.px(node, "margin-left", width, 0.0)
    let mr = p.px(node, "margin-right", width, 0.0)
    let pt = p.px(node, "padding-top", width, 0.0)
    let pb = p.px(node, "padding-bottom", width, 0.0)
    let pl = p.px(node, "padding-left", width, 0.0)
    let pr = p.px(node, "padding-right", width, 0.0)
    let fit = get(s, "width").unwrap_or("") == "fit-content"
    let outer = p.px(node, "width", width, -1.0)
    if fit
        shrink = true
    if outer < 0.0
        outer = width - ml - mr
        if node.tag == "table"
            shrink = true
        if shrink
            outer = min(outer, natural_box(p, node, outer) + 1.0)
    outer = min(outer, p.px(node, "max-width", width, outer))
    let left = x + ml
    let parent_fit = fit and get(s, "margin-left").unwrap_or("auto") == "auto"
    if get(s, "margin-left").unwrap_or("") == "auto" or parent_fit
        left = x + max(0.0, (width - outer) / 2.0)
    let top = y + mt
    let inner = max(0.0, outer - pl - pr)

    let background = values.color(get(s, "background-color").unwrap_or(""))
    let line = get(s, "border").unwrap_or("")
    let border = ""
    if line != "" and line != "none" and line != "0"
        border = values.color(values.top_split(line, " ")[-1])
    let start = len(p.ops)
    let picture = get(s, "background-image").unwrap_or("")
    let back = nil
    let mask = get(s, "mask-image").unwrap_or("")
    if mask != ""
        # The shape of a picture, filled with the background color.
        let ink = background
        if get(s, "background-color").unwrap_or("") == "currentcolor" or ink == ""
            ink = values.color(get(s, "color").unwrap_or("#000000"))
        back = Op("image", left, top, outer, 0.0, ink, mask + "#mask")
        back.weight = "contain"
        push(p.ops, back)
    elif picture != ""
        back = Op("image", left, top, outer, 0.0, "", picture)
        push(p.ops, back)
    elif background != "" or border != ""
        back = Op("box", left, top, outer, 0.0, background, border)
        back.radius = min(512.0, p.px(node, "border-radius", outer, 0.0))
        push(p.ops, back)

    let own = encloses(node)
    let outside = p.floats
    let mark = len(p.lifted)
    if own
        p.floats = []
    let height = 0.0
    if node.tag == "svg"
        let size = svg_size(p, node, inner)
        height = size[1]
        if node.text != ""
            push(p.ops, Op("image", left + pl, top + pt, size[0], size[1], "", svg_address(node)))
    elif node.tag == "img"
        let src = get(node.attrs, "src").unwrap_or("")
        let w = parse_float(get(node.attrs, "width").unwrap_or("")).unwrap_or(inner)
        let h = parse_float(get(node.attrs, "height").unwrap_or("")).unwrap_or(w * 0.5625)
        let shown_w = min(inner, p.px(node, "width", width, w))
        height = p.px(node, "height", 0.0, h * shown_w / max(w, 1.0))
        # The image decoder reads PNG, JPEG, GIF, WebP and SVG.
        if src != ""
            push(p.ops, Op("image", left + pl, top + pt, shown_w, height, "", src))
    elif contains(node.attrs, "data-jw")
        let wide = min(inner, control_width(p, node, inner))
        # About as tall as Chrome's, unless the page says.
        # A text area is as many lines tall as it asks, two by default.
        let tall = 21.0
        if node.attrs["data-jw-kind"] == "textarea"
            tall = float(max(1, min(100, parse_int(get(node.attrs, "rows").unwrap_or("2")).unwrap_or(2)))) * 16.0 + 4.0
        height = p.px(node, "height", 0.0, tall)
        let kind = node.attrs["data-jw-kind"]
        if kind == "check" or kind == "radio"
            height = 13.0
            push(p.ops, Op(kind, left + pl, top + pt, 13.0, 13.0, "", node.attrs["data-jw"]))
        elif kind == "select"
            height = 19.0
            push(p.ops, Op("select", left + pl, top + pt, wide, height, "", node.attrs["data-jw"]))
        elif kind != "hidden"
            let op = Op("field", left + pl, top + pt, wide, height, "", node.attrs["data-jw"])
            op.weight = kind
            if kind == "submit"
                op.href = label_of(node)
            else
                op.color = get(node.attrs, "placeholder").unwrap_or("")
            push(p.ops, op)
    elif node.tag == "table"
        height = table(p, node, left + pl, top + pt, inner)
        p.trailing = 0.0
    else
        if node.tag == "li" and get(s, "list-style").unwrap_or("") != "none" and get(s, "list-style-type").unwrap_or("") != "none"
            let size = s["font-size-px"]
            push(p.ops, Op("text", left + pl - size, top + pt, size, size * 1.25, values.color(get(s, "color").unwrap_or("#000000")), "•", size))
        # The margin of a first child is one with its parent's.
        if not own and pt == 0.0 and border == "" and get(s, "border-top").unwrap_or("") == ""
            p.given = max(above, mt)
        height = content(p, node, left + pl, top + pt, inner)

    # And that of a last child with its parent's bottom margin.
    let below = max(0.0, mb)
    let shared = 0.0
    if not own and pb == 0.0 and border == "" and get(s, "border-bottom").unwrap_or("") == "" and get(s, "height").unwrap_or("") == ""
        shared = max(0.0, min(p.trailing, mb))
        below = max(below, p.trailing)
    if own
        for f in p.floats
            height = max(height, f[3] - top - pt)
        p.floats = outside
        extend(p.ops, slice(p.lifted, mark))
        while len(p.lifted) > mark
            pop(p.lifted)
    let total = height + pt + pb
    total = max(total, p.px(node, "height", 0.0, total))
    total = max(total, p.px(node, "min-height", 0.0, 0.0))
    if back != nil
        back.h = total
        back.w = outer
    # align-content: end pushes the content to the bottom.
    if get(s, "align-content").unwrap_or("") == "end" and total > height + pt + pb
        let down = total - height - pt - pb
        let skip = 0
        if back != nil
            skip = 1
        for i in start + skip..len(p.ops)
            p.ops[i].y += down
    for k in kids_of(node)
        if covers(k)
            # Painted under the content.
            let before = len(p.ops)
            overlay(p, k, left, top, outer, total)
            let added = slice(p.ops, before)
            while len(p.ops) > before
                pop(p.ops)
            let at = start
            if back != nil
                at += 1
            for op in added
                insert(p.ops, at, op)
                at += 1
    for k in kids_of(node)
        if shown(k) and sits_at_bottom(k) and not offscreen(p, k, outer)
            let ax = left + p.px(k, "left", outer, 0.0)
            let wide = p.px(k, "width", outer, -1.0)
            if get(k.style, "left").unwrap_or("auto") == "auto" and get(k.style, "right").unwrap_or("auto") != "auto" and wide >= 0.0
                ax = left + outer - wide - p.px(k, "right", outer, 0.0)
            let before = len(p.ops)
            let tall = block(p, k, ax, top, outer, true)
            let down = total - tall - p.px(k, "bottom", total, 0.0)
            for i in before..len(p.ops)
                p.ops[i].y += down
    # Single sides of a border, drawn as thin boxes.
    for side in ["top", "bottom", "left", "right"]
        let edge = get(s, "border-" + side).unwrap_or("")
        if edge != "" and edge != "none" and edge != "0"
            let parts = values.top_split(edge, " ")
            let ink = values.color(parts[-1])
            let thick = values.length(parts[0], outer, font, p.screen, 1.0)
            if ink != "" and side == "top"
                push(p.ops, Op("box", left, top, outer, thick, ink))
            elif ink != "" and side == "bottom"
                push(p.ops, Op("box", left, top + total - thick, outer, thick, ink))
            elif ink != "" and side == "left"
                push(p.ops, Op("box", left, top, thick, total, ink))
            elif ink != ""
                push(p.ops, Op("box", left + outer - thick, top, thick, total, ink))
    let position = get(s, "position").unwrap_or("")
    if position == "sticky" or position == "fixed"
        let lifted = slice(p.ops, start)
        while len(p.ops) > start
            pop(p.ops)
        extend(p.above, lifted)
    p.trailing = below
    return mt + total + mb - shared

# The ways a page hides what only a screen reader should read.
fn offscreen(p, node, width)
    if p.px(node, "left", width, 0.0) < -1000.0 or p.px(node, "top", 0.0, 0.0) <= -100.0
        return true
    let s = node.style
    if starts_with(get(s, "clip-path").unwrap_or(""), "inset(50%") or starts_with(get(s, "clip").unwrap_or(""), "rect(")
        return true
    return get(s, "width").unwrap_or("") == "1px" and get(s, "overflow").unwrap_or("") == "hidden"

fn content(p, node, x, y, width)
    let s = node.style
    let d = s["display"]
    let last = p.given
    p.given = 0.0
    p.trailing = 0.0
    let align = get(s, "text-align").unwrap_or("left")
    let gap = p.px(node, "gap", width, 0.0)
    let flows = []      # in-flow children
    for k in kids_of(node)
        if not shown(k)
            continue
        let position = get(k.style, "position").unwrap_or("")
        if covers(k) or (position == "absolute" and offscreen(p, k, width))
            continue
        if sits_at_bottom(k)
            continue
        if k.tag != "#text" and position == "absolute"
            # Out of the flow: placed against this box, taking no room.
            let ax = x + p.px(k, "left", width, 0.0)
            let ay = y + p.px(k, "top", 0.0, 0.0)
            block(p, k, ax, ay, width, true)
            continue
        push(flows, k)

    if d == "grid" or d == "inline-grid"
        return grid(p, node, filter(flows, |k| k.tag != "#text"), x, y, width, gap)

    let flex = d == "flex" or d == "inline-flex"
    let direction = get(s, "flex-direction").unwrap_or("row")
    if flex and not starts_with(direction, "column")
        return row(p, node, flows, x, y, width, gap)

    let centered = get(s, "align-items").unwrap_or("") == "center" or get(s, "place-items").unwrap_or("") == "center" or get(s, "justify-items").unwrap_or("") == "center"
    let height = 0.0
    let words = []
    let filled = false     # something stands in the flow
    for k in flows
        if not flex and float_of(k) != ""
            float_box(p, k, x, y + height, width)
            continue
        if not flex and k.tag != "#text"
            let clear = get(k.style, "clear").unwrap_or("")
            if clear != "" and clear != "none"
                if len(words) > 0
                    height += flow(p, words, x, y + height, width, align)
                    words = []
                last = 0.0
                height = under(p, clear, y + height) - y
        if not flex and (is_inline(k) or is_atom(k))
            collect(p, k, link_of(node), words)
            continue
        if len(words) > 0
            let lines = flow(p, words, x, y + height, width, align)
            if lines > 0.0
                last = 0.0
                filled = true
            height += lines
            words = []
        if k.tag == "#text"
            collect(p, k, link_of(node), words)
            continue
        let inline = starts_with(k.style["display"], "inline")
        let shrink = inline or ((flex or d == "grid") and centered)
        let left = x
        let wide = width
        if len(p.floats) > 0 and encloses(k)
            # It goes beside the floats, not under them.
            let free = room(p, x, width, y + height, 1.0)
            while free[1] < min(width, 120.0) and next_bottom(p, y + height) > y + height
                height = next_bottom(p, y + height) - y
                free = room(p, x, width, y + height, 1.0)
            left = free[0]
            wide = free[1]
        if shrink and (centered or align == "center")
            left += max(0.0, (wide - min(wide, natural(p, k, wide))) / 2.0)
        # Margins that meet between two blocks count once, the larger one.
        let over = 0.0
        if not flex and not inline
            over = max(0.0, min(last, p.px(k, "margin-top", wide, 0.0)))
            p.given = last
        height += block(p, k, left, y + height - over, wide, shrink) - over
        last = p.trailing
        filled = true
        if flex or inline
            last = 0.0
        if flex
            height += gap
    if len(words) > 0
        let lines = flow(p, words, x, y + height, width, align)
        if lines > 0.0
            last = 0.0
            filled = true
        height += lines
    if filled
        p.trailing = last
    return height

# Where a click on an element's text goes: "js:<id>" is one a script answers.
fn link_of(node)
    if contains(node.attrs, "data-jc") and node.tag != "input" and node.tag != "textarea"
        return "js:" + node.attrs["data-jc"]
    if contains(node.attrs, "data-jl")
        return "jw:" + node.attrs["data-jl"]
    if node.tag == "a"
        return get(node.attrs, "href").unwrap_or("")
    return ""

# Whether the left and right margins are "auto", as 0 or 1.
fn auto_margins(node)
    let out = [0, 0]
    if node.tag != "#text" and get(node.style, "margin-left").unwrap_or("") == "auto"
        out[0] = 1
    if node.tag != "#text" and get(node.style, "margin-right").unwrap_or("") == "auto"
        out[1] = 1
    return out

fn basis_of(p, node, width)
    if node.tag == "#text"
        return -1.0
    let basis = get(node.style, "flex-basis").unwrap_or("")
    if basis == ""
        let short = split(trim(get(node.style, "flex").unwrap_or("")))
        if len(short) == 3
            basis = short[2]
    if basis == "" or basis == "auto" or basis == "content" or basis == "0" or basis == "0%" or basis == "0px"
        return p.px(node, "width", width, -1.0)
    return values.length(basis, width, node.style["font-size-px"], p.screen, -1.0)

# How much of the free room in its row an item asks for.
fn grow_of(node)
    if node.tag == "#text"
        return 0.0
    let own = get(node.style, "flex-grow").unwrap_or("")
    if own == ""
        let short = trim(get(node.style, "flex").unwrap_or(""))
        if short == "auto"
            return 1.0
        if short == "" or short == "none" or short == "initial"
            return 0.0
        own = split(short)[0]
    return max(0.0, parse_float(own).unwrap_or(1.0))

fn row(p, node, flows, x, y, width, gap)
    let s = node.style
    let kids = filter(flows, |k| shown(k) and not blank(k))
    if len(kids) == 0
        return 0.0
    let wraps = get(s, "flex-wrap").unwrap_or("") == "wrap"
    let justify = get(s, "justify-content").unwrap_or("")
    let sizes = []
    let given = []     # the width an item asks for, in pixels, or -1
    for k in kids
        let asked = basis_of(p, k, width)
        push(given, asked)
        if asked < 0.0
            push(sizes, min(width, natural(p, k, width) + 1.0))
        else
            push(sizes, min(width, asked + p.px(k, "margin-left", width, 0.0) + p.px(k, "margin-right", width, 0.0)))
    let grows = map(kids, |k| grow_of(k))
    let lines = [[]]
    let used = 0.0
    for i in 0..len(kids)
        if wraps and used + sizes[i] > width and len(lines[-1]) > 0
            push(lines, [])
            used = 0.0
        push(lines[-1], i)
        used += sizes[i] + gap
    let height = 0.0
    for line in lines
        let total = sum(map(line, |i| sizes[i])) + gap * float(len(line) - 1)
        let scale = 1.0
        if total > width
            scale = width / total
        let free = max(0.0, width - total)
        let growing = sum(map(line, |i| grows[i]))
        let extra = 0.0
        if growing > 0.0
            extra = free / max(1.0, growing)
            free -= extra * growing
        let cx = x
        let between = gap
        # "margin: auto" on an item takes the free room before justify-content.
        let autos = 0
        for i in line
            autos += auto_margins(kids[i])[0] + auto_margins(kids[i])[1]
        let share = 0.0
        if autos > 0
            share = free / float(autos)
        elif justify == "center"
            cx += free / 2.0
        elif justify == "flex-end" or justify == "end"
            cx += free
        elif justify == "space-between" and len(line) > 1
            between += free / float(len(line) - 1)
        let tallest = 0.0
        let spans = []     # where each item's drawing starts, and its height
        for i in line
            let first = len(p.ops)
            cx += share * float(auto_margins(kids[i])[0])
            let w = sizes[i] * scale
            w += extra * grows[i]
            let h = 0.0
            if kids[i].tag == "#text"
                let words = []
                collect(p, kids[i], link_of(node), words)
                h = flow(p, words, cx, y + height, w, "left")
            elif given[i] >= 0.0
                # The row has settled the width: a percentage is not taken twice.
                let style = kids[i].style
                let had = get(style, "width").unwrap_or("")
                let margins = p.px(kids[i], "margin-left", width, 0.0) + p.px(kids[i], "margin-right", width, 0.0)
                style["width"] = "{max(0.0, w - margins)}px"
                h = block(p, kids[i], cx, y + height, w, false)
                style["width"] = had
            else
                h = block(p, kids[i], cx, y + height, w, false)
            tallest = max(tallest, h)
            push(spans, [first, len(p.ops), h])
            cx += w + between + share * float(auto_margins(kids[i])[1])
        let align = get(s, "align-items").unwrap_or("")
        if align == "center" or align == "flex-end"
            let room = max(tallest, p.px(node, "height", 0.0, 0.0))
            for span in spans
                let down = room - span[2]
                if align == "center"
                    down = down / 2.0
                for n in span[0]..span[1]
                    p.ops[n].y += down
        height += tallest + gap
    return height - gap
