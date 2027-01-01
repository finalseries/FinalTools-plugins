//! What is on the canvas: boxes of words, pictures and drawings, and what goes from one into another. Nothing here is of
//! the screen or of a service, so all of it can be tried without either.

use std::path::PathBuf;

use lang::Text;
use serde::{Deserialize, Serialize};

use super::paint::Paint;
use super::rewrite;
use crate::api::{
    self, Lane, Params, Settings, ACCOUNT_MODEL, GEMINI_MODELS, MAX_PROMPT, MODELS, QUALITIES,
    RESOLUTIONS,
};
use crate::MAX_REFERENCES;

pub type Id = u32;

/// Pictures asked for with one press, at most.
pub const MAX_COUNT: u32 = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: Id,
    pub x: f32,
    pub y: f32,
    #[serde(flatten)]
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Kind {
    Words { text: String },
    Picture(Given),
    Draw(Draw),
}

/// A picture of the person's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Given {
    /// Its name among the canvas' own copies. None until one is chosen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// What it was called where it came from.
    #[serde(default)]
    pub name: String,
    /// In pixels.
    #[serde(default)]
    pub size: (u32, u32),
    /// The file it is a copy of, if that is one of the library's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

/// A picture that a service is to make.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draw {
    /// What is written in the box itself. It comes after the words that go into it.
    pub text: String,
    pub lane: Lane,
    pub model: String,
    /// Of a Gemini picture, its resolution.
    pub quality: String,
    /// An [`api::Shape::ratio`].
    pub shape: String,
    pub count: u32,
    /// The words are said better before they are sent, see [`rewrite`].
    #[serde(default = "yes")]
    pub rewrite: bool,
    /// With nothing behind it.
    #[serde(default)]
    pub clear: bool,
    /// What of the first picture is changed. All of it when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<Paint>,
}

fn yes() -> bool {
    true
}

impl Default for Draw {
    fn default() -> Self {
        Draw {
            text: String::new(),
            lane: Lane::Account,
            model: ACCOUNT_MODEL.into(),
            quality: QUALITIES[0].0.into(),
            shape: "auto".into(),
            count: 1,
            rewrite: true,
            clear: false,
            paint: None,
        }
    }
}

pub const SUBSCRIPTION: Text = Text::new("ChatGPT 订阅", "ChatGPT subscription");

/// Every model with who is paid for it and what the canvas calls it.
pub const OFFERED: [(Lane, &str, Text); 5] = [
    (Lane::Account, ACCOUNT_MODEL, SUBSCRIPTION),
    (
        Lane::Key,
        MODELS[0].0,
        Text::new("OpenAI 快速", "OpenAI Fast"),
    ),
    (
        Lane::Key,
        MODELS[1].0,
        Text::new("OpenAI 精细", "OpenAI Detailed"),
    ),
    (Lane::Gemini, GEMINI_MODELS[0].0, GEMINI_MODELS[0].1),
    (Lane::Gemini, GEMINI_MODELS[1].0, GEMINI_MODELS[1].1),
];

impl Draw {
    /// The qualities the service has, each with what it is called.
    pub fn qualities(&self) -> &'static [(&'static str, Text)] {
        match self.lane {
            Lane::Gemini => &RESOLUTIONS,
            Lane::Account | Lane::Key => &QUALITIES,
        }
    }

    pub fn model_name(&self) -> &str {
        let of = OFFERED.iter().find(|o| o.1 == self.model);
        of.map_or(&self.model, |o| o.2.s())
    }

    /// Another model. The quality stays where that has it, too.
    pub fn take_model(&mut self, lane: Lane, model: &str) {
        (self.lane, self.model) = (lane, model.into());
        let has = self.qualities().iter().any(|q| q.0 == self.quality);
        if !has {
            self.quality = self.qualities()[0].0.into();
        }
        self.clear &= self.params().can();
    }

    /// Somebody else pays, with the first model there is for that.
    pub fn pay_with(&mut self, lane: Lane) {
        if let Some((_, model, _)) = OFFERED.iter().find(|o| o.0 == lane) {
            self.take_model(lane, model);
        }
    }

    fn settings(&self) -> Settings {
        let mut settings = Settings {
            shape: self.shape.clone(),
            ..Settings::default()
        };
        settings.take(&self.model, "", &self.quality);
        settings
    }

    /// The shape it gets, which is the nearest one the service has.
    pub fn shape(&self) -> &'static api::Shape {
        self.settings().shape(self.lane)
    }

    pub fn params(&self) -> Params {
        self.settings().params(self.lane)
    }

    /// US dollars for all it asks for, where that is known.
    pub fn price(&self) -> Option<f64> {
        let one = api::price(&self.params())?;
        let words = if self.rewrite {
            rewrite::GEMINI_PRICE
        } else {
            0.
        };
        Some(one * f64::from(self.count) + words)
    }

    /// What an unknown or a damaged file may hold is as at the beginning.
    pub fn mend(&mut self) {
        if !OFFERED
            .iter()
            .any(|o| (o.0, o.1) == (self.lane, &self.model))
        {
            let of = OFFERED.iter().find(|o| o.0 == self.lane);
            self.model = of.map_or(ACCOUNT_MODEL, |o| o.1).into();
        }
        let (lane, model) = (self.lane, self.model.clone());
        self.take_model(lane, &model);
        self.count = self.count.clamp(1, MAX_COUNT);
        if let Some(paint) = &mut self.paint {
            paint.mend();
        }
        self.paint.take_if(|p| p.strokes.is_empty());
    }
}

