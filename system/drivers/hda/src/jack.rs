//! The jacks of the analog codec: which outputs play and which microphone
//! records, from what is plugged in.
//!
//! A pin says in its default configuration what it is (speaker, headphones,
//! line out, microphone) and how it is connected: a jack, something soldered
//! inside, or nothing. A jack whose pin can sense presence, and whose
//! configuration does not forbid it, is watched: the codec sends an
//! unsolicited response when something goes in or out, and the driver also
//! looks by the clock, for the codecs that do not.
//!
//! The rules are those of Linux's auto-mute and auto-mic (`hda_generic.c`,
//! `hda_jack.c`), read as a description of what the hardware wants; the
//! verbs and bits are those of the HD Audio specification 1.0a, as
//! `include/sound/hda_verbs.h` names them.

use crate::Bus;
use alloc::vec::Vec;

const GET_PIN_SENSE: u32 = 0xF09;
const SET_UNSOLICITED_ENABLE: u32 = 0x708;
const SET_PIN_SENSE: u32 = 0x709;
const SET_PIN_CONTROL: u32 = 0x707;
const SET_EAPD: u32 = 0x70C;
/// 4-bit verb with a 16-bit payload.
const SET_AMP: u32 = 0x3;

/// Output amplifier, both channels.
const AMP_OUT: u32 = 0xB000;
const AMP_MUTE: u32 = 1 << 7;

const PINCAP_TRIGGER: u32 = 1 << 1;
const PINCAP_PRESENCE: u32 = 1 << 2;
const PINCAP_EAPD: u32 = 1 << 16;
/// Widget capability: can send unsolicited responses.
const WCAP_UNSOL: u32 = 1 << 7;

/// How long a pin is left muted around a change, to let amplifiers settle.
const BEFORE_MS: u64 = 10;
const AFTER_MS: u64 = 20;

/// A pin and what the codec says of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pin {
    pub node: u32,
    /// Audio widget capabilities.
    pub wcaps: u32,
    /// Pin capabilities.
    pub caps: u32,
    /// Configuration default.
    pub config: u32,
}

impl Pin {
    /// Port connectivity: 0 a jack, 1 nothing, 2 fixed inside, 3 both.
    pub fn connectivity(&self) -> u32 {
        self.config >> 30
    }

    /// The default device: 0 line out, 1 speaker, 2 headphones, 8 line in,
    /// 9 auxiliary, 0xA microphone.
    pub fn device(&self) -> u32 {
        self.config >> 20 & 15
    }

    /// Whether plugging into it can be seen: a jack, a pin that senses, and
    /// no "no presence detect" bit (misc, bit 0) in its configuration.
    pub fn detectable(&self) -> bool {
        matches!(self.connectivity(), 0 | 3) && self.caps & PINCAP_PRESENCE != 0 && self.config & 1 << 8 == 0
    }

    /// Whether something is plugged in (bit 31 of the pin sense). Some pins
    /// must be told to measure first.
    pub fn sense(&self, bus: &impl Bus, codec: u32) -> bool {
        if self.caps & PINCAP_TRIGGER != 0 {
            bus.command(codec, self.node, SET_PIN_SENSE << 8);
        }
        bus.command(codec, self.node, GET_PIN_SENSE << 8) & 1 << 31 != 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Inside the computer.
    Speaker,
    Headphones,
    /// A jack for loudspeakers.
    LineOut,
}

/// What an output pin is for. A "line out" soldered inside is the
/// computer's own loudspeaker.
pub fn role(pin: &Pin) -> Option<Role> {
    match pin.device() {
        0 if pin.connectivity() == 2 => Some(Role::Speaker),
        0 => Some(Role::LineOut),
        1 => Some(Role::Speaker),
        2 => Some(Role::Headphones),
        _ => None,
    }
}

/// An output pin already routed to a converter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub pin: Pin,
    pub role: Role,
    /// The pin's output amplifier's 0 dB step, if it has one.
    pub gain: Option<u8>,
}

/// Which outputs play: `plugged` says for each whether something is in its
/// jack (false where that cannot be seen). Headphones silence the line out
/// and the speakers; a line out silences the speakers.
pub fn routing(outputs: &[Output], plugged: &[bool]) -> Vec<bool> {
    let there = |role| outputs.iter().zip(plugged).any(|(o, &p)| o.role == role && p);
    let (phones, line) = (there(Role::Headphones), there(Role::LineOut));
    outputs
        .iter()
        .map(|o| match o.role {
            Role::Headphones => true,
            Role::LineOut => !phones,
            Role::Speaker => !phones && !line,
        })
        .collect()
}

