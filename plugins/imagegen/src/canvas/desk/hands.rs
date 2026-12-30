//! What the mouse and the keys do.

use gpui::{
    ExternalPaths, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    ScrollDelta, ScrollEvent,
};

use super::*;
use crate::canvas::graph::LEAST;
use crate::canvas::layout::{Area, NEAR};

/// The mouse has to go so far before anything moves.
pub(super) const SLACK: f32 = 4.;
/// How near a press is to a link that is on it.
const BY: f32 = 8.;

pub(super) fn pair(at: Point<Pixels>) -> (f32, f32) {
    (f32::from(at.x), f32::from(at.y))
}

impl Desk {
    fn world(&self, at: Point<Pixels>) -> (f32, f32) {
        self.view.world(pair(at))
    }

    // On the empty canvas.

    pub(super) fn press(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        self.card = None;
        cx.notify();
        let at = self.world(e.position);
        match e.button {
            MouseButton::Left if !self.space => {}
            MouseButton::Right => {
                return self.card = Some((Card::Add { at, with: None }, e.position));
            }
            MouseButton::Left | MouseButton::Middle => return self.pan(e),
            _ => return,
        }
        if let Some(link) = self.link_at(at) {
            (self.picked, self.link) = (Vec::new(), Some(link));
        } else if e.click_count == 2 {
            self.card = Some((Card::Add { at, with: None }, e.position));
        } else if e.modifiers.shift || e.modifiers.control {
            let was = self.picked.clone();
            self.hold = Some(Hold::Frame {
                from: at,
                to: at,
                was,
            });
        } else {
            (self.picked, self.link) = (Vec::new(), None);
            self.pan(e);
        }
    }

    fn pan(&mut self, e: &MouseDownEvent) {
        self.hold = Some(Hold::Pan {
            from: e.position,
            was: self.view,
        });
    }

    fn link_at(&self, at: (f32, f32)) -> Option<Link> {
        let links = self.board.graph.links.iter();
        let away = |l: &Link| Some(layout::away(layout::ends(&self.board, *l)?, at));
        let near = links.filter_map(|l| Some((*l, away(l)?)));
        let near = near.min_by(|a, b| a.1.total_cmp(&b.1))?;
        (near.1 * self.view.k <= BY).then_some(near.0)
    }

    // On a box.

    pub(super) fn press_box(
        &mut self,
        id: Id,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        cx.notify();
        self.card = None;
        if self.space || e.button == MouseButton::Middle {
            return self.pan(e);
        }
        window.focus(&self.focus, cx);
        let has = self.picked.contains(&id);
        if e.modifiers.shift || e.modifiers.control {
            if has {
                return self.picked.retain(|p| *p != id);
            }
            self.link = None;
            self.picked.push(id);
        } else if !has {
            self.pick(id);
        }
        self.link = None;
        if e.button == MouseButton::Right {
            self.card = Some((Card::Box(id), e.position));
            return;
        }
        let graph = &self.board.graph;
        let place = |id: &Id| graph.node(*id).map(|n| (n.id, n.x, n.y));
        self.hold = Some(Hold::Boxes {
            from: self.world(e.position),
            was: self.picked.iter().filter_map(place).collect(),
            moved: false,
        });
    }

    /// A press on what is typed: the box is the one that is picked, and does not move.
    pub(super) fn press_text(&mut self, id: Id, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.card = None;
        if self.picked != [id] {
            self.pick(id);
            cx.notify();
        }
    }

    pub(super) fn press_edge(&mut self, id: Id, e: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.pick(id);
        if let Some(Kind::Words { w, h, .. }) = self.board.graph.node(id).map(|n| &n.kind) {
            self.hold = Some(Hold::Edge {
                id,
                from: self.world(e.position),
                was: (*w, *h),
                moved: false,
            });
        }
        cx.notify();
    }

    pub(super) fn press_socket(
        &mut self,
        id: Id,
        socket: Socket,
        e: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        self.card = None;
        let graph = &self.board.graph;
        let into = match socket {
            Socket::Out => Vec::new(),
            Socket::Words => graph.words(id),
            Socket::Pictures => graph.references(id),
        };
        let at = self.world(e.position);
        // What goes into it is taken by its end.
        let (id, socket, loose) = match into.last() {
            Some(from) => (
                *from,
                Socket::Out,
                Some(Link {
                    from: *from,
                    to: id,
                }),
            ),
            None => (id, socket, None),
        };
        self.hold = Some(Hold::Wire(Wire {
            id,
            socket,
            from: at,
            at,
            loose,
        }));
        cx.notify();
    }

    /// The box a wire would go to from there: the one that is there, or whose socket is near.
    pub(super) fn aim(&self, wire: &Wire) -> Option<Id> {
        let near = |id: &Id| {
            let node = self.board.graph.node(*id)?;
            let sockets = match wire.socket {
                Socket::Out => &[Socket::Words, Socket::Pictures][..],
                _ => &[Socket::Out][..],
            };
            let mut all = sockets.iter();
            all.find(|s| {
                let at = layout::socket(&self.board, node, **s);
                at.is_some_and(|p| (p.0 - wire.at.0).hypot(p.1 - wire.at.1) <= 2. * NEAR)
            })
        };
        let over = layout::over(&self.board, wire.at);
        let over = over.or_else(|| self.ids().into_iter().find(|id| near(id).is_some()));
        over.filter(|id| *id != wire.id)
    }

