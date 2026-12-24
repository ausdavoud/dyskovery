//! The 3D pie: a hub for the open folder, a ring of its largest items and an outer ring with
//! what is inside those. Every value that can move is a spring, so diving into a slice, backing
//! out, growing during a scan and lifting under the pointer share one mechanism and can
//! interrupt each other at any moment.

use std::f32::consts::{PI, TAU};

use gpui::{
    App, Background, Bounds, BoxShadow, Corners, FontWeight, Hsla, PathBuilder, Pixels, Point,
    Rgba, SharedString, SpringConfig, SpringState, TextAlign, TextRun, Window, black, font,
    linear_color_stop, linear_gradient, point, px, size, white,
};

use crate::{
    scan::{Kind, Node},
    theme::Theme,
};

/// Inner and outer radius of the hub, the ring and the outer ring.
const RADII: [(f32, f32); 3] = [(0.0, 0.38), (0.392, 0.80), (0.812, 1.0)];
const RIM: f32 = RADII[2].1;
const GAP: f32 = 0.011;
/// Distance from the camera to the middle of the pie, in pie radii.
const CAMERA: f32 = 5.0;
const HOME_YAW: f32 = -0.5;
const HOME_TILT: f32 = 0.95;

const SHAPE: SpringConfig = SpringConfig::new(120.0, 21.9, 1.0);
const LIFT: SpringConfig = SpringConfig::new(420.0, 26.0, 1.0);
const SWING: SpringConfig = SpringConfig::new(80.0, 15.5, 1.0);

/// Indices into the animated values of a slice. Angles are fractions of a full turn.
const START: usize = 0;
const END: usize = 1;
const INNER: usize = 2;
const OUTER: usize = 3;
const HEIGHT: usize = 4;
const RED: usize = 5;
type Values = [f32; 8];

/// Where one slice should be.
pub struct Slice {
    /// Follows the item from ring to ring; see [`key`].
    pub key: usize,
    pub parent: usize,
    /// Child indices from the open folder. Empty for the hub and the merged rest.
    pub rel: Vec<usize>,
    pub label: SharedString,
    pub size: u64,
    pub ring: usize,
    pub start: f32,
    pub end: f32,
    pub height: f32,
    pub color: Rgba,
}

/// The identity of a node's slice. The tree never changes once scanned, so its address will do.
pub fn key(node: &Node) -> usize {
    std::ptr::from_ref(node) as usize
}

/// The identity of the slice for everything in `dir` too small for its own. Nodes are aligned,
/// so no node has this address.
pub fn rest_key(dir: &Node) -> usize {
    key(dir) + 1
}

/// The part of `dir`'s circle that its descendant at `rel` covers, as fractions of a turn.
pub fn span(dir: &Node, rel: &[usize]) -> (f32, f32) {
    let (mut node, mut start, mut width) = (dir, 0.0, 1.0);
    for &index in rel {
        let total = node.size.max(1) as f64;
        let before: u64 = node.children[..index].iter().map(|child| child.size).sum();
        start += width * before as f64 / total;
        node = &node.children[index];
        width *= node.size as f64 / total;
    }
    (start as f32, (start + width) as f32)
}

/// The colour of `dir`'s child `index`, or `None` if it is part of the merged rest.
pub fn own_color(dir: &Node, index: usize, theme: &Theme) -> Option<Rgba> {
    let child = &dir.children[index];
    let color = *theme.slices.get(index)?;
    (child.size as f64 >= dir.size as f64 * 0.01).then_some(match child.kind {
        Kind::Small => theme.other,
        _ => color,
    })
}

pub fn label(node: &Node) -> SharedString {
    match node.kind {
        Kind::Small => "Small files".into(),
        _ => node.name.to_string_lossy().into_owned().into(),
    }
}

/// The slices that show `dir`.
pub fn layout(dir: &Node, theme: &Theme) -> Vec<Slice> {
    let total = dir.size.max(1) as f64;
    let mut slices = vec![hub(key(dir), theme)];
    let mut start = 0.0;
    for (i, child) in dir.children.iter().enumerate() {
        let Some(color) = own_color(dir, i, theme) else {
            break;
        };
        let share = child.size as f64 / total;
        let height = height(share as f32);
        slices.push(Slice {
            key: key(child),
            parent: key(dir),
            rel: vec![i],
            label: label(child),
            size: child.size,
            ring: 1,
            start: start as f32,
            end: (start + share) as f32,
            height,
            color,
        });
        let mut inner = start;
        for (j, grandchild) in child.children.iter().enumerate().take(14) {
            let share = grandchild.size as f64 / total;
            if share < 0.004 {
                break;
            }
            slices.push(Slice {
                key: key(grandchild),
                parent: key(child),
                rel: vec![i, j],
                label: label(grandchild),
                size: grandchild.size,
                ring: 2,
                start: inner as f32,
                end: (inner + share) as f32,
                height: height * 0.55,
                color: mix(color, theme.sheet.into(), 0.18 + 0.035 * j as f32),
            });
            inner += share;
        }
        // What is left of the folder lies flat, so the outer ring has no holes.
        if child.kind == Kind::Dir && start + share - inner > 0.004 {
            slices.push(Slice {
                key: rest_key(child),
                parent: key(child),
                rel: vec![i],
                label: label(child),
                size: child.size,
                ring: 2,
                start: inner as f32,
                end: (start + share) as f32,
                height: 0.025,
                color: mix(color, theme.sheet.into(), 0.72),
            });
        }
        start += share;
    }
    if start < 0.998 {
        slices.push(Slice {
            key: rest_key(dir),
            parent: key(dir),
            rel: Vec::new(),
            label: "Other".into(),
            size: (total * (1.0 - start)) as u64,
            ring: 1,
            start: start as f32,
            end: 1.0,
            height: height((1.0 - start) as f32) * 0.6,
            color: theme.other,
        });
    }
    slices
}

