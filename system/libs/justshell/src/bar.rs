//! The dynamic bar: one surface anchored at the bottom centre of the screen,
//! one state at a time. Each state has a shape (width, height, radius) and
//! the bar morphs between them; transient states (the volume, a
//! notification...) go back to the dock by themselves.

use crate::anim::{Drop, Tween, DROP_MS, EASE, LINEAR, SETTLE, SPRING};

/// Distance of the bar from the bottom of the screen.
pub const BOTTOM: f32 = 28.0;
/// The bar's height at rest (the dock): tiles of 50 with 9 round them.
pub const IDLE_H: f32 = 68.0;
/// The dock's corner: the icons' own (215 of 824 of a tile of 50, 13)
/// plus the 9 between them and the edge, so that the two are concentric.
pub const DOCK_R: f32 = 22.0;

pub const MORPH_MS: u32 = 600;
/// The dock making room for the capsule before the drop leaves it (and
/// taking it back after the drop is in).
pub const ROOM_MS: u32 = 420;
/// The capsule going in this many times faster, the bar becoming something
/// else.
const SPLIT_QUICK: u32 = 2;
pub const SCALE_MS: u32 = 500;
pub const BOTTOM_MS: u32 = 600;
pub const BG_MS: u32 = 500;
/// The view going out: faded away quickly (eased), and its scale.
pub const OUT_FADE_MS: u32 = 160;
pub const VIEW_SCALE_MS: u32 = 450;
/// The view coming in waits so that the bar has started to change shape,
/// then comes into focus on the bar's spring.
pub const IN_DELAY_MS: u32 = 60;
pub const IN_FADE_MS: u32 = MORPH_MS;

