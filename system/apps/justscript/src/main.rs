//! justscript: runs justScript programs on justOS.
//!
//! ```text
//! justscript [--window] <program.as | project folder | project.asp | package> [args...]
//! ```
//!
//! A source file (`.as`, the old `.arcs` too) is compiled here, with the
//! modules it imports from its folder; a project folder (with `Arc.toml`)
//! runs its `src/main.as` under the project's title, and so does a zip of
//! one (`.asp`, how the Negozio keeps the justScript apps it installs); a package (an
//! `ARC\0` file, the payload of a built app) runs as it is, with its
//! pictures. A program with a `view` gets a window drawn in just UI
//! ([`view`]); what a program prints goes to the terminal it was started
//! from, or, with `--window` (how the desktop and Files start it: the
//! kernel's runner for `.as` files adds it), to an output window
//! ([`console`]).

#![no_std]
#![no_main]

extern crate alloc;

mod console;
mod system;
mod view;

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use arc_vm::ui::{Attr, UiKind, UiNode};
use arc_vm::{Host, Vm};
use arcc_core::{ArcPackage, CompileOptions, Program};
use console::{Console, Status};
use core::cell::RefCell;
use justkit::Kit;
use justui::Window;
use system::{absolute, JustSystem};

justrt::main!(main);

/// A program ready to run.
struct Loaded {
    program: Program,
    title: String,
    app_id: String,
    /// The folder its relative paths start from.
    base: String,
    /// A package's pictures and files.
    assets: Vec<(String, Vec<u8>)>,
}

fn main(args: &str) -> i32 {
    let mut gui = false;
    let mut words = Vec::new();
    for w in justrt::split_args(args) {
        match w.as_str() {
            "--window" if words.is_empty() => gui = true,
            "--console" if words.is_empty() => gui = false,
            _ => words.push(w),
        }
    }
    let Some(first) = words.first() else {
        justrt::println!("uso: justscript [--window] <programma.as | cartella del progetto> [argomenti...]");
        return 2;
    };
    let path = absolute(&justrt::fs::current_dir(), first);
    let stem = path.rsplit('/').next().unwrap_or(&path);
    let stem = stem.split('.').next().unwrap_or(stem).to_string();
    let out = Rc::new(RefCell::new(Console::new(gui, &stem)));
    let loaded = match load(&path) {
        Ok(l) => l,
        Err(e) => {
            out.borrow_mut().title = stem;
            out.borrow_mut().finish(Status::Failed(e));
            return 1;
        }
    };
    out.borrow_mut().title = loaded.title.clone();
    let mut vm = match Vm::with_host(loaded.program, Box::new(Output(out.clone(), None))) {
        Ok(vm) => vm,
        Err(e) => {
            out.borrow_mut().finish(Status::Failed(alloc::format!("il programma non è valido: {e:?}")));
            return 1;
        }
    };
    vm.set_system(Box::new(JustSystem { base: loaded.base.clone(), cookies: justhttp::cookies::Jar::new() }));
    vm.set_args(words[1..].to_vec());
    vm.set_app(&loaded.title, &loaded.app_id);
    let result = vm.run_main();
    if let Some(code) = vm.exit_code() {
        out.borrow_mut().finish(Status::Done(code));
        return code;
    }
    if let Err(e) = result {
        out.borrow_mut().finish(Status::Failed(e.to_string()));
        return 1;
    }
    if !vm.has_view() {
        out.borrow_mut().finish(Status::Done(0));
        return 0;
    }
    out.borrow_mut().close();
    show(vm, loaded.title, loaded.base, loaded.assets)
}