pub fn hub(key: usize, theme: &Theme) -> Slice {
    Slice {
        key,
        parent: 0,
        rel: Vec::new(),
        label: "".into(),
        size: 0,
        ring: 0,
        start: 0.0,
        end: 1.0,
        height: 0.05,
        color: theme.hub,
    }
}

pub fn height(share: f32) -> f32 {
    0.07 + 0.16 * share.max(0.0).sqrt()
}

/// How angles in the view being left map to angles in the view being opened.
#[derive(Clone, Copy)]
pub struct Jump {
    offset: f32,
    scale: f32,
}

impl Jump {
    /// Opening the slice that covers `start..end`.
    pub fn into(start: f32, end: f32) -> Self {
        let scale = 1.0 / (end - start).max(1e-6);
        Self {
            offset: -start * scale,
            scale,
        }
    }

    /// Going back out to a folder in which the current one covers `start..end`.
    pub fn out_of(start: f32, end: f32) -> Self {
        Self {
            offset: start,
            scale: (end - start).max(1e-6),
        }
    }

    fn dives(self) -> bool {
        self.scale >= 1.0
    }

    fn apply(self, angle: f32) -> f32 {
        (angle * self.scale + self.offset).clamp(0.0, 1.0)
    }

    fn undo(self, angle: f32) -> f32 {
        ((angle - self.offset) / self.scale).clamp(0.0, 1.0)
    }
}

/// A slice on screen: where it is, how fast it is moving and where it is going.
struct Moving {
    slice: Slice,
    at: Values,
    speed: Values,
    to: Values,
    lift: SpringState,
    leaving: bool,
}

struct Axis {
    state: SpringState,
    to: f32,
}

impl Axis {
    fn at(position: f32) -> Self {
        Self {
            state: rest(position),
            to: position,
        }
    }
}

fn rest(position: f32) -> SpringState {
    SpringState {
        position,
        velocity: 0.0,
    }
}

/// The text in the middle of the pie.
pub struct Caption {
    pub title: SharedString,
    pub value: SharedString,
    pub note: SharedString,
}

pub struct Pie {
    slices: Vec<Moving>,
    /// The key of the slice under the pointer or picked in the list.
    pub active: Option<usize>,
    yaw: Axis,
    tilt: Axis,
    zoom: Axis,
    /// How far the slices that are not active fade back.
    fade: Axis,
    bounds: Bounds<Pixels>,
}

impl Pie {
    pub fn new() -> Self {
        Self {
            slices: Vec::new(),
            active: None,
            yaw: Axis::at(HOME_YAW),
            tilt: Axis::at(HOME_TILT),
            zoom: Axis::at(1.0),
            fade: Axis::at(0.0),
            bounds: Bounds::default(),
        }
    }

    pub fn clear(&mut self) {
        self.slices.clear();
        self.active = None;
        self.zoom = Axis::at(0.8);
        self.zoom.to = 1.0;
    }

    /// Sends the pie to a new set of slices. With a `jump` it flies there: the slices both views
    /// share travel to their new place and the others open or fold away beside them. Without
    /// one, new slices fan out from the start of the circle.
    pub fn go(&mut self, slices: Vec<Slice>, jump: Option<Jump>) {
        for moving in &mut self.slices {
            moving.leaving = true;
        }
        for slice in slices {
            let (inner, outer) = RADII[slice.ring];
            let Rgba { r, g, b, .. } = slice.color;
            let to = [slice.start, slice.end, inner, outer, slice.height, r, g, b];
            if let Some(moving) = self.slices.iter_mut().find(|m| m.slice.key == slice.key) {
                moving.leaving = false;
                moving.to = to;
                moving.slice = slice;
                continue;
            }
            let mut at = to;
            at[HEIGHT] = 0.0;
            match jump {
                _ if slice.ring == 0 => at[OUTER] = 0.0,
                None => (at[START], at[END]) = (0.0, 0.0),
                Some(jump) => {
                    at[START] = jump.undo(slice.start);
                    at[END] = jump.undo(slice.end);
                    if jump.dives() {
                        (at[INNER], at[OUTER]) = (RIM, RIM);
                    }
                }
            }
            self.slices.push(Moving {
                slice,
                at,
                speed: [0.0; 8],
                to,
                lift: rest(0.0),
                leaving: false,
            });
        }
        for moving in self.slices.iter_mut().filter(|m| m.leaving) {
            moving.to[HEIGHT] = 0.0;
            match jump {
                _ if moving.slice.ring == 0 => moving.to[OUTER] = 0.0,
                None => (moving.to[START], moving.to[END]) = (1.0, 1.0),
                Some(jump) => {
                    moving.to[START] = jump.apply(moving.to[START]);
                    moving.to[END] = jump.apply(moving.to[END]);
                    if !jump.dives() {
                        (moving.to[INNER], moving.to[OUTER]) = (RIM, RIM);
                    }
                }
            }
        }
        // The camera leans into the move and swings back.
        if let Some(jump) = jump {
            let direction = if jump.dives() { 1.0 } else { -1.0 };
            self.zoom.state.velocity += 1.9 * direction;
            self.tilt.state.velocity += 1.3 * direction;
            self.yaw.state.velocity += 1.6 * direction;
        }
    }

