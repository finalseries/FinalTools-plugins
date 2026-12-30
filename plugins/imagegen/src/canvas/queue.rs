//! Which pictures are asked for and which come next. A press on a button makes a run: the canvas as it was then, so that what is
//! changed meanwhile is for the next press. A drawing waits for the pictures that go into it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::book::Board;
use super::graph::{Graph, Id};
use super::work::{Order, Words};
use crate::MAX_AT_ONCE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Not asked for yet: others come first, or it needs one of them.
    Queued,
    /// The words for it are said better first.
    Words,
    Asked,
    /// There is a limit for each minute: it is asked for again after so many seconds.
    Waits(u32),
}

/// One picture.
#[derive(Debug)]
struct Task {
    job: u64,
    run: u64,
    node: Id,
    state: State,
    /// The drawings whose pictures it is still to get. One that is made in the same run is taken from that run only: an
    /// older one that is still on its way is not what was asked for. Else it is None, and any one will do.
    needs: BTreeMap<Id, Option<u64>>,
    /// The pictures that one press asks of a drawing are of the same words.
    words: Arc<Words>,
    /// Set when it is not to be asked for, or not again.
    stop: Arc<AtomicBool>,
}

impl Task {
    /// Whether it waits for a picture of `node` that `run` makes.
    fn waits_for(&self, node: Id, run: u64) -> bool {
        self.needs
            .get(&node)
            .is_some_and(|of| of.is_none_or(|of| of == run))
    }
}

#[derive(Debug)]
struct Run {
    board: PathBuf,
    graph: Graph,
    /// What each box gives.
    pictures: BTreeMap<Id, String>,
    /// The drawings that have one of this run already.
    had: BTreeSet<Id>,
}

#[derive(Debug, Default)]
pub struct Queue {
    runs: BTreeMap<u64, Run>,
    /// The one that was asked for first first.
    tasks: Vec<Task>,
    next: u64,
}

/// A picture that is over, for the canvas and the drawing it is for.
#[derive(Debug, PartialEq, Eq)]
pub struct Over {
    pub board: PathBuf,
    pub node: Id,
    /// The first of its run, which is the one that counts from now on.
    pub first: bool,
    /// The drawings that needed it and get nothing now.
    pub lost: Vec<Id>,
}

/// What is going on with one drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Busy {
    pub queued: usize,
    pub words: usize,
    pub asked: usize,
    /// The shortest of the waits.
    pub waits: Option<u32>,
}

impl Busy {
    /// Something of it could still be stopped.
    pub fn can_stop(&self) -> bool {
        self.queued + self.words > 0 || self.waits.is_some()
    }
}

impl Queue {
    /// Asks for the pictures of `nodes`, which come in the order they need each other.
    pub fn add(&mut self, path: &Path, board: &Board, nodes: &[Id]) {
        self.next += 1;
        let run = self.next;
        // One that has no picture and is being made already is waited for as well.
        let here = |t: &&Task| self.runs[&t.run].board == path;
        let made: BTreeSet<Id> = self.tasks.iter().filter(here).map(|t| t.node).collect();
        let boxes = board.graph.nodes.iter();
        let pictures = boxes.filter_map(|n| Some((n.id, board.picture(n.id)?.to_string())));
        let pictures: BTreeMap<Id, String> = pictures.collect();
        for node in nodes {
            let Some(draw) = board.graph.draw(*node) else {
                continue;
            };
            let references = board.graph.references(*node).into_iter();
            let missing =
                |r: &Id| nodes.contains(r) || (made.contains(r) && !pictures.contains_key(r));
            let of = |r: Id| (r, nodes.contains(&r).then_some(run));
            let needs: BTreeMap<Id, Option<u64>> = references.filter(missing).map(of).collect();
            let words = Arc::<Words>::default();
            for _ in 0..draw.count {
                self.next += 1;
                self.tasks.push(Task {
                    job: self.next,
                    run,
                    node: *node,
                    state: State::Queued,
                    needs: needs.clone(),
                    words: words.clone(),
                    stop: Arc::default(),
                });
            }
        }
        let new = Run {
            board: path.into(),
            graph: board.graph.clone(),
            pictures,
            had: BTreeSet::new(),
        };
        self.runs.insert(run, new);
        self.tidy();
    }

