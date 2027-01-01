//! Info sistema: what this computer is and what justOS does with it.
//!
//! On the left the parts: Panoramica (justOS, the device's name, the
//! processor, the memory, the screen, the graphics, the sound, the power,
//! the secure start), Memoria (in use, the disks' cache, free), Archiviazione
//! (the volumes), Dispositivi (each with its driver, or without one: a
//! click shows its numbers) and Aggiornamenti (the version, the search for
//! a new one, the other slot to go back to).
//!
//! Keys: Ctrl+1..5 the parts, Su and Giù a device, Ctrl+C copies what this
//! computer is (to paste in a message asking for help).

use crate::dev::input::{Key, KeyEvent};
use crate::gui::gfx::{Canvas, Rect};
use crate::gui::res;
use crate::gui::text::{self, Font};
use crate::gui::ui;
use crate::gui::wm::{self, Action, App};
use crate::time;
use crate::util::Size;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, Ordering};

/// The page of updates was asked for from elsewhere.
static UPDATES_ASKED: AtomicBool = AtomicBool::new(false);

/// Info sistema opens (or turns) at its page of updates.
pub fn request_updates() {
    UPDATES_ASKED.store(true, Ordering::Relaxed);
}

const SIDEBAR: i32 = 230;
const HEADER: i32 = 70;
const PART_STEP: i32 = 43;
const ROW: i32 = 54;
const DETAIL_H: i32 = 96;

const PARTS: [(&str, &str, u32); 5] = [
    ("Panoramica", "info", 0xFF60_A5FA),
    ("Memoria", "memory-stick", 0xFFA7_8BFA),
    ("Archiviazione", "hard-drive", 0xFF94_A3B8),
    ("Dispositivi", "cpu", 0xFF4A_DE80),
    ("Aggiornamenti", "refresh-cw", 0xFFFB_923C),
];

/// The memory's colours: in use, the disks' cache.
const USED: u32 = 0xFFA7_8BFA;
const CACHE: u32 = 0xFF60_A5FA;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hot {
    Part(usize),
    Copy,
    Filter(usize),
    Device(usize),
    Update,
    Second,
}

pub struct About {
    part: usize,
    hot: Option<Hot>,
    /// Dispositivi: all, or only those without a driver; the one chosen.
    only_missing: bool,
    sel: Option<usize>,
    scroll: i32,
    note: Option<u64>,
    last: Rect,
}

/// What the second button next to the update button does.
enum Second {
    /// Keep this version (an update or a change of slot waits).
    Cancel,
    /// Start the version in the other slot (it worked).
    Switch(String),
}

fn second_action() -> Option<Second> {
    use crate::update::State;
    match crate::update::state() {
        State::Staged(_) => Some(Second::Cancel),
        State::Checking | State::Downloading { .. } | State::Installing { .. } => None,
        // On trial, a version that does not work goes back by itself.
        _ if crate::sysupdate::on_trial() => None,
        _ => crate::sysupdate::slots().previous.filter(|p| p != crate::VERSION).map(Second::Switch),
    }
}

fn percent(done: u64, total: u64) -> u64 {
    (done * 100 / total.max(1)).min(100)
}

/// An icon for a kind of device.
fn device_icon(d: &crate::dev::Device) -> &'static str {
    let i = &d.info;
    match (i.bus, i.class) {
        (justdk::BUS_USB, 0x08) | (justdk::BUS_SD, _) => "usb",
        (justdk::BUS_USB, 0x03) => "keyboard",
        (_, 0x01) => "hard-drive",
        (_, 0x02) => "wifi",
        (_, 0x03) => "monitor",
        (_, 0x04) => "volume-2",
        (_, 0x0C) => "usb",
        _ => "cpu",
    }
}

fn bus_name(bus: u32) -> &'static str {
    match bus {
        justdk::BUS_PCI => "PCI",
        justdk::BUS_USB => "USB",
        justdk::BUS_SD => "SD",
        _ => "Sistema",
    }
}

fn devices(only_missing: bool) -> Vec<crate::dev::Device> {
    crate::dev::list().into_iter().filter(|d| !d.gone && d.needs_driver()).filter(|d| !only_missing || !has_driver(d)).collect()
}

