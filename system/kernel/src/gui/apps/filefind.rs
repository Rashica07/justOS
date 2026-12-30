//! File's search: every file and folder under the places searched, looked
//! at a few folders at a time while the window draws (so the typing never
//! waits, however big the disk), each one compared by name as it comes in
//! (`justshell::filesearch`), and the text files read for what they say.
//!
//! What was walked stays while the search is open: a new letter typed
//! compares again what is in memory, without the disk. The bin and hidden
//! things are left out; a folder reached twice (through a link) is looked
//! into once.

use super::search;
use crate::fs;
use alloc::collections::{BTreeSet, VecDeque};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use justshell::filesearch::{self, Kind, Name, Query};

/// Folders below the places searched looked into at most (a loop that the
/// node check does not see stops here).
const MAX_DEPTH: u16 = 48;
/// Things walked at most (about 30 MiB of memory): past them the walk
/// stops, with what was found so far.
const MAX_ENTRIES: usize = 150_000;
/// What is looked for inside files from this many letters on.
const MIN_CONTENT: usize = 3;
/// A file found by what it says comes after those found by name.
const CONTENT_SCORE: i32 = 40;

/// A file or folder walked.
pub struct Entry {
    /// Its folder, in [`Finder::folders`].
    pub folder: u32,
    pub name: String,
    pub dir: bool,
    pub size: u64,
    pub modified: u64,
    /// How many folders down from the place searched.
    pub depth: u16,
    key: Name,
}

/// One thing found.
pub struct Hit {
    pub entry: usize,
    pub score: i32,
    /// The letters of the name that matched (byte ranges).
    pub marks: Vec<(usize, usize)>,
    /// Found by what it says: the line, and the words in it.
    pub says: Option<(String, (usize, usize))>,
}

pub struct Finder {
    pub folders: Vec<String>,
    pub entries: Vec<Entry>,
    queue: VecDeque<(u32, u16)>,
    /// The folders looked into already: volume and node.
    seen: BTreeSet<(String, u32)>,
    /// Not looked into: the bin (unless it is what is searched).
    skip: Vec<String>,
    query: Query,
    /// The query for inside files: whole, and its words (see
    /// [`search::fold_text`]).
    phrase: String,
    words: Vec<String>,
    kind: Kind,
    /// Entries compared with the query so far.
    scored: usize,
    /// Entries looked into for what they say so far.
    read: usize,
    /// Entries found by name (not read for what they say).
    named: BTreeSet<usize>,
    pub hits: Vec<Hit>,
    /// Folders looked into so far.
    pub looked: usize,
}

impl Finder {
    /// A search of the folders `roots` ("sys:/home", "usb:/").
    pub fn new(roots: &[String]) -> Finder {
        let mut f = Finder {
            folders: Vec::new(),
            entries: Vec::new(),
            queue: VecDeque::new(),
            seen: BTreeSet::new(),
            skip: Vec::new(),
            query: Query::default(),
            phrase: String::new(),
            words: Vec::new(),
            kind: Kind::Any,
            scored: 0,
            read: 0,
            named: BTreeSet::new(),
            hits: Vec::new(),
            looked: 0,
        };
        let bin = String::from("sys:/home/Cestino");
        if !roots.iter().any(|r| r.starts_with(&bin)) {
            f.skip.push(bin);
        }
        // The apps are the launcher's to find.
        let apps = super::appfolder::DIR;
        if !roots.iter().any(|r| r.starts_with(apps)) {
            f.skip.push(String::from(apps));
        }
        for r in roots {
            f.folders.push(String::from(r.trim_end_matches('/')));
            f.queue.push_back((f.folders.len() as u32 - 1, 0));
        }
        f
    }

    /// Something else typed, or another kind chosen: compared again, from
    /// what is in memory.
    pub fn set_query(&mut self, text: &str, kind: Kind) {
        self.query = Query::parse(text);
        self.phrase = search::fold_text(text.replace('"', "").trim());
        self.words = text.split_whitespace().map(|w| search::fold_text(w.trim_matches('"'))).filter(|w| !w.is_empty()).collect();
        self.kind = kind;
        self.scored = 0;
        self.read = 0;
        self.named.clear();
        self.hits.clear();
    }

    /// Everything walked, compared and read?
    pub fn done(&self) -> bool {
        self.queue.is_empty() && self.scored == self.entries.len() && !self.reading()
    }

    /// Still walking the folders?
    pub fn walking(&self) -> bool {
        !self.queue.is_empty()
    }

    fn reading(&self) -> bool {
        self.phrase.chars().count() >= MIN_CONTENT && self.read < self.entries.len()
    }

