//! Point's own pages, in HTML as any other, and the reader view.

use crate::net::host;
use crate::store::{Place, Store};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use justjson::Value;
use justlang::tr;
use justpage::{Dom, NodeId};

/// Where the links of Point's own pages lead: only they may use them.
pub const OWN: &str = "http://point/";

const LOOK: &str = "<style>:root{color-scheme:light dark;--bg:#f5f5f7;--card:#fff;--ink:#1d1d1f;--dim:#6e6e73;--line:#0001;--blue:#2979ff}\
@media(prefers-color-scheme:dark){:root{--bg:#1c1c1e;--card:#2c2c2e;--ink:#f5f5f7;--dim:#98989d;--line:#fff1}}\
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:15px/1.45 system-ui}main{max-width:760px;margin:0 auto;padding:44px 24px 60px}\
a{color:inherit;text-decoration:none}h1{font-size:30px;margin:0 0 22px}h2{font-size:15px;color:var(--dim);margin:30px 4px 10px;font-weight:600}\
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(104px,1fr));gap:14px}.tile{display:block;text-align:center;font-size:13px;padding:12px 6px;border-radius:16px}\
.tile:hover{background:var(--card)}.tile b{display:block;width:52px;height:52px;line-height:52px;margin:0 auto 8px;border-radius:14px;background:var(--blue);color:#fff;font-size:22px}\
.tile span,.t,.u{display:block;overflow:hidden;white-space:nowrap;text-overflow:ellipsis}.list{background:var(--card);border-radius:16px;overflow:hidden}\
.row{display:flex;align-items:center;gap:14px;padding:12px 16px;border-top:1px solid var(--line)}.row:first-child{border-top:0}.row:hover{background:var(--line)}.g{flex:1;min-width:0}\
.u{color:var(--dim);font-size:13px}.x{color:var(--dim);padding:4px 10px;border-radius:10px}.x:hover{background:var(--line)}\
.sw{width:44px;height:26px;border-radius:13px;background:#8886;position:relative;flex:none}.sw i{position:absolute;left:3px;top:3px;width:20px;height:20px;border-radius:10px;background:#fff}\
.on{background:var(--blue)}.on i{left:21px}.b{display:inline-block;background:var(--card);border-radius:12px;padding:10px 18px;margin:0 8px 8px 0}.b:hover{background:var(--line)}\
.big{font-size:44px;font-weight:700;letter-spacing:-1px;text-align:center;margin:36px 0 34px}.big em{color:var(--blue);font-style:normal}</style>";

pub fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn whole(title: &str, body: &str) -> String {
    format!("<!doctype html><title>{}</title>{LOOK}<main>{body}</main>", escape(&tr(title)))
}

fn tiles(all: &[Place], most: usize) -> String {
    let mut out = String::from("<div class=grid>");
    for p in all.iter().take(most) {
        let h = host(&p.url).trim_start_matches("www.");
        let name = if p.title.is_empty() { h } else { &p.title };
        let letter = h.chars().next().unwrap_or('•').to_uppercase().to_string();
        // A color of its own for each site.
        let hue = crate::net::hash(h) % 360;
        out.push_str(&format!("<a class=tile href=\"{}\"><b style=\"background:hsl({hue},55%,48%)\">{letter}</b><span>{}</span></a>", escape(&p.url), escape(name)));
    }
    out + "</div>"
}

pub fn start(store: &Store, before: &[Place]) -> String {
    let mut b = String::from("<div class=big>P<em>o</em>int</div>");
    if !before.is_empty() {
        b.push_str(&format!("<p style=\"text-align:center\"><a class=b href=\"{OWN}reopen\">{} ({})</a></p>", tr("Riapri le schede dell'ultima volta"), before.len()));
    }
    if !store.bookmarks.is_empty() {
        b.push_str(&format!("<h2>{}</h2>{}", tr("Segnalibri"), tiles(&store.bookmarks, 18)));
    }
    // One place for each site.
    let mut seen: Vec<&str> = Vec::new();
    let recent: Vec<Place> = store.history.iter().filter(|p| !store.marked(&p.url) && !seen.contains(&host(&p.url)) && { seen.push(host(&p.url)); true }).take(12).cloned().collect();
    if !recent.is_empty() {
        b.push_str(&format!("<h2>{}</h2>{}", tr("Recenti"), tiles(&recent, 12)));
    }
    if store.bookmarks.is_empty() && recent.is_empty() {
        b.push_str(&format!("<p style=\"text-align:center;color:var(--dim)\">{}</p>", tr("Scrivi un indirizzo o qualcosa da cercare.")));
    }
    whole("Nuova scheda", &b)
}