fn has_driver(d: &crate::dev::Device) -> bool {
    d.driver.is_some() || d.builtin.is_some() || d.has_driver()
}

fn cpu() -> String {
    let mut brand = [0u8; 48];
    let name = crate::arch::cpu::brand(&mut brand).trim().to_string();
    match crate::arch::smp::count() {
        1 => name,
        n => format!("{name} · {n} core"),
    }
}

/// Panoramica's rows: name and value.
fn overview() -> Vec<(&'static str, String)> {
    let (used, cached, total) = crate::mem::usage();
    let free = total.saturating_sub(used + cached);
    let (sw, sh) = crate::dev::display::monitor_size().unwrap_or((0, 0));
    let screens = crate::dev::display::shown_outputs().len();
    let mut rows = alloc::vec![
        ("Processore", cpu()),
        ("Memoria", format!("{} ({} libera)", Size(total), Size(free + cached))),
        ("Schermo", if screens > 1 { format!("{sw} × {sh} · {screens} monitor") } else { format!("{sw} × {sh}") }),
        ("Grafica", crate::dev::display::controller().unwrap_or_else(|| String::from("Framebuffer del firmware"))),
        ("Audio", crate::dev::audio::current_name().unwrap_or_else(|| String::from("Nessuno"))),
    ];
    // Laptops: the battery and the temperature, from ACPI.
    let mut power = Vec::new();
    if let Some((pct, plugged)) = crate::acpi::power::battery() {
        power.push(format!("Batteria {pct}%{}", if plugged { ", collegata" } else { "" }));
    }
    if let Some(t) = crate::acpi::power::hottest() {
        power.push(format!("{},{} °C", t / 10, t % 10));
    }
    if !power.is_empty() {
        rows.push(("Energia", power.join(" · ")));
    }
    if let Some(on) = crate::efi::secure_boot() {
        rows.push(("Avvio sicuro", String::from(if on { "Attivo (UEFI Secure Boot)" } else { "Spento" })));
    }
    let up = time::uptime_ms() / 1000;
    rows.push(("Acceso da", format!("{} h {} min {} s", up / 3600, up / 60 % 60, up % 60)));
    rows
}

/// What this computer is, as text.
fn report() -> String {
    let mut out = format!("justOS {}\nDispositivo: {}\n", crate::VERSION, crate::host::name());
    for (k, v) in overview() {
        out.push_str(&format!("{k}: {v}\n"));
    }
    out.push_str("\nDischi:\n");
    for v in crate::fs::volumes() {
        let (total, free) = v.space();
        out.push_str(&format!("  {}: {} liberi su {} ({})\n", v.name, Size(free), Size(total), v.source));
    }
    out.push_str("\nDispositivi:\n");
    for d in devices(false) {
        let drv = d
            .driver
            .clone()
            .or(d.builtin.map(String::from))
            .unwrap_or_else(|| String::from(if d.has_driver() { "gestito" } else { "senza driver" }));
        out.push_str(&format!("  {} [{:04x}:{:04x}] {} · {}\n", d.description(), d.info.vendor, d.info.device, d.location(), drv));
    }
    out
}

impl About {
    pub fn new() -> About {
        let part = if UPDATES_ASKED.swap(false, Ordering::Relaxed) { 4 } else { 0 };
        About { part, hot: None, only_missing: false, sel: None, scroll: 0, note: None, last: Rect::new(0, 0, 0, 0) }
    }

    fn main(area: Rect) -> Rect {
        Rect::new(area.x + SIDEBAR + wm::GAP, area.y, area.w - SIDEBAR - wm::GAP, area.h)
    }

    fn part_rect(area: Rect, i: usize) -> Rect {
        Rect::new(area.x + 12, area.y + 14 + i as i32 * PART_STEP, SIDEBAR - 24, 40)
    }

    fn copy_rect(area: Rect) -> Rect {
        Rect::new(area.x + 16, area.bottom() - 16 - 36, SIDEBAR - 32, 36)
    }

