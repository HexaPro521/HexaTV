//! Moving the selection with the arrows of a remote control. The same as in HexaPlay.

use eframe::egui::{self, Event, Id, Key, Order, Rect, Response};

#[derive(Clone, Copy, PartialEq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// Whether the first choice of a window should be taken: nothing is chosen, or only something under the window.
pub fn unchosen(r: &Response) -> bool {
    let Some(f) = r.ctx.memory(|m| m.focused()) else { return true };
    let under = r.ctx.read_response(f).is_some_and(|o| o.layer_id != r.layer_id && o.layer_id.order == Order::Background);
    under && r.layer_id.order != Order::Background
}
/// The next one in a direction.
pub fn toward<T>(from: Rect, d: Dir, all: impl Iterator<Item = (T, Rect)>) -> Option<T> {
    // Turned so that "down" is where to go: how far, and how far to the side.
    let turned = |r: Rect| match d {
        Dir::Down => (r.y_range(), r.x_range()),
        Dir::Up => (egui::Rangef::new(-r.max.y, -r.min.y), r.x_range()),
        Dir::Right => (r.x_range(), r.y_range()),
        Dir::Left => (egui::Rangef::new(-r.max.x, -r.min.x), r.y_range()),
    };
    let (go, side) = turned(from);
    let level = matches!(d, Dir::Left | Dir::Right);
    let next = all.filter_map(|(t, r)| {
        let (g, s) = turned(r);
        if g.min < go.center() || g.center() <= go.center() {
            return None;
        }
        let far = (g.min - go.max).max(0.0);
        let off = (s.min - side.max).max(side.min - s.max).max(0.0);
        // Left and right stay in their row, more or less.
        (!level || off <= 40.0 + far).then_some((far + off * 2.0 + (s.center() - side.center()).abs() * 0.05, t))
    });
    next.min_by(|a, b| a.0.total_cmp(&b.0)).map(|n| n.1)
}
/// Moves to the next button with the arrow keys. egui does that by itself, but it also goes to buttons under a popup,
/// sees nothing that lies too far to the side, and takes one step when two keys come at once.
pub fn steer(ctx: &egui::Context, before: Option<Id>) -> Option<Id> {
    if ctx.text_edit_focused() {
        return None;
    }
    let keys: Vec<Key> = ctx.input(|i| i.events.iter().filter_map(|e| match e { Event::Key { key, pressed: true, modifiers, .. } if !modifiers.any() => Some(*key), _ => None }).collect());
    let keys: Vec<Key> = keys.into_iter().filter(|k| matches!(k, Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown)).collect();
    if keys.is_empty() {
        return None;
    }
    ctx.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    // Chosen just now, because of this very key.
    let from = ctx.memory(|m| m.focused()).filter(|f| before == Some(*f))?;
    let layer = ctx.read_response(from)?.layer_id;
    let all: Vec<(Id, Rect)> = ctx.viewport(|v| v.this_pass.widgets.get_layer(layer).filter(|w| w.enabled && w.sense.is_focusable() && w.sense.senses_click()).map(|w| (w.id, w.rect)).collect());
    let mut at = from;
    for k in keys {
        let Some(r) = all.iter().find(|w| w.0 == at).map(|w| w.1) else { break };
        let d = match k { Key::ArrowLeft => Dir::Left, Key::ArrowRight => Dir::Right, Key::ArrowUp => Dir::Up, _ => Dir::Down };
        at = toward(r, d, all.iter().copied().filter(|w| w.0 != at)).unwrap_or(at);
    }
    if at != from {
        ctx.memory_mut(|m| m.request_focus(at));
        ctx.request_repaint();
    }
    (at != from).then_some(at)
}
