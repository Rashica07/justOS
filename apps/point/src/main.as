# Point: justOS's web browser. Pages are drawn on a canvas by a small CSS
# engine (dom, css, style, layout), with their scripts (pagejs); any page can
# also be read as plain text (html).
#
# `http` blocks the window, so opening an address only sets `pending`: the
# window's timer makes the request at its next tick, after the "Loading…"
# frame is on screen.
import http
import os
import fs
import path
import dom
import css
import values
import style
import layout
import ext
import form
import json
import js
import pagejs
import html
import url
import store

let WIDTH = 1000.0
let HEIGHT = 640.0
let TALLEST = 100000.0   # the runtime's limit for a length; longer pages are cut
let AGENT = "Mozilla/5.0 (compatible) Point/0.2 (justOS)"
let HOME = "about:home"
let HISTORY = "about:history"
let SETTINGS = "about:settings"
let NAMES = {"about:home": "Inizio", "about:history": "Cronologia", "about:settings": "Impostazioni"}
let PAGE_STEP = 150      # rows shown at a time in lists and in the reader view
let SIDE = 252           # the sidebar's width
let MAX_TABS = 8
let MAX_CACHE = 10
let MAX_HISTORY = 200

# A tab that is not on screen: the page as it was left.
struct Tab
    id = 0
    shown = "about:home"
    title = "Inizio"
    address = ""
    base = ""
    source = ""
    root = nil
    sheet = nil
    sheet_key = ""
    forms = nil
    typed = []
    ops = []
    page_height = 0.0
    background = "#ffffff"
    links = {}
    control_ids = {}
    back = []
    forward = []
    stops = {}
    error = ""
    offer = ""
    scripted = false
    reading = false

# What is on screen: the current tab's page.
let shown = HOME         # its address
let title = "Inizio"
let address = ""         # what the address field holds
let base = ""            # what its links are relative to
let source = ""          # its HTML, for the reader view
let root = nil           # its elements
let sheet = css.Sheet()  # its styles, and what they were made from
let sheet_key = ""
let forms = form.Forms()
let typed = []           # what each control of the forms holds
let ops = []
let page_height = 0.0
let background = "#ffffff"
let links = {}           # click id -> the address it would follow
let control_ids = {}     # form control -> click id
let back = []
let forward = []
let stops = {}           # requests and elements stopped here, counted once
let error = ""           # why the page could not be opened
let offer = ""           # a file that is no page: it can be saved
let scripted = false     # the page has scripts running

let tabs = [Tab(id: 1)]
let current = 0
let serial = 1
let owner = 0            # the tab whose page is in the sandbox: there is one
let asleep = false       # the page had scripts, and lost the sandbox
let unrun = false        # its scripts are still to run: it is shown first

let pending = nil        # what the next tick loads
let saving = ""          # a download does the same
let status = ""
let good = ""            # good news, for the same place
let extensions = ext.load()
let on_top = store.setting("tabs_on_top", false)   # the tabs: a row over the page, or in the sidebar
let can_script = is_ok(js.eval("1"))   # not every system's runtime has it
let javascript = can_script and store.setting("javascript", true)
let css_files = {}       # stylesheets already downloaded, by address
let cache = {}           # address -> [source, final address], for going back
let cache_order = []
let jumps = 0            # pages a script moved on to, in a row
let goto = ""            # where a script asked to go
let wake = 0.0           # milliseconds to the next timer of the page

let reading = false      # the reader view is on
let page = nil           # the page as text, made when it is first read
let whole = false        # with nav, footer and aside too
let found = nil          # the blocks matching "Find", when searching
let needle = ""
let limit = PAGE_STEP
let zoom = 0             # added to every text size of the reader view
let bookmarks = store.read("bookmarks.json")
let history = store.read("history.json")

fn is_about(target)
    return contains(NAMES, target)

# ---- Tabs ----

fn save()
    let t = tabs[current]
    t.shown = shown
    t.title = title
    t.address = address
    t.base = base
    t.source = source
    t.root = root
    t.sheet = sheet
    t.sheet_key = sheet_key
    t.forms = forms
    t.typed = typed
    t.ops = ops
    t.page_height = page_height
    t.background = background
    t.links = links
    t.control_ids = control_ids
    t.back = back
    t.forward = forward
    t.stops = stops
    t.error = error
    t.offer = offer
    t.scripted = scripted or asleep or unrun
    t.reading = reading

fn restore(i)
    current = i
    let t = tabs[i]
    shown = t.shown
    title = t.title
    address = t.address
    base = t.base
    source = t.source
    root = t.root
    sheet = t.sheet
    sheet_key = t.sheet_key
    forms = t.forms
    typed = t.typed
    ops = t.ops
    page_height = t.page_height
    background = t.background
    links = t.links
    control_ids = t.control_ids
    back = t.back
    forward = t.forward
    stops = t.stops
    error = t.error
    offer = t.offer
    scripted = t.scripted and owner == t.id
    asleep = t.scripted and owner != t.id
    wake = 0.0
    if scripted
        wake = 100.0
    unrun = false
    status = ""
    good = ""
    reading = false
    page = nil
    if t.reading
        read_page()

fn busy()
    return pending != nil or saving != ""

fn select(i)
    if i != current and not busy()
        save()
        restore(i)

