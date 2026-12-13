use crate::manifest::{self, Feature, Features, Package, Profile};
use crate::oobe::{BarMode, Effect, Input, Link, Oobe, Problem, Step};
use crate::plan::{self, Queue, State, MAX_TRIES};
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

const BASE: &str = include_str!("../../../../rootfs/system/profiles/base.profile");
const STUDENT: &str = include_str!("../../../../rootfs/system/profiles/student.profile");
const DEVELOPER: &str = include_str!("../../../../rootfs/system/profiles/developer.profile");
const MUSIC: &str = include_str!("../../../../rootfs/system/profiles/music.profile");
const CATALOG: &str = include_str!("../../../../rootfs/system/store-catalog.json");

fn shipped() -> Vec<Profile> {
    let (list, bad) = manifest::load_all([("developer", DEVELOPER), ("music", MUSIC), ("base", BASE), ("student", STUDENT)]);
    assert!(bad.is_empty(), "{bad:?}");
    list
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn shipped_manifests_read_and_sort() {
    let l = shipped();
    let ids: Vec<&str> = l.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["base", "student", "developer", "music"]);
    assert!(l[0].required && !l[1].required && !l[2].required && !l[3].required);
    assert!(l[3].packages.contains(&Package::Store(String::from("justchords"))));
    assert!(l[3].packages.contains(&Package::Store(String::from("audacity"))));
    assert!(l[3].packages.contains(&Package::Store(String::from("musescore"))));
    assert_eq!(l[1].name, "School Kit");
    assert!(l[0].packages.is_empty(), "Base installs nothing");
    assert!(l[1].features.has(Feature::Focus) && l[1].features.has(Feature::Ocr));
    assert!(l[2].features.has(Feature::FilesGit) && !l[2].features.has(Feature::Focus));
    assert!(l[2].packages.contains(&Package::Deb(String::from("git"))));
}

#[test]
fn store_packages_are_in_the_catalog() {
    for p in shipped() {
        for pkg in &p.packages {
            if let Package::Store(id) = pkg {
                let needle = alloc::format!("\"id\": \"{id}\"");
                assert!(CATALOG.contains(&needle), "{}: {id} is not in the store's catalog", p.id);
            }
        }
    }
}

#[test]
fn manifest_errors_name_the_line() {
    let e = manifest::parse("id=x\nname=X\nicon=a\nsummary=b\nfeature=volare\n").unwrap_err();
    assert_eq!((e.line, e.what.as_str()), (5, "funzione sconosciuta: volare"));
    let e = manifest::parse("id=x\nid=y\n").unwrap_err();
    assert_eq!(e.line, 2);
    let e = manifest::parse("id=x\nname=X\nicon=a\nsummary=b\ndeb=Bad Name\n").unwrap_err();
    assert_eq!(e.line, 5);
    let e = manifest::parse("id=x\nname=X\nicon=a\nsummary=b\ncolour=red\n").unwrap_err();
    assert_eq!(e.what, "chiave sconosciuta: colour");
    let e = manifest::parse("id=x\nname=X\n").unwrap_err();
    assert_eq!((e.line, e.what.as_str()), (0, "manca icon"));
    assert_eq!(manifest::parse("id=Bad\n").unwrap_err().line, 1);
    assert!(manifest::parse("id=x\nname=X\nicon=a\nsummary=b\nrequired=forse\n").is_err());
}

#[test]
fn load_all_needs_one_required_profile_and_unique_ids() {
    let (_, bad) = manifest::load_all([("s", STUDENT)]);
    assert_eq!(bad.len(), 1);
    let (list, bad) = manifest::load_all([("b", BASE), ("b2", BASE), ("s", STUDENT)]);
    assert_eq!(list.len(), 2);
    assert_eq!(bad[0].0, "b2");
}

#[test]
fn features_round_trip_and_skip_unknown() {
    let mut f = Features::NONE;
    f.add(Feature::Focus);
    f.add(Feature::SshKeys);
    assert_eq!(f.to_text(), "focus,ssh-keys");
    assert_eq!(Features::parse("focus, ssh-keys,teleport"), f);
}