    fn filter_rect(area: Rect) -> Rect {
        let m = Self::main(area);
        Rect::new(m.right() - 16 - 260, m.y + 20, 260, 34)
    }

    fn list_rect(&self, area: Rect) -> Rect {
        let m = Self::main(area);
        let bottom = if self.sel.is_some() { m.bottom() - 12 - DETAIL_H - 10 } else { m.bottom() - 12 };
        Rect::new(m.x + 12, m.y + HEADER, m.w - 24, bottom - m.y - HEADER)
    }

    fn row_rect(&self, area: Rect, i: usize) -> Rect {
        let l = self.list_rect(area);
        Rect::new(l.x, l.y + i as i32 * ROW - self.scroll, l.w, ROW - 4)
    }

    fn detail_rect(area: Rect) -> Rect {
        let m = Self::main(area);
        Rect::new(m.x + 12, m.bottom() - 12 - DETAIL_H, m.w - 24, DETAIL_H)
    }

    fn update_rect(area: Rect) -> Rect {
        let m = Self::main(area);
        Rect::new(m.x + 22, m.y + HEADER + 150, 200, 38)
    }

    fn second_rect(area: Rect) -> Rect {
        let b = Self::update_rect(area);
        Rect::new(b.right() + 10, b.y, 180, b.h)
    }

