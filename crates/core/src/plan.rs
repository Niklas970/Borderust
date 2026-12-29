//! Where all screens of all computers stand on the desk, and how the mouse
//! gets from one to the other.
//!
//! The desktop of a computer has its own idea of how its monitors lie next to
//! each other. Here they can stand elsewhere, for example with the screen of
//! another computer between them.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{
    identity::Fingerprint,
    protocol::Edge,
    screen::{Passage, Point, Rect, Side},
};

/// A computer, or nothing for this one.
pub type Who = Option<Fingerprint>;

/// So much of the shorter side touches at least when a screen is put down.
const LEAST_CONTACT: f64 = 0.2;
/// Screens closer than this to a common line are put there, compared to the
/// length of the side.
const MAGNET: f64 = 0.15;
/// So many monitors that are gone are kept for each computer, because a laptop
/// often comes back to the same desk.
const REMEMBERED: usize = 12;

/// A monitor on the desk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placed {
    #[serde(default, with = "as_text", skip_serializing_if = "Option::is_none")]
    pub who: Who,
    /// Its upper left corner on the desk.
    pub x: i32,
    pub y: i32,
    /// Connected when it was seen last.
    pub present: bool,
    /// What its own computer says about it.
    pub monitor: Rect,
}

impl Placed {
    pub fn area(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            ..self.monitor
        }
    }

    fn shift(&mut self, (x, y): (i32, i32)) {
        self.x += x;
        self.y += y;
    }

    fn is(&self, who: Who, monitor: &Rect) -> bool {
        self.who == who && self.monitor == *monitor
    }
}

/// A place at which the mouse goes from one computer to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Way {
    pub from: Who,
    pub exit: Side,
    pub to: Who,
    pub entrance: Side,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    /// When the user moved something last, in seconds since 1970. The newest
    /// plan counts on all computers.
    pub changed: u64,
    /// The mouse only leaves where two screens touch, not along the whole
    /// side.
    pub touching: bool,
    screens: Vec<Placed>,
}

/// The far end of `rect` in the direction of `edge`, one past the last pixel.
fn border(rect: &Rect, edge: Edge) -> i32 {
    match edge {
        Edge::Left => rect.x,
        Edge::Right => rect.x + rect.width,
        Edge::Top => rect.y,
        Edge::Bottom => rect.y + rect.height,
    }
}

/// Start and length along `edge`.
fn along(rect: &Rect, edge: Edge) -> (i32, i32) {
    match edge {
        Edge::Left | Edge::Right => (rect.y, rect.height),
        Edge::Top | Edge::Bottom => (rect.x, rect.width),
    }
}

/// Length across `edge`.
fn depth(rect: &Rect, edge: Edge) -> i32 {
    match edge {
        Edge::Left | Edge::Right => rect.width,
        Edge::Top | Edge::Bottom => rect.height,
    }
}

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height
}

/// The common part of both spans, as start and end.
fn common(a: (i32, i32), b: (i32, i32)) -> Option<(i32, i32)> {
    let (start, end) = (a.0.max(b.0), (a.0 + a.1).min(b.0 + b.1));
    (start < end).then_some((start, end))
}

/// Where `b` touches `edge` of `a`.
fn contact(a: &Rect, edge: Edge, b: &Rect) -> Option<(i32, i32)> {
    let touches = border(a, edge) == border(b, edge.opposite());
    touches.then(|| common(along(a, edge), along(b, edge)))?
}

fn bounds<'a>(rects: impl IntoIterator<Item = &'a Rect>) -> Option<Rect> {
    rects.into_iter().copied().reduce(|a, b| {
        let (x, y) = (a.x.min(b.x), a.y.min(b.y));
        Rect {
            x,
            y,
            width: (a.x + a.width).max(b.x + b.width) - x,
            height: (a.y + a.height).max(b.y + b.height) - y,
        }
    })
}