fn new_tab()
    if len(tabs) < MAX_TABS and not busy()
        save()
        serial += 1
        push(tabs, Tab(id: serial, sheet: css.Sheet(), forms: form.Forms()))
        restore(len(tabs) - 1)

fn close_tab()
    if len(tabs) > 1 and not busy()
        remove(tabs, current)
        restore(min(current, len(tabs) - 1))

# The sandbox was given to another tab: the page's scripts start again.
fn awaken()
    asleep = false
    let kept = typed
    start_page()
    start_scripts()
    if len(kept) == len(typed)
        for i in 0..len(kept)
            typed[i] = kept[i]

# ---- Opening addresses ----

fn absolute(link)
    if link == "" or starts_with(link, "data:")
        return link
    return url.resolve(base, link)

# What the person asks for: the page on screen goes to the history.
fn navigate(target)
    send(target, nil)

# `sent` is a form's data, for a POST.
fn send(target, sent)
    if busy()
        return
    if is_torrent(target)
        take(target)
        return
    if target != shown or sent != nil
        push(back, shown)
        forward = []
    jumps = 0
    begin(target, sent, "visit")

# `how`: "visit", "reload" or "back".
fn begin(target, sent, how)
    address = target
    status = ""
    good = ""
    if is_about(target)
        blank()
        shown = target
        title = NAMES[target]
        address = ""
        return
    pending = {"target": target, "sent": sent, "how": how}

# Nothing of the last page stays.
fn blank()
    root = nil
    source = ""
    base = ""
    ops = []
    page_height = 0.0
    background = "#ffffff"
    links = {}
    control_ids = {}
    typed = []
    forms = form.Forms()
    sheet = css.Sheet()
    sheet_key = ""
    stops = {}
    error = ""
    offer = ""
    scripted = false
    asleep = false
    unrun = false
    wake = 0.0
    goto = ""
    reading = false
    page = nil
    whole = false
    found = nil
    limit = PAGE_STEP

fn go()
    if trim(address) != ""
        navigate(url.from_input(address))

fn go_back()
    if len(back) > 0 and not busy()
        push(forward, shown)
        begin(pop(back), nil, "back")

fn go_forward()
    if len(forward) > 0 and not busy()
        push(back, shown)
        begin(pop(forward), nil, "back")

fn reload()
    if not busy()
        begin(shown, nil, "reload")

fn header_of(reply, name)
    return lower(get(reply["headers"], name).unwrap_or(""))

fn escaped(text)
    return replace(replace(text, "&", "&amp;"), "<", "&lt;")

fn remember(target, entry)
    if contains(cache, target)
        remove(cache_order, index_of(cache_order, target).unwrap())
    push(cache_order, target)
    cache[target] = entry
    if len(cache_order) > MAX_CACHE
        remove(cache, cache_order[0])
        remove(cache_order, 0)

fn load_pending()
    let what = pending
    pending = nil
    let target = ext.redirected(extensions, what["target"])
    blank()
    shown = target
    address = target
    title = target
    if len(css_files) > 100 or what["how"] == "reload"
        css_files = {}
    if what["how"] == "back" and contains(cache, target)
        let kept = cache[target]
        show_page(kept[0], kept[1], what["how"])
        return
    let headers = {"User-Agent": AGENT, "Accept": "text/html,application/xhtml+xml,*/*;q=0.8", "Accept-Language": "it,en;q=0.8"}
    let reply = nil
    if what["sent"] == nil
        reply = http.get(target, headers)
    else
        headers["Content-Type"] = "application/x-www-form-urlencoded"
        reply = http.post(target, what["sent"], headers)
    match reply
        Err(message) =>
            error = message
            return
        Ok(r) => reply = r
    let kind = trim(split(header_of(reply, "content-type") + ";", ";")[0])
    let body = reply["body"]
    if starts_with(header_of(reply, "content-disposition"), "attachment")
        kind = "file"
    if starts_with(kind, "image/")
        body = "<title>" + escaped(file_name(reply["url"])) + "</title><body style=\"margin:0\"><img src=\"" + replace(reply["url"], "\"", "%22") + "\"></body>"
    elif kind == "application/json" or kind == "application/xml" or (starts_with(kind, "text/") and kind != "text/html")
        body = "<title>" + escaped(file_name(reply["url"])) + "</title><pre>" + escaped(body) + "</pre>"
    elif kind != "" and not contains(kind, "html")
        offer = reply["url"]
        return
    # The page of an error is worth showing, when there is one.
    if reply["status"] >= 400 and trim(body) == ""
        error = "Il server ha risposto con l'errore {reply["status"]}."
        return
    if what["sent"] == nil and reply["status"] < 400
        remember(reply["url"], [body, reply["url"]])
    show_page(body, reply["url"], what["how"])

fn show_page(text, from, how)
    # Where redirects led: links are relative to it.
    shown = from
    address = from
    source = text
    start_page()
    if goto == "" and how == "visit"
        add_history(shown, title)
    if goto != ""
        jump(goto)

# Builds the page from its source, and runs its scripts.
fn start_page()
    let t0 = clock()
    base = shown
    root = dom.parse(source)
    let bases = find_all(root, "base", [])
    if len(bases) > 0
        base = url.resolve(shown, get(bases[0].attrs, "href").unwrap_or(""))
    typed = []
    forms = form.Forms()
    # A page without styles has an empty key: the last page's must go too.
    sheet = css.Sheet()
    sheet_key = ""
    scripted = false
    wake = 0.0
    goto = ""
    js.reset()
    owner = 0
    unrun = javascript and contains(lower(source), "<script")
    goto = refresh_of(root)
    let t1 = clock()
    render()
    print("read {t1 - t0} render {clock() - t1} rules {sheet.count} ops {len(ops)} height {page_height}")