    fn hot_at(&self, area: Rect, ax: i32, ay: i32) -> Option<Hot> {
        if let Some(i) = (0..PARTS.len()).find(|&i| Self::part_rect(area, i).contains(ax, ay)) {
            return Some(Hot::Part(i));
        }
        if Self::copy_rect(area).contains(ax, ay) {
            return Some(Hot::Copy);
        }
        match self.part {
            3 => {
                let f = Self::filter_rect(area);
                if f.contains(ax, ay) {
                    return ui::segments(f, 2).iter().position(|r| r.contains(ax, ay)).map(Hot::Filter);
                }
                let l = self.list_rect(area);
                if l.contains(ax, ay) {
                    let k = ((ay - l.y + self.scroll) / ROW) as usize;
                    return (k < devices(self.only_missing).len()).then_some(Hot::Device(k));
                }
                None
            }
            4 => {
                if Self::update_rect(area).contains(ax, ay) {
                    Some(Hot::Update)
                } else if second_action().is_some() && Self::second_rect(area).contains(ax, ay) {
                    Some(Hot::Second)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn header(c: &mut Canvas, m: Rect, title: &str, sub: &str) {
        let k = ui::kit();
        k.text_fit(c, Font::Strong22, m.x + 22, m.y + 30, m.w - 300, title, ui::text());
        k.text_fit(c, Font::Small, m.x + 22, m.y + 52, m.w - 300, sub, ui::text_dim());
    }

    fn reveal(&mut self) {
        let Some(k) = self.sel else { return };
        let h = self.list_rect(self.last).h;
        let top = k as i32 * ROW;
        if top < self.scroll {
            self.scroll = top;
        } else if top + ROW > self.scroll + h {
            self.scroll = top + ROW - h;
        }
    }

    fn show(&mut self, i: usize) {
        self.part = i;
        self.sel = None;
        self.scroll = 0;
    }

    fn copy(&mut self) {
        ui::copy(&report());
        self.note = Some(time::uptime_ms());
    }

    // ---- Drawing ------------------------------------------------------

    fn draw_sidebar(&self, c: &mut Canvas, area: Rect) {
        let k = ui::kit();
        for (i, (name, icon, col)) in PARTS.iter().enumerate() {
            let r = Self::part_rect(area, i);
            let on = self.part == i;
            let radii = justkit::group_corners(i, PARTS.len(), Some(self.part), 20, 6, false);
            k.segment(c, r, radii, "", None, on, self.hot == Some(Hot::Part(i)), false, false);
            ui::nav_badge(c, r, icon, *col);
            k.text_mid(
                c,
                if on { Font::Strong } else { Font::Body },
                r.x + ui::NAV_TEXT,
                r.y + r.h / 2,
                name,
                if on { ui::text() } else { ui::text_dim() },
            );
            if i == 3 {
                let missing = devices(true).len();
                if missing > 0 {
                    text::draw_right(c, Font::Small, r.right() - 14, r.y + r.h / 2 - 8, &format!("{missing}"), ui::ORANGE);
                }
            }
            if i == 4 && matches!(crate::update::state(), crate::update::State::Available(_) | crate::update::State::Staged(_)) {
                c.fill_circle(r.right() - 18, r.y + r.h / 2, 4, ui::ORANGE);
            }
        }
        let copied = self.note.is_some_and(|t| time::uptime_ms() - t < 1800);
        ui::button(c, Self::copy_rect(area), if copied { "Copiate" } else { "Copia le informazioni" }, false, self.hot == Some(Hot::Copy));
    }

    fn draw_overview(&self, c: &mut Canvas, area: Rect) {
        let k = ui::kit();
        let m = Self::main(area);
        // This version's icon and the name.
        res::draw_icon(c, "update", 128, m.x + 28, m.y + 32);
        let x = m.x + 172;
        text::draw(c, Font::Title, x, m.y + 52, "justOS", ui::text());
        k.text_mid(c, Font::Body, x, m.y + 104, &format!("Versione {}", crate::VERSION), ui::text_dim());
        k.text_fit(c, Font::Small, x, m.y + 126, m.right() - x - 20, &format!("Dispositivo: {}", crate::host::name()), ui::text_faint());
        // What it is made of.
        let card = Rect::new(m.x + 16, m.y + 168, m.w - 32, m.bottom() - 52 - (m.y + 168));
        ui::well_pane(c, card, 18);
        let rows = overview();
        let step = (card.h - 16) / rows.len().max(1) as i32;
        let step = step.min(38);
        let mut y = card.y + 8 + step / 2;
        for (i, (name, value)) in rows.iter().enumerate() {
            k.text_mid(c, Font::Strong, card.x + 18, y, name, ui::text());
            k.text_fit(c, Font::Body, card.x + 150, y, card.w - 168, value, ui::text_dim());
            if i + 1 < rows.len() {
                c.fill(Rect::new(card.x + 18, y + step / 2, card.w - 36, 1), ui::line());
            }
            y += step;
        }
        text::draw_centered(
            c,
            Font::Small,
            m.x + m.w / 2,
            m.bottom() - 34,
            "Scritto da zero, in Rust · © just",
            ui::text_faint(),
        );
    }

    fn draw_memory(&self, c: &mut Canvas, area: Rect) {
        let k = ui::kit();
        let m = Self::main(area);
        let (used, cached, total) = crate::mem::usage();
        let free = total.saturating_sub(used + cached);
        Self::header(c, m, "Memoria", &format!("{} in tutto", Size(total)));
        let bar = Rect::new(m.x + 22, m.y + HEADER + 20, m.w - 44, 26);
        c.fill_round(bar, 13, ui::cell());
        let wu = (bar.w as u64 * used / total.max(1)) as i32;
        let wc = (bar.w as u64 * cached / total.max(1)) as i32;
        let saved = c.clip();
        c.set_clip(saved.intersect(&bar));
        c.fill_round(Rect::new(bar.x, bar.y, (wu + wc).max(26), bar.h), 13, CACHE);
        c.fill_round(Rect::new(bar.x, bar.y, wu.max(26), bar.h), 13, USED);
        c.set_clip(saved);
        let items = [
            ("In uso", used, USED, "Quello che il sistema e le app tengono."),
            ("Cache dei dischi", cached, CACHE, "File letti di recente: si libera da sola quando serve."),
            ("Libera", free, ui::cell(), "Pronta per le app."),
        ];
        let mut y = bar.bottom() + 30;
        for (name, v, col, what) in items {
            c.fill_circle(m.x + 30, y + 10, 7, col);
            k.text_mid(c, Font::Strong, m.x + 46, y + 10, name, ui::text());
            text::draw_right(c, Font::Strong, m.right() - 22, y + 1, &format!("{}", Size(v)), ui::text());
            k.text_fit(c, Font::Small, m.x + 46, y + 32, m.w - 90, what, ui::text_faint());
            let pct = v * 100 / total.max(1);
            text::draw_right(c, Font::Small, m.right() - 22, y + 24, &format!("{pct}%"), ui::text_dim());
            y += 64;
        }
    }

    fn draw_storage(&self, c: &mut Canvas, area: Rect) {
        let k = ui::kit();
        let m = Self::main(area);
        let vols = crate::fs::volumes();
        let (all, free) = vols.iter().fold((0u64, 0u64), |(a, f), v| {
            let (t, fr) = v.space();
            (a + t, f + fr)
        });
        Self::header(c, m, "Archiviazione", &format!("{} volumi · {} liberi su {}", vols.len(), Size(free), Size(all)));
        let mut y = m.y + HEADER;
        for v in vols {
            if y + 86 > m.bottom() {
                break;
            }
            let (total, free) = v.space();
            let r = Rect::new(m.x + 16, y, m.w - 32, 82);
            ui::well_pane(c, r, 16);
            let icon = if v.source == "memory" { "memory-stick" } else { "hard-drive" };
            c.fill_circle(r.x + 34, r.y + 34, 18, ui::cell());
            k.icon_mid(c, icon, 18, r.x + 34, r.y + 34, ui::text());
            let name = if v.label.is_empty() { format!("{}:", v.name) } else { format!("{} ({}:)", v.label, v.name) };
            k.text_fit(c, Font::Strong, r.x + 66, r.y + 22, r.w - 300, &name, ui::text());
            let ro = if v.read_only() { " · sola lettura" } else { "" };
            text::draw_right(
                c,
                Font::Small,
                r.right() - 16,
                r.y + 14,
                &format!("{} liberi su {}{ro}", Size(free), Size(total)),
                ui::text_dim(),
            );
            let bar = Rect::new(r.x + 66, r.y + 42, r.w - 82, 10);
            let used = total.saturating_sub(free);
            ui::cell_bar(c, bar, (used * 1000 / total.max(1)) as u32, true);
            let what = if v.source == "memory" { String::from("In memoria: si svuota allo spegnimento") } else { v.source.clone() };
            k.text_fit(c, Font::Small, r.x + 66, r.y + 66, r.w - 82, &what, ui::text_faint());
            y += 92;
        }
    }

    fn draw_devices(&self, c: &mut Canvas, area: Rect) {
        let k = ui::kit();
        let m = Self::main(area);
        let all = devices(false);
        let missing = all.iter().filter(|d| !has_driver(d)).count();
        let sub = match missing {
            0 => format!("{} dispositivi, tutti con un driver", all.len()),
            1 => format!("{} dispositivi, 1 senza driver", all.len()),
            n => format!("{} dispositivi, {n} senza driver", all.len()),
        };
        Self::header(c, m, "Dispositivi", &sub);
        let hover = match self.hot {
            Some(Hot::Filter(i)) => Some(i),
            _ => None,
        };
        ui::segmented_hover(c, Self::filter_rect(area), &["Tutti", "Senza driver"], self.only_missing as usize, hover);
        let devs = devices(self.only_missing);
        let l = self.list_rect(area);
        if devs.is_empty() {
            k.empty(
                c,
                Rect::new(l.x + 30, l.y + 30, l.w - 60, 150),
                ui::symbol("circle-check"),
                "Tutti hanno un driver",
                Some("Ogni dispositivo di questo computer funziona con justOS."),
            );
            return;
        }
        let saved = c.clip();
        c.set_clip(saved.intersect(&l));
        for (i, d) in devs.iter().enumerate() {
            let r = self.row_rect(area, i);
            if r.bottom() < l.y || r.y > l.bottom() {
                continue;
            }
            if self.sel == Some(i) {
                c.fill_round(r, 14, ui::sel());
            } else if self.hot == Some(Hot::Device(i)) {
                c.fill_round(r, 14, ui::hover());
            }
            let cy = r.y + r.h / 2;
            c.fill_circle(r.x + 26, cy, 16, ui::cell());
            k.icon_mid(c, device_icon(d), 16, r.x + 26, cy, ui::text());
            k.text_fit(c, Font::Strong, r.x + 52, cy - 9, r.w - 240, &d.description(), ui::text());
            k.text_fit(c, Font::Small, r.x + 52, cy + 11, r.w - 240, &d.location(), ui::text_faint());
            let (label, color) = match (&d.driver, d.builtin, d.has_driver()) {
                (Some(drv), _, _) => (drv.clone(), ui::GREEN),
                (None, Some(b), _) => (String::from(b), ui::GREEN),
                (_, _, true) => (String::from("gestito"), ui::GREEN),
                _ => (String::from("senza driver"), ui::ORANGE),
            };
            c.fill_circle(r.right() - 160, cy, 4, color);
            k.text_fit(c, Font::Small, r.right() - 150, cy, 140, &label, ui::text_dim());
        }
        c.set_clip(saved);
        // The chosen one's numbers.
        if let Some(d) = self.sel.and_then(|i| devs.get(i)) {
            let r = Self::detail_rect(area);
            ui::well_pane(c, r, 16);
            let i = &d.info;
            let cols = [
                ("Bus", String::from(bus_name(i.bus))),
                ("ID", format!("{:04x}:{:04x}", i.vendor, i.device)),
                ("Classe", format!("{:02x}.{:02x}.{:02x}", i.class, i.subclass, i.prog_if)),
                ("Revisione", format!("{:02x}", i.revision)),
            ];
            let w = (r.w - 36) / cols.len() as i32;
            for (n, (name, v)) in cols.iter().enumerate() {
                let x = r.x + 18 + n as i32 * w;
                k.caps(c, Font::Caps, x, r.y + 20, name, 2, ui::text_faint());
                k.text_fit(c, Font::Body, x, r.y + 42, w - 10, v, ui::text());
            }
            let why = match (&d.problem, has_driver(d)) {
                (Some(p), false) => format!("Nessun driver: {p}"),
                (None, false) => String::from("Nessun driver per questo dispositivo."),
                _ => format!(
                    "Driver: {}",
                    d.driver.clone().or(d.builtin.map(String::from)).unwrap_or_else(|| String::from("gestito dal sistema"))
                ),
            };
            k.text_fit(c, Font::Small, r.x + 18, r.bottom() - 18, r.w - 36, &why, if has_driver(d) { ui::text_dim() } else { ui::ORANGE });
        }
    }

    fn draw_updates(&self, c: &mut Canvas, area: Rect) {
        use crate::update::State;
        let k = ui::kit();
        let m = Self::main(area);
        Self::header(c, m, "Aggiornamenti", &format!("justOS {}", crate::VERSION));
        let state = crate::update::state();
        let card = Rect::new(m.x + 16, m.y + HEADER, m.w - 32, 128);
        ui::well_pane(c, card, 18);
        let (title, line, color) = match &state {
            State::NotChecked => ("Non ancora controllato", String::from("Cerca se c'è una versione nuova di justOS."), ui::text_dim()),
            State::Checking => ("Controllo…", String::from("Chiedo a GitHub l'ultima versione."), ui::text_dim()),
            State::UpToDate => ("justOS è aggiornato", format!("La {} è l'ultima versione.", crate::VERSION), ui::GREEN),
            State::Available(v) => ("C'è una versione nuova", format!("justOS {v} è pronto da installare."), ui::ORANGE),
            State::Released(v) => ("C'è una versione nuova", format!("justOS {v} si installa da qui, dalle release su GitHub."), ui::ORANGE),
            State::Downloading { version, done, total } => {
                ("Scarico", format!("justOS {version}: {} di {} ({}%)", Size(*done), Size(*total), percent(*done, *total)), ui::text_dim())
            }
            State::Installing { version, done, total } => {
                ("Installo", format!("Scrivo justOS {version} accanto a questo sistema… {}%", percent(*done, *total)), ui::text_dim())
            }
            State::Staged(v) => ("Pronto al riavvio", format!("justOS {v} parte al prossimo riavvio."), ui::GREEN),
            State::Failed(e) => ("Non riuscito", e.clone(), ui::ORANGE),
        };
        let cy = card.y + 40;
        c.fill_circle(card.x + 38, cy + 4, 20, PARTS[4].2);
        k.icon_mid(c, "refresh-cw", 18, card.x + 38, cy + 4, ui::WHITE);
        k.text_mid(c, Font::Strong18, card.x + 72, cy - 6, title, ui::text());
        k.text_fit(c, Font::Small, card.x + 72, cy + 16, card.w - 90, &line, color);
        if let State::Downloading { done, total, .. } | State::Installing { done, total, .. } = &state {
            ui::cell_bar(c, Rect::new(card.x + 72, card.y + 86, card.w - 100, 8), (percent(*done, *total) * 10) as u32, true);
        }
        let b = Self::update_rect(area);
        let label = match &state {
            State::Checking => String::from("Controllo…"),
            State::Available(v) | State::Released(v) => format!("Installa {v}"),
            State::Downloading { done, total, .. } => format!("Scarico… {}%", percent(*done, *total)),
            State::Installing { done, total, .. } => format!("Installo… {}%", percent(*done, *total)),
            State::Staged(_) => String::from("Riavvia ora"),
            _ => String::from("Cerca aggiornamenti"),
        };
        ui::button(c, b, &label, matches!(state, State::Available(_) | State::Released(_) | State::Staged(_)), self.hot == Some(Hot::Update));
        match second_action() {
            Some(Second::Cancel) => ui::button(c, Self::second_rect(area), "Annulla", false, self.hot == Some(Hot::Second)),
            Some(Second::Switch(v)) => {
                let verb = if crate::update::newer(&v, crate::VERSION) { "Passa a" } else { "Torna a" };
                ui::button(c, Self::second_rect(area), &format!("{verb} {v}"), false, self.hot == Some(Hot::Second));
            }
            None => {}
        }
        // The two slots.
        let slots = crate::sysupdate::slots();
        let mut y = b.bottom() + 36;
        k.caps(c, Font::Caps, m.x + 24, y, "Le due copie di justOS", 2, ui::text_faint());
        y += 22;
        let trial = crate::sysupdate::on_trial();
        let rows = [
            ("In uso", format!("justOS {}{}", crate::VERSION, if trial { " (in prova: se non parte, si torna indietro)" } else { "" })),
            ("L'altra", slots.previous.as_ref().map_or(String::from("vuota"), |p| format!("justOS {p}, funzionante"))),
            ("Al riavvio", slots.next.as_ref().map_or(format!("justOS {}", crate::VERSION), |n| format!("justOS {n}"))),
        ];
        for (name, v) in rows {
            k.text_mid(c, Font::Strong, m.x + 24, y + 10, name, ui::text());
            k.text_fit(c, Font::Body, m.x + 140, y + 10, m.w - 160, &v, ui::text_dim());
            y += 32;
        }
        k.text_fit(
            c,
            Font::Small,
            m.x + 24,
            m.bottom() - 26,
            m.w - 48,
            "Un aggiornamento si scrive nell'altra copia: quella in uso resta com'è.",
            ui::text_faint(),
        );
    }
}

impl App for About {
    fn menus(&self) -> alloc::vec::Vec<crate::gui::wm::Menu> {
        use crate::dev::input::Key as K;
        use crate::gui::wm as m;
        alloc::vec![
            m::Menu::new("Modifica", alloc::vec![m::item("Copia le informazioni", "copy", m::ctrl(K::Char('c')))]),
            m::Menu::new(
                "Vista",
                alloc::vec![
                    m::item("Panoramica", "info", m::ctrl(K::Char('1'))),
                    m::item("Memoria", "memory-stick", m::ctrl(K::Char('2'))),
                    m::item("Archiviazione", "hard-drive", m::ctrl(K::Char('3'))),
                    m::item("Dispositivi", "cpu", m::ctrl(K::Char('4'))),
                    m::item("Aggiornamenti", "refresh-cw", m::ctrl(K::Char('5')))
                ]
            )
        ]
    }

    fn title(&self) -> String {
        String::from("Info sistema")
    }

    fn icon(&self) -> &str {
        "info"
    }

    fn kind(&self) -> &'static str {
        "about"
    }

    fn size(&self) -> (i32, i32) {
        (860, 560)
    }

    fn resizable(&self) -> bool {
        true
    }

    fn sidebar(&self) -> i32 {
        SIDEBAR
    }

    fn draw(&mut self, c: &mut Canvas, area: Rect, _blur: &Canvas, _focused: bool) {
        self.last = area;
        if self.part == 3 {
            let n = devices(self.only_missing).len();
            self.sel = self.sel.filter(|&s| s < n);
            let max = (n as i32 * ROW - self.list_rect(area).h).max(0);
            self.scroll = self.scroll.clamp(0, max);
        }
        self.draw_sidebar(c, area);
        match self.part {
            0 => self.draw_overview(c, area),
            1 => self.draw_memory(c, area),
            2 => self.draw_storage(c, area),
            3 => self.draw_devices(c, area),
            _ => self.draw_updates(c, area),
        }
    }

    fn press(&mut self, x: i32, y: i32, _double: bool, area: Rect) -> Action {
        use crate::update::State;
        let (ax, ay) = (area.x + x, area.y + y);
        match self.hot_at(area, ax, ay) {
            Some(Hot::Part(i)) => self.show(i),
            Some(Hot::Copy) => self.copy(),
            Some(Hot::Filter(i)) => {
                self.only_missing = i == 1;
                self.sel = None;
                self.scroll = 0;
            }
            Some(Hot::Device(i)) => self.sel = if self.sel == Some(i) { None } else { Some(i) },
            Some(Hot::Update) => match crate::update::state() {
                State::Available(_) | State::Released(_) => crate::update::install_in_background(),
                State::Staged(_) => crate::acpi::reboot(),
                State::Checking | State::Downloading { .. } | State::Installing { .. } => {}
                _ => crate::update::check(false),
            },
            Some(Hot::Second) => {
                let done = match second_action() {
                    Some(Second::Cancel) => crate::sysupdate::cancel(),
                    Some(Second::Switch(_)) => crate::sysupdate::rollback().map(|_| ()),
                    None => return Action::None,
                };
                if let Err(e) = done {
                    crate::gui::notify("Sistema", &e, "info");
                }
            }
            None => return Action::None,
        }
        Action::Redraw
    }

    fn hover(&mut self, at: Option<(i32, i32)>, area: Rect) -> bool {
        let h = at.and_then(|(x, y)| self.hot_at(area, area.x + x, area.y + y));
        let changed = h != self.hot;
        self.hot = h;
        changed
    }

    fn scroll(&mut self, lines: i32) -> bool {
        if self.part != 3 {
            return false;
        }
        let old = self.scroll;
        let n = devices(self.only_missing).len() as i32;
        let max = (n * ROW - self.list_rect(self.last).h).max(0);
        self.scroll = (self.scroll + lines * ROW).clamp(0, max);
        old != self.scroll
    }

    fn key(&mut self, ev: KeyEvent) -> Action {
        if ev.ctrl {
            match ev.key {
                Key::Char(c @ '1'..='5') => self.show(c as usize - '1' as usize),
                Key::Char('c' | 'C') => self.copy(),
                _ => return Action::None,
            }
            return Action::Redraw;
        }
        match ev.key {
            Key::Tab => self.show((self.part + 1) % PARTS.len()),
            Key::Down if self.part == 3 => {
                let n = devices(self.only_missing).len();
                if n > 0 {
                    self.sel = Some(self.sel.map_or(0, |k| (k + 1).min(n - 1)));
                    self.reveal();
                }
            }
            Key::Up if self.part == 3 => {
                if !devices(self.only_missing).is_empty() {
                    self.sel = Some(self.sel.map_or(0, |k| k.saturating_sub(1)));
                    self.reveal();
                }
            }
            Key::Escape if self.sel.is_some() => self.sel = None,
            _ => return Action::None,
        }
        Action::Redraw
    }

    fn tick(&mut self) -> bool {
        if UPDATES_ASKED.swap(false, Ordering::Relaxed) {
            self.show(4);
            return true;
        }
        // The uptime and the memory change every second; the answer about
        // updates comes in.
        matches!(self.part, 0 | 1 | 4) && time::uptime_ms() % 1000 < 100 || self.note.is_some_and(|t| time::uptime_ms() - t < 2000)
    }
}
