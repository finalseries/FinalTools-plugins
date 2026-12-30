//! What the mouse and the keys do.

use gpui::{
    ExternalPaths, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollDelta,
    ScrollEvent,
};

use super::*;

/// The mouse has to go so far before anything moves.
const SLACK: f32 = 4.;
/// How near a press is to a link that is on it.
const BY: f32 = 8.;

fn pair(at: Point<Pixels>) -> (f32, f32) {
    (f32::from(at.x), f32::from(at.y))
}

fn far(from: Point<Pixels>, to: Point<Pixels>) -> bool {
    let (x, y) = pair(to - from);
    x.hypot(y) > SLACK
}

impl Desk {
    fn world(&self, at: Point<Pixels>) -> (f32, f32) {
        self.eye.world(pair(at))
    }

    /// Whoever moves the canvas by hand sees it move at once.
    fn moved_by_hand(&mut self, cx: &mut Context<Self>) {
        let View { x, y, k } = self.view;
        self.moves.put(Key::ViewX, -x * k);
        self.moves.put(Key::ViewY, -y * k);
        self.moves.put(Key::ViewK, k);
        self.eye = self.view;
        self.fit = false;
        self.changed(cx);
    }

    // On the empty canvas.

    pub(super) fn press(&mut self, e: &MouseDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        self.shelf.adds = false;
        let open = self.menu.take().is_some();
        match e.button {
            MouseButton::Left if open => {}
            MouseButton::Left => {
                let at = self.world(e.position);
                if let Some(link) = self.link_at(at) {
                    (self.picked, self.link) = (Vec::new(), Some(link));
                } else if e.modifiers.shift || e.modifiers.control {
                    let was = self.picked.clone();
                    self.hold = Some(Hold::Frame {
                        from: at,
                        to: at,
                        was,
                    });
                } else {
                    self.pan(e);
                }
            }
            MouseButton::Middle => self.pan(e),
            MouseButton::Right if !self.board.graph.nodes.is_empty() => {
                self.pick_none();
                self.toggle(Menu::Add, cx);
            }
            _ => {}
        }
    }

    fn pan(&mut self, e: &MouseDownEvent) {
        // It stops where it is if it was on its way.
        self.hold = Some(Hold::Pan {
            from: e.position,
            was: self.eye,
            moved: false,
        });
    }

    fn link_at(&self, at: (f32, f32)) -> Option<Link> {
        let links = self.board.graph.links.iter();
        let away = |l: &Link| Some(layout::away(layout::ends(&self.board, *l)?, at));
        let near = links.filter_map(|l| Some((*l, away(l)?)));
        let near = near.min_by(|a, b| a.1.total_cmp(&b.1))?;
        (near.1 * self.eye.k <= BY).then_some(near.0)
    }

    // On a box.

    pub(super) fn press_box(
        &mut self,
        id: Id,
        e: &MouseDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        cx.notify();
        self.menu = None;
        self.shelf.adds = false;
        let has = self.picked.contains(&id);
        match e.button {
            MouseButton::Right => {
                if !has || self.picked.len() > 1 {
                    self.pick(id);
                }
                return self.toggle(Menu::More, cx);
            }
            MouseButton::Middle => return self.pan(e),
            _ => {}
        }
        if e.click_count == 2 {
            return self.enlarge(id, cx);
        }
        let graph = &self.board.graph;
        let place = |id: &Id| graph.node(*id).map(|n| (n.id, n.x, n.y));
        let was = if has {
            self.picked.iter().filter_map(place).collect()
        } else {
            place(&id).into_iter().collect()
        };
        self.hold = Some(Hold::Boxes {
            id,
            more: e.modifiers.shift || e.modifiers.control,
            from: self.world(e.position),
            was,
            moved: false,
        });
    }

    /// On the button that goes on from a box: a press makes one beside it, and it can be pulled elsewhere.
    pub(super) fn press_out(&mut self, id: Id, e: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.menu = None;
        let at = self.world(e.position);
        self.hold = Some(Hold::Wire(Wire { id, from: at, at }));
        cx.notify();
    }

