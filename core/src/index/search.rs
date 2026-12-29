//! Finding things by name, kind, size and age across every drive at once.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

use headroom_core::sys;
use memchr::memmem::Finder;

use super::tree::{Entry, ROOT, Tree, fold};
use crate::types::{Kind, Match, Query};

/// Entries one thread looks at before asking for more.
const CHUNK: u32 = 50_000;
const KNOWN: u32 = 1 << 31;

struct Wanted {
    text: String,
    words: Vec<Finder<'static>>,
    kind: Option<Kind>,
    min_size: u64,
    /// Only things last used before this moment.
    before: Option<u32>,
    limit: usize,
}

/// A drive, with what has to be worked out along its folders for this search.
struct Searched<'a> {
    tree: &'a Tree,
    /// With several words: which of them appear in a folder's name or in any folder above it. Filled in
    /// as needed, with `KNOWN` set, because most folders never matter to a search.
    words_above: Vec<AtomicU32>,
    /// With an age limit: when anything in a folder was last used.
    last_used: Vec<u32>,
}

/// Best first: ordinary places before quiet ones, then rank, folders, and newest.
type Order = (u8, Reverse<i64>, usize, u32);

#[derive(Default)]
struct Hits {
    total: usize,
    best: BinaryHeap<Order>,
}

pub fn find(trees: &[&Tree], query: &Query) -> (usize, Vec<Match>) {
    let text = fold(query.text.trim()).replace('\0', " ");
    let words: Vec<_> = text
        .split_whitespace()
        .take(31)
        .map(|w| Finder::new(w.as_bytes()).into_owned())
        .collect();
    let idle = i64::from(query.idle_days) * 86_400;
    let wanted = Wanted {
        words,
        text,
        kind: query.kind,
        min_size: query.min_size,
        before: (idle > 0).then(|| (sys::now() - idle).clamp(0, i64::from(u32::MAX)) as u32),
        limit: if query.limit == 0 { 200 } else { query.limit },
    };
    let filtered = wanted.kind.is_some() || wanted.min_size > 0 || wanted.before.is_some();
    if wanted.words.is_empty() && !filtered {
        return (0, Vec::new());
    }

    let searched: Vec<Searched> = std::thread::scope(|scope| {
        let wanted = &wanted;
        let all: Vec<_> = trees
            .iter()
            .map(|tree| (tree.len() > CHUNK).then(|| scope.spawn(|| Searched::new(tree, wanted))))
            .collect();
        all.into_iter()
            .zip(trees)
            .map(|(thread, tree)| match thread {
                Some(thread) => thread.join().expect("search thread panicked"),
                None => Searched::new(tree, wanted),
            })
            .collect()
    });

    let jobs: Vec<(usize, u32)> = trees
        .iter()
        .enumerate()
        .flat_map(|(drive, tree)| {
            (0..tree.len())
                .step_by(CHUNK as usize)
                .map(move |from| (drive, from))
        })
        .collect();
    let next = AtomicUsize::new(0);
    let all = Mutex::new(Hits::default());
    let work = || {
        let mut hits = Hits::default();
        while let Some(&(drive, from)) = jobs.get(next.fetch_add(1, Relaxed)) {
            searched[drive].search(&wanted, drive, from, &mut hits);
        }
        let mut all = all.lock().unwrap();
        all.total += hits.total;
        all.best.append(&mut hits.best);
    };
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .min(8)
        .min(jobs.len());
    if threads <= 1 {
        work();
    } else {
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(work);
            }
        });
    }

    let hits = all.into_inner().unwrap();
    let mut best = hits.best.into_sorted_vec();
    best.truncate(wanted.limit);
    (
        hits.total,
        best.into_iter()
            .map(|(_, _, drive, id)| trees[drive].to_match(id))
            .collect(),
    )
}

impl<'a> Searched<'a> {
    fn new(tree: &'a Tree, wanted: &Wanted) -> Self {
        let mut words_above = Vec::new();
        if wanted.words.len() > 1 {
            words_above.resize_with(tree.entries.len(), AtomicU32::default);
        }
        let mut last_used = Vec::new();
        if wanted.before.is_some() {
            last_used = vec![0u32; tree.entries.len()];
            for (id, entry) in tree.entries.iter().enumerate().skip(1).rev() {
                if entry.alive() {
                    let used = last_used[id].max(entry.used);
                    last_used[id] = used;
                    let up = &mut last_used[entry.parent as usize];
                    *up = used.max(*up);
                }
            }
        }
        Self {
            tree,
            words_above,
            last_used,
        }
    }

