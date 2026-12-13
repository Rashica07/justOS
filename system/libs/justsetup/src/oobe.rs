//! The setup's state machine: which step is shown, what moving on needs,
//! and what the system has to do along the way.
//!
//! The kernel's `gui/setup.rs` draws [`Oobe::step`] and its fields, turns
//! the user's clicks and keys into [`Input`]s and does the [`Effect`]s
//! [`Oobe::handle`] gives back. The JustOS Link step and the network are
//! fed in as inputs too (the desktop polls them), so that every path
//! through the setup can be tested here.
//!
//! Nothing is kept until [`Effect::Finish`]: a setup cut off starts again
//! from the beginning, as before.

use crate::manifest::{Features, Profile};
use crate::plan;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Welcome,
    Keyboard,
    Network,
    Account,
    Device,
    Clock,
    Privacy,
    /// Theme, size of the interface, the bar, the wallpaper.
    Appearance,
    /// Pairing a phone with JustOS Link (can be skipped).
    Link,
    /// Base, School Kit, JustOS Dev Kit (several at once).
    Profiles,
    Done,
}

impl Step {
    pub const ALL: [Step; 11] = [
        Step::Welcome,
        Step::Keyboard,
        Step::Network,
        Step::Account,
        Step::Device,
        Step::Clock,
        Step::Privacy,
        Step::Appearance,
        Step::Link,
        Step::Profiles,
        Step::Done,
    ];

    pub fn index(self) -> usize {
        Step::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }

    /// The sidebar's name and Lucide icon.
    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            Step::Welcome => ("Benvenuto", "hand"),
            Step::Keyboard => ("Tastiera", "keyboard"),
            Step::Network => ("Rete", "wifi"),
            Step::Account => ("Account", "user-round"),
            Step::Device => ("Dispositivo", "laptop"),
            Step::Clock => ("Data e ora", "clock"),
            Step::Privacy => ("Privacy", "shield-check"),
            Step::Appearance => ("Aspetto", "palette"),
            Step::Link => ("JustOS Link", "smartphone"),
            Step::Profiles => ("Profilo", "layers"),
            Step::Done => ("Fine", "sparkles"),
        }
    }

    /// Thousandths of the way through, for the sidebar's progress bar.
    pub fn permille(self) -> u32 {
        (self.index() * 1000 / (Step::ALL.len() - 1)) as u32
    }

    fn next(self) -> Step {
        Step::ALL.get(self.index() + 1).copied().unwrap_or(Step::Done)
    }

    fn back(self) -> Step {
        self.index().checked_sub(1).map_or(Step::Welcome, |i| Step::ALL[i])
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Theme {
    #[default]
    Dark,
    Light,
    /// Light from 7 to 19.
    Auto,
}

/// The size of the interface: the settings' `scale` (pixels per unit).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scale {
    /// By the screen.
    #[default]
    Auto,
    Normal,
    Large,
}

impl Scale {
    pub fn setting(self) -> u32 {
        match self {
            Scale::Auto => 0,
            Scale::Normal => 1,
            Scale::Large => 2,
        }
    }
}

/// How the dynamic bar behaves.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BarMode {
    /// Always on the screen; windows stay above it.
    #[default]
    Fixed,
    /// Out of the way while a window covers its place; the pointer at the
    /// bottom edge brings it back.
    AutoHide,
}

impl BarMode {
    pub fn setting(self) -> &'static str {
        match self {
            BarMode::Fixed => "fixed",
            BarMode::AutoHide => "autohide",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Appearance {
    pub theme: Theme,
    pub scale: Scale,
    pub bar: BarMode,
    /// The wallpaper's place in the setup's list.
    pub wallpaper: usize,
}

/// The JustOS Link step. The phone starts the pairing (its app finds the
/// computer on the network): the computer then shows a six-digit code to
/// type on the phone.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum Link {
    /// Not reached yet.
    #[default]
    Idle,
    /// No network: a phone cannot find the computer.
    Offline,
    /// Waiting for a phone to ask.
    Waiting,
    /// A phone asked: the code to type on it.
    Code { code: String, phone: String },
    Paired { phone: String },
}

/// What the user typed that moving on needs.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Account {
    pub name: String,
    pub password: String,
    pub confirm: String,
    pub device: String,
}

/// Why the setup cannot move on from this step.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Problem {
    NoName,
    PasswordsDiffer,
    NoDeviceName,
}

impl Problem {
    pub fn message(self) -> &'static str {
        match self {
            Problem::NoName => "Scrivi il tuo nome.",
            Problem::PasswordsDiffer => "Le due password non sono uguali.",
            Problem::NoDeviceName => "Dai un nome al computer.",
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Input<'a> {
    Next,
    Back,
    /// "Salta" (the Link step, the profiles: only Base).
    Skip,
    /// The network came or went.
    Online(bool),
    /// A phone asked to pair: the code shown for it.
    LinkCode { code: &'a str, phone: &'a str },
    /// The code ran out without the phone finishing.
    LinkCodeGone,
    LinkPaired { phone: &'a str },
    /// A profile's switch.
    Toggle(&'a str),
}

/// What the system has to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Effect {
    /// Turn JustOS Link on, so that a phone can find the computer.
    LinkOn,
    /// Leave JustOS Link as it was before the step (no phone paired).
    LinkRestore,
    /// The setup is over: keep the choices, start the queue.
    Finish(Outcome),
}

/// What the setup ends with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Outcome {
    pub account: Account,
    pub appearance: Appearance,
    /// The phone paired, if any.
    pub phone: Option<String>,
    /// The profiles chosen, Base first.
    pub profiles: Vec<String>,
    pub features: Features,
}

pub struct Oobe {
    step: Step,
    pub account: Account,
    pub appearance: Appearance,
    link: Link,
    online: bool,
    profiles: Vec<Profile>,
    chosen: Vec<String>,
    finished: bool,
}

impl Oobe {
    /// `profiles` as [`crate::manifest::load_all`] read them.
    pub fn new(profiles: Vec<Profile>, online: bool) -> Oobe {
        let chosen = plan::chosen(&profiles, &[]);
        Oobe {
            step: Step::Welcome,
            account: Account::default(),
            appearance: Appearance::default(),
            link: Link::Idle,
            online,
            profiles,
            chosen,
            finished: false,
        }
    }