/// An entry of the menu "Vai": its label, the name of its symbol and what
/// its click does.
type Nav = (String, &'static str, arc_vm::ui::ActionId);

/// The items and buttons of the view's sidebar (the first panel of its
/// `split`): the menu "Vai" of the window lists them.
fn nav(nodes: &[UiNode]) -> Vec<Nav> {
    fn split(nodes: &[UiNode]) -> Option<&UiNode> {
        nodes.iter().find_map(|n| if n.kind == UiKind::Split { Some(n) } else { split(&n.children) })
    }
    fn items(n: &UiNode, out: &mut Vec<Nav>) {
        if matches!(n.kind, UiKind::Item | UiKind::Button) && !n.text.trim().is_empty() {
            if let Some(a) = n.action {
                let icon =
                    n.icon().and_then(|ch| arcc_core::ui::icon_names().find(|name| arcc_core::ui::icon(name) == Some(ch))).unwrap_or("");
                out.push((n.text.clone(), icon, a));
            }
        }
        for ch in &n.children {
            items(ch, out);
        }
    }
    let mut out = Vec::new();
    if let Some(side) = split(nodes).and_then(|s| s.children.first()) {
        items(side, &mut out);
    }
    out.truncate(30);
    out
}

/// The menus of the window for `nav` (none without a sidebar).
fn menus_text(nav: &[Nav]) -> String {
    if nav.is_empty() {
        return String::new();
    }
    let mut t = String::from("# Vai\n");
    for (label, icon, _) in nav {
        t.push_str(&label.replace(['\n', '\t'], " "));
        t.push_str("\t\t");
        t.push_str(icon);
        t.push('\n');
    }
    t
}

/// The program's view in a window, until it closes.
fn show(mut vm: Vm, title: String, base: String, assets: Vec<(String, Vec<u8>)>) -> i32 {
    let mut error = None;
    let mut nodes = match vm.render_view() {
        Ok(n) => n,
        Err(e) => {
            error = Some(e.to_string());
            Vec::new()
        }
    };
    let window = nodes.iter().find(|n| n.kind == UiKind::Window);
    let size = |a: Attr, d: f32| window.and_then(|w| w.number(a)).unwrap_or(d).clamp(200.0, 4000.0) as i32;
    let (w, h) = (size(Attr::Width, 520.0), size(Attr::Height, 420.0));
    let mut shown_title = UiNode::window_title(&nodes).unwrap_or(&title).to_string();
    let Ok(mut win) = Window::with_flags(&shown_title, w, h, justui::RESIZABLE) else {
        justrt::eprintln!("justscript: impossibile aprire la finestra");
        return 1;
    };
    let symbols = console::symbols();
    let loader: view::Loader = Box::new(move |name: &str| {
        if let Some((_, data)) = assets.iter().find(|(n, _)| n == name || n.rsplit('/').next() == Some(name)) {
            return Some(data.clone());
        }
        // "#mask" asks the view for the shape alone; it is not part of the address.
        let name = name.strip_suffix("#mask").unwrap_or(name);
        if name.starts_with("data:") {
            return view::data_bytes(name);
        }
        if name.starts_with("http://") || name.starts_with("https://") {
            return justrt::net::get(name).ok().filter(|r| r.status < 400).map(|r| r.body);
        }
        justrt::fs::read(&absolute(&base, name)).ok()
    });
    let mut v = view::View::new(Kit::new(win.fonts, symbols), loader);
    v.error = error;
    v.load_images(&nodes);
    let mut dirty = true;
    let mut sidebar = 0;
    let mut menu = nav(&nodes);
    let mut menu_text = menus_text(&menu);
    win.set_menus(&menu_text);
    let mut light = justkit::color::light_chosen();
    arc_vm::theme::set_light(light);
    // What the window showed before the program changed it, and since
    // when: the change crossfades in over FADE_MS.
    let mut fade: Option<(Vec<u32>, u64)> = None;
    // The window's `every` handler, and when it last ran.
    let mut last_tick = justrt::time::uptime_ms();
    let mut tick_end = last_tick;
    loop {
        // The theme switched in Impostazioni: drawn again in the new one.
        justui::ui::refresh_theme();
        if justkit::color::light_chosen() != light {
            light = !light;
            arc_vm::theme::set_light(light);
            dirty = true;
        }
        if dirty {
            v.frame(&mut win.canvas, &nodes);
            if let Some((old, at)) = &fade {
                let t = justrt::time::uptime_ms().saturating_sub(*at);
                if t >= FADE_MS || old.len() != win.canvas.px.len() {
                    fade = None;
                } else {
                    crossfade(&mut win.canvas.px, old, ease(t));
                }
            }
            // A sidebar and the content: the window's two panes, as the
            // system's apps have them.
            if v.sidebar != sidebar {
                sidebar = v.sidebar;
                win.set_sidebar(sidebar);
            }
            win.present();
            dirty = false;
        }
        let every = ticker(&nodes);
        let now = justrt::time::uptime_ms();
        let mut waiting = None;
        if let Some((ms, action)) = every {
            let due = now.saturating_sub(last_tick) >= ms;
            // A handler that takes longer than its interval is always due:
            // what the person does goes first, for a while.
            if due && now.saturating_sub(tick_end) < TICK_PATIENCE_MS {
                waiting = win.event(0);
            }
            if due && waiting.is_none() {
                // Not left halfway through a fade while the handler works.
                if fade.take().is_some() {
                    v.frame(&mut win.canvas, &nodes);
                    win.present();
                }
                last_tick = now;
                match vm.dispatch(arc_vm::ui::UiEvent::Click(action)) {
                    Ok(()) => v.error = None,
                    Err(e) => v.error = Some(e.to_string()),
                }
                if let Some(code) = vm.exit_code() {
                    return code;
                }
                match vm.render_view() {
                    Ok(n) => {
                        nodes = n;
                        v.load_images(&nodes);
                    }
                    Err(e) => v.error = Some(e.to_string()),
                }
                tick_end = justrt::time::uptime_ms();
                dirty = true;
                continue;
            }
        } else {
            last_tick = now;
        }
        let wait = if fade.is_some() {
            16
        } else if v.animating {
            40
        } else if v.editing() {
            530
        } else {
            3_600_000
        };
        let wait = match every {
            Some((ms, _)) => wait.min((last_tick + ms).saturating_sub(now).max(1)),
            None => wait,
        };
        // A picture of the web waits for the window to be quiet.
        let picture = v.next_picture();
        let wait = if picture.is_some() { 0 } else { wait };
        let Some(ev) = waiting.or_else(|| win.event(wait.min(2_000))) else {
            if let Some(name) = picture {
                v.load_picture(name);
                dirty = true;
                continue;
            }
            if fade.is_some() || v.animating || v.blink() {
                dirty = true;
            }
            continue;
        };
        dirty |= picture.is_some();
        if let justui::Event::Resize { .. } = ev {
            v.set_kit(Kit::new(win.fonts, symbols));
        }
        let out = match ev {
            // An item of the menu "Vai": as a click on it.
            justui::Event::Command { menu: 0, item } => {
                view::Outcome { redraw: true, event: menu.get(item).map(|(_, _, a)| arc_vm::ui::UiEvent::Click(*a)), close: false }
            }
            ev => v.handle(ev),
        };
        if out.close {
            return 0;
        }
        if let Some(e) = out.event {
            fade = Some((win.canvas.px.clone(), justrt::time::uptime_ms()));
            match vm.dispatch(e) {
                Ok(()) => v.error = None,
                Err(e) => v.error = Some(e.to_string()),
            }
            if let Some(code) = vm.exit_code() {
                return code;
            }
            match vm.render_view() {
                Ok(n) => {
                    nodes = n;
                    v.load_images(&nodes);
                }
                Err(e) => v.error = Some(e.to_string()),
            }
            menu = nav(&nodes);
            let t = menus_text(&menu);
            if t != menu_text {
                win.set_menus(&t);
                menu_text = t;
            }
            let t = UiNode::window_title(&nodes).unwrap_or(&title).to_string();
            if t != shown_title {
                win.set_title(&t);
                shown_title = t;
            }
            dirty = true;
        }
        dirty |= out.redraw;
    }
}

/// How long after an `every` handler the events in the queue go before the
/// next one.
const TICK_PATIENCE_MS: u64 = 400;

/// How long a change of the view takes to fade in.
const FADE_MS: u64 = 180;

/// How far into the fade (0..=255 of the new frame), easing out.
fn ease(t: u64) -> u32 {
    let x = 255 - (t.min(FADE_MS) * 255 / FADE_MS) as u32;
    255 - x * x / 255
}

/// The old frame over the new one at 255 - `a`, channel by channel (alpha
/// too: the window is glass); pixels that did not change stay as they are.
fn crossfade(px: &mut [u32], old: &[u32], a: u32) {
    for (p, &o) in px.iter_mut().zip(old) {
        if *p == o {
            continue;
        }
        let mut out = 0;
        for sh in [0, 8, 16, 24] {
            let n = (*p >> sh) & 0xFF;
            let b = (o >> sh) & 0xFF;
            out |= ((b * (255 - a) + n * a) / 255) << sh;
        }
        *p = out;
    }
}

/// The window's `every: ms` and its handler, when it has both.
fn ticker(nodes: &[UiNode]) -> Option<(u64, arc_vm::ui::ActionId)> {
    let w = nodes.iter().find(|n| n.kind == UiKind::Window)?;
    let ms = w.number(Attr::Every)?;
    (ms >= 1.0).then_some((ms.max(16.0) as u64, w.action?))
}

/// The program's `print` and `input`.
struct Output(Rc<RefCell<Console>>, Option<justjs::Sandbox>);

impl Host for Output {
    fn print(&mut self, text: &str) {
        self.0.borrow_mut().print(text);
    }

    fn js_eval(&mut self, source: &str) -> Option<Result<String, String>> {
        if self.1.is_none() {
            match justjs::Sandbox::new() {
                Ok(sandbox) => self.1 = Some(sandbox),
                Err(e) => return Some(Err(e)),
            }
        }
        self.1.as_mut().map(|sandbox| sandbox.eval(source))
    }

    fn js_reset(&mut self) {
        self.1 = None;
    }

    fn read_line(&mut self, prompt: Option<&str>) -> Option<String> {
        self.0.borrow_mut().read_line(prompt)
    }
}

/// The folder of a path.
fn parent(path: &str) -> String {
    match path.rfind('/') {
        Some(i) if path[..i].ends_with(':') => path[..=i].to_string(),
        Some(i) => path[..i].to_string(),
        None => String::new(),
    }
}

/// A value of `key` in the `[package]` table of an `Arc.toml`.
fn toml_value(text: &str, key: &str) -> Option<String> {
    let mut in_package = true;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        if k.trim() != key {
            continue;
        }
        let v = v.trim();
        let v = v.split_once(" #").map_or(v, |(a, _)| a).trim();
        return Some(v.trim_matches('"').to_string());
    }
    None
}