pub const HUD_MS: u32 = 1600;
pub const NOTIFY_MS: u32 = 4600;
pub const SILENT_MS: u32 = 1600;
pub const CHARGE_MS: u32 = 2600;
/// An installation from the Negozio starts or ends.
pub const DOWNLOAD_MS: u32 = 3200;
/// The song's capsule: while music plays the dock splits in two, the
/// capsule sliding out of its right end, the pair centred. It holds the
/// cover, the title and the artist, pause and skip.
pub const SPLIT_W: f32 = 300.0;
pub const SPLIT_GAP: f32 = 10.0;
/// The lock screen's bar at rest, and with the password or the PIN.
pub const LOCK_W: f32 = 560.0;
pub const UNLOCK_W: f32 = 640.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BarState {
    Idle,
    Launch,
    /// The lock screen at rest: the account and a hint, over the clock
    /// and what is new.
    Lock,
    /// Unlocking: the password or the PIN's dots in the bar.
    Unlock,
    Control,
    /// The control centre's other page: the month and the notifications
    /// received (the same size, so the two swap in place).
    Notes,
    CcWifi,
    CcBt,
    /// The control centre's "Attività" page: the programs that run, how
    /// much processor and memory each takes, and a button to pause one
    /// (App Freeze) or let it go on.
    CcApps,
    Hud,
    Notify,
    Silent,
    Music,
    Power,
    Spin,
    Boot,
    Off,
    Charge,
    /// A stick came in: its name and size, for a moment; a click opens it.
    Stick,
    /// Wine's C: drive being made before a Windows program starts.
    Prep,
    /// A program asks for a permission: its icon, the question and three
    /// answers in a row.
    Ask,
    /// An alarm or a timer rings: its time and name, "Posticipa" and
    /// "Ferma".
    Alarm,
    /// An app from the Negozio is downloading (its name, how far) or has
    /// just been installed.
    Download,
    /// A file on its way to or from a phone over Link: its name, the
    /// phone, how far. It stays while the file moves (Link says when it
    /// has arrived, with a notification).
    Transfer,
    /// The clipboard's history (Just+V): a search field and what was
    /// copied, the newest first.
    Clips,
    /// A file carried over the bar: what can be done with it ("Invia al
    /// telefono", "Comprimi", "Estrai testo"), one action per tile.
    Drop,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Shape {
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

impl BarState {
    /// Width, height and radius before the scale `K`.
    pub fn shape(self, _music_active: bool) -> Shape {
        use BarState::*;
        let (w, h, r) = match self {
            // The song has a capsule of its own: the dock keeps its width.
            Idle => (240.0, IDLE_H, DOCK_R),
            Launch => (540.0, 60.0, 30.0),
            Lock => (LOCK_W, 64.0, 32.0),
            Unlock => (UNLOCK_W, 64.0, 32.0),
            Control | Notes => (712.0, 316.0, 28.0),
            CcWifi | CcBt | CcApps => (440.0, 384.0, 28.0),
            Hud => (400.0, 68.0, 34.0),
            Notify => (490.0, 92.0, 34.0),
            Silent => (300.0, 56.0, 28.0),
            Music => (520.0, 200.0, 38.0),
            Power => (420.0, 146.0, 30.0),
            Spin => (72.0, 72.0, 36.0),
            Boot => (150.0, 96.0, 48.0),
            Off => (14.0, 14.0, 7.0),
            Charge => (330.0, 68.0, 34.0),
            Stick => (360.0, 68.0, 34.0),
            Download | Transfer => (440.0, 68.0, 34.0),
            Prep => (520.0, 104.0, 38.0),
            Ask | Alarm => (560.0, 152.0, 31.0),
            Clips => (520.0, 404.0, 30.0),
            Drop => (560.0, 116.0, 32.0),
        };
        Shape { w, h, r }
    }

    pub fn is_cc(self) -> bool {
        matches!(self, Self::Control | Self::Notes | Self::CcWifi | Self::CcBt | Self::CcApps)
    }

    /// A solid dark bar instead of glass.
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Spin | Self::Boot | Self::Off)
    }

    /// The desktop behind is dimmed.
    pub fn dims_desktop(self) -> bool {
        self.is_cc() || matches!(self, Self::Music | Self::Power | Self::Ask | Self::Alarm | Self::Clips)
    }

    /// The windows fade out and take no input.
    pub fn hides_windows(self) -> bool {
        matches!(self, Self::Lock | Self::Unlock | Self::Launch | Self::Off | Self::Boot)
    }

    /// How long a transient state stays.
    pub fn transient_ms(self) -> Option<u32> {
        match self {
            Self::Hud => Some(HUD_MS),
            Self::Notify => Some(NOTIFY_MS),
            Self::Silent => Some(SILENT_MS),
            Self::Charge => Some(CHARGE_MS),
            Self::Stick => Some(NOTIFY_MS),
            Self::Download => Some(DOWNLOAD_MS),
            _ => None,
        }
    }

    /// One level back (Esc): a subpage to the control centre, the rest to
    /// the dock. None where Esc does nothing.
    pub fn back(self) -> Option<BarState> {
        match self {
            Self::CcWifi | Self::CcBt | Self::CcApps => Some(Self::Control),
            Self::Unlock => Some(Self::Lock),
            Self::Control
            | Self::Notes
            | Self::Music
            | Self::Power
            | Self::Hud
            | Self::Notify
            | Self::Silent
            | Self::Charge
            | Self::Stick
            | Self::Download
            | Self::Transfer
            | Self::Clips
            | Self::Drop
            | Self::Prep => Some(Self::Idle),
            _ => None,
        }
    }
}

/// The global scale: everything shrinks on small screens, never grows.
pub fn scale(sw: f32, sh: f32) -> f32 {
    1.0f32.min((sw - 32.0) / 880.0).min((sh - 60.0) / 640.0).max(0.2)
}

/// Where the lock screen's big clock and its date end.
pub fn clock_bottom(sh: f32) -> f32 {
    sh * 0.07 + 120.0f32.min(sh * 0.14) + 56.0
}

/// The scale and the distance from the bottom for state `s` of height `h`
/// (before scaling) on a screen of `sw` x `sh`.
pub fn placement(s: BarState, h: f32, sw: f32, sh: f32) -> (f32, f32) {
    let k = scale(sw, sh);
    match s {
        BarState::Off | BarState::Boot | BarState::Spin => (k, BOTTOM.max((sh - h * k) / 2.0)),
        _ => (k, BOTTOM),
    }
}

/// Where the bar is at one moment, on the screen (already scaled).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Geometry {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
    /// The scale (the content is drawn at it).
    pub k: f32,
}