/// How good an input is to record from (the lower the better): a microphone
/// plugged into a jack, then the one inside, then any other microphone, the
/// line in and the auxiliary input. `None` for what is not recorded from.
pub fn input_rank(pin: &Pin, plugged: bool) -> Option<u32> {
    if pin.connectivity() == 1 {
        return None;
    }
    match pin.device() {
        0xA if plugged && pin.detectable() => Some(0),
        0xA if pin.connectivity() == 2 => Some(1),
        0xA => Some(2),
        8 => Some(3),
        9 => Some(4),
        _ => None,
    }
}

/// The input to record from: the best, the first of equals.
pub fn pick_input(pins: &[Pin], plugged: &[bool]) -> Option<usize> {
    pins.iter().zip(plugged).enumerate().filter_map(|(i, (p, &x))| input_rank(p, x).map(|r| (r, i))).min().map(|x| x.1)
}

/// What [`Jacks::update`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// The outputs were switched.
    pub outputs: bool,
    /// Another input is the one to record from.
    pub input: Option<usize>,
}

/// The pins of the analog codec that plays, and what they do.
pub struct Jacks {
    pub codec: u32,
    outputs: Vec<Output>,
    /// Which outputs are on.
    on: Vec<bool>,
    /// The inputs that can be recorded from.
    inputs: Vec<Pin>,
    input: Option<usize>,
    headset: bool,
}

impl Jacks {
    /// `outputs` are all on, as the codec's setup leaves them.
    pub fn new(codec: u32, outputs: Vec<Output>, inputs: Vec<Pin>) -> Jacks {
        let on = alloc::vec![true; outputs.len()];
        Jacks { codec, outputs, on, inputs, input: None, headset: false }
    }

    /// Whether any jack can be seen at all: otherwise nothing is watched.
    pub fn watched(&self) -> bool {
        self.outputs.iter().map(|o| &o.pin).chain(&self.inputs).any(Pin::detectable)
    }

    /// Which outputs play.
    pub fn playing(&self) -> impl Iterator<Item = &Output> {
        self.outputs.iter().zip(&self.on).filter(|x| *x.1).map(|x| x.0)
    }

    /// The input recorded from.
    pub fn input(&self) -> Option<usize> {
        self.input
    }

    /// Whether that input is a microphone just plugged into a jack.
    pub fn headset(&self) -> bool {
        self.headset
    }

    /// The codec was just set up (at start, or after sleep): every output is
    /// on and no input chosen. Asks the watched pins to tell of changes.
    pub fn start(&mut self, bus: &impl Bus) {
        self.on.fill(true);
        self.input = None;
        let pins = self.outputs.iter().map(|o| &o.pin).chain(&self.inputs).filter(|p| p.detectable() && p.wcaps & WCAP_UNSOL != 0);
        // Tags 1 to 63, to tell the pins apart; every change makes the
        // driver look at all of them anyway.
        for (i, p) in pins.enumerate() {
            bus.command(self.codec, p.node, SET_UNSOLICITED_ENABLE << 8 | 0x80 | (i as u32 % 63 + 1));
        }
    }

    /// Looks at the jacks and switches the outputs; says which input is now
    /// the one to record from, if it changed.
    pub fn update(&mut self, bus: &impl Bus) -> Change {
        let sense = |p: &Pin| p.detectable() && p.sense(bus, self.codec);
        let plugged: Vec<bool> = self.outputs.iter().map(|o| sense(&o.pin)).collect();
        let mics: Vec<bool> = self.inputs.iter().map(sense).collect();
        let want = routing(&self.outputs, &plugged);
        let outputs = want != self.on;
        if outputs {
            self.switch(bus, &want);
        }
        let input = pick_input(&self.inputs, &mics);
        let changed = input != self.input;
        self.input = input;
        self.headset = input.is_some_and(|i| input_rank(&self.inputs[i], mics[i]) == Some(0));
        Change { outputs, input: input.filter(|_| changed) }
    }

    fn amp(&self, bus: &impl Bus, o: &Output, mute: bool) {
        if let Some(g) = o.gain {
            let mute = if mute { AMP_MUTE } else { 0 };
            bus.command(self.codec, o.pin.node, SET_AMP << 16 | AMP_OUT | mute | g as u32);
        }
    }