# The scripts of the page on screen, and what they made of it.
fn start_scripts()
    unrun = false
    let t0 = clock()
    owner = tabs[current].id
    let kept = typed
    run_page()
    let t1 = clock()
    if goto == ""
        render()
        # What was typed meanwhile stays.
        if len(kept) == len(typed)
            for i in 0..len(kept)
                if kept[i] != "" and typed[i] == ""
                    typed[i] = kept[i]
    print("scripts {t1 - t0} render {clock() - t1}")

# Where a <meta http-equiv="refresh"> sends at once; "" when nowhere.
fn refresh_of(root)
    for node in find_all(root, "meta", [])
        if lower(get(node.attrs, "http-equiv").unwrap_or("")) == "refresh"
            let parts = split(get(node.attrs, "content").unwrap_or(""), ";")
            let rest = trim(join(slice(parts, 1), ";"))
            if parse_float(trim(parts[0])).unwrap_or(99.0) <= 5.0 and starts_with(lower(rest), "url=")
                return absolute(replace(replace(trim(slice(rest, 4)), "'", ""), "\"", ""))
    return ""

# The page itself asked for another address: it takes the place of this one.
fn jump(where)
    goto = ""
    if jumps < 3 and (starts_with(where, "http://") or starts_with(where, "https://")) and where != shown
        jumps += 1
        begin(where, nil, "visit")

fn stopped(target)
    if ext.blocked(extensions, target)
        stops[target] = true
        return true
    return false

# Elements that would fetch something blocked are not there at all.
fn prune(node)
    let src = get(node.attrs, "src").unwrap_or("")
    # A picture a script would load once it is scrolled to.
    if node.tag == "img" and (src == "" or starts_with(src, "data:")) and get(node.attrs, "data-src").unwrap_or("") != ""
        src = node.attrs["data-src"]
        node.attrs["src"] = src
    if src != "" and stopped(absolute(src))
        node.attrs["hidden"] = ""
    for kid in node.kids
        prune(kid)

# A stylesheet or a script; "" when it can't be had.
fn download(target)
    if stopped(target)
        return ""
    match http.get(target, {"User-Agent": AGENT})
        Ok(r) =>
            if r["status"] < 400
                return r["body"]
            print("HTTP {r["status"]}: {target}")
        Err(e) => print(e)
    return ""

fn stylesheet(href)
    if contains(css_files, href)
        return css_files[href]
    let text = download(href)
    if text != ""
        css_files[href] = text
    return text

# Styles, layout and the drawing list of the page as it is now.
fn render()
    prune(root)
    forms = form.collect(root, -1, form.Forms())
    form.link_labels(root)
    typed = map(forms.controls, |c| c.value)
    links = {}
    control_ids = {}
    find_links(root, "")
    let screen = values.Screen(WIDTH, HEIGHT)
    let linked = []
    for node in find_all(root, "link", [])
        if lower(get(node.attrs, "rel").unwrap_or("")) == "stylesheet" and not contains(node.attrs, "media")
            let href = absolute(get(node.attrs, "href").unwrap_or(""))
            if not contains(href, "fonts.googleapis.com")
                push(linked, href)
    let styles = find_all(root, "style", [])
    let inline = join(map(filter(styles, |k| not contains(k.attrs, "data-scope")), |k| k.text), "\n")
    # Each component's styles once, however many times it is on the page.
    let parts = {}
    for k in styles
        if contains(k.attrs, "data-scope")
            parts[k.attrs["data-scope"] + "\n" + k.text] = [k.attrs["data-scope"], k.text]
    let key = join(linked, " ") + inline + join(keys(parts), "")
    for e in extensions
        if e.on
            key += e.css
    # The styles are read again only when they change.
    if key != sheet_key
        sheet_key = key
        sheet = css.Sheet()
        for href in linked
            css.parse(sheet, stylesheet(href), WIDTH)
        css.parse(sheet, inline, WIDTH)
        for k in keys(parts)
            css.parse_scoped(sheet, parts[k][1], WIDTH, parts[k][0])
        for e in extensions
            if e.on and e.css != ""
                css.parse(sheet, e.css, WIDTH)
    style.compute(root, [], {}, {"font-size-px": 16.0, "color": "#000000", "font-family": "serif"}, {}, sheet, ext.hidden(extensions, WIDTH), screen)
    let painter = layout.Painter(screen)
    let height = layout.block(painter, root_of(root), 0.0, 0.0, WIDTH, false)
    # Pictures named by the styles are checked too.
    ops = filter(painter.ops + painter.above, |op| op.y < TALLEST and (op.kind != "image" or not stopped(absolute(op.text))))
    for op in ops
        op.h = min(op.h, TALLEST)
    # As tall as what is drawn: the canvas itself fills a taller window.
    let bottom = height
    for op in ops
        bottom = max(bottom, op.y + op.h)
    page_height = min(bottom, TALLEST)
    # Nothing a page says may stop the view: colors and places it accepts.
    let known = {"": ""}
    for op in ops
        op.x = max(0.0, min(op.x, TALLEST))
        op.y = max(0.0, op.y)
        op.w = max(0.0, min(op.w, TALLEST))
        op.h = max(0.0, op.h)
        if op.kind == "image"
            # Its address in full, once: it is asked for on every frame.
            op.text = absolute(op.text)
        elif op.kind == "box"
            op.radius = max(0.0, min(op.radius, 1000.0))
            op.text = painted(op.text, known)
        if op.kind != "field"
            op.color = painted(op.color, known)
    ops = filter(ops, |op| op.kind != "box" or op.color != "" or op.text != "")
    let sides = find_all(root, "html", []) + find_all(root, "body", [])
    background = "#ffffff"
    for node in sides
        let c = values.color(get(node.style, "background-color").unwrap_or(""))
        if c != ""
            background = c
    let titles = find_all(root, "title", [])
    title = shown
    if len(titles) > 0 and len(titles[0].kids) > 0
        title = trim(titles[0].kids[0].text)