/// From a box into a drawing. What goes along it is what the first one is: words, or a picture to look at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub from: Id,
    pub to: Id,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Graph {
    /// The one that lies on top last.
    pub nodes: Vec<Node>,
    /// Those into the same drawing in their order: the first picture is the one that is changed.
    pub links: Vec<Link>,
    #[serde(default)]
    last: Id,
}

impl Graph {
    pub fn node(&self, id: Id) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: Id) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn draw(&self, id: Id) -> Option<&Draw> {
        match &self.node(id)?.kind {
            Kind::Draw(draw) => Some(draw),
            _ => None,
        }
    }

    pub fn draw_mut(&mut self, id: Id) -> Option<&mut Draw> {
        match &mut self.node_mut(id)?.kind {
            Kind::Draw(draw) => Some(draw),
            _ => None,
        }
    }

    /// What is written in a box, where something can be.
    pub fn text(&self, id: Id) -> Option<&str> {
        match &self.node(id)?.kind {
            Kind::Words { text } => Some(text),
            Kind::Draw(draw) => Some(&draw.text),
            Kind::Picture(_) => None,
        }
    }

    pub fn text_mut(&mut self, id: Id) -> Option<&mut String> {
        match &mut self.node_mut(id)?.kind {
            Kind::Words { text } => Some(text),
            Kind::Draw(draw) => Some(&mut draw.text),
            Kind::Picture(_) => None,
        }
    }

    pub fn is_words(&self, id: Id) -> bool {
        matches!(self.node(id).map(|n| &n.kind), Some(Kind::Words { .. }))
    }

    /// Numbers are not used again, for what was made is known by them.
    pub fn add(&mut self, x: f32, y: f32, kind: Kind) -> Id {
        self.last += 1;
        let id = self.last;
        self.nodes.push(Node { id, x, y, kind });
        id
    }

    /// Numbers up to this one were given to boxes that are gone.
    pub fn number_from(&mut self, last: Id) {
        self.last = self.last.max(last);
    }

    pub fn last(&self) -> Id {
        self.last
    }

    pub fn raise(&mut self, id: Id) {
        if let Some(at) = self.nodes.iter().position(|n| n.id == id) {
            let node = self.nodes.remove(at);
            self.nodes.push(node);
        }
    }

    pub fn remove(&mut self, ids: &[Id]) {
        self.nodes.retain(|n| !ids.contains(&n.id));
        let gone = |id: &Id| ids.contains(id);
        self.links.retain(|l| !gone(&l.from) && !gone(&l.to));
    }

    /// Another one of each, with the links among them and those from boxes that are not. Gives the new ones.
    pub fn double(&mut self, ids: &[Id], by: f32) -> Vec<Id> {
        let mut pairs = Vec::new();
        for id in ids {
            if let Some(node) = self.node(*id).cloned() {
                pairs.push((*id, self.add(node.x + by, node.y + by, node.kind)));
            }
        }
        let new = |id: Id| pairs.iter().find(|p| p.0 == id).map(|p| p.1);
        let links: Vec<Link> = self
            .links
            .iter()
            .filter_map(|l| {
                let to = new(l.to)?;
                let from = new(l.from).unwrap_or(l.from);
                Some(Link { from, to })
            })
            .collect();
        self.links.extend(links);
        pairs.into_iter().map(|p| p.1).collect()
    }

    fn sources(&self, to: Id) -> impl Iterator<Item = Id> + '_ {
        self.links
            .iter()
            .filter(move |l| l.to == to)
            .map(|l| l.from)
    }

    /// The boxes whose pictures go into a drawing, the one that is changed first.
    pub fn references(&self, to: Id) -> Vec<Id> {
        self.sources(to).filter(|id| !self.is_words(*id)).collect()
    }

    pub fn words(&self, to: Id) -> Vec<Id> {
        self.sources(to).filter(|id| self.is_words(*id)).collect()
    }

    /// Whether `to` has something, on whatever way, of `from`.
    fn leads(&self, from: Id, to: Id) -> bool {
        let mut seen = vec![to];
        let mut at = 0;
        while let Some(id) = seen.get(at).copied() {
            if id == from {
                return true;
            }
            let new: Vec<Id> = self.sources(id).filter(|s| !seen.contains(s)).collect();
            seen.extend(new);
            at += 1;
        }
        false
    }

    /// Why the one cannot go into the other.
    pub fn refuses(&self, from: Id, to: Id) -> Option<Text> {
        self.check_link(Link { from, to }, true)
    }

    fn check_link(&self, link: Link, check_cycle: bool) -> Option<Text> {
        let Link { from, to } = link;
        if self.node(from).is_none() || self.draw(to).is_none() {
            Some(Text::new(
                "只能接到「生成」节点",
                "Only a node that creates an image can use this",
            ))
        } else if self.links.contains(&link) {
            Some(Text::new("已经连着了", "Already connected"))
        } else if check_cycle && self.leads(to, from) {
            Some(Text::new(
                "这样会绕成一圈，永远画不完",
                "This would make a loop that never finishes",
            ))
        } else if !self.is_words(from) && self.references(to).len() >= MAX_REFERENCES {
            Some(Text::new(
                "一张图最多用 4 张参考图",
                "An image can use up to 4 reference images",
            ))
        } else {
            None
        }
    }

    pub fn link(&mut self, from: Id, to: Id) -> Result<(), Text> {
        self.try_link(Link { from, to }, true)
    }

    fn try_link(&mut self, link: Link, check_cycle: bool) -> Result<(), Text> {
        match self.check_link(link, check_cycle) {
            Some(why) => Err(why),
            None => {
                self.links.push(link);
                Ok(())
            }
        }
    }

    pub fn unlink(&mut self, link: Link) {
        self.links.retain(|l| *l != link);
    }

    /// All that is asked for: the words that go into it, and then its own.
    pub fn prompt(&self, id: Id) -> String {
        let own = self.text(id).into_iter();
        let words = self.words(id);
        let parts = words.iter().filter_map(|w| self.text(*w)).chain(own);
        let parts: Vec<&str> = parts.map(str::trim).filter(|t| !t.is_empty()).collect();
        parts.join("\n")
    }

    /// Why nothing can be drawn there, whatever the others do.
    pub fn lacks(&self, id: Id) -> Option<Text> {
        let prompt = self.prompt(id);
        let empty = |r: &Id| matches!(self.node(*r).map(|n| &n.kind), Some(Kind::Picture(g)) if g.file.is_none());
        if prompt.is_empty() {
            Some(Text::new("先写下想画什么", "Describe what you want first"))
        } else if prompt.chars().count() > MAX_PROMPT {
            Some(Text::new(
                "提示词太长，最多 32000 个字符",
                "This prompt is too long. It can have up to 32,000 characters.",
            ))
        } else if self.references(id).iter().any(empty) {
            Some(Text::new(
                "接着的图片节点还没选图",
                "A connected image node doesn’t have an image yet",
            ))
        } else if self
            .draw(id)
            .is_some_and(|d| d.paint.is_some() && !d.params().can())
        {
            Some(Text::new(
                "Nano Banana Pro 不能只改涂过的地方，换个模型",
                "Nano Banana Pro can’t change just the painted area. Choose another model.",
            ))
        } else {
            None
        }
    }

    /// The drawings, each after those it needs.
    pub fn in_order(&self) -> Vec<Id> {
        let mut done = Vec::new();
        for node in &self.nodes {
            self.before(node.id, &mut done);
        }
        done
    }

    fn before(&self, id: Id, done: &mut Vec<Id>) {
        // There are no circles, so this ends.
        if self.draw(id).is_none() || done.contains(&id) {
            return;
        }
        for from in self.references(id) {
            self.before(from, done);
        }
        done.push(id);
    }

    /// What a press on one drawing makes: that one, after those it needs that have no picture yet. One that has a picture is
    /// left alone, for it may be the one that was chosen.
    pub fn plan(&self, id: Id, has: impl Fn(Id) -> bool) -> Vec<Id> {
        fn walk(graph: &Graph, id: Id, has: &dyn Fn(Id) -> bool, all: &mut Vec<Id>) {
            if graph.draw(id).is_none() || all.contains(&id) {
                return;
            }
            for from in graph.references(id) {
                if !has(from) {
                    walk(graph, from, has, all);
                }
            }
            all.push(id);
        }
        let mut all = Vec::new();
        walk(self, id, &has, &mut all);
        all
    }

    /// What there is to draw on all of the canvas: what has no picture, what was changed since it was made, and what needs one
    /// of those.
    pub fn plan_all(&self, right: impl Fn(Id) -> bool) -> Vec<Id> {
        let mut all: Vec<Id> = Vec::new();
        for id in self.in_order() {
            let needs = self.references(id).iter().any(|r| all.contains(r));
            if needs || !right(id) {
                all.push(id);
            }
        }
        all
    }

    /// What a picture is made of, as a number: another one when anything of it is changed. `picture` names what a box
    /// gives.
    pub fn recipe(&self, id: Id, picture: impl Fn(Id) -> Option<String>) -> String {
        let Some(draw) = self.draw(id) else {
            return String::new();
        };
        let p = draw.params();
        let references = self.references(id);
        let references = references.iter().map(|r| picture(*r).unwrap_or_default());
        let how = format!("{}{}", u8::from(draw.rewrite), u8::from(draw.clear));
        let parts = [self.prompt(id), p.model, p.size, p.quality, how];
        // FNV-1a, which is the same in every version of the program.
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut add = |b: u8| hash = (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        for part in parts.into_iter().chain(references) {
            for b in part.bytes().chain([0xff]) {
                add(b);
            }
        }
        draw.paint.iter().flat_map(Paint::bytes).for_each(add);
        format!("{hash:016x}")
    }

    /// A file may be damaged or changed by hand: what does not fit together goes.
    pub fn mend(&mut self) {
        let mut seen = Vec::new();
        self.nodes.retain_mut(|n| {
            let new = !seen.contains(&n.id) && n.x.is_finite() && n.y.is_finite();
            seen.push(n.id);
            match &mut n.kind {
                Kind::Draw(draw) => draw.mend(),
                Kind::Words { .. } | Kind::Picture(_) => {}
            }
            new
        });
        self.number_from(seen.into_iter().max().unwrap_or(0));
        let links = std::mem::take(&mut self.links);
        // If every saved link increases the ID, no path can return to its start.
        let check_cycle = links.iter().any(|l| l.from >= l.to);
        for link in links {
            let _ = self.try_link(link, check_cycle);
        }
    }

    /// What the canvas is known by: the first words on it, from the left.
    pub fn title(&self) -> Option<String> {
        let mut all: Vec<&Node> = self.nodes.iter().collect();
        all.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        let mut texts = all.iter().filter_map(|n| self.text(n.id)).map(str::trim);
        let text = texts.find(|t| !t.is_empty())?;
        let line = text.lines().next().unwrap_or_default();
        // As wide as 14 Chinese characters.
        let mut room = 28;
        let fits = |c: &char| {
            room -= if *c < '\u{1100}' { 1 } else { 2 };
            room >= 0
        };
        let mut short: String = line.chars().take_while(fits).collect();
        if short.len() < line.len() {
            short.push('…');
        }
        Some(short)
    }

    /// Words, a drawing of them, and one that goes on from it.
    #[cfg(test)]
    pub fn example(draw: &Draw) -> Graph {
        let mut graph = Graph::default();
        let with = |text: &str| {
            Kind::Draw(Draw {
                text: text.into(),
                count: 1,
                ..draw.clone()
            })
        };
        let text = "窗边打盹的橘猫，水彩，光线柔和".into();
        let words = graph.add(0., 76., Kind::Words { text });
        let first = graph.add(338., 0., with(""));
        let next = graph.add(692., 0., with("换成下雪的晚上，猫和构图不变"));
        graph.links = vec![
            Link {
                from: words,
                to: first,
            },
            Link {
                from: first,
                to: next,
            },
        ];
        graph
    }
}