fn load(path: &str) -> Result<Loaded, String> {
    // A project folder.
    if justrt::fs::list_dir(path).is_ok() {
        let toml = justrt::fs::read_to_string(&alloc::format!("{path}/Arc.toml")).unwrap_or_default();
        let name = toml_value(&toml, "name").unwrap_or_else(|| path.rsplit('/').next().unwrap_or("app").to_string());
        let title = toml_value(&toml, "title").unwrap_or_else(|| name.clone());
        let app_id = toml_value(&toml, "app_id").unwrap_or_else(|| arcc_core::package::app_id(&name));
        let main = ["src/main.as", "main.as", "src/main.arcs"]
            .iter()
            .map(|m| alloc::format!("{path}/{m}"))
            .find(|p| justrt::fs::File::open(p).is_ok())
            .ok_or_else(|| alloc::format!("{path}: nessun src/main.as nel progetto"))?;
        let mut l = compile(&main)?;
        (l.title, l.app_id, l.base) = (title, app_id, path.to_string());
        return Ok(l);
    }
    let data = justrt::fs::read(path).map_err(|e| alloc::format!("{path}: {e:?}"))?;
    // A project the Negozio installed: a zip of its folder (`.asp`).
    if data.starts_with(b"PK\x03\x04") {
        return load_zipped(path, &data);
    }
    if data.starts_with(&arcc_core::package::MAGIC) {
        let pkg = ArcPackage::from_bytes(&data).map_err(|e| alloc::format!("{path}: pacchetto non valido ({e:?})"))?;
        let name = pkg.manifest.get("name").unwrap_or("justScript").to_string();
        let title = pkg.manifest.get("title").unwrap_or(&name).to_string();
        let app_id = pkg.manifest.get("app_id").map_or_else(|| arcc_core::package::app_id(&name), str::to_string);
        let assets = pkg.assets.into_iter().map(|a| (a.name, a.data)).collect();
        return Ok(Loaded { program: pkg.program, title, app_id, base: parent(path), assets });
    }
    compile(path)
}