    /// The box that gets what is held, if it is let go now.
    pub(super) fn aimed(&self) -> Option<Id> {
        match self.hold.as_ref()? {
            Hold::Wire(wire) => {
                let over = layout::over(&self.board, wire.at)?;
                let refuses = self.board.graph.refuses(wire.id, over);
                refuses.is_none().then_some(over)
            }
            Hold::Shelf {
                at, moved: true, ..
            } if !self.on_shelf(*at) => self.takes(self.world(*at)),
            _ => None,
        }
    }

    /// The box there that a picture can be laid on.
    fn takes(&self, at: (f32, f32)) -> Option<Id> {
        layout::over(&self.board, at).filter(|id| !self.board.graph.is_words(*id))
    }

    fn on_shelf(&self, at: Point<Pixels>) -> bool {
        f32::from(at.x) < self.shelf.wide()
    }

    // On the way. These hear of the mouse wherever it is.

    pub(super) fn drag(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        if e.pressed_button.is_none() {
            // It was let go where nobody saw it.
            return self.release(e.position, false, cx);
        }
        if matches!(self.hold, Some(Hold::Paint)) {
            return self.stroke_goes(e.position, cx);
        }
        let at = self.world(e.position);
        let k = self.eye.k;
        let Some(mut hold) = self.hold.take() else {
            return;
        };
        match &mut hold {
            Hold::Pan { from, was, moved } => {
                *moved |= far(*from, e.position);
                if *moved {
                    let by = pair(e.position - *from);
                    self.view = View {
                        x: was.x - by.0 / k,
                        y: was.y - by.1 / k,
                        k,
                    };
                    self.moved_by_hand(cx);
                }
            }
            Hold::Boxes {
                id,
                from,
                was,
                moved,
                ..
            } => {
                let by = (at.0 - from.0, at.1 - from.1);
                if !*moved && by.0.hypot(by.1) * k > SLACK {
                    *moved = true;
                    self.keep(cx);
                    self.board.graph.raise(*id);
                }
                if *moved {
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
                self.link = None;
            }
            Hold::Wire(wire) => wire.at = at,
            Hold::Shelf {
                from, at, moved, ..
            } => {
                *moved |= far(*from, e.position);
                *at = e.position;
            }
            Hold::Paint => {}
        }
        self.hold = Some(hold);
        cx.notify();
    }

    /// `seen`: it was let go there, and not lost.
    pub(super) fn release(&mut self, at: Point<Pixels>, seen: bool, cx: &mut Context<Self>) {
        let Some(hold) = self.hold.take() else {
            return;
        };
        cx.notify();
        match hold {
            Hold::Pan { moved, .. } => {
                if !moved && seen {
                    self.pick_none();
                }
            }
            Hold::Boxes { moved: true, .. } => self.changed(cx),
            Hold::Boxes { id, more, .. } if seen => {
                if !more {
                    self.pick(id);
                    self.reveal(id);
                } else if self.picked.contains(&id) {
                    self.picked.retain(|p| *p != id);
                } else {
                    self.link = None;
                    self.picked.push(id);
                }
            }
            Hold::Wire(wire) if seen => self.end_wire(&wire, cx),
            Hold::Shelf {
                files, moved: true, ..
            } => {
                if seen && !self.on_shelf(at) {
                    let at = self.world(at);
                    (self.shelf.picking, self.shelf.adds) = (false, false);
                    self.shelf.picks.clear();
                    self.add_files(files, self.takes(at), Some(at), cx);
                }
            }
            Hold::Shelf { files, more, .. } if seen => {
                if let Some(file) = files.into_iter().next() {
                    self.press_on_shelf(file, more, cx);
                }
            }
            _ => {}
        }
    }

    fn end_wire(&mut self, wire: &Wire, cx: &mut Context<Self>) {
        let (at, from) = (wire.at, wire.from);
        let moved = (at.0 - from.0).hypot(at.1 - from.1) * self.eye.k > SLACK;
        if !moved {
            self.go_on(wire.id, String::new(), None, cx);
            return;
        }
        match layout::over(&self.board, at) {
            // Back where it came from.
            Some(id) if id == wire.id => {}
            Some(id) => {
                if let Some(why) = self.board.graph.refuses(wire.id, id) {
                    return self.say(why, cx);
                }
                self.keep(cx);
                let _ = self.board.graph.link(wire.id, id);
                self.changed(cx);
            }
            None => {
                self.go_on(wire.id, String::new(), Some(at), cx);
            }
        }
    }

    /// Something lies over all of the canvas.
    fn covered(&self) -> bool {
        self.large.is_some() || self.sheet.is_some() || self.asks
    }

    pub(super) fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Self>) {
        if self.covered() || self.board.graph.nodes.is_empty() {
            return;
        }
        self.menu = None;
        self.view = self.eye;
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
        self.moved_by_hand(cx);
    }