    /// The link that a wire would become there.
    pub(super) fn would_be(&self, wire: &Wire) -> Option<Link> {
        let other = self.aim(wire)?;
        Some(match wire.socket {
            Socket::Out => Link {
                from: wire.id,
                to: other,
            },
            _ => Link {
                from: other,
                to: wire.id,
            },
        })
    }

    /// Why that is none. The one that is taken off is not in the way.
    pub(super) fn refuses(&self, wire: &Wire, link: Link) -> Option<&'static str> {
        if wire.loose == Some(link) {
            return None;
        }
        let words = self.board.graph.is_words(link.from);
        match wire.socket {
            Socket::Words if !words => return Some("这里接「提示词」节点"),
            Socket::Pictures if words => return Some("这里接图片，或另一张生成的图"),
            _ => {}
        }
        let mut graph;
        let graph = match wire.loose {
            Some(loose) => {
                graph = self.board.graph.clone();
                graph.unlink(loose);
                &graph
            }
            None => &self.board.graph,
        };
        graph.refuses(link.from, link.to)
    }

    // On the way. These hear of the mouse wherever it is.

    pub(super) fn drag(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let at = self.world(e.position);
        let k = self.view.k;
        let far = |from: (f32, f32)| (at.0 - from.0).hypot(at.1 - from.1) * k > SLACK;
        let Some(mut hold) = self.hold.take() else {
            return;
        };
        if e.pressed_button.is_none() {
            // It was let go where nobody saw it.
            self.hold = Some(hold);
            return self.release(e.position, None, cx);
        }
        match &mut hold {
            Hold::Pan { from, was } => {
                let by = pair(e.position - *from);
                self.fit = false;
                (self.view.x, self.view.y) = (was.x - by.0 / k, was.y - by.1 / k);
            }
            Hold::Boxes { from, was, moved } => {
                if !*moved && far(*from) {
                    *moved = true;
                    self.keep(cx);
                }
                if *moved {
                    let by = (at.0 - from.0, at.1 - from.1);
                    for (id, x, y) in was.iter() {
                        if let Some(node) = self.board.graph.node_mut(*id) {
                            (node.x, node.y) = ((x + by.0).round(), (y + by.1).round());
                        }
                    }
                }
            }
            Hold::Frame { from, to, was } => {
                *to = at;
                let frame = Area::between(*from, at);
                let mut picked = was.clone();
                for node in &self.board.graph.nodes {
                    let meets = layout::area(&self.board, node).meets(&frame);
                    if meets && !picked.contains(&node.id) {
                        picked.push(node.id);
                    }
                }
                self.picked = picked;
            }
            Hold::Wire(wire) => wire.at = at,
            Hold::Edge {
                id,
                from,
                was,
                moved,
            } => {
                if !*moved && far(*from) {
                    *moved = true;
                    self.keep(cx);
                }
                let node = self.board.graph.node_mut(*id).map(|n| &mut n.kind);
                if let (true, Some(Kind::Words { w, h, .. })) = (*moved, node) {
                    *w = (was.0 + at.0 - from.0).max(LEAST.0).round();
                    *h = (was.1 + at.1 - from.1).max(LEAST.1).round();
                }
            }
        }
        self.hold = Some(hold);
        cx.notify();
    }

    /// `window` is there when it was let go, and not lost.
    pub(super) fn release(
        &mut self,
        at: Point<Pixels>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        cx.notify();
        match hold {
            Hold::Pan { was, .. } => {
                if was != self.view {
                    self.changed(cx);
                }
            }
            Hold::Boxes { moved, .. } | Hold::Edge { moved, .. } => {
                if moved {
                    self.changed(cx);
                }
            }
            Hold::Frame { .. } => {}
            Hold::Wire(wire) => {
                if let Some(window) = window {
                    self.end_wire(&wire, at, window, cx);
                }
            }
        }
    }

    fn end_wire(
        &mut self,
        wire: &Wire,
        place: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (at, from) = (wire.at, wire.from);
        let moved = (at.0 - from.0).hypot(at.1 - from.1) * self.view.k > SLACK;
        if let Some(link) = self.would_be(wire).filter(|_| moved) {
            if wire.loose == Some(link) {
                return;
            }
            if let Some(why) = self.refuses(wire, link) {
                return self.say(why, cx);
            }
            self.keep(cx);
            if let Some(loose) = wire.loose {
                self.board.graph.unlink(loose);
            }
            let _ = self.board.graph.link(link.from, link.to);
            return self.changed(cx);
        }
        match (wire.loose, wire.socket) {
            (Some(loose), _) if moved => {
                self.keep(cx);
                self.board.graph.unlink(loose);
                self.changed(cx);
            }
            (Some(_), _) => {}
            // Only a drawing takes something, so there is nothing to choose.
            (None, Socket::Out) if moved => {
                let kind = Kind::Draw(self.usual());
                let y = layout::HEAD + layout::ROWS[0] / 2.;
                let with = Some((wire.id, Socket::Out));
                self.add(kind, (at.0, at.1 - y), with, window, cx);
            }
            (None, Socket::Out) => self.go_on(wire.id, window, cx),
            (None, Socket::Words) => {
                let at = self.left_of(wire.id, at, moved, WORDS);
                let with = Some((wire.id, Socket::Words));
                self.add(Self::new_words(), at, with, window, cx);
            }
            (None, Socket::Pictures) => {
                let with = Some((wire.id, Socket::Pictures));
                self.card = Some((Card::Add { at, with }, place));
                cx.notify();
            }
        }
    }

    /// Where a box goes that is made for a socket on the left: where the wire was let go, or beside.
    pub(super) fn left_of(
        &self,
        id: Id,
        at: (f32, f32),
        moved: bool,
        size: (f32, f32),
    ) -> (f32, f32) {
        match self.board.graph.node(id) {
            Some(node) if !moved || at.0 > node.x - size.0 / 4. => {
                layout::free(&self.board, (node.x - BESIDE - size.0, node.y), size)
            }
            _ => (at.0 - size.0, at.1 - layout::HEAD / 2.),
        }
    }

    pub(super) fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        if self.large.is_some() || self.asks {
            return;
        }
        self.card = None;
        self.fit = false;
        let by = pair(e.delta.pixel_delta(gpui::px(24.)));
        match e.delta {
            // Two fingers move it, and with Ctrl they zoom, as elsewhere.
            ScrollDelta::Pixels(_) if !e.modifiers.control => {
                self.view.x -= by.0 / self.view.k;
                self.view.y -= by.1 / self.view.k;
            }
            _ if e.modifiers.shift => self.view.x -= (by.0 + by.1) / self.view.k,
            _ => self.view.zoom(pair(e.position), (by.1 * 0.0028).exp()),
        }
        self.changed(cx);
    }

    pub(super) fn zoom(&mut self, by: f32, cx: &mut Context<Self>) {
        self.fit = false;
        self.view.zoom((self.room.0 / 2., self.room.1 / 2.), by);
        self.changed(cx);
    }

    pub(super) fn fit_all(&mut self, cx: &mut Context<Self>) {
        (self.fit, self.new) = (true, true);
        self.changed(cx);
    }

    pub(super) fn drop_files(
        &mut self,
        paths: &ExternalPaths,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let at = self.world(at);
        let to = layout::over(&self.board, at).filter(|id| !self.board.graph.is_words(*id));
        let corner = (at.0 - layout::PICTURE / 2., at.1 - layout::HEAD / 2.);
        self.add_files(paths.paths().to_vec(), to, Some(corner), cx);
    }

    // The keys.

    pub(super) fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let m = &k.modifiers;
        if m.alt || m.platform {
            return;
        }
        let writes = self.writes(window, cx);
        let key = k.key.as_str();
        if self.asks || self.large.is_some() {
            match (key, self.large) {
                ("escape", _) => (self.asks, self.large) = (false, None),
                ("left", Some(id)) => self.turn(id, false, cx),
                ("right", Some(id)) => self.turn(id, true, cx),
                _ => return,
            }
            cx.stop_propagation();
            return cx.notify();
        }
        match (m.control, key) {
            (_, "escape") => {
                if self.card.take().is_none() && self.hold.take().is_none() && !writes {
                    (self.picked, self.link) = (Vec::new(), None);
                }
                window.focus(&self.focus, cx);
                cx.notify();
            }
            (true, "enter") if m.shift => self.draw_all(cx),
            (true, "enter") => {
                let draws = |id: &Id| self.board.graph.draw(*id).is_some();
                match self.picked.iter().copied().find(draws) {
                    Some(id) => self.draw(id, window, cx),
                    None => self.say("先选一个「生成」节点", cx),
                }
            }
            (true, "z") => self.step(!m.shift, cx),
            (true, "y") => self.step(false, cx),
            (true, "=" | "+") => self.zoom(1.25, cx),
            (true, "-") => self.zoom(0.8, cx),
            (true, "0") => self.fit_all(cx),
            (true, "d") => self.double(cx),
            (true, "v") => self.paste(window, cx),
            _ if writes => return,
            (false, "delete" | "backspace") => self.remove(cx),
            (true, "a") => {
                self.picked = self.ids();
                cx.notify();
            }
            (true, "c") => match self.picked[..] {
                [id] if self.board.picture(id).is_some() => self.copy_picture(id, cx),
                _ => return,
            },
            (false, "f") => self.fit_all(cx),
            (false, "space") => self.space = true,
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn key_up(&mut self, e: &KeyUpEvent, cx: &mut Context<Self>) {
        if e.keystroke.key == "space" && self.space {
            self.space = false;
            cx.notify();
        }
    }
}