/// The starts of a span of `length` next to `side`, best first: close to
/// `wish`, or flush with one of the ends.
fn beside(side: (i32, i32), length: i32, wish: i32) -> [i32; 3] {
    let (start, end) = (side.0, side.0 + side.1 - length);
    let middle = i32::midpoint(start, end);
    let least = (f64::from(side.1.min(length)) * LEAST_CONTACT).ceil() as i32;
    let wish = wish.clamp(side.0 - length + least, side.0 + side.1 - least);
    let near = [middle, start, end];
    let near = near.into_iter().min_by_key(|line| (line - wish).abs());
    let caught =
        near.filter(|line| f64::from((line - wish).abs()) < f64::from(side.1.max(length)) * MAGNET);
    [caught.unwrap_or(wish), start, end]
}

/// The upper left corner of `rect`, put at `edge` of `at`.
fn next_to(at: &Rect, edge: Edge, rect: &Rect, along: i32) -> (i32, i32) {
    let across = match edge {
        Edge::Left | Edge::Top => border(at, edge) - depth(rect, edge),
        Edge::Right | Edge::Bottom => border(at, edge),
    };
    match edge {
        Edge::Left | Edge::Right => (across, along),
        Edge::Top | Edge::Bottom => (along, across),
    }
}

/// How far to move something by `length` in the direction of `edge`.
fn towards(edge: Edge, length: i32) -> (i32, i32) {
    match edge {
        Edge::Left => (-length, 0),
        Edge::Right => (length, 0),
        Edge::Top => (0, -length),
        Edge::Bottom => (0, length),
    }
}

impl Plan {
    pub fn new(changed: u64, touching: bool, screens: Vec<Placed>) -> Self {
        Self {
            changed,
            touching,
            screens,
        }
    }

    /// What stands on the desk now.
    pub fn screens(&self) -> impl Iterator<Item = &Placed> + Clone {
        self.screens.iter().filter(|s| s.present)
    }

    pub fn monitors(&self, who: Who) -> Vec<Rect> {
        let own = self.screens().filter(|s| s.who == who);
        own.map(|s| s.monitor).collect()
    }

    pub fn knows(&self, who: Who) -> bool {
        self.screens.iter().any(|s| s.who == who)
    }

    pub fn forget(&mut self, who: Who) {
        self.screens.retain(|s| s.who != who);
        self.settle();
    }

    /// Learns which monitors a computer has now. The computer has to be known.
    pub fn update(&mut self, who: Who, monitors: &[Rect]) {
        let is_same = {
            let mut now = self.monitors(who);
            now.len() == monitors.len()
                && monitors.iter().all(|m| {
                    let at = now.iter().position(|n| n == m);
                    at.map(|at| now.swap_remove(at)).is_some()
                })
        };
        if is_same || monitors.is_empty() {
            return;
        }
        let gone: Vec<_> = self
            .screens
            .iter_mut()
            .filter(|s| s.who == who && s.present)
            .filter_map(|screen| {
                screen.present = monitors.contains(&screen.monitor);
                (!screen.present).then(|| screen.clone())
            })
            .collect();
        for monitor in monitors {
            if let Some(known) = self.screens.iter_mut().find(|s| s.is(who, monitor)) {
                known.present = true;
                continue;
            }
            // Another resolution, or a new one next to those that are known.
            let heir = gone
                .iter()
                .find(|s| (s.monitor.x, s.monitor.y) == (monitor.x, monitor.y));
            let stays = self.screens.iter().find(|s| s.who == who && s.present);
            let Some(model) = heir.or(stays).or(gone.first()) else {
                continue;
            };
            let (x, y) = (
                model.x + monitor.x - model.monitor.x,
                model.y + monitor.y - model.monitor.y,
            );
            if let Some(old) = heir.map(Placed::area) {
                // The neighbours keep their distance.
                let (wider, higher) = (monitor.width - old.width, monitor.height - old.height);
                for other in self.screens.iter_mut().filter(|s| s.present) {
                    let right = other.x >= old.x + old.width;
                    let below = other.y >= old.y + old.height;
                    other.shift((
                        if right { wider } else { 0 },
                        if below { higher } else { 0 },
                    ));
                }
            }
            self.screens.push(Placed {
                who,
                x,
                y,
                present: true,
                monitor: *monitor,
            });
        }
        let absent = |s: &Placed| s.who == who && !s.present;
        let mut surplus = self.screens.iter().filter(|s| absent(s)).count();
        self.screens.retain(|s| {
            let drop = absent(s) && surplus > REMEMBERED;
            surplus -= usize::from(drop);
            !drop
        });
        self.settle();
    }