    /// Changes which outputs are on, without a pop: everything that changes
    /// is muted first, what goes is turned off before what comes is turned
    /// on, and unmuted last.
    fn switch(&mut self, bus: &impl Bus, want: &[bool]) {
        let changes: Vec<(Output, bool)> =
            self.outputs.iter().zip(want.iter().zip(&self.on)).filter(|(_, (w, o))| w != o).map(|(x, (w, _))| (*x, *w)).collect();
        for (o, _) in &changes {
            self.amp(bus, o, true);
        }
        bus.sleep_ms(BEFORE_MS);
        let verb = |node, verb: u32, payload: u32| bus.command(self.codec, node, verb << 8 | payload);
        for (o, _) in changes.iter().filter(|c| !c.1) {
            verb(o.pin.node, SET_PIN_CONTROL, 0);
            if o.pin.caps & PINCAP_EAPD != 0 {
                verb(o.pin.node, SET_EAPD, 0);
            }
        }
        for (o, _) in changes.iter().filter(|c| c.1) {
            // Output on, with the headphone amplifier for headphones.
            verb(o.pin.node, SET_PIN_CONTROL, if o.role == Role::Headphones { 0xC0 } else { 0x40 });
            if o.pin.caps & PINCAP_EAPD != 0 {
                verb(o.pin.node, SET_EAPD, 2);
            }
        }
        bus.sleep_ms(AFTER_MS);
        for (o, _) in changes.iter().filter(|c| c.1) {
            self.amp(bus, o, false);
        }
        self.on = want.to_vec();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    // Pin configurations as laptops and desktops have them, from the tables
    // in Linux's patch_realtek.c (ALC256_STANDARD_PINS and the reference
    // boards of the ALC260/ALC880 families). The capabilities are put
    // together from the specification's bits, not dumped from a codec.
    const SPEAKER: u32 = 0x9017_0110;
    const PHONES: u32 = 0x0221_1020;
    const INTERNAL_MIC: u32 = 0x90A6_0140;
    const JACK_MIC: u32 = 0x03A1_1040;
    const REAR_LINE: u32 = 0x0101_4010;
    const FRONT_PHONES: u32 = 0x0221_401F;
    const REAR_MIC: u32 = 0x01A1_9C30;
    const FRONT_MIC: u32 = 0x02A1_9C40;
    const LINE_IN: u32 = 0x0181_344F;
    const UNUSED: u32 = 0x4111_11F0;

    const CAN_OUT: u32 = 1 << 4;
    const SENSES: u32 = PINCAP_PRESENCE | CAN_OUT;

    fn pin(node: u32, caps: u32, config: u32) -> Pin {
        Pin { node, wcaps: 4 << 20 | WCAP_UNSOL, caps, config }
    }

    fn out(node: u32, caps: u32, config: u32, gain: Option<u8>) -> Output {
        let pin = pin(node, caps, config);
        Output { pin, role: role(&pin).unwrap(), gain }
    }

    #[derive(Default)]
    struct Fake {
        plugged: RefCell<Vec<u32>>,
        /// Every verb sent, (node, verb), the sense reads apart.
        log: RefCell<Vec<(u32, u32)>>,
        sleeps: RefCell<Vec<usize>>,
    }

    impl Bus for Fake {
        fn command(&self, codec: u32, node: u32, v: u32) -> u32 {
            assert_eq!(codec, 0);
            if v >> 8 == GET_PIN_SENSE {
                return (self.plugged.borrow().contains(&node) as u32) << 31;
            }
            self.log.borrow_mut().push((node, v));
            0
        }
        fn sleep_ms(&self, _: u64) {
            self.sleeps.borrow_mut().push(self.log.borrow().len());
        }
        fn connections(&self, _: u32, _: u32) -> Vec<u32> {
            Vec::new()
        }
    }

    /// An ALC256 laptop: speaker 0x14, headphones 0x21, internal mic 0x12,
    /// jack mic 0x19.
    fn laptop() -> Jacks {
        let outs = vec![out(0x14, CAN_OUT | PINCAP_EAPD, SPEAKER, Some(0x40)), out(0x21, SENSES | PINCAP_EAPD | PINCAP_TRIGGER, PHONES, Some(0))];
        Jacks::new(0, outs, vec![pin(0x12, 1 << 5, INTERNAL_MIC), pin(0x19, 1 << 5 | PINCAP_PRESENCE, JACK_MIC)])
    }

    #[test]
    fn configurations_read() {
        let p = pin(0x14, SENSES, SPEAKER);
        assert_eq!((p.connectivity(), p.device(), p.detectable(), role(&p)), (2, 1, false, Some(Role::Speaker)));
        let p = pin(0x21, SENSES, PHONES);
        assert_eq!((p.connectivity(), p.device(), p.detectable(), role(&p)), (0, 2, true, Some(Role::Headphones)));
        // No presence detect bit, and a pin that cannot sense.
        assert!(!pin(0x21, SENSES, PHONES | 1 << 8).detectable());
        assert!(!pin(0x21, CAN_OUT, PHONES).detectable());
        assert!(!pin(0x21, SENSES, UNUSED).detectable());
        assert_eq!(role(&pin(0x14, SENSES, REAR_LINE)), Some(Role::LineOut));
        assert_eq!(role(&pin(0x14, SENSES, REAR_LINE & 0x3FFF_FFFF | 2 << 30)), Some(Role::Speaker));
        assert_eq!(role(&pin(0x19, SENSES, JACK_MIC)), None);
    }

    #[test]
    fn headphones_take_over_and_give_back() {
        let f = Fake::default();
        let mut j = laptop();
        assert!(j.watched());
        j.start(&f);
        // The two sensing jacks are asked to tell.
        assert_eq!(f.log.borrow().as_slice(), [(0x21, 0x70881), (0x19, 0x70882)]);
        // Nothing plugged: all on as set up, the internal microphone.
        assert_eq!(j.update(&f), Change { outputs: false, input: Some(0) });
        assert_eq!(j.update(&f), Change::default());

        f.plugged.borrow_mut().push(0x21);
        f.log.borrow_mut().clear();
        f.sleeps.borrow_mut().clear();
        assert_eq!(j.update(&f), Change { outputs: true, input: None });
        // The trigger, then mute, off, EAPD off; nothing of the headphones,
        // which were on already.
        assert_eq!(f.log.borrow().as_slice(), [(0x21, 0x70900), (0x14, 0x3_B0C0), (0x14, 0x70700), (0x14, 0x70C00)]);
        // Muted before anything is turned off.
        assert_eq!(f.sleeps.borrow().as_slice(), [2, 4]);
        assert_eq!(j.playing().map(|o| o.pin.node).collect::<Vec<_>>(), [0x21]);

        f.plugged.borrow_mut().clear();
        f.log.borrow_mut().clear();
        assert!(j.update(&f).outputs);
        assert_eq!(f.log.borrow().as_slice(), [(0x21, 0x70900), (0x14, 0x3_B0C0), (0x14, 0x70740), (0x14, 0x70C02), (0x14, 0x3_B040)]);
        assert_eq!(j.playing().count(), 2);
    }

    #[test]
    fn headset_microphone_against_the_internal_one() {
        let f = Fake::default();
        let mut j = laptop();
        j.start(&f);
        f.plugged.borrow_mut().extend([0x19, 0x21]);
        // At start with both plugged: speakers off at once, jack mic.
        assert_eq!(j.update(&f), Change { outputs: true, input: Some(1) });
        f.plugged.borrow_mut().retain(|&n| n != 0x19);
        assert_eq!(j.update(&f), Change { outputs: false, input: Some(0) });
        // After sleep everything is on again and told again.
        f.log.borrow_mut().clear();
        j.start(&f);
        assert_eq!(f.log.borrow().len(), 2);
        assert_eq!(j.update(&f), Change { outputs: true, input: Some(0) });
    }

    #[test]
    fn a_desktop() {
        let outs = vec![out(0x14, SENSES, REAR_LINE, Some(0)), out(0x1B, SENSES, FRONT_PHONES, None)];
        let mics = vec![pin(0x18, 1 << 5 | PINCAP_PRESENCE, REAR_MIC), pin(0x19, 1 << 5 | PINCAP_PRESENCE, FRONT_MIC), pin(0x1A, 1 << 5, LINE_IN)];
        let mut j = Jacks::new(0, outs, mics);
        let f = Fake::default();
        j.start(&f);
        f.plugged.borrow_mut().push(0x14);
        assert_eq!(j.update(&f), Change { outputs: false, input: Some(0) });
        // Front headphones: the loudspeakers in the line out go silent.
        f.plugged.borrow_mut().extend([0x1B, 0x19]);
        assert_eq!(j.update(&f), Change { outputs: true, input: Some(1) });
        assert_eq!(j.playing().map(|o| o.pin.node).collect::<Vec<_>>(), [0x1B]);
        f.plugged.borrow_mut().retain(|&n| n != 0x1B);
        assert!(j.update(&f).outputs);
        assert_eq!(j.playing().count(), 2);
    }

    #[test]
    fn line_out_silences_the_speaker() {
        let outs = [out(0x14, CAN_OUT, SPEAKER, None), out(0x15, SENSES, REAR_LINE, None), out(0x21, SENSES, PHONES, None)];
        assert_eq!(routing(&outs, &[false, true, false]), [false, true, true]);
        assert_eq!(routing(&outs, &[false, true, true]), [false, false, true]);
        assert_eq!(routing(&outs, &[false, false, false]), [true, true, true]);
    }

    #[test]
    fn nothing_to_watch() {
        let j = Jacks::new(0, vec![out(0x14, CAN_OUT, SPEAKER, None)], vec![pin(0x12, 1 << 5, INTERNAL_MIC)]);
        assert!(!j.watched());
        assert_eq!(pick_input(&[pin(0x1A, 0, LINE_IN), pin(0x19, 0, JACK_MIC)], &[false, false]), Some(1));
        assert_eq!(pick_input(&[pin(0x1A, 0, UNUSED)], &[false]), None);
    }
}