# `color`, or "" when the view would not take it.
fn painted(color, known)
    if not contains(known, color)
        let digits = lower(slice(color, 1))
        let good = starts_with(color, "#") and contains([3, 6, 8], len(digits)) and all(chars(digits), |c| contains("0123456789abcdef", c))
        known[color] = ""
        if good
            known[color] = color
    return known[color]

# The address each clickable element would lead to.
fn find_links(node, href)
    if node.tag == "a"
        href = get(node.attrs, "href").unwrap_or("")
    let id = get(node.attrs, "data-jc").unwrap_or("")
    if id != ""
        links[id] = href
        if contains(node.attrs, "data-jw")
            control_ids[node.attrs["data-jw"]] = id
    for k in node.kids
        find_links(k, href)

# ---- JavaScript ----

fn quote(value)
    return json.stringify(value)

# Calls into the page's sandbox; `""` and a line on the console when it fails.
fn call(code)
    match js.eval(code)
        Ok(text) => return text
        Err(e) => print("js: " + e)
    return ""

fn state(code)
    let text = call(code)
    if text == ""
        return nil
    return json.parse(text).unwrap_or(nil)

fn source_of(src)
    let text = download(src)
    if len(text) > 1500000
        print("js: skipped, too large: " + src)
        return ""
    return text

fn run_script(code, name)
    if code != ""
        call("__page.run(" + quote(code) + ", " + quote(name) + ")")

# Runs the page's scripts, in order, on a copy of the page in the sandbox.
fn run_page()
    match js.eval(pagejs.CODE)
        Ok(_) => scripted = true
        Err(e) =>
            status = "JavaScript: " + e
            return
    call("__page.load(" + quote(map(root.kids, |k| dom.data(k))) + ", " + quote(base) + ")")
    let started = clock()
    let skipped = 0
    for node in find_all(root, "script", [])
        let kind = lower(get(node.attrs, "type").unwrap_or(""))
        if kind == "module"
            skipped += 1
        if kind != "" and kind != "text/javascript" and kind != "application/javascript"
            continue
        if clock() - started > 5.0
            print("js: the rest not run: too slow")
            break
        let src = get(node.attrs, "src").unwrap_or("")
        if src == ""
            run_script(node.text, "inline")
        else
            run_script(source_of(absolute(src)), src)
    if skipped > 0
        print("js: {skipped} ES modules not run")
    # The tree always comes back once, with what the scripts changed.
    call("document.body && document.body.setAttribute('data-js', '1')")
    settle(state("__page.ready()"))

fn origin(address)
    let parts = split(address, "/")
    return lower(join(slice(parts, 0, 3), "/"))

# One `fetch` of the page. Its own site is asked as usual; another one only
# to read, without cookies, and only if it allows the page to.
fn fetch_for(item)
    let target = item["url"]
    let same = origin(target) == origin(base)
    let headers = {}
    if same
        for name in keys(item["headers"])
            if name != "cookie" and name != "host" and name != "origin"
                headers[name] = item["headers"][name]
    headers["User-Agent"] = AGENT
    let why = ""
    if not (starts_with(target, "http://") or starts_with(target, "https://"))
        why = "not an http address"
    elif not same and item["method"] != "GET"
        why = "only GET to other sites"
    elif stopped(target)
        why = "blocked"
    if not same
        headers["Cookie"] = ""
    if why == ""
        let body = nil
        if item["method"] != "GET" and item["method"] != "HEAD"
            body = item["body"]
        match http.request(item["method"], target, body, headers)
            Ok(r) =>
                let allow = get(r["headers"], "access-control-allow-origin").unwrap_or("")
                if origin(r["url"]) == origin(base) or allow == "*" or lower(allow) == origin(base)
                    call("__page.answer({item["id"]}, {r["status"]}, {quote(r["body"])}, {quote(r["headers"])}, {quote(r["url"])})")
                    return
                why = "the other site does not allow it"
            Err(e) => why = e
    call("__page.answer({item["id"]}, 0, {quote(why)}, \{\}, \"\")")