#[cfg(test)]
pub mod tests {
    use super::super::paint::Stroke;
    use super::*;

    pub fn words(text: &str) -> Kind {
        Kind::Words { text: text.into() }
    }

    pub fn draw(text: &str) -> Kind {
        Kind::Draw(Draw {
            text: text.into(),
            ..Draw::default()
        })
    }

    fn picture(file: &str) -> Kind {
        Kind::Picture(Given {
            file: Some(file.into()),
            ..Given::default()
        })
    }

    /// Words into one drawing, that into two more, and those into a last one.
    fn diamond() -> (Graph, [Id; 5]) {
        let mut g = Graph::default();
        let ids = [
            g.add(0., 0., words("猫")),
            g.add(1., 0., draw("")),
            g.add(2., 0., draw("晚上")),
            g.add(2., 1., draw("雪")),
            g.add(3., 0., draw("都要")),
        ];
        let [w, a, b, c, d] = ids;
        for (from, to) in [(w, a), (a, b), (a, c), (c, d), (b, d)] {
            g.link(from, to).unwrap();
        }
        (g, ids)
    }

    #[test]
    fn only_what_can_be_drawn_is_linked() {
        let (mut g, [w, a, _, _, d]) = diamond();
        let count = g.links.len();
        assert!(g.link(a, w).is_err(), "words take nothing");
        assert!(g.link(w, a).is_err(), "it is there already");
        assert!(g.link(d, a).is_err() && g.link(a, a).is_err(), "a circle");
        assert!(g.link(99, a).is_err());
        assert_eq!(g.links.len(), count);
        let more: Vec<Id> = (0..3)
            .map(|n| g.add(0., 0., picture(&n.to_string())))
            .collect();
        g.link(more[0], d).unwrap();
        g.link(more[1], d).unwrap();
        assert!(g.link(more[2], d).is_err(), "four pictures at most");
        g.link(w, d).expect("words do not count");
    }