/// One state's content as it fades: opacity 0..1 and scale.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ViewFade {
    pub state: BarState,
    pub alpha: f32,
    pub scale: f32,
}

pub struct Bar {
    pub state: BarState,
    /// The state before (its view fades out).
    pub prev: BarState,
    /// When the state last changed.
    pub changed_at: u64,
    deadline: Option<u64>,
    w: Tween,
    h: Tween,
    r: Tween,
    k: Tween,
    bottom: Tween,
    /// 0 shown, 1 hidden below the screen (full screen).
    hide: Tween,
    /// 0 glass, 1 dark (Spin, Boot, Off).
    dark: Tween,
    /// The song's capsule, a drop: out since then (None: in, or not yet)...
    split_at: Option<u64>,
    /// ...and going back in since then (and how much faster).
    split_back: Option<(u64, u32)>,
    /// 0 the dock in the middle, 1 left of it by half the capsule's room.
    room: Tween,
    idle_w: f32,
    music: bool,
    sw: f32,
    sh: f32,
}

impl Bar {
    pub fn new(state: BarState, sw: f32, sh: f32) -> Bar {
        let mut b = Bar {
            state,
            prev: state,
            changed_at: 0,
            deadline: None,
            w: Tween::at(0.0, MORPH_MS, SPRING),
            h: Tween::at(0.0, MORPH_MS, SPRING),
            r: Tween::at(0.0, MORPH_MS, SPRING),
            k: Tween::at(1.0, SCALE_MS, EASE),
            bottom: Tween::at(BOTTOM, BOTTOM_MS, EASE),
            hide: Tween::at(0.0, SCALE_MS, EASE),
            dark: Tween::at(if state.is_dark() { 1.0 } else { 0.0 }, BG_MS, LINEAR),
            split_at: None,
            split_back: None,
            room: Tween::at(0.0, ROOM_MS, EASE),
            idle_w: 0.0,
            music: false,
            sw,
            sh,
        };
        b.retarget(0);
        b.settle();
        b
    }

    /// Everything where it is going, at once.
    pub fn settle(&mut self) {
        for t in [&mut self.w, &mut self.h, &mut self.r, &mut self.k, &mut self.bottom, &mut self.hide, &mut self.dark, &mut self.room] {
            let v = t.target();
            t.jump(v);
        }
        if self.split_back.take().is_some() {
            self.split_at = None;
        } else if self.split_at.is_some() {
            self.split_at = Some(0);
        }
        self.changed_at = 0;
        self.prev = self.state;
    }

    /// State `s`'s shape here: the dock is as wide as its content needs.
    pub fn shape_of(&self, s: BarState) -> Shape {
        let mut sh = s.shape(self.music);
        if s == BarState::Idle {
            sh.w = sh.w.max(self.idle_w);
        }
        sh
    }

    fn retarget(&mut self, now: u64) {
        let s = self.shape_of(self.state);
        let (k, bottom) = placement(self.state, s.h, self.sw, self.sh);
        // Closing (back to the dock), the spring does not go past.
        let curve = if self.state == BarState::Idle { SETTLE } else { SPRING };
        self.w.set_along(now, 0, s.w, curve);
        self.h.set_along(now, 0, s.h, curve);
        self.r.set_along(now, 0, s.r.min(s.w / 2.0).min(s.h / 2.0), curve);
        self.bottom.set(now, bottom);
        self.dark.set(now, if self.state.is_dark() { 1.0 } else { 0.0 });
        // The song's capsule beside the dock, one step at a time, as a
        // drop: the dock makes room (smaller, if the two would not fit),
        // then the drop leaves it. Going back, the drop goes in first, then
        // the dock takes its room back.
        if self.state == BarState::Idle && self.music {
            self.k.set(now, k * self.fit());
            self.room.set_timed(now, 0, ROOM_MS, 1.0);
            if self.split_at.is_none() || self.split_back.is_some() {
                // While the dock still moves over: one movement, not two.
                let wait = if self.room.value(now) >= 1.0 { 0 } else { ROOM_MS / 2 };
                self.split_at = Some(now + wait as u64);
                self.split_back = None;
            }
        } else if self.state == BarState::Idle {
            // The dock moves back once the drop is nearly in.
            let left = self.split_in(now, 1) / 2;
            self.room.set_timed(now, left, ROOM_MS, 0.0);
            self.k.set_after(now, left, k);
        } else {
            // Something else takes the bar: the capsule goes in with it.
            self.split_in(now, SPLIT_QUICK);
            self.room.set_timed(now, 0, MORPH_MS, 0.0);
            self.k.set(now, k);
        }
    }