    /// The path of entry `i` ("sys:/home/Documenti/a.txt").
    pub fn path(&self, i: usize) -> String {
        let e = &self.entries[i];
        join(&self.folders[e.folder as usize], &e.name)
    }

    /// The folder entry `i` is in.
    pub fn folder_of(&self, i: usize) -> &str {
        &self.folders[self.entries[i].folder as usize]
    }

    /// Goes on for about `budget` nanoseconds: walks, compares, reads.
    /// True if what was found changed.
    pub fn step(&mut self, budget: u64) -> bool {
        let start = crate::time::uptime_ns();
        let over = || crate::time::uptime_ns().saturating_sub(start) > budget;
        let before = self.hits.len();
        // The folders, half the time at most.
        while let Some((folder, depth)) = self.queue.pop_front() {
            self.walk(folder, depth);
            if self.entries.len() >= MAX_ENTRIES {
                self.queue.clear();
            }
            if crate::time::uptime_ns().saturating_sub(start) > budget / 2 {
                break;
            }
        }
        // By name: cheap, all of what came.
        while self.scored < self.entries.len() {
            let i = self.scored;
            self.scored += 1;
            let e = &self.entries[i];
            if !self.kind.admits(Kind::of(&e.name, e.dir)) {
                continue;
            }
            if self.query.is_empty() {
                // Only a kind chosen: all of that kind.
                if self.kind != Kind::Any {
                    self.named.insert(i);
                    self.hits.push(Hit { entry: i, score: 0, marks: Vec::new(), says: None });
                }
            } else if let Some(m) = filesearch::score(&e.key, &self.query) {
                self.named.insert(i);
                self.hits.push(Hit { entry: i, score: m.score, marks: m.marks, says: None });
            }
        }
        // By what they say, as long as there is time.
        let mut changed = self.hits.len() != before;
        while self.reading() && !over() {
            let i = self.read;
            self.read += 1;
            let e = &self.entries[i];
            if e.dir || !search::readable(&e.name, e.size) || !self.kind.admits(Kind::of(&e.name, false)) {
                continue;
            }
            if self.named.contains(&i) {
                continue;
            }
            let path = self.path(i);
            if let Some(says) = search::file_says(&path, e.size, &self.phrase, &self.words) {
                self.hits.push(Hit { entry: i, score: CONTENT_SCORE, marks: Vec::new(), says: Some(says) });
                changed = true;
            }
        }
        if changed {
            let entries = &self.entries;
            self.hits.sort_by(|a, b| {
                let (x, y) = (&entries[a.entry], &entries[b.entry]);
                filesearch::order((a.score, x.depth as usize, x.modified, &x.name), (b.score, y.depth as usize, y.modified, &y.name))
            });
        }
        changed
    }

    /// Lists one folder: its things into the entries, its folders into
    /// the queue.
    fn walk(&mut self, folder: u32, depth: u16) {
        let dir = self.folders[folder as usize].clone();
        let Ok(p) = fs::abs(if dir.ends_with(':') { format!("{dir}/") } else { dir.clone() }.as_str()) else { return };
        let Ok(list) = fs::list_dir(&p) else { return };
        self.looked += 1;
        for (e, st) in list {
            if st.hidden || e.name.starts_with('.') {
                continue;
            }
            let path = join(&dir, &e.name);
            let is_dir = st.kind == justfs::Kind::Dir;
            if is_dir {
                if self.skip.contains(&path) {
                    continue;
                }
                let vol = String::from(path.split(':').next().unwrap_or(""));
                if depth < MAX_DEPTH && self.seen.insert((vol, st.node)) {
                    self.folders.push(path);
                    self.queue.push_back((self.folders.len() as u32 - 1, depth + 1));
                }
            }
            let key = Name::new(&e.name);
            self.entries.push(Entry { folder, name: e.name, dir: is_dir, size: st.size, modified: st.modified, depth, key });
        }
    }
}

/// `dir` + `/` + `name`, for a volume's root too ("sys:" + "a": "sys:/a").
pub fn join(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

/// Where a found thing is, as shown: "Home › Documenti › Lavoro",
/// "usb: › Foto".
pub fn place_of(folder: &str) -> String {
    let (head, rest) = match folder.strip_prefix("sys:/home") {
        Some(rest) => ("Home", rest),
        None => match folder.split_once(":/") {
            Some(("sys", rest)) => ("Sistema", rest),
            Some((vol, rest)) => (vol, rest),
            None => (folder, ""),
        },
    };
    let mut out = String::from(head);
    for part in rest.split('/').filter(|p| !p.is_empty()) {
        out.push_str(" › ");
        out.push_str(part);
    }
    out
}