    /// Puts all monitors of a new computer on the desk, the way they lie there,
    /// at `edge` of this computer, or of one of its monitors.
    pub fn place(&mut self, who: Who, monitors: &[Rect], edge: Edge, monitor: Option<&Rect>) {
        self.screens.retain(|s| s.who != who);
        let new = monitors.iter().map(|monitor| Placed {
            who,
            x: monitor.x,
            y: monitor.y,
            present: true,
            monitor: *monitor,
        });
        let own: Vec<_> = self.screens().filter(|s| s.who.is_none()).collect();
        let own: Vec<_> = own.iter().map(|s| s.area()).collect();
        let at = own_part(self, monitor).or_else(|| bounds(&own));
        let (Some(at), Some(size)) = (at, bounds(monitors)) else {
            self.screens.extend(new);
            self.settle();
            return;
        };
        let (x, y) = towards(edge, i32::midpoint(depth(&at, edge), depth(&size, edge)));
        let middle = at.center();
        let wish = Point {
            x: middle.x + f64::from(x),
            y: middle.y + f64::from(y),
        };
        let only = monitor.filter(|_| own_part(self, monitor).is_some());
        *self = self.put(new.collect(), wish, |screen, side| {
            side == edge && screen.who.is_none() && only.is_none_or(|m| screen.monitor == *m)
        });
    }

    /// Makes only a part of the side of `passage` lead to a computer that stands
    /// at `edge`, by moving it along.
    pub fn narrow(&mut self, who: Who, edge: Edge, passage: &Passage) {
        let areas: Vec<_> = self.screens().filter(|s| s.who == who).collect();
        let areas: Vec<_> = areas.iter().map(|s| s.area()).collect();
        let (Some(at), Some(peer)) = (own_part(self, Some(&passage.monitor)), bounds(&areas))
        else {
            return;
        };
        let ((start, length), (now, extent)) = (along(&at, edge), along(&peer, edge));
        let part = |value: f32| start + (f64::from(length) * f64::from(value)).round() as i32;
        let new = if passage.start > 0.0 {
            part(passage.start)
        } else {
            part(passage.end) - extent
        };
        let shift = match edge {
            Edge::Left | Edge::Right => (0, new - now),
            Edge::Top | Edge::Bottom => (new - now, 0),
        };
        let screens = self.screens.iter_mut();
        for screen in screens.filter(|s| s.who == who && s.present) {
            screen.shift(shift);
        }
        self.touching = true;
        self.settle();
    }

    /// The same desk without some of the screens. The others close the gap.
    pub fn lift(&self, lifted: impl Fn(&Placed) -> bool) -> Self {
        let mut plan = self.clone();
        plan.screens.retain(|s| !(s.present && lifted(s)));
        plan.settle();
        plan
    }

    /// Puts screens down together, with their middle as close to `wish` as
    /// possible, next to a side that is `allowed`. Between two others they push
    /// them apart.
    pub fn put(
        &self,
        screens: Vec<Placed>,
        wish: Point,
        allowed: impl Fn(&Placed, Edge) -> bool,
    ) -> Self {
        let areas: Vec<_> = screens.iter().map(Placed::area).collect();
        let Some(size) = bounds(&areas) else {
            return self.clone();
        };
        let mut sides: Vec<_> = self
            .screens()
            .flat_map(|s| Edge::ALL.map(|edge| (s, edge)))
            .filter(|(screen, edge)| allowed(screen, *edge))
            .map(|(screen, edge)| (screen.area(), edge))
            .collect();
        let distance = |(area, edge): &(Rect, Edge)| Side::whole(*area, *edge).distance(wish);
        sides.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        for (area, edge) in sides {
            let length = along(&size, edge).1;
            let middle = match edge {
                Edge::Left | Edge::Right => wish.y,
                Edge::Top | Edge::Bottom => wish.x,
            };
            let start = (middle - f64::from(length) / 2.0).round() as i32;
            for start in beside(along(&area, edge), length, start) {
                let (x, y) = next_to(&area, edge, &size, start);
                let target = Rect { x, y, ..size };
                let Some(mut plan) = self.make_room(&area, edge, &target) else {
                    continue;
                };
                let mut screens = screens.clone();
                for screen in &mut screens {
                    screen.shift((x - size.x, y - size.y));
                }
                plan.screens.extend(screens);
                plan.settle();
                return plan;
            }
        }
        let mut plan = self.clone();
        plan.screens.extend(screens);
        plan.settle();
        plan
    }