    /// The capsule starts back in (`quick` times faster), if it is out; how
    /// long that takes.
    fn split_in(&mut self, now: u64, quick: u32) -> u32 {
        match (self.split_at, self.split_back) {
            (Some(at), None) if now >= at => {
                self.split_back = Some((now, quick));
                DROP_MS / quick
            }
            (Some(_), None) => {
                // Not out yet: it stays in.
                self.split_at = None;
                0
            }
            (Some(_), Some((b, q))) => (DROP_MS / q).saturating_sub(now.saturating_sub(b) as u32),
            _ => 0,
        }
    }

    /// Where the capsule's drop was when it started back in at `b`.
    fn split_from(&self, b: u64) -> Drop {
        Drop::out(b.saturating_sub(self.split_at.unwrap_or(b)).min(DROP_MS as u64) as u32)
    }

    /// The capsule's drop at `now`; None while it is in.
    pub fn split_drop(&self, now: u64) -> Option<Drop> {
        let at = self.split_at?;
        if now < at {
            return None;
        }
        match self.split_back {
            Some((b, q)) if now >= b => {
                let from = self.split_from(b);
                let t = (now - b).min(u32::MAX as u64 / 4) as u32 * q;
                (t < DROP_MS).then(|| Drop::back(t, from))
            }
            _ => Some(Drop::out((now - at).min(DROP_MS as u64) as u32)),
        }
    }

    /// How much the dock and the capsule shrink to fit side by side on
    /// the screen (1: they fit).
    pub fn fit(&self) -> f32 {
        let k = scale(self.sw, self.sh);
        let dock = self.shape_of(BarState::Idle).w;
        // Room for the capsule's wobble too.
        let avail = (self.sw - 32.0 - 48.0) / k;
        (avail / (dock + SPLIT_GAP + SPLIT_W)).clamp(0.6, 1.0)
    }

    /// Into state `s` (cancelling a transient's timer).
    pub fn go(&mut self, s: BarState, now: u64) {
        self.deadline = None;
        if s != self.state {
            self.prev = self.state;
            self.state = s;
            self.changed_at = now;
        }
        self.retarget(now);
    }

    /// A transient state for `ms`, then back to the dock; refused while the
    /// bar is busy with something the user is doing.
    pub fn transient(&mut self, s: BarState, ms: u32, now: u64) -> bool {
        use BarState::*;
        if matches!(self.state, Lock | Unlock | Off | Boot | Spin | Power | Launch | Ask | Alarm) {
            return false;
        }
        if self.state.is_cc() && s == Hud {
            return false; // the control centre has its own sliders
        }
        self.go(s, now);
        self.deadline = Some(now + ms as u64);
        true
    }

    /// When the transient ends (to wake up then).
    pub fn deadline(&self) -> Option<u64> {
        self.deadline
    }

    /// Time passes: a transient that is over goes back to the dock. True if
    /// the state changed.
    pub fn tick(&mut self, now: u64) -> bool {
        match self.deadline {
            Some(d) if now >= d => {
                self.go(BarState::Idle, now);
                true
            }
            _ => false,
        }
    }

    pub fn set_screen(&mut self, sw: f32, sh: f32, now: u64) {
        self.sw = sw;
        self.sh = sh;
        self.retarget(now);
    }

    /// The dock's content needs `w` (it is never narrower than its shape).
    pub fn set_idle_width(&mut self, w: f32, now: u64) {
        if w != self.idle_w {
            self.idle_w = w;
            self.retarget(now);
        }
    }

    pub fn set_music(&mut self, on: bool, now: u64) {
        if on != self.music {
            self.music = on;
            self.retarget(now);
        }
    }