    #[test]
    fn what_cannot_be_is_said_in_english_too() {
        lang::with(lang::Lang::En, || {
            let (mut g, [w, a, _, _, d]) = diamond();
            let new = g.add(0., 0., Kind::Draw(Draw::default()));
            let lost = g.add(0., 0., Kind::Picture(Given::default()));
            g.link(lost, a).unwrap();
            let said = [
                g.refuses(a, w),
                g.refuses(w, a),
                g.refuses(d, a),
                g.lacks(new),
                g.lacks(a),
            ];
            for said in said {
                let said = said.unwrap();
                assert!(!lang::has_chinese(&said), "{said}");
            }
            for (_, _, name) in OFFERED {
                assert!(!lang::has_chinese(&name), "{name}");
            }
        });
    }

    #[test]
    fn a_prompt_is_the_words_in_their_order_and_then_its_own() {
        let mut g = Graph::default();
        let to = g.add(0., 0., draw(" 自己的 "));
        for text in ["一", "  ", "二\n三"] {
            let from = g.add(0., 0., words(text));
            g.link(from, to).unwrap();
        }
        assert_eq!(g.prompt(to), "一\n二\n三\n自己的");
        assert_eq!(g.lacks(to), None);
        let none = g.add(0., 0., Kind::Picture(Given::default()));
        g.link(none, to).unwrap();
        assert!(g.lacks(to).unwrap().contains("还没选图"));
        let empty = g.add(0., 0., draw(" \n"));
        assert!(g.lacks(empty).is_some());
        *g.text_mut(empty).unwrap() = "长".repeat(MAX_PROMPT + 1);
        assert!(g.lacks(empty).unwrap().contains("太长"));
    }

