# Extensions: data, never code. Each one can block addresses, hide elements,
# add CSS and redirect. The ad blocker is the first of them.
#
# In ~/.justbrowse/extensions/:
#   name.json  {"about", "block": [], "hide": [], "css": "", "redirect": [[from, to]]}
#   name.txt   a filter list: ||host^, plain fragments of addresses, ##selector
import fs
import json
import os
import path
import css

struct Extension
    name
    about
    on = true
    hosts = {}       # blocked, with their subdomains
    parts = []       # blocked wherever they appear in an address
    hide = []        # selectors
    css = ""
    redirects = []   # [from, to]: the start of an address

let FOLDER = path.join(os.env("HOME").unwrap_or("."), ".justbrowse")

let AD_HOSTS = ["doubleclick.net", "googlesyndication.com", "googleadservices.com", "google-analytics.com", "googletagmanager.com", "googletagservices.com", "adservice.google.com", "amazon-adsystem.com", "adnxs.com", "criteo.com", "criteo.net", "taboola.com", "outbrain.com", "pubmatic.com", "rubiconproject.com", "openx.net", "scorecardresearch.com", "quantserve.com", "hotjar.com", "cloudflareinsights.com", "facebook.net", "ads-twitter.com", "adsafeprotected.com", "moatads.com", "casalemedia.com", "smartadserver.com", "advertising.com", "bidswitch.net", "yandex.ru", "mc.yandex.ru"]
let AD_PARTS = ["/ads/", "/adserver/", "/advert", "/banners/", "-ad-banner", "/pixel.gif", "/tracking/"]
let AD_HIDE = [".ad", ".ads", ".advert", ".advertisement", ".ad-banner", ".ad-container", ".ad-slot", ".adsbygoogle", ".sponsored", ".sponsored-content", "#ad", "#ads", ".taboola", ".outbrain", ".cookie-banner", ".cookie-consent", "#cookie-banner", "#onetrust-banner-sdk", ".newsletter-popup"]

fn built_in()
    let ads = Extension("Blocco pubblicità", "Pubblicità, tracciamento e avvisi sui cookie")
    for h in AD_HOSTS
        ads.hosts[h] = true
    ads.parts = AD_PARTS
    ads.hide = AD_HIDE
    return [ads]

fn strings(data, key)
    let value = get(data, key).unwrap_or([])
    if type_of(value) != "list"
        return []
    return filter(value, |v| type_of(v) == "string")

fn add_block(ext, rule)
    if starts_with(rule, "||")
        ext.hosts[lower(replace(slice(rule, 2), "^", ""))] = true
    elif rule != ""
        push(ext.parts, rule)

fn from_list(name, text)
    let ext = Extension(name, "Filter list")
    for line in lines(text)
        let rule = trim(line)
        if rule == "" or starts_with(rule, "!") or starts_with(rule, "[")
            continue
        if starts_with(rule, "##")
            push(ext.hide, slice(rule, 2))
        # Exceptions, options and wildcards are not supported: skipped, so
        # that nothing is blocked by a rule read only in part.
        elif not starts_with(rule, "@@") and not contains(rule, "$") and not contains(rule, "*") and not contains(rule, "#")
            add_block(ext, rule)
    return ext

fn from_json(name, data)
    let ext = Extension(name, str(get(data, "about").unwrap_or("")))
    for rule in strings(data, "block")
        add_block(ext, rule)
    ext.hide = strings(data, "hide")
    ext.css = str(get(data, "css").unwrap_or(""))
    let redirects = get(data, "redirect").unwrap_or([])
    if type_of(redirects) == "list"
        ext.redirects = filter(redirects, |r| type_of(r) == "list" and len(r) == 2 and type_of(r[0]) == "string" and type_of(r[1]) == "string")
    return ext

# The built-in ones and those in the folder. A damaged file is left out.
fn load()
    let found = built_in()
    let dir = path.join(FOLDER, "extensions")
    if let Ok(names) = fs.list(dir)
        for file in names
            if let Ok(text) = fs.read(path.join(dir, file))
                if ends_with(file, ".txt")
                    push(found, from_list(path.stem(file), text))
                elif ends_with(file, ".json")
                    if let Ok(data) = json.parse(text)
                        if type_of(data) == "map"
                            push(found, from_json(path.stem(file), data))
    if let Ok(text) = fs.read(path.join(FOLDER, "disabled.json"))
        if let Ok(off) = json.parse(text)
            if type_of(off) == "list"
                for ext in found
                    ext.on = not contains(off, ext.name) and not (ext.name == "Blocco pubblicità" and contains(off, "Ad blocker"))
    return found

fn save(extensions)
    fs.mkdir(FOLDER)
    fs.write(path.join(FOLDER, "disabled.json"), json.stringify(map(filter(extensions, |e| not e.on), |e| e.name)))

fn host_of(address)
    let after = split(address, "://")
    if len(after) < 2
        return ""
    return lower(split(split(split(after[1], "/")[0], "?")[0], ":")[0])

fn blocked(extensions, address)
    if address == ""
        return false
    let labels = split(host_of(address), ".")
    for ext in extensions
        if not ext.on
            continue
        for i in 0..len(labels)
            if contains(ext.hosts, join(slice(labels, i), "."))
                return true
        if any(ext.parts, |part| contains(address, part))
            return true
    return false

fn redirected(extensions, address)
    for ext in extensions
        if ext.on
            for r in ext.redirects
                if starts_with(address, r[0])
                    return r[1] + slice(address, len(r[0]))
    return address

# The elements the page's extensions hide.
fn hidden(extensions, width)
    let sheet = css.Sheet()
    for ext in extensions
        if ext.on
            for selector in ext.hide
                sheet.add(trim(selector), [["display", "none"]])
    return sheet