#[test]
fn plan_is_ordered_deduplicated_and_skips_installed() {
    let l = shipped();
    let chosen = plan::chosen(&l, &["developer", "student", "nope"]);
    assert_eq!(chosen, s(&["base", "student", "developer"]));
    let installed = |p: &Package| *p == Package::Store(String::from("evince"));
    let p = plan::plan(&l, &chosen, installed);
    assert_eq!(p.first(), Some(&Package::Store(String::from("libreoffice"))));
    assert!(!p.contains(&Package::Store(String::from("evince"))));
    let mut sorted = p.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), p.len());
    let f = plan::features(&l, &chosen);
    assert!(f.has(Feature::Focus) && f.has(Feature::Inspector) && f.has(Feature::DiskUsage));
    // Base alone: nothing.
    assert!(plan::plan(&l, &plan::chosen(&l, &[]), |_| false).is_empty());
}

#[test]
fn queue_one_at_a_time_retries_then_gives_up() {
    let a = Package::Deb(String::from("git"));
    let b = Package::Store(String::from("geany"));
    let mut q = Queue::new(vec![a.clone(), b.clone()]);
    assert_eq!(q.take_next(), Some(a.clone()));
    assert_eq!(q.take_next(), None, "one at a time");
    assert_eq!(q.progress().label(), "Installo 1 di 2");
    q.finish(&a, Err(String::from("rete")));
    // The failed one waits for the others.
    assert_eq!(q.take_next(), Some(b.clone()));
    q.finish(&b, Ok(()));
    for _ in 1..MAX_TRIES {
        assert_eq!(q.take_next(), Some(a.clone()));
        q.finish(&a, Err(String::from("rete")));
    }
    assert_eq!(q.take_next(), None);
    let p = q.progress();
    assert!(p.over());
    assert_eq!((p.done, p.failed, p.permille()), (1, 1, 1000));
    assert_eq!(p.label(), "Un programma non si è installato");
    assert_eq!(q.failures(), vec![(a.clone(), String::from("rete"))]);
    q.retry(&a);
    assert_eq!(q.take_next(), Some(a));
}

#[test]
fn queue_survives_a_restart() {
    let a = Package::Deb(String::from("git"));
    let b = Package::Store(String::from("geany"));
    let c = Package::Store(String::from("jq"));
    let mut q = Queue::new(vec![a.clone(), b.clone(), c.clone()]);
    q.take_next();
    q.finish(&a, Err(String::from("server\noccupato")));
    q.take_next();
    q.finish(&b, Ok(()));
    // c is running when the computer goes off.
    assert_eq!(q.take_next(), Some(c.clone()));
    let text = q.to_text();
    assert_eq!(text, "deb:git failed 1 server occupato\nstore:geany done\nstore:jq waiting\n");
    let mut r = Queue::parse(&(text + "rubbish\nstore:jq done\n"));
    assert_eq!(r.entries().len(), 3);
    assert_eq!(r.entries()[0].state, State::Failed { tries: 1, why: String::from("server occupato") });
    assert_eq!(r.take_next(), Some(c));
    r.extend(vec![b, Package::Deb(String::from("tig"))]);
    assert_eq!(r.entries().len(), 4);
}

#[test]
fn an_empty_queue_is_over() {
    let q = Queue::new(Vec::new());
    assert!(q.progress().over());
    assert_eq!(q.progress().label(), "Profili pronti");
}

/// Up to a step, with the account filled in.
fn to(o: &mut Oobe, step: Step) {
    o.account.name = String::from("Alex");
    o.account.device = String::from("PC di Alex");
    while o.step() != step {
        o.handle(Input::Next).unwrap();
    }
}

#[test]
fn account_and_device_block_moving_on() {
    let mut o = Oobe::new(shipped(), true);
    while o.step() != Step::Account {
        o.handle(Input::Next).unwrap();
    }
    assert_eq!(o.handle(Input::Next), Err(Problem::NoName));
    o.account.name = String::from("  ");
    assert_eq!(o.problem(), Some(Problem::NoName));
    o.account.name = String::from("Alex");
    o.account.password = String::from("a");
    assert_eq!(o.handle(Input::Next), Err(Problem::PasswordsDiffer));
    o.account.confirm = String::from("a");
    o.handle(Input::Next).unwrap();
    assert_eq!(o.step(), Step::Device);
    assert_eq!(o.handle(Input::Next), Err(Problem::NoDeviceName));
    // Back is never blocked.
    o.handle(Input::Back).unwrap();
    assert_eq!(o.step(), Step::Account);
}