    /// Gives slices new identities, so what was shown during a scan becomes the finished tree.
    pub fn rekey(&mut self, new: impl Fn(usize) -> Option<usize>) {
        for moving in &mut self.slices {
            if let Some(key) = new(moving.slice.key) {
                moving.slice.key = key;
            }
        }
    }

    /// The slice in focus, if it is on screen.
    pub fn active_slice(&self) -> Option<&Slice> {
        let key = self.active?;
        self.slices
            .iter()
            .find(|m| m.slice.key == key && !m.leaving)
            .map(|m| &m.slice)
    }

    /// Nudges a slice that cannot be opened.
    pub fn bump(&mut self, key: usize) {
        for moving in self.slices.iter_mut().filter(|m| m.slice.key == key) {
            moving.lift.velocity += 14.0;
        }
    }

    /// Turns the pie by hand.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw.to -= dx * 0.007;
        self.tilt.to = (self.tilt.to + dy * 0.006).clamp(0.5, 1.45);
    }

    /// Keeps the pie turning during a scan.
    pub fn spin(&mut self, dt: f32) {
        self.yaw.to += dt * 0.35;
    }

    /// Turns back to the usual angle the short way round.
    pub fn face_front(&mut self) {
        let turns = ((self.yaw.state.position - HOME_YAW) / TAU).round();
        self.yaw.to = HOME_YAW + turns * TAU;
        self.tilt.to = HOME_TILT;
    }

    /// Advances every spring by `dt` seconds. Returns whether anything is still moving; when
    /// nothing is, no more frames are drawn.
    pub fn step(&mut self, dt: f32, reduce_motion: bool) -> bool {
        // Long enough for any spring to come to rest.
        let dt = if reduce_motion { 60.0 } else { dt };
        let active = self.active_slice().map(|slice| slice.key);
        self.fade.to = if active.is_some() { 1.0 } else { 0.0 };

        let swing = SWING.propagator(dt);
        let mut moving = false;
        for axis in [
            &mut self.yaw,
            &mut self.tilt,
            &mut self.zoom,
            &mut self.fade,
        ] {
            moving |= advance(
                &swing,
                &mut axis.state.position,
                &mut axis.state.velocity,
                axis.to,
            );
        }
        let (shape, lift) = (SHAPE.propagator(dt), LIFT.propagator(dt));
        self.slices.retain_mut(|m| {
            let mut changing = false;
            for i in 0..m.at.len() {
                changing |= advance(&shape, &mut m.at[i], &mut m.speed[i], m.to[i]);
            }
            let lifted = active.is_some_and(|key| {
                m.slice.ring > 0 && (m.slice.key == key || m.slice.parent == key)
            });
            let to = if lifted && !m.leaving { 1.0 } else { 0.0 };
            moving |= changing | advance(&lift, &mut m.lift.position, &mut m.lift.velocity, to);
            changing || !m.leaving
        });
        moving
    }

    fn view(&self) -> View {
        let (sin, cos) = self.tilt.state.position.sin_cos();
        let Bounds { origin, size } = self.bounds;
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        let radius = (width / 2.5).min(height / (2.0 * sin + 0.4 * cos + 0.22));
        View {
            x: f32::from(origin.x) + width / 2.0,
            y: f32::from(origin.y) + height / 2.0 - 0.03 * radius,
            radius: radius * self.zoom.state.position.max(0.1),
            sin,
            cos,
        }
    }

    /// The slice under the pointer. Follows the line of sight from the tallest top down to the
    /// ground and stops at the first slice in the way, so walls count and hidden slices do not.
    pub fn hit(&self, position: Point<Pixels>) -> Option<&Slice> {
        const STEPS: usize = 20;
        let view = self.view();
        let top = self.slices.iter().map(Moving::height).fold(0.0, f32::max);
        (0..=STEPS).find_map(|step| {
            let z = top * (1.0 - step as f32 / STEPS as f32);
            let ground = view.unproject(position, z);
            self.slices
                .iter()
                .find(|m| !m.leaving && m.height() >= z && self.covers(m, ground))
                .map(|m| &m.slice)
        })
    }

    fn covers(&self, moving: &Moving, (x, y): (f32, f32)) -> bool {
        let radius = x.hypot(y);
        let turn = ((x.atan2(-y) - self.yaw.state.position) / TAU).rem_euclid(1.0);
        (moving.at[INNER]..=moving.at[OUTER]).contains(&radius)
            && (moving.at[START]..=moving.at[END]).contains(&turn)
    }

    pub fn paint(
        &mut self,
        bounds: Bounds<Pixels>,
        caption: &Caption,
        theme: &Theme,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.bounds = bounds;
        let view = self.view();
        view.ground(theme, window);

        let mut pieces: Vec<Piece> = Vec::with_capacity(self.slices.len() * 2);
        for moving in &self.slices {
            split(
                moving,
                self.yaw.state.position,
                CAMERA * view.cos,
                &mut pieces,
            );
        }
        pieces.sort_by(|a, b| {
            let depth = a.order.0.total_cmp(&b.order.0);
            depth.then(a.order.1.total_cmp(&b.order.1))
        });
        let fade = self.fade.state.position.clamp(0.0, 1.0);
        for piece in &pieces {
            piece.paint(&view, fade, theme, window);
        }
        for moving in self
            .slices
            .iter()
            .filter(|m| m.slice.ring == 1 && !m.leaving)
        {
            self.paint_label(moving, &view, fade, window, cx);
        }

        let hub = self.slices.iter().find(|m| m.slice.ring == 0 && !m.leaving);
        let Some(hub) = hub else { return };
        let alpha = (hub.at[OUTER] / RADII[0].1).clamp(0.0, 1.0).powi(3);
        let middle = view.project(0.0, 0.0, hub.height());
        let width = px(view.radius * RADII[0].1 * 1.5);
        let lines = [
            (
                &caption.title,
                12.5,
                FontWeight::MEDIUM,
                theme.text_dim,
                -34.0,
            ),
            (
                &caption.value,
                27.0,
                FontWeight::SEMIBOLD,
                theme.text,
                -15.0,
            ),
            (
                &caption.note,
                11.5,
                FontWeight::NORMAL,
                theme.text_faint,
                19.0,
            ),
        ];
        for (text, size, weight, color, dy) in lines {
            let color = color.opacity(alpha);
            let line = fit(text, size, weight, color, width, window);
            let origin = point(middle.x - line.width() / 2.0, middle.y + px(dy));
            line.paint(origin, px(size * 1.25), TextAlign::Left, None, window, cx)
                .ok();
        }
    }

    /// Writes name and size on a slice if they fit on its top.
    fn paint_label(&self, m: &Moving, view: &View, fade: f32, window: &mut Window, cx: &mut App) {
        // Text on something that moves fast is noise, so it fades with speed.
        let speed = m.speed[START].abs() + m.speed[END].abs() + m.speed[INNER].abs();
        let dimmed = 0.6 * fade * (1.0 - m.lift.position.clamp(0.0, 1.0));
        let alpha = (1.0 - speed * 5.0).clamp(0.0, 1.0) * (1.0 - dimmed);
        if alpha < 0.02 {
            return;
        }
        let [red, green, blue] = [m.at[RED], m.at[RED + 1], m.at[RED + 2]];
        let bright = 0.299 * red + 0.587 * green + 0.114 * blue > 0.62;
        let ink = if bright { black() } else { white() }.opacity(alpha);

        let angle = (m.at[START] + m.at[END]) / 2.0 * TAU + self.yaw.state.position;
        let radius = (m.at[INNER] + m.at[OUTER]) / 2.0;
        let z = m.height();
        let shift = m.shift(self.yaw.state.position);
        let middle = view.project(
            radius * angle.sin() + shift.0,
            -radius * angle.cos() + shift.1,
            z,
        );
        let size_text = crate::app::bytes(m.slice.size).into();
        let size_line = fit(
            &size_text,
            11.0,
            FontWeight::NORMAL,
            ink.opacity(0.85),
            px(200.0),
            window,
        );
        for width in [150.0, 104.0, 72.0] {
            let name = fit(
                &m.slice.label,
                12.5,
                FontWeight::SEMIBOLD,
                ink,
                px(width),
                window,
            );
            let half = name.width().max(size_line.width()) / 2.0 + px(3.0);
            let fits = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)]
                .iter()
                .all(|&(sx, sy)| {
                    let corner = middle + point(half * sx, px(15.0 * sy));
                    let (x, y) = view.unproject(corner, z);
                    self.covers(m, (x - shift.0, y - shift.1))
                });
            if fits {
                for (line, dy, height) in [(&name, -16.0, 16.0), (&size_line, 1.0, 14.0)] {
                    let origin = point(middle.x - line.width() / 2.0, middle.y + px(dy));
                    line.paint(origin, px(height), TextAlign::Left, None, window, cx)
                        .ok();
                }
                return;
            }
        }
    }
}