# Takes what the sandbox answered: does its requests, runs the scripts it
# added, and keeps the newest tree. Returns whether the tree changed.
fn settle(reply)
    let tree = nil
    let rounds = 0
    while reply != nil and rounds < 8
        rounds += 1
        if contains(reply, "dom")
            tree = reply["dom"]
        if reply["go"] != nil
            goto = reply["go"]
        for e in reply["errors"]
            print("js: " + e)
        wake = float(reply["next"])
        if len(reply["fetch"]) == 0 and len(reply["scripts"]) == 0
            break
        for item in reply["fetch"]
            fetch_for(item)
        for s in reply["scripts"]
            if s["src"] == ""
                run_script(s["code"], "added")
            elif not stopped(s["src"])
                run_script(source_of(s["src"]), s["src"])
                call("__page.scriptDone({s["id"]}, true)")
        reply = state("__page.state()")
    if tree == nil
        return false
    root = dom.document(tree)
    return true

# What has been typed goes to the sandbox before its code runs.
fn send_values()
    let list = []
    let checks = []
    for i in 0..len(forms.controls)
        let id = get(control_ids, str(i)).unwrap_or("")
        if id == ""
            continue
        let c = forms.controls[i]
        if c.kind == "check" or c.kind == "radio"
            push(checks, [int(id), c.sent])
        elif typed[i] != c.value
            push(list, [int(id), typed[i]])
    if len(list) > 0 or len(checks) > 0
        call("__page.values(" + quote(list) + "," + quote(checks) + ")")

fn tick()
    if pending != nil
        load_pending()
        return
    if saving != ""
        keep_file()
        return
    if unrun
        start_scripts()
        if goto != ""
            jump(goto)
        return
    if not scripted
        return
    let t0 = clock()
    send_values()
    if settle(state("__page.tick()"))
        render()
    # A page slow to draw changes less often, and leaves the computer free.
    if wake > 0.0
        wake = max(wake, (clock() - t0) * 3000.0)
    if goto != ""
        jump(goto)

# A click a script answers; then what the element would have done anyway.
fn press(id)
    if asleep
        awaken()
    elif unrun
        start_scripts()
    send_values()
    let answer = state("__page.click({id})")
    if settle(state("__page.state()"))
        render()
    if goto != ""
        jump(goto)
        return false
    return answer == nil or answer["proceed"]

# The timer runs only when there is something to do: each tick redraws.
fn period()
    if busy() or unrun
        return 30.0
    return wake

fn root_of(root)
    let found = find_all(root, "body", [])
    if len(found) > 0
        return found[0]
    return root

fn find_all(node, tag, out)
    if node.tag == tag
        push(out, node)
    for k in node.kids
        find_all(k, tag, out)
    return out

# What a link leads to.
fn visit(href)
    let target = split(url.unwrap_redirect(absolute(href)), "#")[0]
    let kind = url.scheme(target)
    if kind == "magnet" or kind == "http" or kind == "https"
        if starts_with(href, "#") or (contains(href, "#") and target == split(shown, "#")[0])
            return
        if kind == "magnet"
            target = trim(href)
        navigate(target)
    elif kind != "javascript"
        status = "Point non apre i link {kind}:"

fn follow(link)
    if starts_with(link, "jw:")
        check(parse_int(slice(link, 3)).unwrap_or(0))
        return
    elif starts_with(link, "js:")
        let id = slice(link, 3)
        let href = get(links, id).unwrap_or("")
        if press(id) and href != ""
            visit(href)
        return
    visit(link)

# A click on a checkbox or a radio button.
fn check(i)
    let c = forms.controls[i]
    if c.kind == "radio"
        # One of a group: those with its name, in its form.
        for other in forms.controls
            if other.kind == "radio" and other.form == c.form and other.name == c.name
                other.sent = false
        c.sent = true
    else
        c.sent = not c.sent
    let id = get(control_ids, str(i)).unwrap_or("")
    if (scripted or asleep or unrun) and id != ""
        press(id)

# A drop-down list: each click takes the next of its options.
fn choose(i)
    let all = forms.controls[i].choices
    let at = 0
    for n in 0..len(all)
        if all[n][0] == typed[i]
            at = (n + 1) % len(all)
    typed[i] = all[at][0]
    let id = get(control_ids, str(i)).unwrap_or("")
    if (scripted or asleep or unrun) and id != ""
        press(id)

fn chosen(i)
    for choice in forms.controls[i].choices
        if choice[0] == typed[i]
            return choice[1]
    return ""

fn submit(pressed)
    let id = get(control_ids, str(pressed)).unwrap_or("")
    if (scripted or asleep or unrun) and id != ""
        if not press(id) or pressed >= len(forms.controls)
            return
    if forms.controls[pressed].form < 0
        return
    let f = forms.forms[forms.controls[pressed].form]
    let data = form.data(forms, pressed, typed)
    let target = base
    if f.action != ""
        target = absolute(f.action)
    if f.method == "post"
        send(target, data)
    else
        navigate(split(split(target, "#")[0], "?")[0] + "?" + data)

fn toggle(i, on)
    extensions[i].on = on
    ext.save(extensions)

fn set_on_top(on)
    on_top = on
    store.set("tabs_on_top", on)

fn set_javascript(on)
    javascript = on
    store.set("javascript", on)

# The page in a window of the system's web engine, for what Point cannot
# draw: video and large web apps.
fn full_mode()
    match os.webview(shown)
        Ok(_) => status = ""
        Err(message) => status = message

# ---- Files ----

# The name in an address, without what a file's name can't have.
fn file_name(target)
    let last = url.decode(split(split(split(target, "://")[-1], "?")[0], "/")[-1])
    let name = join(filter(chars(last), |c| not contains("/\\:*?\"<>|", c) and ord(c) >= 32), "")
    if trim(replace(name, ".", "")) == ""
        return "download"
    return slice(name, 0, 120)