    fn search(&self, wanted: &Wanted, drive: usize, from: u32, hits: &mut Hits) {
        let tree = self.tree;
        let to = (from + CHUNK).min(tree.len());
        if wanted.words.is_empty() {
            for id in from.max(ROOT + 1)..to {
                let entry = tree.get(id);
                if self.passes(wanted, id, entry) {
                    hits.add(wanted, drive, id, entry, "");
                }
            }
            return;
        }
        let names = tree.lower.as_bytes();
        let end = tree.span(to - 1).1;
        for (index, word) in wanted.words.iter().enumerate() {
            let (mut id, mut at) = (from, tree.span(from).0);
            while at < end {
                let Some(offset) = word.find(&names[at..end]) else {
                    break;
                };
                id = tree.entry_at(id, at + offset);
                at = tree.span(id).1 + 1;
                let entry = tree.get(id);
                if !self.passes(wanted, id, entry) {
                    continue;
                }
                let name = tree.lower_name(id);
                if wanted.words.len() > 1 {
                    let has = |word: &Finder| contains(name, word);
                    let (earlier, later) = (&wanted.words[..index], &wanted.words[index + 1..]);
                    // If an earlier word is in the name, it already led here.
                    let new = !earlier.iter().any(has) && {
                        let missing = later.iter().zip(index + 1..).filter(|(w, _)| !has(w));
                        let needed = missing.fold((1 << index) - 1, |all, (_, i)| all | 1 << i);
                        needed == 0 || needed & !self.words_from(wanted, entry.parent) == 0
                    };
                    if !new {
                        continue;
                    }
                }
                hits.add(wanted, drive, id, entry, name);
            }
        }
    }

    /// Which words appear in the name of a folder or of any folder above it.
    fn words_from(&self, wanted: &Wanted, folder: u32) -> u32 {
        let known = |id: u32| self.words_above[id as usize].load(Relaxed);
        let mut unknown = Vec::new();
        let mut at = folder;
        while at != ROOT && known(at) == 0 {
            unknown.push(at);
            at = self.tree.get(at).parent;
        }
        let mut words = known(at) | KNOWN;
        for id in unknown.into_iter().rev() {
            words |= wanted.words_in(self.tree.lower_name(id));
            self.words_above[id as usize].store(words, Relaxed);
        }
        words
    }

    fn passes(&self, wanted: &Wanted, id: u32, entry: &Entry) -> bool {
        entry.alive()
            && wanted.kind.is_none_or(|k| k == entry.kind)
            && entry.size >= wanted.min_size
            && wanted
                .before
                .is_none_or(|t| (1..=t).contains(&self.last_used[id as usize]))
    }
}

impl Wanted {
    fn words_in(&self, name: &str) -> u32 {
        let words = self.words.iter().enumerate();
        words.fold(0, |all, (i, word)| {
            all | u32::from(contains(name, word)) << i
        })
    }

    /// The best rank a name could have, from a quick look at how it starts.
    fn rank_at_best(&self, name: &str) -> u8 {
        if self.words.is_empty() {
            0
        } else if name.starts_with(&self.text) {
            u8::from(name.len() != self.text.len())
        } else {
            2
        }
    }

    fn rank(&self, name: &str) -> u8 {
        match self.rank_at_best(name) {
            2 if !self.words.iter().all(|w| starts_a_word(name, w)) => 3,
            rank => rank,
        }
    }
}

fn contains(name: &str, word: &Finder) -> bool {
    match word.needle() {
        // Much quicker in something as short as a name.
        [letter] => name.as_bytes().contains(letter),
        _ => word.find(name.as_bytes()).is_some(),
    }
}

fn starts_a_word(name: &str, word: &Finder) -> bool {
    let mut from = 0;
    while let Some(offset) = word.find(&name.as_bytes()[from..]) {
        let at = from + offset;
        if name[..at]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric())
        {
            return true;
        }
        from = at + 1;
    }
    false
}

impl Hits {
    fn add(&mut self, wanted: &Wanted, drive: usize, id: u32, entry: &Entry, name: &str) {
        self.total += 1;
        let order = |rank: u8| {
            let class = u8::from(entry.quiet()) << 4 | rank << 1 | u8::from(!entry.is_dir());
            (class, Reverse(entry.modified), drive, id)
        };
        if self.best.len() < wanted.limit {
            self.best.push(order(wanted.rank(name)));
            return;
        }
        // Short searches match a million names, nearly all of which can't make the list at any rank.
        let mut worst = self.best.peek_mut().expect("the limit is never zero");
        if order(0) < *worst && order(wanted.rank_at_best(name)) < *worst {
            let order = order(wanted.rank(name));
            if order < *worst {
                *worst = order;
            }
        }
    }
}
