# Bookmarks and history, as JSON in ~/.justbrowse. Nothing here may stop the
# browser: a missing or damaged file reads as an empty list.

import fs
import json
import os
import path

let folder = path.join(os.env("HOME").unwrap_or("."), ".justbrowse")

# A list of {url, title} maps.
fn read(name)
    let file = path.join(folder, name)
    let out = []
    if not fs.is_file(file)
        return out
    if let Ok(text) = fs.read(file)
        match json.parse(text)
            Ok(data) =>
                if type_of(data) == "list"
                    for e in data
                        if type_of(e) == "map" and type_of(e.get("url").unwrap_or(nil)) == "string"
                            push(out, {"url": e["url"], "title": str(e.get("title").unwrap_or(e["url"]))})
                else
                    fs.write(file + ".bak", text)
            Err(_) =>
                # Keep what was there: the next save replaces the file.
                fs.write(file + ".bak", text)
    return out

fn write(name, entries)
    fs.mkdir(folder)
    return fs.write(path.join(folder, name), json.stringify(entries))

# One of the settings; `other` when it was never set.
fn setting(name, other)
    if let Ok(text) = fs.read(path.join(folder, "settings.json"))
        if let Ok(data) = json.parse(text)
            if type_of(data) == "map" and type_of(data.get(name).unwrap_or(nil)) == type_of(other)
                return data[name]
    return other

fn set(name, value)
    let all = {}
    if let Ok(text) = fs.read(path.join(folder, "settings.json"))
        if let Ok(data) = json.parse(text)
            if type_of(data) == "map"
                all = data
    all[name] = value
    return write("settings.json", all)