    #[test]
    fn what_is_needed_is_drawn_before_and_what_is_there_is_left_alone() {
        let (g, [_, a, b, c, d]) = diamond();
        assert_eq!(g.plan(d, |_| false), [a, c, b, d]);
        assert_eq!(g.plan(d, |id| id == a), [c, b, d]);
        assert_eq!(g.plan(d, |_| true), [d], "a press draws another one");
        assert_eq!(g.plan(d, |id| id != a), [d], "nothing is needed of it");
        assert!(g.plan_all(|_| true).is_empty());
        assert_eq!(g.plan_all(|id| id != b), [b, d]);
        let all = g.plan_all(|id| id != a);
        assert_eq!(all.len(), 4);
        assert_eq!((all[0], all[3]), (a, d));
    }

    #[test]
    fn a_recipe_is_another_one_when_anything_is() {
        let (mut g, [w, a, b, c, d]) = diamond();
        let made = |id: Id| Some(id.to_string());
        let recipe = |g: &Graph| g.recipe(d, made);
        let first = recipe(&g);
        assert_eq!(first, recipe(&g));
        g.node_mut(d).unwrap().x = 500.;
        *g.text_mut(w).unwrap() = "狗".into();
        assert_eq!(
            first,
            recipe(&g),
            "what is farther away counts by its picture"
        );
        g.links.reverse();
        assert_eq!(g.references(d), [b, c]);
        assert_ne!(first, recipe(&g), "another one is changed");
        g.links.reverse();
        assert_eq!(first, recipe(&g));
        assert_ne!(first, g.recipe(d, |id| Some(format!("{id} new"))));
        g.draw_mut(d).unwrap().count = 3;
        assert_eq!(first, recipe(&g));
        g.draw_mut(d).unwrap().shape = "1:1".into();
        assert_ne!(first, recipe(&g));
        g.draw_mut(d).unwrap().shape = "auto".into();
        assert_eq!(first, recipe(&g));
        let changes: [fn(&mut Draw); 3] = [
            |d| d.rewrite = false,
            |d| d.clear = true,
            |d| d.paint = Some(painted()),
        ];
        for change in changes {
            let mut g = g.clone();
            change(g.draw_mut(d).unwrap());
            assert_ne!(first, recipe(&g));
        }
        assert_ne!(g.recipe(a, made), g.recipe(b, made));
    }