    /// Frees `target` at `edge` of `area`, if that is possible.
    fn make_room(&self, area: &Rect, edge: Edge, target: &Rect) -> Option<Self> {
        let is_free =
            |plan: &Self| (!plan.screens().any(|s| overlaps(&s.area(), target))).then_some(());
        if is_free(self).is_some() {
            return Some(self.clone());
        }
        let line = border(area, edge);
        let mut plan = self.clone();
        for screen in plan.screens.iter_mut().filter(|s| s.present) {
            let near = border(&screen.area(), edge.opposite());
            let is_beyond = match edge {
                Edge::Left | Edge::Top => near <= line,
                Edge::Right | Edge::Bottom => near >= line,
            };
            if is_beyond {
                screen.shift(towards(edge, depth(target, edge)));
            }
        }
        is_free(&plan)?;
        Some(plan)
    }

    /// Takes over what another computer knows, as far as it concerns `known`
    /// computers. Its positions count from another corner.
    pub fn merge(&mut self, other: &Self, known: impl Fn(Fingerprint) -> bool) {
        let relevant = |s: &&Placed| s.who.is_none_or(&known);
        let new: Vec<_> = other.screens().filter(relevant).collect();
        let mut moves: HashMap<(i32, i32), usize> = HashMap::new();
        for screen in &new {
            if let Some(old) = self.screens().find(|s| s.is(screen.who, &screen.monitor)) {
                *moves
                    .entry((old.x - screen.x, old.y - screen.y))
                    .or_default() += 1;
            }
        }
        // What most have in common is no movement.
        let most = moves.into_iter().max_by_key(|(by, count)| (*count, *by));
        let Some((shift, _)) = most else {
            return;
        };
        let known_before: Vec<_> = self.screens.iter().map(|s| s.who).collect();
        for screen in new {
            let mut screen = screen.clone();
            screen.shift(shift);
            let own = self
                .screens
                .iter_mut()
                .find(|s| s.is(screen.who, &screen.monitor));
            if let Some(own) = own {
                (own.x, own.y) = (screen.x, screen.y);
            } else if !known_before.contains(&screen.who) {
                // Otherwise the computer itself knows better what it has.
                self.screens.push(screen);
            }
        }
        self.changed = other.changed;
        self.touching = other.touching;
        self.settle();
    }

    /// Whether both have the same monitors, wherever they stand.
    pub fn has_same_screens(&self, other: &Self) -> bool {
        let is_known = |s: &Placed| other.screens().any(|o| o.is(s.who, &s.monitor));
        self.screens().count() == other.screens().count() && self.screens().all(is_known)
    }