fn save_file()
    if not busy()
        good = ""
        status = ""
        saving = offer

fn keep_file()
    let target = saving
    saving = ""
    let folder = path.join(os.env("HOME").unwrap_or("."), "Scaricati")
    let name = file_name(target)
    let file = path.join(folder, name)
    let n = 1
    while fs.exists(file)
        n += 1
        file = path.join(folder, "{n}-{name}")
    fs.mkdir(folder)
    match os.run("download", [target, file])
        Ok(_) => good = "Salvato in Scaricati: " + path.name(file)
        Err(message) => status = message

# Whether an address is a torrent: the system opens it, it is not a page.
fn is_torrent(target)
    let low = lower(target)
    return starts_with(low, "magnet:") or ends_with(split(split(low, "?")[0], "#")[0], ".torrent")

fn take(target)
    status = ""
    match os.run("open", [target])
        Ok(_) => good = ""
        Err(message) => status = message

# ---- History and bookmarks ----

fn add_history(target, name)
    if len(history) > 0 and history[0]["url"] == target
        return
    insert(history, 0, {"url": target, "title": name})
    while len(history) > MAX_HISTORY
        pop(history)
    store.write("history.json", history)

# The last `n` pages visited, once each, but the bookmarks and this one.
fn recent(n)
    let out = []
    for e in history
        if len(out) == n
            break
        let url = e["url"]
        if url != shown and not marked(url) and not any(out, |o| o["url"] == url)
            push(out, e)
    return out

fn clear_history()
    history = []
    store.write("history.json", history)

fn marked(target)
    return any(bookmarks, |b| b["url"] == target)

fn toggle_bookmark()
    if marked(shown)
        bookmarks = filter(bookmarks, |b| b["url"] != shown)
    else
        push(bookmarks, {"url": shown, "title": title})
    store.write("bookmarks.json", bookmarks)

# ---- Reader view ----

fn read_page()
    if page == nil
        page = html.parse(source)
    reading = true

fn toggle_reader()
    if reading
        reading = false
    elif root != nil
        read_page()

fn blocks_of()
    if whole
        return page.all
    return page.reader

fn toggle_whole()
    whole = not whole
    found = nil

fn more()
    limit += PAGE_STEP

# Matches are collected on the click, not in the view.
fn find()
    let low = lower(trim(needle))
    found = nil
    limit = PAGE_STEP
    if low != ""
        found = filter(blocks_of(), |b| contains(lower(b.text), low) or any(b.links, |l| contains(lower(l[0]), low)))

fn clear_find()
    needle = ""
    found = nil

fn resize_text(step)
    zoom = max(-3, min(9, zoom + step))

fn ask(form)
    let query = [url.encode(form.name) + "=" + url.encode(form.value[0])]
    for h in form.hidden
        if h[0] != ""
            push(query, url.encode(h[0]) + "=" + url.encode(h[1]))
    let target = base
    if form.action != ""
        target = absolute(form.action)
    navigate(split(split(target, "#")[0], "?")[0] + "?" + join(query, "&"))

# ---- Drawing ----

fn draw(op)
    if op.kind == "box"
        if op.text != "" and op.color != ""
            column x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, radius: op.radius, fill: op.color, border: op.text
        elif op.color != ""
            column x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, radius: op.radius, fill: op.color
        else
            column x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, radius: op.radius, border: op.text
    elif op.kind == "field"
        let i = int(op.text)
        if op.weight == "submit"
            button op.href x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, enter: true -> submit(i)
        elif op.weight == "password"
            input typed[i] x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, password: true, placeholder: op.color, fill: "#00000000", border: "#00000000"
        elif op.weight == "textarea"
            input typed[i] x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, lines: max(2, int(op.h / 18.0)), placeholder: op.color, fill: "#00000000", border: "#00000000"
        else
            input typed[i] x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, placeholder: op.color, fill: "#00000000", border: "#00000000"
    elif op.kind == "check" or op.kind == "radio"
        let i = int(op.text)
        let round = 2.0
        if op.kind == "radio"
            round = 7.0
        let x = max(0.0, op.x)
        let y = max(0.0, op.y)
        let on = i < len(forms.controls) and forms.controls[i].sent
        if on and op.kind == "check"
            column x: x, y: y, width: op.w, height: op.h, radius: round, fill: "#0075ff"
            # The tick, drawn: not every font has one.
            for dot in [[3, 6], [4, 7], [5, 8], [6, 7], [7, 6], [8, 5], [9, 4]]
                column x: x + float(dot[0]) - 0.5, y: y + float(dot[1]) - 1.0, width: 2.0, height: 2.0, fill: "#ffffff"
        elif on
            column x: x, y: y, width: op.w, height: op.h, radius: round, fill: "#ffffff", border: "#0075ff"
            column x: x + 3.0, y: y + 3.0, width: 7.0, height: 7.0, radius: 4.0, fill: "#0075ff"
        else
            column x: x, y: y, width: op.w, height: op.h, radius: round, fill: "#ffffff", border: "#767676"
        # An unseen mark takes the clicks.
        label "●" x: x + 2.0, y: y - 1.0, width: op.w, size: 11.0, color: "#00000000" -> check(i)
    elif op.kind == "select"
        let i = int(op.text)
        let x = max(0.0, op.x)
        let y = max(0.0, op.y)
        if i < len(forms.controls)
            column x: x, y: y, width: op.w, height: op.h, radius: 3.0, fill: "#ffffff", border: "#767676"
            label chosen(i) x: x + 6.0, y: y + 1.0, width: op.w - 24.0, size: 13.0, color: "#000000"
            for row in 0..4
                column x: x + op.w - 14.0 + float(row), y: y + 8.0 + float(row), width: float(7 - 2 * row), height: 1.0, fill: "#000000"
            # An unseen mark over the whole list takes the clicks.
            label "●" x: x, y: y + 1.0, width: op.w, size: 13.0, color: "#00000000" -> choose(i)
    elif op.kind == "image"
        let fit = "cover"
        if op.weight == "contain"
            fit = "contain"
        if op.color != ""
            image op.text x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, fit: fit, tint: op.color
        else
            image op.text x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, height: op.h, fit: fit
    else
        let size = max(4.0, min(512.0, float(int(op.size + 0.5))))
        let ink = op.color
        if ink == ""
            ink = "#000000"
        let weight = op.weight
        let italic = op.italic
        let serif = starts_with(weight, "serif")
        if serif
            if weight == "serif-bold"
                weight = "bold"
            else
                weight = "regular"
        let mono = weight == "mono"
        if mono
            weight = "regular"
        if op.href == "" or starts_with(op.href, "jw:")
            label op.text x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, size: size, weight: weight, mono: mono, italic: italic, serif: serif, color: ink
            if op.href != ""
                # The text of a form label takes clicks without looking like a link.
                label op.text x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, size: size, weight: weight, mono: mono, italic: italic, serif: serif, color: "#00000000" -> follow(op.href)
        else
            label op.text x: max(0.0, op.x), y: max(0.0, op.y), width: op.w, size: size, weight: weight, mono: mono, italic: italic, serif: serif, color: ink -> follow(op.href)