/// Moves one value along its spring. Returns whether it is still moving.
fn advance(spring: &[[f32; 2]; 2], position: &mut f32, velocity: &mut f32, to: f32) -> bool {
    let away = *position - to;
    if away.abs() < 1e-4 && velocity.abs() < 1e-3 {
        (*position, *velocity) = (to, 0.0);
        return false;
    }
    *position = to + spring[0][0] * away + spring[0][1] * *velocity;
    *velocity = spring[1][0] * away + spring[1][1] * *velocity;
    true
}

/// Shapes `text` on one line, shortened with an ellipsis to at most `width`.
fn fit(
    text: &SharedString,
    size: f32,
    weight: FontWeight,
    color: Hsla,
    width: Pixels,
    window: &Window,
) -> gpui::ShapedLine {
    let mut font = font(crate::FONT);
    font.weight = weight;
    let shape = |text: SharedString| {
        let run = TextRun {
            len: text.len(),
            font: font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(text, px(size), &[run], None)
    };
    // File names may contain line breaks, which a single line cannot hold.
    let text = if text.contains('\n') {
        text.replace('\n', " ").into()
    } else {
        text.clone()
    };
    let line = shape(text.clone());
    if line.width() <= width {
        return line;
    }
    let keep = line.index_for_x(width - px(size * 0.8)).unwrap_or(0);
    shape(format!("{}…", text[..text.floor_char_boundary(keep)].trim_end()).into())
}

fn mix(a: Rgba, b: Rgba, amount: f32) -> Rgba {
    let amount = amount.clamp(0.0, 1.0);
    let channel = |a: f32, b: f32| a + (b - a) * amount;
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: 1.0,
    }
}