    /// The next one there is room for. It counts as asked for from now on.
    pub fn next(&mut self) -> Option<Order> {
        let place = self.asked();
        if place >= MAX_AT_ONCE {
            return None;
        }
        let ready = |t: &&mut Task| t.state == State::Queued && t.needs.is_empty();
        let task = self.tasks.iter_mut().find(ready)?;
        task.state = State::Asked;
        let run = &self.runs[&task.run];
        let draw = run.graph.draw(task.node)?;
        let references = run.graph.references(task.node).into_iter();
        let picture = |id| run.pictures.get(&id).cloned();
        Some(Order {
            job: task.job,
            prompt: run.graph.prompt(task.node),
            lane: draw.lane,
            params: draw.params(),
            words: draw.rewrite.then(|| task.words.clone()),
            clear: draw.clear,
            paint: draw.paint.clone(),
            recipe: run.graph.recipe(task.node, picture),
            references: references.map(|r| picture(r).unwrap_or_default()).collect(),
            place,
            stop: task.stop.clone(),
        })
    }

    /// How it goes with one that was given out.
    pub fn goes(&mut self, job: u64, state: State) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.job == job) {
            task.state = state;
        }
    }

    /// One is over: `file` is its picture, if there is one.
    pub fn over(&mut self, job: u64, file: Option<&str>) -> Option<Over> {
        let at = self.tasks.iter().position(|t| t.job == job)?;
        let Task { run: of, node, .. } = self.tasks.remove(at);
        let board = self.runs[&of].board.clone();
        let first = file.is_some() && self.runs.get_mut(&of)?.had.insert(node);
        let mut lost = Vec::new();
        if let Some(file) = file {
            for t in &mut self.tasks {
                let run = self.runs.get_mut(&t.run)?;
                if t.job > job && run.board == board && t.waits_for(node, of) {
                    t.needs.remove(&node);
                    run.pictures.insert(node, file.into());
                }
            }
        } else {
            self.lose(&board, node, &mut lost);
        }
        self.tidy();
        Some(Over {
            board,
            node,
            first,
            lost,
        })
    }

    /// No picture of `node` came. What needs one goes as well, unless another one is still on its way.
    fn lose(&mut self, board: &Path, node: Id, lost: &mut Vec<Id>) {
        let runs = &self.runs;
        let here = |t: &Task| runs[&t.run].board == board;
        let mut gone = BTreeSet::new();
        let mut kept = Vec::new();
        for t in std::mem::take(&mut self.tasks) {
            // Those are in the order they were asked for, so what it could wait for is before it.
            let hope = |k: &Task| k.node == node && here(k) && t.waits_for(node, k.run);
            if here(&t) && t.needs.contains_key(&node) && !kept.iter().any(hope) {
                gone.insert(t.node);
            } else {
                kept.push(t);
            }
        }
        self.tasks = kept;
        for id in gone {
            if !lost.contains(&id) {
                lost.push(id);
            }
            self.lose(board, id, lost);
        }
    }

    /// Whatever was not sent yet is not: all of it, or what is for one drawing with what waits for that. Gives how many those
    /// are, and the drawings that get nothing now.
    pub fn stop(&mut self, of: Option<(&Path, Id)>) -> (usize, Vec<Id>) {
        let runs = &self.runs;
        let meant = |t: &Task| of.is_none_or(|(b, id)| t.node == id && runs[&t.run].board == b);
        let before = self.tasks.len();
        let mut others = 0;
        for t in self.tasks.iter().filter(|t| meant(t)) {
            // One that was sent comes all the same, but is not asked for again.
            t.stop.store(true, Ordering::Relaxed);
            others += usize::from(matches!(t.state, State::Words | State::Waits(_)));
        }
        let runs = &self.runs;
        self.tasks.retain(|t| {
            let meant = of.is_none_or(|(b, id)| t.node == id && runs[&t.run].board == b);
            t.state != State::Queued || !meant
        });
        let mut lost = Vec::new();
        if let Some((board, id)) = of {
            self.lose(board, id, &mut lost);
        }
        let all = before - self.tasks.len() + others;
        self.tidy();
        (all, lost)
    }

    fn tidy(&mut self) {
        let tasks = &self.tasks;
        self.runs.retain(|n, _| tasks.iter().any(|t| t.run == *n));
    }

    fn asked(&self) -> usize {
        let queued = |t: &&Task| t.state == State::Queued;
        self.tasks.len() - self.tasks.iter().filter(queued).count()
    }

    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Something of all this could still be stopped.
    pub fn can_stop(&self) -> bool {
        self.tasks.iter().any(|t| t.state != State::Asked)
    }

    pub fn busy(&self, board: &Path, node: Id) -> Option<Busy> {
        let of = |t: &&Task| t.node == node && self.runs[&t.run].board == board;
        let mut busy = Busy::default();
        for t in self.tasks.iter().filter(of) {
            match t.state {
                State::Queued => busy.queued += 1,
                State::Words => busy.words += 1,
                State::Asked => busy.asked += 1,
                State::Waits(n) => busy.waits = Some(busy.waits.map_or(n, |w| w.min(n))),
            }
        }
        (busy != Busy::default()).then_some(busy)
    }

    /// Whether anything of this canvas is still to come.
    pub fn has(&self, board: &Path) -> bool {
        self.runs.values().any(|r| r.board == board)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::book::tests::made;
    use crate::canvas::graph::tests::draw;

    /// A drawing, one that goes on from it, and one more from that.
    fn row() -> (Board, [Id; 3]) {
        let mut g = Graph::default();
        let ids = [("一", 0.), ("二", 1.), ("三", 2.)].map(|(t, x)| g.add(x, 0., draw(t)));
        g.link(ids[0], ids[1]).unwrap();
        g.link(ids[1], ids[2]).unwrap();
        (Board::new(g), ids)
    }

    fn path() -> PathBuf {
        "one".into()
    }

    #[test]
    fn one_after_the_other_and_each_gets_the_one_before() {
        let (board, [a, b, c]) = row();
        let mut q = Queue::default();
        q.add(&path(), &board, &[a, b, c]);
        let first = q.next().unwrap();
        assert_eq!((first.prompt.as_str(), first.references.len()), ("一", 0));
        assert!(q.next().is_none(), "the others need it");
        assert_eq!(q.busy(&path(), a).unwrap().asked, 1);
        assert_eq!(q.busy(&path(), b).unwrap().queued, 1);
        let over = q.over(first.job, Some("a.png")).unwrap();
        assert!(over.first && over.lost.is_empty());
        let second = q.next().unwrap();
        assert_eq!(second.references, ["a.png"]);
        // As the canvas says it once the picture is there.
        let mut now = board.clone();
        now.results
            .entry(a)
            .or_default()
            .add(made("a.png", ""), true);
        assert_eq!(second.recipe, now.recipe(b));
        q.over(second.job, Some("b.png"));
        let third = q.next().unwrap();
        assert_eq!(third.references, ["b.png"]);
        q.over(third.job, Some("c.png"));
        assert!(q.is_empty() && q.runs.is_empty());
    }

    #[test]
    fn what_needed_one_that_failed_goes_unless_another_one_comes() {
        let (mut board, [a, b, c]) = row();
        let mut q = Queue::default();
        q.add(&path(), &board, &[a, b, c]);
        let first = q.next().unwrap();
        let over = q.over(first.job, None).unwrap();
        assert_eq!((over.lost, q.len()), (vec![b, c], 0));

        board.graph.draw_mut(a).unwrap().count = 2;
        q.add(&path(), &board, &[a, b, c]);
        let (first, second) = (q.next().unwrap(), q.next().unwrap());
        assert!(q.over(first.job, None).unwrap().lost.is_empty());
        assert!(q.next().is_none());
        assert!(q.over(second.job, Some("a.png")).unwrap().first);
        assert_eq!(q.next().unwrap().references, ["a.png"]);
    }

    #[test]
    fn the_first_one_of_a_press_counts_and_there_is_a_limit() {
        let (mut board, [a, ..]) = row();
        board.graph.draw_mut(a).unwrap().count = 4;
        let mut q = Queue::default();
        for _ in 0..3 {
            q.add(&path(), &board, &[a]);
        }
        let all: Vec<_> = std::iter::from_fn(|| q.next()).collect();
        assert_eq!((all.len(), all[7].place), (MAX_AT_ONCE, 7));
        let first = |q: &mut Queue, n: usize| q.over(all[n].job, Some("x")).unwrap().first;
        assert!(first(&mut q, 1) && !first(&mut q, 0));
        assert!(first(&mut q, 4), "of the next press");
        assert_eq!(q.next().unwrap().place, 5);
    }

    #[test]
    fn one_that_is_on_its_way_is_waited_for_and_not_made_twice() {
        let (board, [a, b, _]) = row();
        let mut q = Queue::default();
        q.add(&path(), &board, &[a]);
        let first = q.next().unwrap();
        // The canvas leaves out what is being made already.
        q.add(&path(), &board, &[b]);
        q.add(Path::new("other"), &board, &[a]);
        assert_eq!(q.next().unwrap().prompt, "一", "of the other canvas");
        assert!(q.next().is_none());
        q.over(first.job, Some("a.png"));
        assert_eq!(q.next().unwrap().references, ["a.png"]);
        assert!(q.has(Path::new("other")) && q.has(&path()));
    }

    #[test]
    fn one_of_an_older_press_is_not_taken_for_one_of_this() {
        let (board, [a, b, c]) = row();
        let mut q = Queue::default();
        q.add(&path(), &board, &[b]);
        let old = q.next().unwrap();
        // What goes into it was changed, so it is made once more.
        q.add(&path(), &board, &[a, b, c]);
        let first = q.next().unwrap();
        assert_eq!(first.prompt, "一");
        assert!(q.over(old.job, Some("old.png")).unwrap().first);
        assert!(q.next().is_none(), "both wait for the new ones");
        q.over(first.job, Some("a.png"));
        let second = q.next().unwrap();
        assert_eq!(second.references, ["a.png"]);
        q.over(second.job, Some("new.png"));
        assert_eq!(q.next().unwrap().references, ["new.png"]);

        // Nor is there hope in the older one when the new one fails.
        let mut q = Queue::default();
        q.add(&path(), &board, &[b]);
        let old = q.next().unwrap();
        q.add(&path(), &board, &[a, b, c]);
        let first = q.next().unwrap();
        assert_eq!(q.over(first.job, None).unwrap().lost, [b, c]);
        assert_eq!(q.len(), 1);
        assert!(q.over(old.job, Some("old.png")).unwrap().first);
        assert!(q.is_empty());
    }

    #[test]
    fn only_what_was_not_sent_is_stopped() {
        let (board, [a, b, c]) = row();
        let mut q = Queue::default();
        q.add(&path(), &board, &[a, b, c]);
        let first = q.next().unwrap();
        assert!(!q.busy(&path(), a).unwrap().can_stop());
        assert!(q.busy(&path(), b).unwrap().can_stop());
        assert_eq!(q.stop(None), (2, vec![]));
        assert_eq!(q.len(), 1);
        q.goes(first.job, State::Waits(9));
        assert_eq!(q.busy(&path(), a).unwrap().waits, Some(9));
        assert_eq!(q.stop(None).0, 1);
        assert!(first.stop.load(Ordering::Relaxed));
        q.over(first.job, None);
        q.add(&path(), &board, &[a]);
        assert!(!q.next().unwrap().stop.load(Ordering::Relaxed));
    }

    #[test]
    fn one_drawing_is_stopped_with_what_waits_for_it() {
        let (board, [a, b, c]) = row();
        let mut q = Queue::default();
        q.add(&path(), &board, &[a]);
        q.add(Path::new("other"), &board, &[a, b, c]);
        q.add(&path(), &board, &[b, c]);
        let first = q.next().unwrap();
        q.goes(first.job, State::Words);
        assert_eq!(q.stop(Some((&path(), b))), (2, vec![c]));
        assert_eq!(q.len(), 4, "the other canvas goes on");
        assert_eq!(q.stop(Some((&path(), a))).0, 1);
        assert!(first.stop.load(Ordering::Relaxed));
    }
}