    fn zoom(&mut self, by: f32, cx: &mut Context<Self>) {
        let room = self.clear_room();
        self.fit = false;
        self.view
            .zoom((room.x + room.w / 2., room.y + room.h / 2.), by);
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
        if self.covered() {
            return;
        }
        let at = self.world(at);
        self.add_files(paths.paths().to_vec(), self.takes(at), Some(at), cx);
    }

    // The keys.

    /// The box has the keys all the time. As long as nobody has typed in it, some are for what is picked.
    pub(super) fn first_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let k = &e.keystroke;
        let m = &k.modifiers;
        let field = self.field.read(cx);
        let here = self.field.focus_handle(cx).is_focused(window) && !field.composes();
        if !here || !self.fresh || m.alt || m.platform || self.large.is_some() {
            return;
        }
        let has = !self.picked.is_empty() || self.link.is_some();
        match (m.control, k.key.as_str()) {
            // At the end of the text it does nothing else. The other one does, as long as there is a text.
            (false, "delete") if has => self.remove(cx),
            (false, "backspace") if has && field.text().is_empty() => self.remove(cx),
            (false, "space") => match self.one() {
                Some(id) if self.board.picture(id).is_some() => self.enlarge(id, cx),
                _ => return,
            },
            (true, "a") if field.text().is_empty() => {
                (self.picked, self.link) = (self.ids(), None);
                cx.notify();
            }
            // The caret is moved: what comes next is about the text.
            (_, "left" | "right" | "up" | "down" | "home" | "end" | "a") => {
                self.fresh = false;
                return;
            }
            _ => return,
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    pub(super) fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let m = &k.modifiers;
        if m.alt || m.platform || self.field.read(cx).composes() {
            return;
        }
        let key = k.key.as_str();
        let paints = self.large.as_ref().is_some_and(Large::paints);
        if self.covered() {
            match (m.control, key) {
                (_, "escape") if self.asks => self.asks = false,
                _ if self.asks => return,
                (_, "escape") if self.sheet.is_some() => self.leave_sheet(cx),
                _ if self.sheet.is_some() => return,
                (_, "escape") => self.step_out(cx),
                (true, "z") if paints => self.paint_back(cx),
                _ if paints => return,
                (_, "space" | "enter") => self.leave_large(cx),
                (_, "left") => self.turn_large(false, cx),
                (_, "right") => self.turn_large(true, cx),
                _ => return,
            }
            cx.stop_propagation();
            return cx.notify();
        }
        match (m.control, key) {
            (_, "escape") => self.escape(window, cx),
            (true, "enter") if m.shift => self.draw_all(cx),
            (true, "enter") => self.send(window, cx),
            (true, "z") => self.step(!m.shift, cx),
            (true, "y") => self.step(false, cx),
            (true, "=" | "+") => self.zoom(1.25, cx),
            (true, "-") => self.zoom(0.8, cx),
            (true, "0") => self.fit_all(cx),
            (true, "d") => self.double(cx),
            (true, "v") => self.paste(cx),
            (true, "c") => match self.one() {
                Some(id) if self.board.picture(id).is_some() => {
                    self.copy_picture(self.own_file(id), cx);
                }
                _ => return,
            },
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Out of the last thing that was begun.
    fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.menu.take().is_some() || self.hold.take().is_some() {
            return;
        }
        if self.shelf.picking || self.shelf.adds {
            (self.shelf.picking, self.shelf.adds) = (false, false);
            self.shelf.picks.clear();
        } else if self.shelf.find.focus_handle(cx).is_focused(window) {
            window.focus(&self.field.focus_handle(cx), cx);
        } else {
            self.pick_none();
        }
    }
}