    /// Separates what lies on top of each other and brings together what has no
    /// contact, with as little movement as possible. The desk starts at zero.
    fn settle(&mut self) {
        let mut groups: Vec<Vec<usize>> = vec![];
        let areas: Vec<_> = self.screens.iter().map(Placed::area).collect();
        let present = (0..areas.len()).filter(|i| self.screens[*i].present);
        for i in present {
            let is_on = |g: &Vec<usize>| g.iter().any(|j| overlaps(&areas[i], &areas[*j]));
            let touches = |g: &Vec<usize>| {
                g.iter().any(|j| {
                    let touching = |edge| contact(&areas[i], edge, &areas[*j]).is_some();
                    Edge::ALL.into_iter().any(touching)
                })
            };
            if groups.iter().any(is_on) {
                groups.push(vec![i]);
                continue;
            }
            let (near, mut far): (Vec<_>, Vec<_>) = groups.into_iter().partition(touches);
            let mut joined: Vec<_> = near.into_iter().flatten().collect();
            joined.push(i);
            joined.sort_unstable();
            far.push(joined);
            // The first screens stay where they are.
            far.sort_by_key(|g| g[0]);
            groups = far;
        }
        let mut groups = groups.into_iter();
        let mut fixed: Vec<Rect> = match groups.next() {
            Some(group) => group.into_iter().map(|i| areas[i]).collect(),
            None => return,
        };
        for group in groups {
            let own: Vec<_> = group.iter().map(|i| areas[*i]).collect();
            let shift = join(&fixed, &own);
            for i in group {
                self.screens[i].shift(shift);
                fixed.push(self.screens[i].area());
            }
        }
        if let Some(all) = bounds(&fixed) {
            for screen in &mut self.screens {
                screen.shift((-all.x, -all.y));
            }
        }
    }

    /// All ways between two computers.
    pub fn ways(&self) -> Vec<Way> {
        let screens: Vec<_> = self.screens().collect();
        let mut ways = vec![];
        for screen in &screens {
            for edge in Edge::ALL {
                for (other, exit) in self.parts(&screens, screen, edge) {
                    if other.who == screen.who {
                        continue;
                    }
                    let back = self.parts(&screens, other, edge.opposite());
                    let back = back.into_iter().find(|(who, _)| *who == *screen);
                    if let Some((_, entrance)) = back {
                        ways.push(Way {
                            from: screen.who,
                            exit,
                            to: other.who,
                            entrance,
                        });
                    }
                }
            }
        }
        ways
    }

    /// Who gets which part of a side. Unless only the contact counts, the
    /// neighbours share all of it, so that a small screen next to a large one
    /// is easy to hit.
    fn parts<'a>(
        &self,
        screens: &[&'a Placed],
        screen: &Placed,
        edge: Edge,
    ) -> Vec<(&'a Placed, Side)> {
        let area = screen.area();
        let mut contacts: Vec<_> = screens
            .iter()
            .filter_map(|other| Some((*other, contact(&area, edge, &other.area())?)))
            .collect();
        contacts.sort_by_key(|(_, (start, _))| *start);
        let (start, length) = along(&area, edge);
        let own = along(&screen.monitor, edge).0;
        let spans: Vec<_> = contacts.iter().map(|(_, span)| *span).collect();
        let parts = contacts.into_iter().enumerate();
        parts
            .map(|(i, (other, (mut from, mut to)))| {
                if !self.touching {
                    let before = i.checked_sub(1).map(|i| i32::midpoint(spans[i].1, from));
                    let after = spans.get(i + 1).map(|next| i32::midpoint(to, next.0));
                    from = before.unwrap_or(start);
                    to = after.unwrap_or(start + length);
                }
                let side = Side {
                    monitor: screen.monitor,
                    edge,
                    first: own + from - start,
                    last: own + to - start - 1,
                };
                (other, side)
            })
            .collect()
    }
}

/// Where one of the monitors of this computer stands.
fn own_part(plan: &Plan, monitor: Option<&Rect>) -> Option<Rect> {
    let monitor = monitor?;
    let own = plan.screens().find(|s| s.is(None, monitor))?;
    Some(own.area())
}

/// The shortest way for `group` to get in contact with `fixed`.
fn join(fixed: &[Rect], group: &[Rect]) -> (i32, i32) {
    let mut shifts = vec![];
    for at in fixed {
        for area in group {
            for edge in Edge::ALL {
                let (wish, length) = along(area, edge);
                for start in beside(along(at, edge), length, wish) {
                    let (x, y) = next_to(at, edge, area, start);
                    shifts.push((x - area.x, y - area.y));
                }
            }
        }
    }
    let is_free = |(x, y): &(i32, i32)| {
        let moved = |r: &Rect| Rect {
            x: r.x + x,
            y: r.y + y,
            ..*r
        };
        let mut moved = group.iter().map(moved);
        moved.all(|r| !fixed.iter().any(|f| overlaps(f, &r)))
    };
    let length = |(x, y): &(i32, i32)| i64::from(*x).pow(2) + i64::from(*y).pow(2);
    let free = shifts.into_iter().filter(is_free);
    free.min_by_key(length).unwrap_or_default()
}