    fn painted() -> Paint {
        let stroke = Stroke {
            r: 0.1,
            points: vec![(0.5, 0.5)],
        };
        Paint {
            of: "a.png".into(),
            strokes: vec![stroke],
        }
    }

    #[test]
    fn what_a_model_cannot_do_is_not_asked_of_it() {
        let mut g = Graph::default();
        let id = g.add(0., 0., draw("猫"));
        let draw = g.draw_mut(id).unwrap();
        (draw.clear, draw.paint) = (true, Some(painted()));
        draw.take_model(Lane::Gemini, GEMINI_MODELS[0].0);
        assert!(draw.clear);
        assert_eq!(g.lacks(id), None);
        let draw = g.draw_mut(id).unwrap();
        draw.take_model(Lane::Gemini, GEMINI_MODELS[1].0);
        assert!(!draw.clear);
        assert!(g.lacks(id).unwrap().contains("涂过"));
    }

    #[test]
    fn the_price_is_of_all_that_is_asked_for() {
        let mut draw = Draw::default();
        assert_eq!(draw.price(), None, "a subscription has none");
        draw.take_model(Lane::Gemini, GEMINI_MODELS[1].0);
        (draw.count, draw.rewrite) = (3, false);
        let plain = draw.price().unwrap();
        assert!((plain - 0.402).abs() < 1e-9);
        draw.rewrite = true;
        assert!(draw.price().unwrap() > plain);
    }

    #[test]
    fn another_model_keeps_the_quality_it_has_too() {
        let mut draw = Draw {
            quality: "high".into(),
            ..Draw::default()
        };
        assert_eq!(draw.params().quality, "high");
        draw.take_model(Lane::Key, MODELS[1].0);
        let p = draw.params();
        assert_eq!(
            (p.model.as_str(), p.quality.as_str()),
            (MODELS[1].0, "high")
        );
        draw.take_model(Lane::Gemini, GEMINI_MODELS[1].0);
        assert_eq!(draw.quality, "1K");
        draw.quality = "4K".into();
        draw.shape = "21:9".into();
        let p = draw.params();
        assert_eq!((p.size.as_str(), p.quality.as_str()), ("21:9", "4K"));
        assert!(api::price(&p).is_some());
        draw.take_model(Lane::Account, ACCOUNT_MODEL);
        assert_eq!(draw.quality, "auto");
        assert_eq!(draw.shape().ratio, "16:9", "the nearest one it has");
        for (lane, model, name) in OFFERED {
            draw.take_model(lane, model);
            assert_eq!(
                (draw.params().model.as_str(), draw.model_name()),
                (model, name.s())
            );
        }
    }