    pub fn step(&self) -> Step {
        self.step
    }

    pub fn link(&self) -> &Link {
        &self.link
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn is_chosen(&self, id: &str) -> bool {
        self.chosen.iter().any(|c| c == id)
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    /// What the step on the screen lacks to move on, if anything (the
    /// "Avanti" button is dimmed while there is).
    pub fn problem(&self) -> Option<Problem> {
        let a = &self.account;
        match self.step {
            Step::Account if a.name.trim().is_empty() => Some(Problem::NoName),
            Step::Account if a.password != a.confirm => Some(Problem::PasswordsDiffer),
            Step::Device if a.device.trim().is_empty() => Some(Problem::NoDeviceName),
            _ => None,
        }
    }

    pub fn handle(&mut self, input: Input<'_>) -> Result<Vec<Effect>, Problem> {
        if self.finished {
            return Ok(Vec::new());
        }
        match input {
            Input::Next => {
                if let Some(p) = self.problem() {
                    return Err(p);
                }
                if self.step == Step::Done {
                    self.finished = true;
                    return Ok(vec![Effect::Finish(self.outcome())]);
                }
                Ok(self.go(self.step.next()))
            }
            Input::Back => Ok(self.go(self.step.back())),
            Input::Skip => match self.step {
                Step::Link => Ok(self.go(Step::Profiles)),
                Step::Profiles => {
                    self.chosen = plan::chosen(&self.profiles, &[]);
                    Ok(self.go(Step::Done))
                }
                _ => Ok(Vec::new()),
            },
            Input::Online(on) => {
                self.online = on;
                if self.step != Step::Link {
                    return Ok(Vec::new());
                }
                match (&self.link, on) {
                    (Link::Offline, true) => {
                        self.link = Link::Waiting;
                        Ok(vec![Effect::LinkOn])
                    }
                    (Link::Waiting | Link::Code { .. }, false) => {
                        self.link = Link::Offline;
                        Ok(Vec::new())
                    }
                    _ => Ok(Vec::new()),
                }
            }
            Input::LinkCode { code, phone } => {
                if matches!(self.link, Link::Waiting | Link::Code { .. }) {
                    self.link = Link::Code { code: code.to_string(), phone: phone.to_string() };
                }
                Ok(Vec::new())
            }
            Input::LinkCodeGone => {
                if matches!(self.link, Link::Code { .. }) {
                    self.link = Link::Waiting;
                }
                Ok(Vec::new())
            }
            Input::LinkPaired { phone } => {
                // Only while the step is shown: once it is left without a
                // phone, Link is back as it was and a late answer is not
                // taken.
                if self.step == Step::Link {
                    self.link = Link::Paired { phone: phone.to_string() };
                }
                Ok(Vec::new())
            }
            Input::Toggle(id) => {
                if self.step != Step::Profiles {
                    return Ok(Vec::new());
                }
                let Some(p) = self.profiles.iter().find(|p| p.id == id) else {
                    return Ok(Vec::new());
                };
                if p.required {
                    return Ok(Vec::new());
                }
                let mut ids: Vec<&str> = self.chosen.iter().map(String::as_str).filter(|c| *c != id).collect();
                if !self.is_chosen(id) {
                    ids.push(id);
                }
                self.chosen = plan::chosen(&self.profiles, &ids);
                Ok(Vec::new())
            }
        }
    }

    /// Moves to `to`: the Link step turns JustOS Link on when it is
    /// entered and leaves it as it was when it is left without a phone.
    fn go(&mut self, to: Step) -> Vec<Effect> {
        let from = self.step;
        self.step = to;
        let mut fx = Vec::new();
        if from == to {
            return fx;
        }
        if from == Step::Link && !matches!(self.link, Link::Paired { .. }) {
            self.link = Link::Idle;
            fx.push(Effect::LinkRestore);
        }
        if to == Step::Link && !matches!(self.link, Link::Paired { .. }) {
            if self.online {
                self.link = Link::Waiting;
                fx.push(Effect::LinkOn);
            } else {
                self.link = Link::Offline;
            }
        }
        fx
    }

    fn outcome(&self) -> Outcome {
        Outcome {
            account: self.account.clone(),
            appearance: self.appearance.clone(),
            phone: match &self.link {
                Link::Paired { phone } => Some(phone.clone()),
                _ => None,
            },
            profiles: self.chosen.clone(),
            features: plan::features(&self.profiles, &self.chosen),
        }
    }
}