fn short(text, n)
    if len(text) <= n
        return text
    return slice(text, 0, n - 1) + "…"

fn tab_name(i)
    if i == current
        return title
    return tabs[i].title

# The tabs in a row over the page.
fn tab_bar()
    row gap: 6
        group direction: "row", width: 200 * len(tabs)
            for i in 0..len(tabs)
                button short(tab_name(i), 40) icon: "globe", height: 38, selected: i == current -> select(i)
        if len(tabs) < MAX_TABS
            button "" icon: "plus", height: 34, tooltip: "Nuova scheda" -> new_tab()
        if len(tabs) > 1
            button "" icon: "x", height: 34, tooltip: "Chiudi scheda" -> close_tab()
        button "" icon: "panel-left", height: 34, tooltip: "Schede di lato" -> set_on_top(false)

# The sidebar, as the system's apps have it: the address, what to do with
# the page, the places and the tabs.
fn sidebar()
    let web = not is_about(shown)
    row gap: 0
        search address placeholder: "Cerca o indirizzo", width: SIDE - 24
        # What Enter presses: unseen, and too blank for the menu "Vai".
        button " " enter: true, width: 0, height: 0, color: "#00000000" -> go()
    row gap: 4
        button "" icon: "arrow-left", height: 34, tooltip: "Indietro", enabled: len(back) > 0 -> go_back()
        button "" icon: "arrow-right", height: 34, tooltip: "Avanti", enabled: len(forward) > 0 -> go_forward()
        button "" icon: "rotate-cw", height: 34, tooltip: "Ricarica", enabled: web -> reload()
        button "" icon: "star", height: 34, tooltip: "Segnalibro", selected: marked(shown), enabled: root != nil -> toggle_bookmark()
        button "" icon: "book-open", height: 34, tooltip: "Lettura", selected: reading, enabled: root != nil -> toggle_reader()
        button "" icon: "app-window", height: 34, tooltip: "Apri con un altro browser", enabled: web -> full_mode()
    # The address stays; the rest scrolls under it.
    scroll
        group
            button "Inizio" icon: "house", height: 40, selected: shown == HOME -> navigate(HOME)
            button "Cronologia" icon: "history", height: 40, selected: shown == HISTORY -> navigate(HISTORY)
            button "Impostazioni" icon: "shield", height: 40, selected: shown == SETTINGS -> navigate(SETTINGS)
        if not on_top
            section "Schede"
            group
                for i in 0..len(tabs)
                    button short(tab_name(i), 22) icon: "globe", height: 40, selected: i == current -> select(i)
            row gap: 4
                if len(tabs) < MAX_TABS
                    button "Nuova scheda" icon: "plus", size: 12, height: 34 -> new_tab()
                if len(tabs) > 1
                    button "" icon: "x", height: 34, tooltip: "Chiudi scheda" -> close_tab()
                button "" icon: "panel-top", height: 34, tooltip: "Schede in alto" -> set_on_top(true)
        if len(bookmarks) > 0
            section "Segnalibri"
            group
                for b in slice(bookmarks, 0, 6)
                    button short(b["title"], 22) icon: "star", height: 40, tooltip: b["url"], selected: on_top and b["url"] == shown -> navigate(b["url"])
        let pages = recent(12)
        if len(pages) > 0
            section "Recenti"
            group
                for e in pages
                    button short(e["title"], 22) icon: "history", height: 40, tooltip: e["url"] -> navigate(e["url"])
        if web and len(stops) > 0
            label "Elementi bloccati: {len(stops)}" icon: "shield", size: 12, color: "muted"