    #[test]
    fn a_double_has_what_goes_into_it() {
        let (mut g, [w, a, b, _, d]) = diamond();
        let new = g.double(&[a, b], 30.);
        assert_eq!(new.len(), 2);
        assert_eq!(g.words(new[0]), [w]);
        assert_eq!(g.references(new[1]), [new[0]], "the double of the first");
        assert_eq!(
            g.references(d).len(),
            2,
            "what it goes into has the old one only"
        );
        g.remove(&[a]);
        assert!(g.links.iter().all(|l| l.from != a && l.to != a));
        assert!(g.add(0., 0., words("")) > *new.last().unwrap());
    }

    #[test]
    fn mending_forward_links_keeps_input_order_and_limits() {
        let mut g = Graph::default();
        let first = g.add(0., 0., words("一"));
        let second = g.add(0., 0., words("二"));
        let [a, b, c, d, e] = ["a", "b", "c", "d", "e"].map(|f| g.add(0., 0., picture(f)));
        let to = g.add(0., 0., draw(""));
        g.raise(first);
        g.links = [0, c, second, c, a, d, b, e, first]
            .map(|from| Link { from, to })
            .into();
        g.links.push(Link { from: first, to: a });
        g.links.push(Link { from: a, to: 99 });

        g.mend();
        assert_eq!(
            g.links,
            [c, second, a, d, b, first].map(|from| Link { from, to })
        );
        assert_eq!(g.references(to), [c, a, d, b]);
        assert_eq!(g.prompt(to), "二\n一");
    }

    #[test]
    fn a_saved_back_edge_can_make_a_later_forward_link_a_cycle() {
        let mut g = Graph::default();
        let [a, b, c] = ["a", "b", "c"].map(|text| g.add(0., 0., draw(text)));
        let back = Link { from: c, to: a };
        let next = Link { from: a, to: b };
        g.links = vec![back, next, Link { from: b, to: c }];
        g.mend();
        assert_eq!(g.links, [back, next]);
        assert!(g.refuses(b, c).is_some());
        assert!(g.link(b, c).is_err());

        g.links = vec![next, Link { from: c, to: c }];
        g.mend();
        assert_eq!(g.links, [next]);
    }

    #[test]
    fn a_damaged_graph_is_mended() {
        let (g, [_, a, .., d]) = diamond();
        let mut text = serde_json::to_value(&g).unwrap();
        assert_eq!(serde_json::from_value::<Graph>(text.clone()).unwrap(), g);
        let links = text["links"].as_array_mut().unwrap();
        links.push(serde_json::json!({"from": d, "to": a}));
        links.push(serde_json::json!({"from": 77, "to": a}));
        text["last"] = 0.into();
        text["nodes"][1]["model"] = "gone".into();
        text["nodes"][1]["count"] = 900.into();
        let twice = text["nodes"][2].clone();
        text["nodes"].as_array_mut().unwrap().push(twice);
        let mut read: Graph = serde_json::from_value(text).unwrap();
        read.mend();
        assert_eq!(read.links, g.links);
        assert_eq!(read.nodes.len(), 5);
        assert_eq!(read.last(), 5);
        let draw = read.draw(a).unwrap();
        assert_eq!(
            (draw.model.as_str(), draw.count),
            (ACCOUNT_MODEL, MAX_COUNT)
        );
    }

    #[test]
    fn a_canvas_is_called_by_its_first_words() {
        assert_eq!(Graph::default().title(), None);
        let example = Graph::example(&Draw::default());
        assert_eq!(example.title().unwrap(), "窗边打盹的橘猫，水彩，光线柔…");
        assert_eq!(example.plan_all(|_| false).len(), 2);
        assert!(example
            .nodes
            .iter()
            .all(|n| example.lacks(n.id).is_none() || example.is_words(n.id)));
    }
}