#[test]
fn link_step_turns_link_on_and_puts_it_back() {
    let mut o = Oobe::new(shipped(), true);
    to(&mut o, Step::Appearance);
    assert_eq!(o.handle(Input::Next), Ok(vec![Effect::LinkOn]));
    assert_eq!(o.link(), &Link::Waiting);
    o.handle(Input::LinkCode { code: "123456", phone: "Pixel" }).unwrap();
    assert_eq!(o.link(), &Link::Code { code: String::from("123456"), phone: String::from("Pixel") });
    o.handle(Input::LinkCodeGone).unwrap();
    assert_eq!(o.link(), &Link::Waiting);
    // Skipped without a phone: Link as it was.
    assert_eq!(o.handle(Input::Skip), Ok(vec![Effect::LinkRestore]));
    assert_eq!(o.step(), Step::Profiles);
    // A late answer is not taken.
    o.handle(Input::LinkPaired { phone: "Pixel" }).unwrap();
    assert_eq!(o.link(), &Link::Idle);
    // Back into it, paired this time: it stays on when left.
    assert_eq!(o.handle(Input::Back), Ok(vec![Effect::LinkOn]));
    o.handle(Input::LinkPaired { phone: "Pixel" }).unwrap();
    assert_eq!(o.handle(Input::Next), Ok(vec![]));
    assert_eq!(o.handle(Input::Back), Ok(vec![]));
    assert_eq!(o.link(), &Link::Paired { phone: String::from("Pixel") });
}

#[test]
fn link_step_waits_for_the_network() {
    let mut o = Oobe::new(shipped(), false);
    to(&mut o, Step::Link);
    assert_eq!(o.link(), &Link::Offline);
    o.handle(Input::LinkCode { code: "1", phone: "x" }).unwrap();
    assert_eq!(o.link(), &Link::Offline);
    assert_eq!(o.handle(Input::Online(true)), Ok(vec![Effect::LinkOn]));
    assert_eq!(o.link(), &Link::Waiting);
    o.handle(Input::Online(false)).unwrap();
    assert_eq!(o.link(), &Link::Offline);
    // Moving on without the network needs nothing put back but Link.
    assert_eq!(o.handle(Input::Next), Ok(vec![Effect::LinkRestore]));
}

#[test]
fn profiles_toggle_and_finish() {
    let mut o = Oobe::new(shipped(), true);
    o.appearance.bar = BarMode::AutoHide;
    to(&mut o, Step::Profiles);
    assert!(o.is_chosen("base"));
    o.handle(Input::Toggle("base")).unwrap();
    assert!(o.is_chosen("base"), "Base cannot be left out");
    o.handle(Input::Toggle("developer")).unwrap();
    o.handle(Input::Toggle("student")).unwrap();
    o.handle(Input::Toggle("student")).unwrap();
    o.handle(Input::Toggle("ghost")).unwrap();
    o.handle(Input::Next).unwrap();
    assert_eq!(o.step(), Step::Done);
    let fx = o.handle(Input::Next).unwrap();
    let [Effect::Finish(out)] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!(out.profiles, s(&["base", "developer"]));
    assert!(out.features.has(Feature::DropTerminal) && !out.features.has(Feature::Focus));
    assert_eq!(out.appearance.bar, BarMode::AutoHide);
    assert_eq!(out.account.name, "Alex");
    assert_eq!(out.phone, None);
    assert!(o.finished());
    assert_eq!(o.handle(Input::Back), Ok(vec![]));
    assert_eq!(o.step(), Step::Done);
}

#[test]
fn skipping_profiles_keeps_base_only() {
    let mut o = Oobe::new(shipped(), true);
    to(&mut o, Step::Profiles);
    o.handle(Input::Toggle("student")).unwrap();
    o.handle(Input::Skip).unwrap();
    assert_eq!(o.step(), Step::Done);
    let fx = o.handle(Input::Next).unwrap();
    let [Effect::Finish(out)] = fx.as_slice() else { panic!() };
    assert_eq!(out.profiles, s(&["base"]));
}

#[test]
fn steps_and_progress() {
    assert_eq!(Step::ALL.len(), 11);
    assert_eq!(Step::Welcome.permille(), 0);
    assert_eq!(Step::Done.permille(), 1000);
    assert_eq!(Step::Link.label(), ("JustOS Link", "smartphone"));
}