/// `light` below 1 darkens, above 1 moves towards white.
fn shade(color: Rgba, light: f32) -> Hsla {
    let target = if light < 1.0 { black() } else { white() };
    mix(color, target.into(), (light - 1.0).abs()).into()
}

/// Brightness of an upright wall whose outside faces (`x`, `y`): the lamp is at the front left.
fn wall_light(x: f32, y: f32) -> f32 {
    0.60 + 0.20 * (-0.65 * x + 0.76 * y)
}

/// The camera. The pie lies flat on the ground with radius 1; x points right, y towards the
/// viewer and z up.
struct View {
    x: f32,
    y: f32,
    radius: f32,
    sin: f32,
    cos: f32,
}

impl View {
    fn project(&self, x: f32, y: f32, z: f32) -> Point<Pixels> {
        let scale = self.radius * CAMERA / (CAMERA - y * self.cos - z * self.sin);
        point(
            px(self.x + x * scale),
            px(self.y + (y * self.sin - z * self.cos) * scale),
        )
    }

    /// The point at height `z` that is drawn at `position`.
    fn unproject(&self, position: Point<Pixels>, z: f32) -> (f32, f32) {
        let u = (f32::from(position.x) - self.x) / self.radius;
        let v = (f32::from(position.y) - self.y) / self.radius;
        let y = (v * (CAMERA - z * self.sin) + CAMERA * z * self.cos)
            / (CAMERA * self.sin + v * self.cos);
        (u * (CAMERA - y * self.cos - z * self.sin) / CAMERA, y)
    }

    /// A soft shadow and a faint plate for the pie to stand on.
    fn ground(&self, theme: &Theme, window: &mut Window) {
        let middle = self.project(0.0, 0.06, 0.0);
        let half = size(px(self.radius * 0.94), px(self.radius * 0.94 * self.sin));
        let bounds = Bounds::new(
            middle - point(half.width, half.height),
            size(half.width * 2.0, half.height * 2.0),
        );
        let shadow = BoxShadow::new(
            px(0.0),
            px(self.radius * 0.07),
            black().opacity(theme.shadow),
        )
        .blur_radius(px(self.radius * 0.13));
        window.paint_drop_shadows(bounds, Corners::all(half.height), &[shadow]);
        for (radius, alpha) in [(1.09, 0.9), (1.17, 0.45)] {
            let circle = arc(0.0, TAU, radius).map(|(x, y)| self.project(x, y, 0.0));
            stroke(circle, 1.0, theme.field.opacity(alpha), window);
        }
    }
}

/// Points along an arc, close enough together to look round at any window size.
fn arc(from: f32, to: f32, radius: f32) -> impl DoubleEndedIterator<Item = (f32, f32)> + Clone {
    let steps = ((to - from).abs() / 0.045).ceil().max(1.0) as usize;
    (0..=steps).map(move |i| {
        let (sin, cos) = (from + (to - from) * i as f32 / steps as f32).sin_cos();
        (radius * sin, -radius * cos)
    })
}

fn fill(
    points: impl Iterator<Item = Point<Pixels>>,
    color: impl Into<Background>,
    window: &mut Window,
) {
    outline(PathBuilder::fill(), points, color, window);
}