mod as_text {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use super::Who;

    pub fn serialize<S: Serializer>(who: &Who, to: S) -> Result<S::Ok, S::Error> {
        match who {
            Some(who) => to.collect_str(who),
            None => to.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Who, D::Error> {
        let text = Option::<String>::deserialize(from)?;
        text.map(|text| text.parse().map_err(D::Error::custom))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    const FULL_HD: Rect = rect(0, 0, 1920, 1080);
    const SECOND: Rect = rect(1920, 0, 1920, 1080);

    fn name(number: u8) -> Who {
        Some(Fingerprint::from_bytes([number; 32]))
    }

    /// This computer has two monitors, the other one stands on the right.
    fn desk() -> Plan {
        let mut plan = Plan::default();
        plan.place(None, &[FULL_HD, SECOND], Edge::Right, None);
        plan.place(name(1), &[FULL_HD], Edge::Right, None);
        plan
    }

    fn at(plan: &Plan, who: Who, monitor: Rect) -> (i32, i32) {
        let screen = plan.screens().find(|s| s.is(who, &monitor)).unwrap();
        (screen.x, screen.y)
    }

    fn put(plan: &Plan, who: Who, x: f64, y: f64) -> Plan {
        let screens = plan.screens().filter(|s| s.who == who).cloned().collect();
        let rest = plan.lift(|s| s.who == who);
        rest.put(screens, Point { x, y }, |_, _| true)
    }

    fn check(plan: &Plan) {
        let areas: Vec<_> = plan.screens().map(Placed::area).collect();
        for (i, a) in areas.iter().enumerate() {
            assert!(areas[..i].iter().all(|b| !overlaps(a, b)), "{plan:?}");
            let touches = |b: &Rect| Edge::ALL.iter().any(|e| contact(a, *e, b).is_some());
            assert!(areas.len() == 1 || areas.iter().any(touches), "{plan:?}");
        }
        // There and back is the same way.
        let ways = plan.ways();
        for way in &ways {
            let back = Way {
                from: way.to,
                exit: way.entrance,
                to: way.from,
                entrance: way.exit,
            };
            assert!(ways.contains(&back));
        }
    }

    #[test]
    fn a_screen_between_two_others() {
        let plan = desk();
        check(&plan);
        assert_eq!(at(&plan, name(1), FULL_HD), (3840, 0));
        assert_eq!(plan.ways().len(), 2);

        let plan = put(&plan, name(1), 1900.0, 540.0);
        check(&plan);
        assert_eq!(at(&plan, None, FULL_HD), (0, 0));
        assert_eq!(at(&plan, name(1), FULL_HD), (1920, 0));
        assert_eq!(at(&plan, None, SECOND), (3840, 0));
        let ways = plan.ways();
        let from = |monitor, edge| {
            let mut ways = ways.iter();
            let way = ways.find(|w| w.from.is_none() && w.exit == Side::whole(monitor, edge));
            way.map(|w| (w.to, w.entrance.edge))
        };
        assert_eq!(ways.len(), 4);
        assert_eq!(from(FULL_HD, Edge::Right), Some((name(1), Edge::Left)));
        assert_eq!(from(SECOND, Edge::Left), Some((name(1), Edge::Right)));

        // Taken away again, the others close the gap.
        let plan = put(&plan, name(1), -500.0, 540.0);
        check(&plan);
        assert_eq!(at(&plan, None, SECOND), (3840, 0));
        assert_eq!(at(&plan, name(1), FULL_HD), (0, 0));
    }

    #[test]
    fn a_large_and_a_small_screen_share_the_whole_side() {
        let mut plan = Plan::default();
        let large = rect(0, 0, 3840, 2160);
        plan.place(None, &[large], Edge::Right, None);
        plan.place(name(1), &[FULL_HD], Edge::Left, None);
        check(&plan);
        let way = |plan: &Plan| *plan.ways().iter().find(|w| w.from.is_none()).unwrap();
        assert_eq!(way(&plan).exit, Side::whole(large, Edge::Left));
        assert_eq!(way(&plan).entrance, Side::whole(FULL_HD, Edge::Right));
        plan.touching = true;
        check(&plan);
        assert_eq!((way(&plan).exit.first, way(&plan).exit.last), (540, 1619));

        // Two on one side divide it between them.
        plan.touching = false;
        plan.place(name(2), &[FULL_HD], Edge::Left, None);
        let plan = put(&plan, name(2), 900.0, 1900.0);
        let plan = put(&plan, name(1), 900.0, 300.0);
        check(&plan);
        let mut parts: Vec<_> = plan.ways();
        parts.retain(|w| w.from.is_none());
        parts.sort_by_key(|w| w.exit.first);
        assert_eq!((parts[0].to, parts[1].to), (name(1), name(2)));
        assert_eq!((parts[0].exit.first, parts[1].exit.last), (0, 2159));
        assert_eq!(parts[0].exit.last + 1, parts[1].exit.first);
    }

    #[test]
    fn every_place_is_possible() {
        let mut plan = desk();
        plan.place(name(2), &[rect(0, 0, 3440, 1440)], Edge::Top, None);
        plan.place(
            name(3),
            &[FULL_HD, rect(0, 1080, 1280, 800)],
            Edge::Left,
            None,
        );
        check(&plan);
        for x in (-4000..8000).step_by(700) {
            for y in (-3000..4000).step_by(450) {
                for who in [name(1), name(2), name(3), None] {
                    let moved = put(&plan, who, x.into(), y.into());
                    check(&moved);
                    assert!(moved.has_same_screens(&plan));
                }
            }
        }
    }

    #[test]
    fn monitors_come_and_go() {
        let plan = put(&desk(), name(1), 1900.0, 540.0);
        let mut now = plan.clone();
        now.update(None, &[FULL_HD]);
        check(&now);
        assert_eq!(now.screens().count(), 2);
        assert_eq!(at(&now, name(1), FULL_HD), (1920, 0));
        // Back in the dock, everything stands as before.
        now.update(None, &[SECOND, FULL_HD]);
        assert_eq!(now.ways().len(), 4);
        assert_eq!(at(&now, None, SECOND), (3840, 0));

        // Another resolution does not change the order.
        let larger = rect(0, 0, 2560, 1440);
        now.update(name(1), &[larger]);
        check(&now);
        assert_eq!(now.ways().len(), 4);
        assert!(at(&now, None, FULL_HD).0 < at(&now, name(1), larger).0);
        assert!(at(&now, name(1), larger).0 < at(&now, None, SECOND).0);
    }

    #[test]
    fn a_part_of_the_edge_becomes_a_place() {
        let mut plan = Plan::default();
        plan.place(None, &[FULL_HD, SECOND], Edge::Right, None);
        plan.place(name(1), &[FULL_HD], Edge::Top, Some(&SECOND));
        assert_eq!(at(&plan, name(1), FULL_HD), (1920, 0));
        let (start, end) = (0.5, 1.0);
        let monitor = SECOND;
        let passage = Passage {
            start,
            end,
            monitor,
        };
        plan.narrow(name(1), Edge::Top, &passage);
        check(&plan);
        let mut ways = plan.ways();
        ways.retain(|w| w.from.is_none());
        assert_eq!(ways.len(), 1);
        assert_eq!(ways[0].exit.monitor, SECOND);
        assert_eq!((ways[0].exit.first, ways[0].exit.last), (2880, 3839));
    }

    #[test]
    fn it_survives_the_disk() {
        let plan = put(&desk(), name(1), 1900.0, 540.0);
        let text = toml::to_string(&plan).unwrap();
        assert_eq!(toml::from_str::<Plan>(&text).unwrap(), plan);
    }
}