    pub fn music(&self) -> bool {
        self.music
    }

    /// Hidden below the screen (the dock over a full-screen window).
    pub fn set_hidden(&mut self, hidden: bool, now: u64) -> bool {
        self.hide.set(now, if hidden { 1.0 } else { 0.0 })
    }

    pub fn hidden(&self) -> bool {
        self.hide.target() == 1.0
    }

    /// 0 glass .. 1 solid dark.
    pub fn darkness(&self, now: u64) -> f32 {
        self.dark.value(now)
    }

    pub fn geometry(&self, now: u64) -> Geometry {
        let k = self.k.value(now);
        let (w, h) = (self.w.value(now).max(1.0) * k, self.h.value(now).max(1.0) * k);
        let r = (self.r.value(now).max(0.0) * k).min(w / 2.0).min(h / 2.0);
        // Beside the capsule, the dock is left of the middle by half of its
        // room.
        let x = self.sw / 2.0 - w / 2.0 - self.room.value(now) * (SPLIT_GAP + SPLIT_W) * k / 2.0;
        let y = self.sh - self.bottom.value(now) - h + self.hide.value(now) * (h + 48.0);
        Geometry { x, y, w, h, r, k }
    }

    /// The song's capsule at one moment, and its drop: it comes out of the
    /// dock's right end as a round drop, parts from it and, while it still
    /// moves, widens into its shape. None while it is in.
    pub fn split_geometry(&self, now: u64) -> Option<(Geometry, Drop)> {
        let d = self.split_drop(now)?;
        if d.lift < 0.01 && d.widen < 0.01 {
            return None;
        }
        let g = self.geometry(now);
        let k = g.k;
        let h = IDLE_H * k;
        let w = h + (SPLIT_W - IDLE_H) * k * d.widen;
        let ch = h;
        let x = g.x + g.w - h * (1.0 - d.lift) + SPLIT_GAP * k * d.lift;
        // Round as a drop, then the dock's corners as it widens.
        let r = ch / 2.0 + (DOCK_R * k - ch / 2.0) * d.widen.clamp(0.0, 1.0);
        Some((Geometry { x, y: g.y + g.h - h + (h - ch) / 2.0, w, h: ch, r, k }, d))
    }

    /// The shape and place the bar is going to.
    pub fn final_geometry(&self) -> Geometry {
        self.geometry(u64::MAX / 2)
    }

    /// The views: the one coming in, and the one going out while it fades.
    pub fn views(&self, now: u64) -> (ViewFade, Option<ViewFade>) {
        let t = now.saturating_sub(self.changed_at);
        let fade = |ms: u64, d: u32| (ms as f32 / d as f32).min(1.0);
        let out = if self.prev != self.state && t < VIEW_SCALE_MS as u64 {
            let a = 1.0 - EASE.eval(fade(t, OUT_FADE_MS));
            let s = 1.0 - 0.03 * EASE.eval(fade(t, VIEW_SCALE_MS));
            Some(ViewFade { state: self.prev, alpha: a, scale: s })
        } else {
            None
        };
        let inn = if self.prev == self.state || self.changed_at == 0 {
            ViewFade { state: self.state, alpha: 1.0, scale: 1.0 }
        } else {
            let ti = t.saturating_sub(IN_DELAY_MS as u64);
            let a = if t < IN_DELAY_MS as u64 { 0.0 } else { SPRING.eval(fade(ti, IN_FADE_MS)).min(1.0) };
            let s = 0.97 + 0.03 * EASE.eval(fade(ti, VIEW_SCALE_MS));
            ViewFade { state: self.state, alpha: a, scale: s }
        };
        (inn, out)
    }