fn stroke(
    points: impl Iterator<Item = Point<Pixels>>,
    width: f32,
    color: Hsla,
    window: &mut Window,
) {
    outline(PathBuilder::stroke(px(width)), points, color, window);
}

fn outline(
    mut path: PathBuilder,
    mut points: impl Iterator<Item = Point<Pixels>>,
    color: impl Into<Background>,
    window: &mut Window,
) {
    let Some(first) = points.next() else { return };
    path.move_to(first);
    points.for_each(|point| path.line_to(point));
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

impl Moving {
    fn height(&self) -> f32 {
        (self.at[HEIGHT] + 0.07 * self.lift.position).max(0.0)
    }

    /// How far a lifted slice has slid out of the pie.
    fn shift(&self, yaw: f32) -> (f32, f32) {
        // Half a pie or more has no "outwards".
        let room = (1.0 - (self.at[END] - self.at[START]) * 2.0).clamp(0.0, 1.0);
        let (sin, cos) = ((self.at[START] + self.at[END]) / 2.0 * TAU + yaw).sin_cos();
        let distance = 0.045 * self.lift.position * room;
        (distance * sin, -distance * cos)
    }
}

/// A part of a slice that shows either the inside or the outside of its wall.
struct Piece<'a> {
    moving: &'a Moving,
    from: f32,
    to: f32,
    /// Whether each end is the slice's own edge rather than a split.
    edges: (bool, bool),
    front: bool,
    whole: bool,
    shift: (f32, f32),
    order: (f32, f32),
}

/// How far round from the back the inside of a wall at `radius` can be seen, for a camera `away`
/// from the middle along the ground. Beyond that angle its outside shows.
fn silhouette(radius: f32, away: f32) -> f32 {
    (-radius / away.max(1e-3)).clamp(-1.0, 1.0).acos()
}

/// Cuts a slice into pieces that have an exact back-to-front order, so no depth buffer is
/// needed: first the pieces that show the inside of their wall, from the rim inwards, then those
/// in front of what they surround, from the hub outwards; within a ring from the back round to
/// the front.
fn split<'a>(moving: &'a Moving, yaw: f32, away: f32, pieces: &mut Vec<Piece<'a>>) {
    let [start, end, inner, outer, ..] = moving.at;
    if end - start < 2e-4 || outer - inner < 2e-3 {
        return;
    }
    let shift = moving.shift(yaw);
    let radius = (inner + outer) / 2.0;
    if end - start > 0.999 && inner < 0.02 {
        pieces.push(Piece {
            moving,
            from: 0.0,
            to: TAU,
            edges: (false, false),
            front: true,
            whole: true,
            shift,
            order: (-radius, PI),
        });
        return;
    }
    let side = silhouette(inner, away);
    let cuts = [0.0, side, PI, TAU - side, TAU, TAU + side];
    let first = start * TAU + yaw;
    let last = end * TAU + yaw;
    let full = end - start > 0.9995;
    let mut from = first;
    while last - from > 1e-4 {
        let turn = (from / TAU).floor() * TAU;
        let cut = cuts
            .iter()
            .map(|cut| cut + turn)
            .find(|cut| cut - from > 1e-3);
        let to = cut.unwrap_or(last).min(last);
        let towards_viewer = -((from + to) / 2.0).cos();
        let front = towards_viewer > -side.cos();
        pieces.push(Piece {
            moving,
            from,
            to,
            edges: (from == first && !full, to == last && !full),
            front,
            whole: false,
            shift,
            order: (if front { radius } else { -radius }, towards_viewer),
        });
        from = to;
    }
}