fn link_rows(b)
    for line in b.rows
        row gap: 6
            if b.level > 0
                spacer 20 * b.level
            for i in line
                button b.links[i][0] size: 12, height: 28, tooltip: b.links[i][1] -> visit(b.links[i][1])

fn block(b)
    if b.kind == "p"
        label b.text size: 15 + zoom
    elif b.kind == "li"
        row gap: 8, align: "start"
            spacer 20 * b.level - 12
            label b.marker size: 15 + zoom, color: "muted"
            label b.text size: 15 + zoom
    elif b.kind == "h"
        label b.text size: [26, 22, 19, 17, 15, 15][b.level - 1] + zoom, weight: "bold"
    elif b.kind == "pre"
        card padding: 14
            label b.text mono: true, size: 13 + zoom
    elif b.kind == "quote"
        row gap: 8, align: "start"
            spacer 20
            label b.text size: 15 + zoom, italic: true, color: "secondary"
    elif b.kind == "row"
        label b.text size: 14 + zoom
    elif b.kind == "hr"
        divider
    elif b.kind == "form"
        row gap: 8
            input b.form.value[0] placeholder: b.form.name, width: 360
            button b.form.label enter: true -> ask(b.form)
    link_rows(b)

fn reader()
    let blocks = blocks_of()
    row gap: 6
        if len(page.all) != len(page.reader)
            if whole
                button "Solo il testo" icon: "book-open", size: 12 -> toggle_whole()
            else
                button "Tutta la pagina" icon: "panels-top-left", size: 12 -> toggle_whole()
        input needle placeholder: "Cerca nella pagina", width: 220
        button "Cerca" size: 12, enter: true -> find()
        button "A−" size: 12, tooltip: "Testo più piccolo" -> resize_text(-2)
        button "A+" size: 12, tooltip: "Testo più grande" -> resize_text(2)
    if found != nil
        blocks = found
        row gap: 8
            label "Risultati: {len(blocks)}" color: "muted"
            button "Mostra tutto" size: 12 -> clear_find()
    if len(page.all) == 0
        empty "Niente da leggere" icon: "file-x", description: "Questa pagina non ha testo da leggere."
    for b in slice(blocks, 0, limit)
        block(b)
    if len(blocks) > limit
        row
            button "Mostra altro" icon: "chevron-down" -> more()

fn home_page()
    header "Inizio" description: "Il web, leggero: la pubblicità è bloccata prima di arrivare."
    section "Segnalibri"
    if len(bookmarks) == 0
        empty "Nessun segnalibro" icon: "star", description: "Apri una pagina e premi la stella."
    list
        for b in bookmarks
            item short(b["title"], 80) icon: "star", description: short(b["url"], 90) -> navigate(b["url"])

fn history_page()
    header "Cronologia"
    if len(history) == 0
        empty "Nessuna pagina visitata" icon: "history"
    else
        row
            button "Cancella cronologia" icon: "trash-2", size: 12 -> clear_history()
    list
        for e in slice(history, 0, limit)
            item short(e["title"], 80) description: short(e["url"], 90) -> navigate(e["url"])
    if len(history) > limit
        row
            button "Mostra altro" icon: "chevron-down" -> more()

fn settings_page()
    header "Impostazioni"
    switch on_top text: "Schede in alto", description: "In una riga sopra la pagina, non nella barra laterale" -> set_on_top()
    if can_script
        switch javascript text: "JavaScript", description: "Esegue gli script delle pagine" -> set_javascript()
    else
        label "JavaScript non è disponibile su questo sistema." size: 12, color: "muted"
    section "Estensioni"
    for i in 0..len(extensions)
        switch extensions[i].on text: extensions[i].name, description: extensions[i].about -> toggle(i)
    label "Aggiungi le tue in " + ext.FOLDER + "/extensions" size: 12, color: "muted"

# Everything but a drawn page: one column in the middle.
fn sheet_of_text()
    if pending != nil
        spinner "Caricamento…"
        label pending["target"] color: "muted"
    elif error != ""
        alert "Impossibile aprire la pagina" description: error
        label shown color: "muted"
        row
            button "Riprova" icon: "rotate-cw", style: "primary" -> reload()
    elif offer != ""
        header file_name(offer) description: "È un file, non una pagina."
        if saving != ""
            spinner "Salvataggio…"
        else
            row
                button "Salva in Scaricati" icon: "download", style: "primary" -> save_file()
    elif shown == HOME
        home_page()
    elif shown == HISTORY
        history_page()
    elif shown == SETTINGS
        settings_page()
    elif reading
        reader()

# justOS starts the program with an address to open a link with it.
if len(os.args()) > 0
    address = os.args()[0]
    go()

view
    window "Point" width: 1285, height: 760, every: period() -> tick()
        split padding: 12
            column width: SIDE, gap: 12
                sidebar()
            column gap: 10
                if on_top
                    tab_bar()
                if status != ""
                    alert status tone: "danger"
                if good != ""
                    alert good tone: "success"
                if root != nil and not reading and pending == nil
                    canvas width: WIDTH, height: page_height, fill: background, stretch: true
                        for op in ops
                            draw(op)
                else
                    scroll
                        row gap: 0, align: "start"
                            spacer 12
                            column width: 760, gap: 14
                                sheet_of_text()