/// Compiles a project packed in a zip (how the Negozio keeps a justScript
/// app it downloaded, `<id>.asp`): its `Arc.toml` names it, `src/main.as`
/// and the modules beside it are the program, the rest are its files
/// (pictures in `assets/`).
fn load_zipped(path: &str, data: &[u8]) -> Result<Loaded, String> {
    let files: Vec<(String, Vec<u8>)> = justzip::unzip(data)
        .ok_or_else(|| alloc::format!("{path}: il progetto è danneggiato"))?
        .into_iter()
        .filter(|e| !e.dir && e.link.is_none())
        .map(|e| (e.name.trim_start_matches("./").to_string(), e.data))
        .collect();
    let text = |name: &str| files.iter().find(|(n, _)| n == name).map(|(_, d)| String::from_utf8_lossy(d).into_owned());
    let toml = text("Arc.toml").unwrap_or_default();
    let stem = path.rsplit('/').next().unwrap_or(path).split('.').next().unwrap_or("app").to_string();
    let name = toml_value(&toml, "name").unwrap_or(stem);
    let title = toml_value(&toml, "title").unwrap_or_else(|| name.clone());
    let app_id = toml_value(&toml, "app_id").unwrap_or_else(|| arcc_core::package::app_id(&name));
    let main = ["src/main.as", "main.as", "src/main.arcs"].into_iter().find(|m| text(m).is_some()).ok_or_else(|| alloc::format!("{path}: nessun src/main.as nel progetto"))?;
    let src = text(main).unwrap_or_default();
    let dir = main.rsplit_once('/').map_or("", |(d, _)| d);
    let file = main.rsplit('/').next().unwrap_or(main).to_string();
    let mut load_module = |module: &str| -> Result<(String, String), String> {
        for ext in ["as", "arcs"] {
            let n = if dir.is_empty() { alloc::format!("{module}.{ext}") } else { alloc::format!("{dir}/{module}.{ext}") };
            if let Some(t) = text(&n) {
                return Ok((alloc::format!("{module}.{ext}"), t));
            }
        }
        Err(alloc::format!("modulo `{module}` non trovato nel progetto"))
    };
    let out = arcc_core::compile_with_modules(&file, &src, CompileOptions::DEBUG, &mut load_module).map_err(|f| f.render())?;
    let assets = files.iter().filter(|(n, _)| !n.ends_with(".as") && n != "Arc.toml").map(|(n, d)| (n.strip_prefix("assets/").unwrap_or(n).to_string(), d.clone())).collect();
    Ok(Loaded { program: out.program, title, app_id, base: parent(path), assets })
}

/// Compiles a source file and the modules it imports from its folder.
fn compile(path: &str) -> Result<Loaded, String> {
    let src = justrt::fs::read_to_string(path).map_err(|e| alloc::format!("{path}: {e:?}"))?;
    let base = parent(path);
    let file = path.rsplit('/').next().unwrap_or(path).to_string();
    let mut load_module = |name: &str| -> Result<(String, String), String> {
        for ext in ["as", "arcs"] {
            let p = alloc::format!("{base}/{name}.{ext}");
            if let Ok(text) = justrt::fs::read_to_string(&p) {
                return Ok((alloc::format!("{name}.{ext}"), text));
            }
        }
        Err(alloc::format!("modulo `{name}` non trovato accanto a {file}"))
    };
    let out = arcc_core::compile_with_modules(&file, &src, CompileOptions::DEBUG, &mut load_module).map_err(|f| f.render())?;
    let title = file.split('.').next().unwrap_or(&file).to_string();
    let app_id = arcc_core::package::app_id(&title);
    Ok(Loaded { program: out.program, title, app_id, base, assets: Vec::new() })
}