impl Piece<'_> {
    fn paint(&self, view: &View, fade: f32, theme: &Theme, window: &mut Window) {
        let m = self.moving;
        let (inner, outer, top) = (m.at[INNER], m.at[OUTER], m.height());
        // Edges are parallel, so the gap between slices is equally wide all the way out. Splits
        // overlap a little to hide the seam.
        let from = |radius: f32| {
            self.from
                + if self.edges.0 {
                    GAP / 2.0 / radius.max(0.03)
                } else {
                    -0.004
                }
        };
        let to = |radius: f32| {
            self.to
                - if self.edges.1 {
                    GAP / 2.0 / radius.max(0.03)
                } else {
                    -0.004
                }
        };
        if from(outer) >= to(outer) {
            return;
        }
        let inner_ends = if from(inner) < to(inner) {
            (from(inner), to(inner))
        } else {
            let middle = (self.from + self.to) / 2.0;
            (middle, middle)
        };
        let at = |(x, y): (f32, f32), z| view.project(x + self.shift.0, y + self.shift.1, z);

        let base = Rgba {
            r: m.at[RED],
            g: m.at[RED + 1],
            b: m.at[RED + 2],
            a: 1.0,
        };
        let dimmed = if m.slice.ring == 0 { 0.0 } else { 0.55 * fade };
        let lit = m.lift.position.clamp(0.0, 1.0);
        let color = mix(base, theme.sheet.into(), dimmed * (1.0 - lit));

        if top > 0.002 {
            // The two flat faces, each only if it faces the camera.
            for (is_edge, side, inside, outside) in [
                (self.edges.0, -1.0, inner_ends.0, from(outer)),
                (self.edges.1, 1.0, inner_ends.1, to(outer)),
            ] {
                let (sin, cos) = outside.sin_cos();
                let normal = (side * cos, side * sin);
                let to_camera = (-outer * sin, CAMERA * view.cos + outer * cos);
                if is_edge && normal.0 * to_camera.0 + normal.1 * to_camera.1 > 0.0 {
                    let a = (inner * inside.sin(), -inner * inside.cos());
                    let b = (outer * sin, -outer * cos);
                    let corners = [at(a, top), at(b, top), at(b, 0.0), at(a, 0.0)];
                    let light = wall_light(normal.0, normal.1);
                    fill(corners.into_iter(), shade(color, light), window);
                }
            }
            // The round wall facing the camera: outside in front, inside behind the middle.
            if self.whole {
                let side = silhouette(outer, CAMERA * view.cos);
                self.wall(outer, side, TAU - side, 1.0, color, &at, window);
            } else if self.front {
                self.wall(outer, from(outer), to(outer), 1.0, color, &at, window);
            } else if inner > 0.02 {
                self.wall(inner, inner_ends.0, inner_ends.1, -1.0, color, &at, window);
            }
        }

        let outside = arc(from(outer), to(outer), outer);
        let inside = arc(inner_ends.0, inner_ends.1, inner);
        let hole = if self.whole { 0 } else { usize::MAX };
        let points = outside.clone().chain(inside.clone().rev().take(hole));
        // One lamp for the whole pie: brightness depends only on how far back a point is, which
        // a vertical gradient over this piece's own extent reproduces exactly.
        let (back, near) = points
            .clone()
            .fold((f32::MAX, f32::MIN), |(back, near), (_, y)| {
                (back.min(y), near.max(y))
            });
        let light = |y: f32| shade(color, 1.03 - 0.09 * y);
        let gradient = linear_gradient(
            180.0,
            linear_color_stop(light(back), 0.0),
            linear_color_stop(light(near), 1.0),
        );
        fill(points.map(|p| at(p, top)), gradient, window);

        // Light catches the edge between the top and the wall.
        let crease = if self.front {
            outside.map(|p| at(p, top)).collect::<Vec<_>>()
        } else {
            inside.map(|p| at(p, top)).collect()
        };
        if top > 0.01 && (self.front || inner > 0.02) {
            stroke(
                crease.into_iter(),
                1.0,
                white().opacity(0.22 + 0.2 * lit),
                window,
            );
        }
    }

    /// A curved wall in strips narrow enough for a two-colour gradient to look round.
    #[allow(clippy::too_many_arguments)]
    fn wall(
        &self,
        radius: f32,
        from: f32,
        to: f32,
        facing: f32,
        color: Rgba,
        at: &impl Fn((f32, f32), f32) -> Point<Pixels>,
        window: &mut Window,
    ) {
        let top = self.moving.height();
        let strips = ((to - from) / 0.5).ceil().max(1.0) as usize;
        let width = (to - from) / strips as f32;
        let light = |angle: f32| {
            let (sin, cos) = angle.sin_cos();
            shade(color, wall_light(facing * sin, -facing * cos))
        };
        for i in 0..strips {
            let a = from + width * i as f32;
            // Reach under the next strip so no seam shows between them.
            let b = (a + width + 0.01).min(to);
            let edge = arc(a, b, radius);
            let corners = edge
                .clone()
                .map(|p| at(p, top))
                .chain(edge.rev().map(|p| at(p, 0.0)));
            // In front, a growing angle runs from right to left on screen.
            let (left, right) = if facing > 0.0 { (b, a) } else { (a, b) };
            let gradient = linear_gradient(
                90.0,
                linear_color_stop(light(left), 0.0),
                linear_color_stop(light(right), 1.0),
            );
            fill(corners, gradient, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(size: u64, children: Vec<Node>) -> Node {
        Node {
            name: std::ffi::OsString::from("x").into(),
            size,
            files: 1,
            kind: if children.is_empty() {
                Kind::File
            } else {
                Kind::Dir
            },
            children: children.into(),
        }
    }

    fn sample() -> Node {
        let inner = node(600, vec![node(400, vec![]), node(200, vec![])]);
        node(
            1000,
            vec![inner, node(300, vec![]), node(95, vec![]), node(5, vec![])],
        )
    }

    fn settle(pie: &mut Pie) {
        for _ in 0..600 {
            if !pie.step(1.0 / 60.0, false) {
                return;
            }
        }
        panic!("the pie never came to rest");
    }

    fn pie(tree: &Node, theme: &Theme) -> Pie {
        let mut pie = Pie::new();
        pie.bounds = Bounds::new(point(px(20.0), px(50.0)), size(px(900.0), px(700.0)));
        pie.go(layout(tree, theme), None);
        settle(&mut pie);
        pie
    }

    #[test]
    fn slices_cover_the_circle_and_follow_sizes() {
        let theme = Theme::of(gpui::WindowAppearance::Dark);
        let tree = sample();
        let slices = layout(&tree, &theme);
        let ring: Vec<_> = slices.iter().filter(|s| s.ring == 1).collect();
        assert_eq!(ring.len(), 4); // The 0.5% item is merged into "Other".
        assert_eq!(ring.last().unwrap().key, rest_key(&tree));
        assert_eq!((ring[0].start, ring[3].end), (0.0, 1.0));
        for pair in ring.windows(2) {
            assert!((pair[0].end - pair[1].start).abs() < 1e-6);
        }
        let (start, end) = span(&tree, &[0, 1]);
        assert!((start - 0.4).abs() < 1e-6 && (end - 0.6).abs() < 1e-6);
    }

    #[test]
    fn projection_and_its_inverse_agree() {
        let view = View {
            x: 400.0,
            y: 300.0,
            radius: 250.0,
            sin: 0.75,
            cos: 0.66,
        };
        for (x, y, z) in [(0.0, 0.0, 0.0), (0.8, -0.3, 0.2), (-0.5, 0.7, 0.33)] {
            let (u, v) = view.unproject(view.project(x, y, z), z);
            assert!((u - x).abs() < 1e-4 && (v - y).abs() < 1e-4);
        }
    }

    /// Where the top of a slice is drawn, `share` of the way from its inner to its outer edge.
    fn top_of(pie: &Pie, moving: &Moving, share: f32) -> Point<Pixels> {
        let [start, end, inner, outer, ..] = moving.at;
        let angle = (start + end) / 2.0 * TAU + pie.yaw.state.position;
        let radius = inner + (outer - inner) * share;
        let (x, y) = (radius * angle.sin(), -radius * angle.cos());
        pie.view().project(x, y, moving.height())
    }

    #[test]
    fn a_click_lands_on_the_slice_drawn_there() {
        let theme = Theme::of(gpui::WindowAppearance::Dark);
        let tree = sample();
        let mut pie = pie(&tree, &theme);
        // Almost from above, where no slice hides another.
        pie.tilt = Axis::at(1.45);
        for moving in &pie.slices {
            let hit = pie.hit(top_of(&pie, moving, 0.5)).unwrap();
            assert_eq!(hit.key, moving.slice.key);
        }
        assert!(pie.hit(point(px(21.0), px(51.0))).is_none());
    }

    #[test]
    fn a_tall_slice_in_front_takes_the_click() {
        let theme = Theme::of(gpui::WindowAppearance::Dark);
        let tree = sample();
        let mut pie = pie(&tree, &theme);
        pie.tilt = Axis::at(0.5);
        // Turn the largest slice's flat outer ring to the back, behind the slice itself.
        pie.yaw = Axis::at(-0.2 * TAU);
        let outer = pie
            .slices
            .iter()
            .find(|m| m.slice.key == key(&tree.children[0].children[0]));
        let hit = pie.hit(top_of(&pie, outer.unwrap(), 0.05)).unwrap();
        assert_eq!(hit.key, key(&tree.children[0]));
    }

    #[test]
    fn diving_in_and_out_returns_to_the_same_pie() {
        let theme = Theme::of(gpui::WindowAppearance::Dark);
        let tree = sample();
        let mut pie = pie(&tree, &theme);
        let child = &tree.children[0];
        let (start, end) = span(&tree, &[0]);

        pie.go(layout(child, &theme), Some(Jump::into(start, end)));
        for _ in 0..5 {
            pie.step(1.0 / 60.0, false);
        }
        settle(&mut pie);
        let hub = pie
            .slices
            .iter()
            .find(|m| m.slice.key == key(child))
            .unwrap();
        assert_eq!((hub.at[INNER], hub.at[OUTER]), RADII[0]);
        assert_eq!(pie.slices.len(), layout(child, &theme).len());

        // Turn round in mid-flight as well: springs must cope with being interrupted.
        pie.go(layout(&tree, &theme), Some(Jump::out_of(start, end)));
        pie.step(1.0 / 60.0, false);
        pie.go(layout(child, &theme), Some(Jump::into(start, end)));
        pie.step(1.0 / 60.0, false);
        pie.go(layout(&tree, &theme), Some(Jump::out_of(start, end)));
        settle(&mut pie);
        assert_eq!(pie.slices.len(), layout(&tree, &theme).len());
        for m in &pie.slices {
            assert_eq!((m.at[START], m.at[END]), (m.slice.start, m.slice.end));
        }
    }

    #[test]
    fn reduced_motion_arrives_at_once() {
        let theme = Theme::of(gpui::WindowAppearance::Light);
        let tree = sample();
        let mut pie = Pie::new();
        pie.go(layout(&tree, &theme), None);
        pie.step(1.0 / 60.0, true);
        assert!(
            pie.slices
                .iter()
                .all(|m| (m.at[END] - m.slice.end).abs() < 1e-3)
        );
        assert!(!pie.step(1.0 / 60.0, true));
    }
}