fn rows(all: &[Place], gone: &str) -> String {
    let mut out = String::from("<div class=list>");
    for (i, p) in all.iter().enumerate() {
        let x = if gone.is_empty() { String::new() } else { format!("<a class=x href=\"{OWN}{gone}/{i}\">✕</a>") };
        out.push_str(&format!("<div class=row><a class=g href=\"{0}\"><span class=t>{1}</span><span class=u>{0}</span></a>{x}</div>", escape(&p.url), escape(if p.title.is_empty() { &p.url } else { &p.title })));
    }
    out + "</div>"
}

pub fn history(store: &Store) -> String {
    let b = if store.history.is_empty() { tr("Nessuna pagina visitata.").to_string() } else { format!("<p><a class=b href=\"{OWN}clear\">{}</a></p>{}", tr("Cancella la cronologia"), rows(&store.history, "")) };
    whole("Cronologia", &format!("<h1>{}</h1>{b}", tr("Cronologia")))
}

pub fn bookmarks(store: &Store) -> String {
    let b = if store.bookmarks.is_empty() { tr("Nessun segnalibro: la stella accanto all'indirizzo ne aggiunge uno.").to_string() } else { rows(&store.bookmarks, "unmark") };
    whole("Segnalibri", &format!("<h1>{}</h1>{b}", tr("Segnalibri")))
}

/// The search engine chosen in the system's settings: key, name, address.
pub fn engine() -> (&'static str, &'static str, &'static str) {
    use justshell::webid::{engine, SEARCH, SEARCH_FILE};
    SEARCH[justrt::fs::read_to_string(SEARCH_FILE).map_or(0, |k| engine(&k))]
}

pub fn settings(store: &Store) -> String {
    let row = |what: &str, on: bool, name: &str, about: &str| {
        format!("<a class=row href=\"{OWN}{what}\"><span class=g><span class=t>{}</span><span class=u>{}</span></span><span class=\"sw{}\"><i></i></span></a>", escape(&tr(name)), escape(&tr(about)), if on { " on" } else { "" })
    };
    let mut b = format!("<h1>{}</h1><h2>{}</h2><div class=list>", tr("Impostazioni di Point"), tr("Pagine"));
    b.push_str(&row("javascript", store.javascript, "JavaScript", "Senza, le pagine sono più leggere ma molte non funzionano"));
    b.push_str(&format!("</div><h2>{}</h2><div class=list>", tr("Estensioni")));
    for (i, e) in store.extensions.iter().enumerate() {
        b.push_str(&row(&format!("extension/{i}"), e.on, if i == 0 { "Blocco della pubblicità" } else { &e.name }, &e.about));
    }
    b.push_str(&format!("</div><h2>{}</h2><a class=b href=\"{OWN}forget\">{}</a><a class=b href=\"{OWN}clear\">{}</a>", tr("Dati"), tr("Cancella cookie, dati dei siti e cache"), tr("Cancella la cronologia")));
    b.push_str(&format!("<h2>{}</h2><p class=u>{} ({})</p>", tr("Motore di ricerca"), engine().1, tr("Impostazioni")));
    b.push_str(&format!("<p class=u style=\"white-space:normal\">{}</p>", tr("Come Point si presenta ai siti (justOS, Windows, Mac, Linux o Android) si sceglie nelle Impostazioni del sistema.")));
    whole("Impostazioni", &b)
}

/// Why a page is not there; after a new line, what the system said.
pub fn error(url: &str, why: &str) -> String {
    let (why, said) = why.split_once('\n').unwrap_or((why, ""));
    whole("Pagina non aperta", &format!("<h1>{}</h1><p>{}</p><p class=u>{}</p><p class=u>{}</p><p><a class=b href=\"{}\">{}</a></p>", tr("La pagina non si apre"), escape(&tr(why)), escape(said), escape(url), escape(url), tr("Riprova")))
}

/// Something that is not a page.
pub fn offer(url: &str, name: &str) -> String {
    whole(name, &format!("<h1>{}</h1><p class=u>{}</p><p><a class=b href=\"{OWN}save\">{}</a></p>", escape(name), escape(url), tr("Scarica")))
}

/// A picture or a text by itself.
pub fn bare(name: &str, kind: &str, url: &str, text: &str) -> String {
    let title = escape(name);
    if kind.starts_with("image/") {
        return format!("<title>{title}</title><body style=\"margin:0;background:#222;text-align:center\"><img src=\"{}\" style=\"max-width:100%\">", escape(url));
    }
    format!("<title>{title}</title><meta name=color-scheme content=\"light dark\"><style>@media(prefers-color-scheme:dark){{body{{background:#1c1c1e;color:#eee}}}}</style><pre style=\"white-space:pre-wrap\">{}</pre>", escape(text))
}