    /// Something still moves (to keep drawing frames).
    pub fn moving(&self, now: u64) -> bool {
        let views = self.changed_at != 0 && now < self.changed_at + (IN_DELAY_MS + VIEW_SCALE_MS.max(IN_FADE_MS)) as u64;
        let split = match (self.split_at, self.split_back) {
            (Some(at), None) => now < at + DROP_MS as u64,
            (Some(_), Some(_)) => self.split_drop(now).is_some(),
            _ => false,
        };
        views
            || split
            || [&self.w, &self.h, &self.r, &self.k, &self.bottom, &self.hide, &self.dark, &self.room].iter().any(|t| t.moving(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fabs;
    use BarState::*;

    const ALL: [BarState; 24] = [
        Idle, Launch, Lock, Unlock, Control, Notes, CcWifi, CcBt, CcApps, Clips, Drop, Hud, Notify, Silent, Music, Power, Spin, Boot, Off, Charge, Prep, Ask,
        Alarm, Download,
    ];

    #[test]
    fn shapes_match_the_table() {
        let t = |s: BarState| {
            let x = s.shape(false);
            (x.w, x.h, x.r)
        };
        assert_eq!(t(Idle), (240.0, 68.0, DOCK_R));
        assert_eq!(Idle.shape(true).w, 240.0);
        assert_eq!(t(Launch), (540.0, 60.0, 30.0));
        assert_eq!(t(Lock), (LOCK_W, 64.0, 32.0));
        assert_eq!(t(Control), (712.0, 316.0, 28.0));
        assert_eq!(t(CcWifi), (440.0, 384.0, 28.0));
        assert_eq!(t(CcBt), (440.0, 384.0, 28.0));
        assert_eq!(t(CcApps), (440.0, 384.0, 28.0));
        assert_eq!(t(Clips), (520.0, 404.0, 30.0));
        assert_eq!(t(Drop), (560.0, 116.0, 32.0));
        assert_eq!(t(Hud), (400.0, 68.0, 34.0));
        assert_eq!(t(Notify), (490.0, 92.0, 34.0));
        assert_eq!(t(Silent), (300.0, 56.0, 28.0));
        assert_eq!(t(Music), (520.0, 200.0, 38.0));
        assert_eq!(t(Power), (420.0, 146.0, 30.0));
        assert_eq!(t(Spin), (72.0, 72.0, 36.0));
        assert_eq!(t(Boot), (150.0, 96.0, 48.0));
        assert_eq!(t(Off), (14.0, 14.0, 7.0));
        assert_eq!(t(Charge), (330.0, 68.0, 34.0));
        assert_eq!(t(Ask), (560.0, 152.0, 31.0));
        assert_eq!(t(Alarm), (560.0, 152.0, 31.0));
        assert_eq!(t(Download), (440.0, 68.0, 34.0));
    }

    #[test]
    fn kinds_of_state() {
        assert!(Control.is_cc() && Notes.is_cc() && CcWifi.is_cc() && CcBt.is_cc() && CcApps.is_cc() && !Idle.is_cc());
        assert!(!Clips.is_cc() && !Drop.is_cc() && Clips.dims_desktop() && !Drop.dims_desktop());
        assert!(Spin.is_dark() && Boot.is_dark() && Off.is_dark() && !Lock.is_dark());
        assert!(Music.dims_desktop() && Power.dims_desktop() && Control.dims_desktop() && !Notify.dims_desktop());
        assert_eq!(CcBt.back(), Some(Control));
        assert_eq!(CcApps.back(), Some(Control));
        assert_eq!(Clips.back(), Some(Idle));
        assert_eq!(Drop.back(), Some(Idle));
        assert_eq!(Control.back(), Some(Idle));
        assert_eq!(Lock.back(), None);
    }

    #[test]
    fn transient_refused_while_busy() {
        for s in [Lock, Unlock, Off, Boot, Spin, Power, Launch, Ask, Alarm] {
            let mut b = Bar::new(s, 1440.0, 1024.0);
            assert!(!b.transient(Notify, NOTIFY_MS, 10));
            assert!(!b.transient(Hud, HUD_MS, 10));
            assert_eq!(b.state, s);
        }
    }

    #[test]
    fn hud_refused_in_control_centre_but_notify_shown() {
        for s in [Control, CcWifi, CcBt] {
            let mut b = Bar::new(s, 1440.0, 1024.0);
            assert!(!b.transient(Hud, HUD_MS, 10));
            assert_eq!(b.state, s);
            assert!(b.transient(Notify, NOTIFY_MS, 10));
            assert_eq!(b.state, Notify);
        }
    }

    #[test]
    fn transient_goes_back_after_its_time() {
        for (s, ms) in [(Hud, HUD_MS), (Notify, NOTIFY_MS), (Silent, SILENT_MS), (Charge, CHARGE_MS), (Download, DOWNLOAD_MS)] {
            assert_eq!(s.transient_ms(), Some(ms));
            let mut b = Bar::new(Idle, 1440.0, 1024.0);
            assert!(b.transient(s, ms, 1000));
            assert_eq!(b.deadline(), Some(1000 + ms as u64));
            assert!(!b.tick(1000 + ms as u64 - 1));
            assert_eq!(b.state, s);
            assert!(b.tick(1000 + ms as u64));
            assert_eq!(b.state, Idle);
            assert_eq!(b.deadline(), None);
        }
    }

    #[test]
    fn go_cancels_the_timer() {
        let mut b = Bar::new(Idle, 1440.0, 1024.0);
        b.transient(Notify, NOTIFY_MS, 0);
        b.go(Control, 100);
        assert!(!b.tick(10_000));
        assert_eq!(b.state, Control);
    }

    #[test]
    fn interrupted_morph_starts_from_current_shape() {
        let mut b = Bar::new(Idle, 1440.0, 1024.0);
        b.go(Control, 1000);
        let mid = b.geometry(1200);
        assert!(mid.w > 240.0 && mid.h > 68.0 && mid.h < 316.0);
        b.go(Notify, 1200);
        let again = b.geometry(1200);
        assert!(fabs(again.w - mid.w) < 0.01 && fabs(again.h - mid.h) < 0.01 && fabs(again.r - mid.r) < 0.01);
        let end = b.geometry(1200 + 2000);
        assert_eq!((end.w, end.h, end.r), (490.0, 92.0, 34.0));
    }

    #[test]
    fn placed_at_the_bottom_centre() {
        let b = Bar::new(Idle, 1440.0, 1024.0);
        let g = b.geometry(0);
        assert_eq!((g.x, g.y, g.w, g.h, g.k), (600.0, 1024.0 - 28.0 - 68.0, 240.0, 68.0, 1.0));
    }

    #[test]
    fn scale_shrinks_on_small_screens_only() {
        assert_eq!(scale(1920.0, 1080.0), 1.0);
        assert_eq!(scale(1024.0, 768.0), 1.0);
        assert!(fabs(scale(800.0, 600.0) - (540.0 / 640.0)) < 1e-4);
        assert!(fabs(scale(800.0, 900.0) - (768.0 / 880.0)) < 1e-4);
        assert!(fabs(scale(1400.0, 500.0) - (440.0 / 640.0)) < 1e-4);
    }

    #[test]
    fn lock_sits_where_the_dock_does() {
        for s in [Lock, Unlock] {
            assert_eq!(placement(s, 64.0, 1440.0, 1024.0), placement(Idle, 64.0, 1440.0, 1024.0));
        }
        assert_eq!(Unlock.back(), Some(Lock));
        assert!(Unlock.hides_windows() && Lock.hides_windows());
    }

    #[test]
    fn dark_states_are_centred() {
        for s in [Off, Boot, Spin] {
            let mut b = Bar::new(Idle, 1440.0, 1024.0);
            b.go(s, 0);
            let g = b.geometry(5000);
            assert!(fabs((g.y + g.h / 2.0) - 512.0) < 0.5, "{s:?} centred");
            assert_eq!(b.darkness(5000), 1.0);
        }
    }

    #[test]
    fn radius_never_beyond_half_the_side() {
        for s in ALL {
            let mut b = Bar::new(Idle, 1440.0, 1024.0);
            b.go(s, 0);
            for t in (0..800).step_by(20) {
                let g = b.geometry(t);
                assert!(g.r <= g.w / 2.0 + 1e-3 && g.r <= g.h / 2.0 + 1e-3);
            }
        }
    }

    #[test]
    fn idle_grows_with_its_content_not_with_music() {
        let mut b = Bar::new(Idle, 1440.0, 1024.0);
        b.set_idle_width(720.0, 0);
        assert_eq!(b.final_geometry().w, 720.0);
        // The song goes in a capsule of its own.
        b.set_music(true, 0);
        assert_eq!(b.final_geometry().w, 720.0);
    }

    #[test]
    fn hidden_slides_below_the_screen() {
        let mut b = Bar::new(Idle, 1440.0, 1024.0);
        b.set_hidden(true, 0);
        let g = b.geometry(5000);
        assert!(g.y >= 1024.0);
        assert!(b.hidden());
    }

    #[test]
    fn views_cross_fade() {
        let mut b = Bar::new(Idle, 1440.0, 1024.0);
        b.go(Control, 1000);
        let (inn, out) = b.views(1000);
        assert_eq!(inn.alpha, 0.0);
        assert_eq!(out.unwrap().alpha, 1.0);
        // For a moment both, the new one quick on the spring, the old one
        // eased away.
        let (inn, out) = b.views(1000 + IN_DELAY_MS as u64 + 100);
        assert!(inn.alpha > 0.4 && inn.alpha < 0.9, "{}", inn.alpha);
        let o = out.unwrap().alpha;
        assert!(o < 0.4, "{o}");
        assert_eq!(b.views(1000 + OUT_FADE_MS as u64).1.unwrap().alpha, 0.0);
        let (inn, out) = b.views(1000 + (IN_DELAY_MS + IN_FADE_MS) as u64);
        assert_eq!((inn.alpha, inn.scale), (1.0, 1.0));
        assert!(out.is_none());
        assert!(b.moving(1100) && !b.moving(1000 + 700));
    }

    #[test]
    fn music_splits_the_dock_in_two() {
        let mut b = Bar::new(Idle, 1280.0, 800.0);
        assert!(b.split_geometry(0).is_none());
        b.set_music(true, 0);
        b.settle();
        let g = b.final_geometry();
        let (c, t) = b.split_geometry(u64::MAX / 2).unwrap();
        assert_eq!((t.lift, t.widen), (1.0, 1.0));
        // Side by side, a gap apart, the pair in the middle of the screen.
        assert!(fabs(c.x - (g.x + g.w + SPLIT_GAP * g.k)) < 0.5);
        assert!(fabs((g.x + c.x + c.w) / 2.0 - 640.0) < 0.5);
        assert!(fabs(c.y + c.h - (g.y + g.h)) < 0.5);
        // Another state: the capsule goes back in.
        b.go(Control, 0);
        b.settle();
        assert!(b.split_geometry(u64::MAX / 2).is_none());
    }

    #[test]
    fn the_dock_makes_room_first_and_takes_it_back_last() {
        let mut b = Bar::new(Idle, 1280.0, 800.0);
        let x0 = b.geometry(0).x;
        b.set_music(true, 1000);
        // The dock moves over; the drop is not out yet.
        assert!(b.geometry(1200).x < x0);
        assert!(b.split_geometry(1200).is_none());
        // Then it is, and the dock stays where it went.
        let at = 1000 + ROOM_MS as u64 + DROP_MS as u64;
        let x1 = b.geometry(at).x;
        assert!(b.split_geometry(at).is_some());
        assert!(fabs(b.geometry(at - 300).x - x1) < 0.5);
        // The music stops: the drop goes in while the dock waits.
        b.set_music(false, at);
        assert!(fabs(b.geometry(at + 250).x - x1) < 0.5);
        let back = DROP_MS as u64;
        assert!(b.split_geometry(at + back + 10).is_none());
        let end = at + back + ROOM_MS as u64 + 10;
        assert!(fabs(b.geometry(end).x - x0) < 0.5);
    }

    #[test]
    fn on_a_narrow_screen_the_two_shrink_to_fit() {
        let mut b = Bar::new(Idle, 1024.0, 768.0);
        b.set_idle_width(820.0, 0);
        b.set_music(true, 0);
        b.settle();
        let g = b.final_geometry();
        let (c, _) = b.split_geometry(u64::MAX / 2).unwrap();
        assert!(g.k < 1.0);
        assert!(g.x >= 16.0 && c.x + c.w <= 1024.0 - 16.0, "{} {}", g.x, c.x + c.w);
        // Without the music, the dock is as big as before.
        b.set_music(false, 0);
        b.settle();
        assert_eq!(b.final_geometry().k, 1.0);
    }
}
