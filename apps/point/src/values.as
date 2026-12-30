# CSS values: lengths with their functions, and colors.

struct Screen
    width
    height

# Splits at `sep` outside parentheses.
fn top_split(text, sep)
    let out = []
    let current = []
    let depth = 0
    for piece in split(text, sep)
        push(current, piece)
        depth += len(split(piece, "(")) - len(split(piece, ")"))
        if depth <= 0
            let joined = trim(join(current, sep))
            if joined != ""
                push(out, joined)
            current = []
    return out

# The length in points, or `fallback`. `whole` is what 100% means.
fn length(value, whole, font, screen, fallback)
    let v = trim(value)
    if v == "" or v == "auto" or v == "none" or v == "normal"
        return fallback
    let open = index_of(v, "(")
    if is_some(open) and ends_with(v, ")")
        let name = slice(v, 0, open.unwrap())
        let inner = slice(v, open.unwrap() + 1, -1)
        if name == "calc" or name == ""
            return sum_of(inner, whole, font, screen, fallback)
        let args = map(top_split(inner, ","), |a| sum_of(a, whole, font, screen, fallback))
        if name == "min" and len(args) > 0
            return min(args)
        if name == "max" and len(args) > 0
            return max(args)
        if name == "clamp" and len(args) == 3
            return max(args[0], min(args[1], args[2]))
        return fallback
    for unit in [["rem", 16.0], ["pt", 4.0 / 3.0], ["px", 1.0], ["em", font], ["svh", screen.height / 100.0], ["dvh", screen.height / 100.0], ["vh", screen.height / 100.0], ["vw", screen.width / 100.0], ["ch", font * 0.55], ["%", whole / 100.0]]
        if ends_with(v, unit[0])
            let n = parse_float(slice(v, 0, -len(unit[0])))
            if is_some(n)
                return n.unwrap() * unit[1]
            return fallback
    return parse_float(v).unwrap_or(fallback)

# a + b - c * d, as inside calc().
fn sum_of(text, whole, font, screen, fallback)
    # "*" and "/" need no spaces around them.
    let spaced = replace(replace(text, "*", " * "), "/", " / ")
    let tokens = top_split(spaced, " ")
    if len(tokens) == 1
        return length(tokens[0], whole, font, screen, fallback)
    let total = 0.0
    let term = 0.0
    let sign = 1.0
    let op = ""
    for t in tokens
        if t == "+" or t == "-"
            total += sign * term
            sign = 1.0
            if t == "-"
                sign = -1.0
            op = ""
        elif t == "*" or t == "/"
            op = t
        else
            let n = length(t, whole, font, screen, 0.0)
            if op == "*"
                term *= n
            elif op == "/" and n != 0.0
                term /= n
            else
                term = n
    return total + sign * term