// ------------------------------------------------------------------ reader

/// Text in paragraphs right under an element or a little deeper.
fn weight(d: &Dom, n: NodeId) -> usize {
    let mut all = 0;
    for &k in &d.node(n).kids {
        all += match d.tag(k) {
            "p" | "pre" | "blockquote" | "li" => d.text(k).trim().len(),
            "div" | "section" | "span" => {
                d.node(k).kids.iter().filter(|g| d.tag(**g) == "p").map(|g| d.text(*g).trim().len()).sum::<usize>() / 2
            }
            _ => 0,
        };
    }
    all
}

fn best(d: &Dom, n: NodeId, top: &mut (usize, NodeId)) {
    let bonus = if matches!(d.tag(n), "article" | "main") || d.get(n, "role") == Some("main") { 200 } else { 0 };
    let w = weight(d, n);
    if w > 0 && w + bonus > top.0 {
        *top = (w + bonus, n);
    }
    for &k in &d.node(n).kids {
        if !matches!(d.tag(k), "nav" | "aside" | "footer" | "script" | "style" | "form") {
            best(d, k, top);
        }
    }
}

fn copied(d: &Dom, n: NodeId, base: &str) -> Vec<Value> {
    let tag = d.tag(n);
    if tag.is_empty() {
        return Vec::from([Value::string(&d.text(n))]);
    }
    let kids = |d: &Dom| d.node(n).kids.iter().flat_map(|k| copied(d, *k, base)).collect::<Vec<_>>();
    match tag {
        "script" | "style" | "nav" | "aside" | "footer" | "form" | "button" | "input" | "select" | "textarea" | "svg" | "iframe" | "noscript" | "template" | "dialog" | "video" | "audio" => Vec::new(),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p" | "ul" | "ol" | "li" | "pre" | "code" | "blockquote" | "a" | "img" | "strong" | "b" | "em" | "i" | "figure" | "figcaption" | "table" | "tbody" | "thead" | "tr" | "td" | "th" | "br" | "hr" | "sup" | "sub" | "dl" | "dt" | "dd" => {
            let mut attrs = Vec::new();
            for name in ["href", "src", "alt"] {
                if let Some(v) = d.get(n, name).or_else(|| if name == "src" { d.get(n, "data-src") } else { None }) {
                    attrs.push((String::from(name), Value::string(&if name == "alt" { v.to_string() } else { justpage::absolute(base, v) })));
                }
            }
            Vec::from([Value::Arr(Vec::from([Value::string(tag), Value::Obj(attrs), Value::Arr(kids(d)), Value::Num(f64::from(d.node(n).key))]))])
        }
        "div" | "section" | "article" | "main" | "header" if d.node(n).kids.iter().any(|k| d.tag(*k).is_empty() && !d.text(*k).trim().is_empty()) => {
            Vec::from([Value::Arr(Vec::from([Value::string("div"), Value::Obj(Vec::new()), Value::Arr(kids(d)), Value::Num(0.0)]))])
        }
        _ => kids(d),
    }
}

/// The text of a page and little else; `None` when it has none to speak of.
pub fn reader(d: &Dom, root: NodeId, base: &str, title: &str) -> Option<Value> {
    let mut top = (0, root);
    best(d, root, &mut top);
    if top.0 < 300 {
        return None;
    }
    let css = "body{margin:0;background:#fbfaf7;color:#222;font:19px/1.65 Georgia,serif}main{max-width:700px;margin:0 auto;padding:40px 24px 80px}h1{font-size:34px;line-height:1.2}img{max-width:100%;height:auto;border-radius:8px}a{color:#2060c0}pre{background:#0000000d;padding:14px;border-radius:10px;overflow:auto;font-size:15px}figure{margin:1em 0}figcaption{font-size:15px;opacity:.7}@media(prefers-color-scheme:dark){body{background:#1c1c1e;color:#ddd}a{color:#7ab0ff}pre{background:#ffffff14}}";
    let el = |tag: &str, kids: Vec<Value>| Value::Arr(Vec::from([Value::string(tag), Value::Obj(Vec::new()), Value::Arr(kids), Value::Num(0.0)]));
    let mut inside = copied(d, top.1, base);
    if !d.node(top.1).kids.iter().any(|k| d.tag(*k) == "h1") {
        inside.insert(0, el("h1", Vec::from([Value::string(title)])));
    }
    Some(Value::Arr(Vec::from([el("html", Vec::from([el("head", Vec::from([el("style", Vec::from([Value::string(css)]))])), el("body", Vec::from([el("main", inside)]))]))])))
}