let NAMED = {"aliceblue": "#f0f8ff", "antiquewhite": "#faebd7", "aqua": "#00ffff", "aquamarine": "#7fffd4", "azure": "#f0ffff", "beige": "#f5f5dc", "bisque": "#ffe4c4", "black": "#000000", "blanchedalmond": "#ffebcd", "blue": "#0000ff", "blueviolet": "#8a2be2", "brown": "#a52a2a", "burlywood": "#deb887", "cadetblue": "#5f9ea0", "chartreuse": "#7fff00", "chocolate": "#d2691e", "coral": "#ff7f50", "cornflowerblue": "#6495ed", "cornsilk": "#fff8dc", "crimson": "#dc143c", "cyan": "#00ffff", "darkblue": "#00008b", "darkcyan": "#008b8b", "darkgoldenrod": "#b8860b", "darkgray": "#a9a9a9", "darkgreen": "#006400", "darkgrey": "#a9a9a9", "darkkhaki": "#bdb76b", "darkmagenta": "#8b008b", "darkolivegreen": "#556b2f", "darkorange": "#ff8c00", "darkorchid": "#9932cc", "darkred": "#8b0000", "darksalmon": "#e9967a", "darkseagreen": "#8fbc8f", "darkslateblue": "#483d8b", "darkslategray": "#2f4f4f", "darkslategrey": "#2f4f4f", "darkturquoise": "#00ced1", "darkviolet": "#9400d3", "deeppink": "#ff1493", "deepskyblue": "#00bfff", "dimgray": "#696969", "dimgrey": "#696969", "dodgerblue": "#1e90ff", "firebrick": "#b22222", "floralwhite": "#fffaf0", "forestgreen": "#228b22", "fuchsia": "#ff00ff", "gainsboro": "#dcdcdc", "ghostwhite": "#f8f8ff", "gold": "#ffd700", "goldenrod": "#daa520", "gray": "#808080", "green": "#008000", "greenyellow": "#adff2f", "grey": "#808080", "honeydew": "#f0fff0", "hotpink": "#ff69b4", "indianred": "#cd5c5c", "indigo": "#4b0082", "ivory": "#fffff0", "khaki": "#f0e68c", "lavender": "#e6e6fa", "lavenderblush": "#fff0f5", "lawngreen": "#7cfc00", "lemonchiffon": "#fffacd", "lightblue": "#add8e6", "lightcoral": "#f08080", "lightcyan": "#e0ffff", "lightgoldenrodyellow": "#fafad2", "lightgray": "#d3d3d3", "lightgreen": "#90ee90", "lightgrey": "#d3d3d3", "lightpink": "#ffb6c1", "lightsalmon": "#ffa07a", "lightseagreen": "#20b2aa", "lightskyblue": "#87cefa", "lightslategray": "#778899", "lightslategrey": "#778899", "lightsteelblue": "#b0c4de", "lightyellow": "#ffffe0", "lime": "#00ff00", "limegreen": "#32cd32", "linen": "#faf0e6", "magenta": "#ff00ff", "maroon": "#800000", "mediumaquamarine": "#66cdaa", "mediumblue": "#0000cd", "mediumorchid": "#ba55d3", "mediumpurple": "#9370db", "mediumseagreen": "#3cb371", "mediumslateblue": "#7b68ee", "mediumspringgreen": "#00fa9a", "mediumturquoise": "#48d1cc", "mediumvioletred": "#c71585", "midnightblue": "#191970", "mintcream": "#f5fffa", "mistyrose": "#ffe4e1", "moccasin": "#ffe4b5", "navajowhite": "#ffdead", "navy": "#000080", "oldlace": "#fdf5e6", "olive": "#808000", "olivedrab": "#6b8e23", "orange": "#ffa500", "orangered": "#ff4500", "orchid": "#da70d6", "palegoldenrod": "#eee8aa", "palegreen": "#98fb98", "paleturquoise": "#afeeee", "palevioletred": "#db7093", "papayawhip": "#ffefd5", "peachpuff": "#ffdab9", "peru": "#cd853f", "pink": "#ffc0cb", "plum": "#dda0dd", "powderblue": "#b0e0e6", "purple": "#800080", "rebeccapurple": "#663399", "red": "#ff0000", "rosybrown": "#bc8f8f", "royalblue": "#4169e1", "saddlebrown": "#8b4513", "salmon": "#fa8072", "sandybrown": "#f4a460", "seagreen": "#2e8b57", "seashell": "#fff5ee", "sienna": "#a0522d", "silver": "#c0c0c0", "skyblue": "#87ceeb", "slateblue": "#6a5acd", "slategray": "#708090", "slategrey": "#708090", "snow": "#fffafa", "springgreen": "#00ff7f", "steelblue": "#4682b4", "tan": "#d2b48c", "teal": "#008080", "thistle": "#d8bfd8", "tomato": "#ff6347", "turquoise": "#40e0d0", "violet": "#ee82ee", "wheat": "#f5deb3", "white": "#ffffff", "whitesmoke": "#f5f5f5", "yellow": "#ffff00", "yellowgreen": "#9acd32"}
let DIGITS = "0123456789abcdef"

fn hex(n)
    let v = max(0, min(255, int(n)))
    return slice(DIGITS, v / 16, v / 16 + 1) + slice(DIGITS, v % 16, v % 16 + 1)

# "#rrggbb[aa]", or "" when there is nothing to paint.
fn color(value)
    let v = lower(trim(value))
    if starts_with(v, "#")
        let h = slice(split(v)[0], 1)
        if len(h) == 3 or len(h) == 4
            h = join(map(chars(h), |c| c + c), "")
        if len(h) == 6 or len(h) == 8
            return "#" + h
        return ""
    if contains(NAMED, v)
        return NAMED[v]
    if starts_with(v, "rgb")
        let inner = split(split(v, "(")[1], ")")[0]
        let n = split(replace(replace(inner, ",", " "), "/", " "))
        if len(n) < 3
            return ""
        let out = "#" + hex(parse_float(n[0]).unwrap_or(0.0)) + hex(parse_float(n[1]).unwrap_or(0.0)) + hex(parse_float(n[2]).unwrap_or(0.0))
        if len(n) > 3
            let a = parse_float(replace(n[3], "%", "")).unwrap_or(1.0)
            if ends_with(n[3], "%")
                a = a / 100.0
            out += hex(a * 255.0)
        return out
    # A gradient or a mix: its first color.
    let open = index_of(v, "(")
    if is_some(open)
        for arg in top_split(slice(v, open.unwrap() + 1, -1), ",")
            let c = color(split(arg)[0])
            if c != ""
                return c
            if starts_with(arg, "rgb")
                return color(arg)
    return ""
